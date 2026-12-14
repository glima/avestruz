// SPDX-License-Identifier: MIT

//! A picture that moves, played from the file it came as: its frames read
//! a few ahead of the one that shows, while it shows, and never all kept.
//!
//! The frames of a short one are kept, every one, and shown in turn (see
//! [`crate::images`]): that costs nothing while it plays. A long one does
//! not fit: half a minute of a picture as wide as a row is hundreds of
//! megabytes of pixels. What it came as is a few megabytes, though, and
//! reading one frame of it takes less time than the frame shows for. So
//! that is kept instead, and read as it plays.
//!
//! ```mermaid
//! sequenceDiagram
//!     participant picture as The picture, in view
//!     participant played as Played
//!     participant reader as A thread of its own
//!     picture->>played: which frame, at this time?
//!     played->>reader: started, if none is at it
//!     loop while there is room ahead
//!         reader->>reader: read the next frame of the file
//!         reader->>played: a frame, and how long it shows
//!     end
//!     played-->>picture: the frame whose turn it is, and for how much longer
//!     Note over reader: no room ahead: waits to be asked for more
//!     Note over picture: out of view, or the popup closed: asks nothing
//!     Note over reader: nobody asked for a while: lets go of what it read, and ends
//! ```
//!
//! Frames are read in the order they come, which is the only order they
//! can be read in: each is what changed since the one before. A picture
//! that was out of view long enough for its reader to end starts over
//! from its first frame when it is looked at again.
//!
//! What reads the frames is not known here: it is handed in, as
//! something that reads them once through (see [`Read`]). A file that
//! can't be read, or stops being readable, leaves the picture at the
//! frame it shows, and is not tried again.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cosmic::widget::image::Handle;

/// A frame, and for how many milliseconds it shows.
pub type Frame = (Handle, u64);

/// What reads the frames of a picture once through, from its first:
/// each is given to what it is called with, until that says no more are
/// wanted, or there are no more.
pub type Read = dyn Fn(&mut dyn FnMut(Frame) -> bool) + Send + Sync;

/// How many frames are read ahead of the one that shows.
const AHEAD: usize = 4;

/// How long the reader waits for room ahead before it ends: for as long
/// as nobody looks at the picture.
const IDLE: Duration = Duration::from_secs(5);

/// How many milliseconds late a frame may be and still take its turn
/// from when the one before it ended, so that the pace holds: one later
/// than that takes it from when it is shown. A picture that was out of
/// view is that late, and so is one whose frames are read slower than
/// they show.
const LATE_MS: u64 = 250;

/// In how many milliseconds a picture whose next frame is due, and not
/// read yet, asks again.
pub const SOON_MS: u64 = 20;

/// The frame that shows, and when its turn ends, in the milliseconds
/// the picture counts.
struct Shown {
    frame: Handle,
    ends: u64,
}

#[derive(Default)]
struct Playing {
    shown: Option<Shown>,
    /// Read, and not shown yet, in the order they show.
    ahead: VecDeque<Frame>,
    /// A thread is reading.
    reading: bool,
    /// The file gave no frame when it was last read, or reading it went
    /// wrong: it is not read again.
    over: bool,
}

struct Shared {
    playing: Mutex<Playing>,
    /// Where the reader waits for room ahead.
    room: Condvar,
    idle: Duration,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Playing> {
        self.playing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keep `frame` to be shown after those ahead, waiting for room if
    /// there is none. Whether more are wanted: not if nobody made room
    /// for as long as [`IDLE`], and then what was read ahead is let go
    /// of, and reading is over until it is asked for again.
    fn put(&self, frame: Frame) -> bool {
        let mut playing = self.lock();
        while playing.ahead.len() >= AHEAD {
            let (waited, timeout) = self.room.wait_timeout(playing, self.idle).unwrap_or_else(PoisonError::into_inner);
            playing = waited;
            if timeout.timed_out() && playing.ahead.len() >= AHEAD {
                playing.ahead.clear();
                playing.reading = false;
                return false;
            }
        }
        playing.ahead.push_back(frame);
        true
    }
}

/// Says that reading ended, if it ended by going wrong: whatever read
/// the file panicked, and the file is not read again.
struct Reading(Arc<Shared>);

impl Drop for Reading {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let mut playing = self.0.lock();
            playing.reading = false;
            playing.over = true;
        }
    }
}

