// SPDX-License-Identifier: MIT

//! What was fetched from the web, kept on disk so that it is not fetched
//! again at every start.
//!
//! A [`DiskCache`] is a directory of files, one for each thing kept,
//! named by the hash of what it is kept as: its address, and which form
//! of it this is. Nothing in a name says whose picture it is. What is
//! kept, and how it is written, is its owner's to say (see
//! [`crate::images`], which keeps avatars, emoji and the pictures taken
//! of videos); this is where it is put, how
//! long it counts as fresh, and what goes when there is too much.
//!
//! A file is fresh for a while after it was written. Past that it is
//! still there, but stale: its owner asks the web again, and falls back
//! on it if nobody answers. So what changed at the same address is seen
//! within that while, and what is on disk still shows with no network.
//!
//! What is used is written anew as it goes stale, so a file that has
//! grown old was not asked for in a long time. Those go at the start of a
//! run (see [`DiskCache::sweep`]), and after them the oldest, for as long
//! as the directory holds more than it may.
//!
//! | Limit | Value | Constant |
//! |---|---|---|
//! | Fresh for | 7 days | [`FRESH_FOR`] |
//! | Kept for | 30 days | [`KEPT_FOR`] |
//! | All of it | 64 MiB | [`MAX_BYTES`] |
//!
//! It is a cache: losing any of it costs a fetch. A file that cannot be
//! written is not kept, one that cannot be read was not there, and
//! neither is said to anyone but the journal.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

/// How long what is kept counts as what is there now.
pub(crate) const FRESH_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How long what is kept stays without being written anew: what is
/// older was not asked for since it went stale.
pub(crate) const KEPT_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// How many bytes the files kept may take, all together.
pub(crate) const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// What a file that is being written ends in, until it is whole.
const UNFINISHED: &str = "part";

/// What was kept of something, and whether it still counts as what is
/// there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub bytes: Vec<u8>,
    pub fresh: bool,
}

/// A directory of things fetched, kept by what they are (see the
/// [module](self)).
#[derive(Debug, Clone)]
pub struct DiskCache {
    /// Where the files are. `None` keeps nothing: there is nowhere to.
    directory: Option<PathBuf>,
    fresh_for: Duration,
    kept_for: Duration,
    max_bytes: u64,
}

impl DiskCache {
    /// The cache of avatars, and of the emoji kept with them: under the
    /// user's cache directory, which is what may be deleted at any time.
    pub fn of_avatars() -> Self {
        let directory = dirs::cache_dir().map(|cache| cache.join("cosmic-applet-avestruz").join("avatars"));
        Self { directory, fresh_for: FRESH_FOR, kept_for: KEPT_FOR, max_bytes: MAX_BYTES }
    }

    /// The cache of the pictures that stand for videos that bring none
    /// (see [`crate::video::still`]), beside that of avatars: each is a
    /// video fetched as far as its first picture, and the same videos
    /// are in a feed at every start. What is at a video's address does
    /// not change as a person's picture does: one is fresh for as long
    /// as it is kept.
    pub fn of_stills() -> Self {
        let directory = dirs::cache_dir().map(|cache| cache.join("cosmic-applet-avestruz").join("stills"));
        Self { directory, fresh_for: KEPT_FOR, kept_for: KEPT_FOR, max_bytes: MAX_BYTES }
    }

    /// A cache that keeps nothing.
    pub fn nowhere() -> Self {
        Self { directory: None, fresh_for: FRESH_FOR, kept_for: KEPT_FOR, max_bytes: MAX_BYTES }
    }

    /// A cache in `directory`, with limits of its own.
    #[cfg(test)]
    pub fn at(directory: PathBuf, fresh_for: Duration, kept_for: Duration, max_bytes: u64) -> Self {
        Self { directory: Some(directory), fresh_for, kept_for, max_bytes }
    }

