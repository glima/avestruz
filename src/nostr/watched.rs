// SPDX-License-Identifier: MIT

//! How far in each video was when it was left: where it plays on from
//! the next time it is played.
//!
//! A video, or sound, that was not played to its end is one to go on
//! with. Where it was left is kept here, by its address, and when that
//! was; one that played to its end, or was taken back to its start, is
//! kept nothing of (see [`crate::video`] for when either is said).
//!
//! What is kept is let go of along with the notes: a sweep of the event
//! store, which takes out what is older than the settings say notes are
//! kept, takes out what was left at or before that same moment (see
//! [`crate::nostr::sweep`]). Where notes are kept for good, so is this,
//! up to [`WATCHED_MAX`] of them: past that, the ones left longest ago
//! go.
//!
//! ```mermaid
//! flowchart TD
//!     left["A video is held, left, or plays on: every few seconds"] --> where{"Some way in, and some way from its end?"}
//!     where -->|"yes"| kept["Kept: how far in, and when"]
//!     where -->|"no: at its start, or played out"| gone["Nothing is kept of it"]
//!     kept --> again["It is played again"]
//!     again --> on["It goes there once it has something to play"]
//!     kept --> swept["The store is swept of what is older than notes are kept"]
//!     swept --> gone
//! ```
//!
//! It is kept in a file of its own inside the store's directory, so that
//! whatever does away with the store does away with it (see
//! [`crate::nostr::beside_store`]). The addresses are not in it: each is
//! kept as its SHA-256, which is all that is needed to find one again,
//! so the file is no list of what was watched to whoever reads it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::nostr::beside_store;

/// How many videos it is kept of where they were left.
pub const WATCHED_MAX: usize = 500;

/// The file that is kept in, in the directory of the event store.
const FILE: &str = "watched.json";

/// Where one video was left.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Left {
    /// How far in, in seconds.
    at: f64,
    /// When that was, in seconds.
    when: u64,
}

/// Where each video was left, by the SHA-256 of its address, as hex.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Watched {
    by: HashMap<String, Left>,
}