/// Read the frames over and over, for as long as they are wanted.
fn read_on(read: &Read, shared: &Arc<Shared>) {
    let _reading = Reading(Arc::clone(shared));
    loop {
        let (mut any, mut wanted) = (false, true);
        read(&mut |frame| {
            any = true;
            wanted = shared.put(frame);
            wanted
        });
        if !wanted {
            return;
        }
        if !any {
            let mut playing = shared.lock();
            playing.reading = false;
            playing.over = true;
            return;
        }
    }
}

/// A picture that moves, played from what it came as. See the
/// [module docs](self).
pub struct Played {
    read: Arc<Read>,
    shared: Arc<Shared>,
}

impl Played {
    /// What `read` reads, over and over.
    pub fn new(read: Arc<Read>) -> Self {
        Self::waiting(read, IDLE)
    }

    /// As [`Self::new`], with a reader that ends when nobody made room
    /// for `idle`.
    fn waiting(read: Arc<Read>, idle: Duration) -> Self {
        Self { read, shared: Arc::new(Shared { playing: Mutex::default(), room: Condvar::new(), idle }) }
    }

    /// How many frames are kept at the most: the one that shows, and
    /// those read ahead of it.
    pub const fn kept_at_most() -> usize {
        AHEAD + 1
    }

    /// The frame that shows `elapsed` milliseconds into what the picture
    /// counts, and in how many more it asks again: when that frame's turn
    /// ends, or sooner if the next is due and not read yet; and never
    /// ([`u64::MAX`]) if none is to come after it. `None` until the first
    /// frame is read, and of a file that gave none.
    ///
    /// Asking is what has the frames read: a reader is started if none
    /// is at it, and one that waited for room is given some.
    pub fn frame(&self, elapsed: u64) -> Option<(Handle, u64)> {
        let mut playing = self.shared.lock();
        // Those whose turn has come and gone are passed over, so that
        // one asked late catches up.
        while playing.shown.as_ref().is_none_or(|shown| elapsed >= shown.ends) {
            let Some((frame, shows)) = playing.ahead.pop_front() else {
                break;
            };
            let starts = match &playing.shown {
                Some(shown) if elapsed.saturating_sub(shown.ends) <= LATE_MS => shown.ends,
                _ => elapsed,
            };
            playing.shown = Some(Shown { frame, ends: starts.saturating_add(shows.max(1)) });
        }
        if !playing.reading && !playing.over {
            playing.reading = true;
            let (read, shared) = (Arc::clone(&self.read), Arc::clone(&self.shared));
            let started = std::thread::Builder::new().name("frames".to_string()).spawn(move || read_on(&*read, &shared));
            if started.is_err() {
                playing.reading = false;
                playing.over = true;
            }
        }
        self.shared.room.notify_one();
        let shown = playing.shown.as_ref()?;
        let more = match shown.ends.saturating_sub(elapsed) {
            // None is to come after it: it stays.
            _ if playing.over && playing.ahead.is_empty() => u64::MAX,
            // Due, and the next is not read yet.
            0 => SOON_MS,
            more => more,
        };
        Some((shown.frame.clone(), more))
    }

    /// Whether the first frame is yet to be read, of a file that may
    /// still give one.
    pub fn is_starting(&self) -> bool {
        let playing = self.shared.lock();
        playing.shown.is_none() && !playing.over
    }
}

#[cfg(test)]
mod tests {
    use super::{AHEAD, Frame, LATE_MS, Played, Read};
    use cosmic::widget::image::Handle;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    /// A frame told from the others by its one pixel.
    fn frame(which: u8) -> Frame {
        (Handle::from_rgba(1, 1, vec![which, 0, 0, 255]), 100)
    }

    /// Which frame `handle` is.
    fn which(handle: &Handle) -> u8 {
        match handle {
            Handle::Rgba { pixels, .. } => pixels.first().copied().unwrap_or(u8::MAX),
            _ => u8::MAX,
        }
    }

    /// What reads `count` frames once through, and counts how many times
    /// it was asked to and how many frames it gave.
    fn reader(count: u8) -> (Arc<Read>, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let (times, given) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (counted, gave) = (Arc::clone(&times), Arc::clone(&given));
        let read: Arc<Read> = Arc::new(move |take| {
            counted.fetch_add(1, Ordering::SeqCst);
            for nth in 0..count {
                gave.fetch_add(1, Ordering::SeqCst);
                if !take(frame(nth)) {
                    return;
                }
            }
        });
        (read, times, given)
    }