    /// The file `what` is kept in: its hash, so that any address makes a
    /// name, and none can be read from one.
    fn path(&self, what: &str) -> Option<PathBuf> {
        let name: String = Sha256::digest(what.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
        Some(self.directory.as_ref()?.join(name))
    }

    /// What is kept as `what`, if anything is, and whether it is fresh
    /// at `now`. What says it was written after `now` is stale: a clock
    /// was wrong, and there is no telling how old it is.
    pub fn read(&self, what: &str, now: SystemTime) -> Option<Kept> {
        let path = self.path(what)?;
        let written = fs::metadata(&path).and_then(|file| file.modified()).ok()?;
        let bytes = fs::read(&path).ok()?;
        let fresh = now.duration_since(written).is_ok_and(|age| age < self.fresh_for);
        Some(Kept { bytes, fresh })
    }

    /// Keep `bytes` as `what`, in place of what was kept as it: whole or
    /// not at all, whoever else reads it meanwhile.
    pub fn write(&self, what: &str, bytes: &[u8]) {
        let Some(path) = self.path(what) else {
            return;
        };
        let unfinished = path.with_extension(format!("{}-{UNFINISHED}", std::process::id()));
        let written = (|| {
            if let Some(directory) = path.parent() {
                fs::create_dir_all(directory)?;
            }
            fs::File::create(&unfinished)?.write_all(bytes)?;
            fs::rename(&unfinished, &path)
        })();
        if let Err(e) = written {
            tracing::debug!("nothing kept in {}: {e}", path.display());
            let _ = fs::remove_file(&unfinished);
        }
    }

    /// Keep nothing as `what` any more: it is not there to be had.
    pub fn forget(&self, what: &str) {
        if let Some(path) = self.path(what) {
            let _ = fs::remove_file(path);
        }
    }

    /// Take out what was not asked for in a long time, as of `now`: what
    /// was written longer ago than files are kept for, and what was left
    /// half written. Then the oldest, until what stays is no more than
    /// may be kept. Returns how many files went, and how many bytes stay.
    pub fn sweep(&self, now: SystemTime) -> (usize, u64) {
        let Some(files) = self.directory.as_deref().and_then(|directory| fs::read_dir(directory).ok()) else {
            return (0, 0);
        };
        let mut gone = 0;
        let mut remove = |path: &Path| {
            if fs::remove_file(path).is_ok() {
                gone += 1;
            }
        };
        let mut kept: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        for file in files.flatten() {
            let (path, Ok(about)) = (file.path(), file.metadata()) else {
                continue;
            };
            if !about.is_file() {
                continue;
            }
            let written = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let age = now.duration_since(written).unwrap_or_default();
            // Left by a run that ended while it wrote: not while it may
            // still be one that is being written.
            let unfinished = path.extension().is_some_and(|ends| ends.to_string_lossy().ends_with(UNFINISHED));
            match unfinished {
                true if age > Duration::from_secs(60) => remove(&path),
                true => {}
                false if age > self.kept_for => remove(&path),
                false => kept.push((written, about.len(), path)),
            }
        }
        let mut bytes: u64 = kept.iter().map(|(_, size, _)| size).sum();
        kept.sort();
        for (_, size, path) in &kept {
            if bytes <= self.max_bytes {
                break;
            }
            remove(path);
            bytes -= size;
        }
        (gone, bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use super::{DiskCache, Kept};

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    /// An empty directory of this test's own, by `name`.
    fn directory(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-cache-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        path
    }

    /// A cache in a directory of its own: fresh for a week, kept for a
    /// month, of `max_bytes` at the most.
    fn cache(name: &str, max_bytes: u64) -> (DiskCache, PathBuf) {
        let directory = directory(name);
        (DiskCache::at(directory.clone(), 7 * DAY, 30 * DAY, max_bytes), directory)
    }

    /// The names of the files in `directory`.
    fn names(directory: &PathBuf) -> Vec<String> {
        let mut names: Vec<String> =
            fs::read_dir(directory).unwrap().map(|file| file.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn what_was_kept_is_read_back_and_is_fresh_for_a_while() {
        let (cache, directory) = cache("fresh", 1_000);
        assert_eq!(cache.read("https://example.com/a.jpg", SystemTime::now()), None);

        // Now is after it was written: a file says when by a clock that
        // is never ahead of the one that is read here.
        cache.write("https://example.com/a.jpg", b"a picture");
        let now = SystemTime::now();
        let fresh = Kept { bytes: b"a picture".to_vec(), fresh: true };
        assert_eq!(cache.read("https://example.com/a.jpg", now), Some(fresh.clone()));
        assert_eq!(cache.read("https://example.com/a.jpg", now + 6 * DAY), Some(fresh));
        // Past that it is still there, and said to be stale.
        let stale = Kept { bytes: b"a picture".to_vec(), fresh: false };
        assert_eq!(cache.read("https://example.com/a.jpg", now + 8 * DAY), Some(stale.clone()));
        // So is one a wrong clock wrote: there is no telling its age.
        assert_eq!(cache.read("https://example.com/a.jpg", now - DAY), Some(stale));
        // Another address, or another form of the same, is another file.
        assert_eq!(cache.read("https://example.com/b.jpg", now), None);

        // Written again, it is what was written last; forgotten, nothing.
        cache.write("https://example.com/a.jpg", b"another");
        assert_eq!(cache.read("https://example.com/a.jpg", now).map(|kept| kept.bytes), Some(b"another".to_vec()));
        cache.forget("https://example.com/a.jpg");
        assert_eq!(cache.read("https://example.com/a.jpg", now), None);
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn a_name_says_nothing_of_the_address_and_any_address_makes_one() {
        let (cache, directory) = cache("names", 1_000);
        let address = "https://example.com/../../etc/passwd?who=ana&size=64 px";
        cache.write(address, b"x");
        let names = names(&directory);
        assert_eq!(names.len(), 1, "written whole, with nothing left beside it: {names:?}");
        assert!(names[0].len() == 64 && names[0].chars().all(|c| c.is_ascii_hexdigit()), "{names:?}");
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn a_cache_with_nowhere_to_keep_anything_keeps_nothing() {
        let cache = DiskCache::nowhere();
        cache.write("https://example.com/a.jpg", b"a picture");
        assert_eq!(cache.read("https://example.com/a.jpg", SystemTime::now()), None);
        cache.forget("https://example.com/a.jpg");
        assert_eq!(cache.sweep(SystemTime::now()), (0, 0));
    }

    #[test]
    fn a_sweep_takes_what_grew_old_and_then_the_oldest_until_it_fits() {
        let (cache, directory) = cache("sweep", 25);
        let now = SystemTime::now();
        let aged = |what: &str, days: u32| {
            cache.write(what, b"ten bytes!");
            let file = fs::File::options().write(true).open(cache.path(what).unwrap()).unwrap();
            file.set_modified(now - days * DAY).unwrap();
        };
        aged("grown old", 31);
        aged("oldest", 20);
        aged("older", 10);
        aged("newer", 2);
        aged("newest", 0);
        // Left half written by a run that is over, and by one that may
        // not be.
        let left = directory.join("0123.999-part");
        fs::write(&left, b"half").unwrap();
        fs::File::options().write(true).open(&left).unwrap().set_modified(now - DAY).unwrap();
        fs::write(directory.join("4567.998-part"), b"half").unwrap();

        // What grew old goes, and what was left behind; then the oldest,
        // until two of ten bytes are what stays.
        assert_eq!(cache.sweep(now), (4, 20));
        let stays = |what: &str| cache.read(what, now).is_some();
        assert!(stays("newest") && stays("newer"));
        assert!(!stays("older") && !stays("oldest") && !stays("grown old"));
        assert!(!left.exists() && directory.join("4567.998-part").exists());
        // Nothing more goes the next time.
        assert_eq!(cache.sweep(now), (0, 20));
        let _ = fs::remove_dir_all(directory);
    }
}