/// What the video at `url` is kept by.
fn key(url: &str) -> String {
    Sha256::digest(url.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether `at` is somewhere a video can be: a number, and not before
/// its start.
fn is_somewhere(at: f64) -> bool {
    at.is_finite() && at >= 0.0
}

impl Watched {
    /// How far in the video at `url` was when it was left, in seconds,
    /// if it was left anywhere.
    pub fn left_at(&self, url: &str) -> Option<f64> {
        self.by.get(&key(url)).map(|left| left.at)
    }

    /// The video at `url` was left `at` seconds in, at `now`; or, with
    /// no `at`, is left nowhere any more. No more than [`WATCHED_MAX`]
    /// are kept: the ones left longest ago go.
    pub fn note(&mut self, url: &str, at: Option<f64>, now: u64) {
        match at.filter(|at| is_somewhere(*at)) {
            Some(at) => {
                self.by.insert(key(url), Left { at, when: now });
            }
            None => {
                self.by.remove(&key(url));
            }
        }
        while self.by.len() > WATCHED_MAX {
            let Some(oldest) = self.by.iter().min_by_key(|(_, left)| left.when).map(|(key, _)| key.clone()) else {
                break;
            };
            self.by.remove(&oldest);
        }
    }

    /// The store was swept of what was written at `before` and earlier:
    /// what was left then or earlier goes with it.
    pub fn forget(&mut self, before: u64) {
        self.by.retain(|_, left| left.when > before);
    }

    /// Where this is kept, for the store in `store`.
    pub fn path_in(store: &Path) -> PathBuf {
        store.join(FILE)
    }

    /// What `path` says, less what is nowhere a video can be; or
    /// nothing, if it says nothing that can be read.
    pub async fn load(path: &Path) -> Self {
        let mut kept: Self = beside_store::load(path).await;
        kept.by.retain(|_, left| is_somewhere(left.at));
        kept
    }

    /// Write this to `path`, whole or not at all.
    pub async fn save(&self, path: &Path) -> std::io::Result<()> {
        beside_store::save(self, path).await
    }
}

#[cfg(test)]
mod tests {
    use super::{WATCHED_MAX, Watched};

    const VIDEO: &str = "https://example.com/a.mp4";

    #[test]
    fn where_a_video_was_left_is_kept_until_it_is_left_nowhere() {
        let mut watched = Watched::default();
        assert_eq!(watched.left_at(VIDEO), None);
        watched.note(VIDEO, Some(72.5), 1_000);
        assert_eq!(watched.left_at(VIDEO), Some(72.5));
        // Of that video alone, by the whole of its address.
        assert_eq!(watched.left_at("https://example.com/a.mp4?x=1"), None);
        assert_eq!(watched.left_at("https://example.com/b.mp4"), None);
        // Left further in, it is where it was left last.
        watched.note(VIDEO, Some(90.0), 1_010);
        assert_eq!(watched.left_at(VIDEO), Some(90.0));
        // Played out: nothing is kept of it, and saying so again changes
        // nothing.
        watched.note(VIDEO, None, 1_020);
        assert_eq!(watched, Watched::default());
        watched.note(VIDEO, None, 1_030);
        assert_eq!(watched, Watched::default());
    }

    #[test]
    fn what_is_nowhere_a_video_can_be_is_not_kept() {
        let mut watched = Watched::default();
        for at in [f64::NAN, f64::INFINITY, -1.0] {
            watched.note(VIDEO, Some(40.0), 1_000);
            watched.note(VIDEO, Some(at), 1_001);
            assert_eq!(watched.left_at(VIDEO), None, "{at}");
        }
    }

    #[test]
    fn a_sweep_takes_what_was_left_at_or_before_its_limit() {
        let mut watched = Watched::default();
        watched.note("https://example.com/old.mp4", Some(10.0), 100);
        watched.note("https://example.com/at.mp4", Some(20.0), 200);
        watched.note("https://example.com/new.mp4", Some(30.0), 201);
        watched.forget(200);
        assert_eq!(watched.left_at("https://example.com/old.mp4"), None);
        assert_eq!(watched.left_at("https://example.com/at.mp4"), None);
        assert_eq!(watched.left_at("https://example.com/new.mp4"), Some(30.0));
        // One that is left again is as new as that.
        watched.note("https://example.com/old.mp4", Some(12.0), 300);
        watched.forget(250);
        assert_eq!(watched.left_at("https://example.com/old.mp4"), Some(12.0));
        assert_eq!(watched.left_at("https://example.com/new.mp4"), None);
    }

    #[test]
    fn only_so_many_are_kept_and_the_ones_left_longest_ago_go() {
        let mut watched = Watched::default();
        let video = |number: usize| format!("https://example.com/{number}.mp4");
        for number in 0..WATCHED_MAX + 3 {
            watched.note(&video(number), Some(10.0), 1_000 + number as u64);
        }
        assert_eq!(watched.by.len(), WATCHED_MAX);
        for number in 0..3 {
            assert_eq!(watched.left_at(&video(number)), None, "{number}");
        }
        assert_eq!(watched.left_at(&video(3)), Some(10.0));
        assert_eq!(watched.left_at(&video(WATCHED_MAX + 2)), Some(10.0));
    }

    #[test]
    fn what_is_kept_is_read_back_and_names_no_address() {
        let directory = std::env::temp_dir().join(format!("avestruz-test-watched-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = Watched::path_in(&directory);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            // Nothing there yet.
            assert_eq!(Watched::load(&path).await, Watched::default());
            let mut watched = Watched::default();
            watched.note(VIDEO, Some(72.5), 1_000);
            watched.save(&path).await.unwrap();
            assert_eq!(Watched::load(&path).await, watched);
            let written = std::fs::read_to_string(&path).unwrap();
            assert!(!written.contains("example.com") && !written.contains("a.mp4"), "{written}");
            // What can't be read is nothing; and a place that is none is
            // left out.
            std::fs::write(&path, "not json").unwrap();
            assert_eq!(Watched::load(&path).await, Watched::default());
            std::fs::write(&path, r#"{"by":{"aa":{"at":-3.0,"when":5},"bb":{"at":4.0,"when":6}}}"#).unwrap();
            assert_eq!(Watched::load(&path).await.by.len(), 1);
        });
        let _ = std::fs::remove_dir_all(&directory);
    }
}