    /// Ask `played` for the frame at `elapsed` until `enough` says of the
    /// answer that it is: the reader is a thread of its own, and takes
    /// its time.
    fn asked(played: &Played, elapsed: u64, enough: impl Fn(Option<u8>) -> bool) -> Option<u8> {
        let started = Instant::now();
        loop {
            let shows = played.frame(elapsed).map(|(frame, _)| which(&frame));
            if enough(shows) || started.elapsed() > Duration::from_secs(5) {
                return shows;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn frames_show_in_turn_each_for_as_long_as_it_says_and_start_over() {
        let (read, _, _) = reader(3);
        let played = Played::new(read);
        assert!(played.is_starting());
        // The first, once it is read, and for all of its time from when
        // it was first shown.
        assert_eq!(asked(&played, 1_000, |shows| shows.is_some()), Some(0));
        assert!(!played.is_starting());
        assert_eq!(played.frame(1_050).map(|(frame, more)| (which(&frame), more)), Some((0, 50)));
        // Each after it from when the one before ended, and round again.
        for (at, shows) in [(1_100, 1), (1_199, 1), (1_200, 2), (1_300, 0), (1_400, 1)] {
            assert_eq!(asked(&played, at, |now| now == Some(shows)), Some(shows), "at {at}");
        }
        // Asked late, it catches up: what was due meanwhile is passed
        // over, as far as it was read.
        let caught_up = asked(&played, 1_400 + 100 * AHEAD as u64, |now| now != Some(1));
        assert!(matches!(caught_up, Some(frame) if frame != 1), "{caught_up:?}");
    }

    #[test]
    fn a_frame_that_is_very_late_takes_its_turn_from_when_it_is_shown() {
        let (read, _, _) = reader(200);
        let played = Played::new(read);
        assert_eq!(asked(&played, 0, |shows| shows.is_some()), Some(0));
        // Out of view for a minute: it does not run through what it
        // missed, and the frame it comes back to shows for all its time.
        let back = 60_000;
        assert!(back > LATE_MS);
        let (frame, more) = played.frame(back).unwrap();
        assert!(usize::from(which(&frame)) <= AHEAD, "no further on than was read ahead: {}", which(&frame));
        assert_eq!(more, 100);
    }

    #[test]
    fn no_more_is_read_than_a_few_frames_ahead_and_nothing_while_nobody_asks() {
        let (read, times, given) = reader(200);
        let played = Played::waiting(read, Duration::from_millis(40));
        assert_eq!(asked(&played, 0, |shows| shows.is_some()), Some(0));
        // It reads ahead, and waits there.
        std::thread::sleep(Duration::from_millis(20));
        let read_ahead = given.load(Ordering::SeqCst);
        assert!(read_ahead <= AHEAD + 2, "{read_ahead}");

        // Nobody asks: the reader ends, and no more is read.
        std::thread::sleep(Duration::from_millis(200));
        let at_rest = given.load(Ordering::SeqCst);
        assert!(at_rest <= AHEAD + 2, "{at_rest}");
        assert_eq!(times.load(Ordering::SeqCst), 1);

        // Asked again, it is read again, from its first frame: the one
        // that showed stays until that is there.
        assert_eq!(asked(&played, 10_000, |shows| shows == Some(0) && times.load(Ordering::SeqCst) == 2), Some(0));
    }

    #[test]
    fn a_file_that_gives_no_frame_is_read_once_and_one_that_goes_wrong_is_left_alone() {
        let (read, times, _) = reader(0);
        let played = Played::new(read);
        let started = Instant::now();
        while played.is_starting() && started.elapsed() < Duration::from_secs(5) {
            assert!(played.frame(0).is_none());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(played.frame(0).is_none());
        assert_eq!(times.load(Ordering::SeqCst), 1);

        // One frame, and then whatever reads it panics: the frame stays,
        // and asks for nothing more.
        let wrong: Arc<Read> = Arc::new(|take| {
            take(frame(7));
            #[allow(clippy::panic)]
            {
                panic!("a decoder that gave up");
            }
        });
        let played = Played::new(wrong);
        let started = Instant::now();
        let stays = loop {
            match played.frame(0) {
                Some((frame, u64::MAX)) => break Some(which(&frame)),
                _ if started.elapsed() > Duration::from_secs(5) => break None,
                _ => std::thread::sleep(Duration::from_millis(2)),
            }
        };
        assert_eq!(stays, Some(7));
    }
}
