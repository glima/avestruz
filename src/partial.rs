// SPDX-License-Identifier: MIT

//! A file on the web, read a part at a time, and no more of it than is
//! asked for: what a picture is taken of a video through (see
//! [`crate::video::still`]).
//!
//! A video is megabytes, and a picture of it takes what says how it is
//! laid out and its first picture: a few hundred kilobytes of most, at
//! its start, or at its start and its end. Whoever reads it asks for
//! the bytes it wants ([`Partial::read`]), and those are asked of its
//! host by range, in whole pieces of [`PIECE`] so that small reads one
//! after the other are one request, and kept: nothing is asked for
//! twice. There is a most that is fetched in all, and a read that would
//! take it past that fails, for good: the video is one a picture of
//! which costs more than it is worth.
//!
//! A host that does not answer for ranges sends the file from its start
//! whatever it is asked: as much of that as may be fetched is read, and
//! the rest is out of reach.

use std::collections::HashMap;

use crate::helpers::readable_size;
use crate::http::Unfetched;

/// How large the pieces are that a file is asked for in, in bytes.
pub const PIECE: u64 = 64 * 1024;

/// What a host sent when it was asked for a range of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// The bytes: of the range asked for, if it is [`ranged`](Self::ranged);
    /// from the start of the file otherwise, as far as they were read.
    pub bytes: Vec<u8>,
    /// How long the file is in all, if the host said, or showed by
    /// ending it.
    pub total: Option<u64>,
    /// Whether the host sent the range it was asked for, and not the
    /// file from its start.
    pub ranged: bool,
}

/// What is kept of a file.
enum Kept {
    /// Pieces of it, each by which it is: its host answers for ranges.
    Pieces(HashMap<u64, Vec<u8>>),
    /// Its start, and no more: its host does not.
    Start(Vec<u8>),
}

/// A file on the web, of which parts are fetched as they are read (see
/// the [module](self)). `source` is what asks its host for the bytes
/// from one place to another, both counted.
pub struct Partial<S> {
    source: S,
    kept: Kept,
    total: u64,
    fetched: u64,
    most: u64,
}

impl<S: FnMut(u64, u64) -> Result<Sent, Unfetched>> Partial<S> {
    /// The file `source` fetches, of which no more than `most` bytes are
    /// to be fetched in all: its first piece is, to learn how long it is
    /// and whether its host answers for ranges.
    pub fn open(mut source: S, most: u64) -> Result<Self, Unfetched> {
        let first = source(0, PIECE.min(most).saturating_sub(1))?;
        let fetched = first.bytes.len() as u64;
        if !first.ranged {
            // From its start, as far as it was read: all of it, if
            // that is where it ended.
            let total = first.total.unwrap_or(fetched).max(fetched);
            return Ok(Self { source, kept: Kept::Start(first.bytes), total, fetched, most });
        }
        let total = first.total.ok_or_else(|| Unfetched::for_good("its host does not say how long it is"))?;
        if fetched != PIECE.min(most).min(total) {
            return Err(Unfetched::for_good("its host sent another range than the one asked for"));
        }
        Ok(Self { source, kept: Kept::Pieces(HashMap::from([(0, first.bytes)])), total, fetched, most })
    }

    /// How long the file is, in bytes.
    pub fn length(&self) -> u64 {
        self.total
    }

    /// How many bytes of it were fetched so far.
    pub fn fetched(&self) -> u64 {
        self.fetched
    }

    /// The `length` bytes of it from `at`, or as many as there are
    /// before its end: fetched, as far as they were not yet. An error if
    /// that would be more than may be fetched in all, or if its host
    /// could not be asked, or does not answer for ranges and these are
    /// past what it sent.
    pub fn read(&mut self, at: u64, length: usize) -> Result<Vec<u8>, Unfetched> {
        let end = at.saturating_add(length as u64).min(self.total);
        if at >= end {
            return Ok(Vec::new());
        }
        let pieces = match &mut self.kept {
            Kept::Start(start) => {
                let within = usize::try_from(at).ok().zip(usize::try_from(end).ok());
                return within.and_then(|(at, end)| start.get(at..end)).map(<[u8]>::to_vec).ok_or_else(|| {
                    Unfetched::for_good("its host sends it from its start only, and what a picture takes is further in")
                });
            }
            Kept::Pieces(pieces) => pieces,
        };
        let (first, last) = (at / PIECE, (end - 1) / PIECE);
        // What is missing, a run of pieces at a time: each run is one
        // request.
        let mut which = first;
        while which <= last {
            if pieces.contains_key(&which) {
                which += 1;
                continue;
            }
            let run_end = (which..=last).find(|piece| pieces.contains_key(piece)).unwrap_or(last + 1);
            let (from, to) = (which * PIECE, (run_end * PIECE).min(self.total));
            if self.fetched + (to - from) > self.most {
                let most = readable_size(usize::try_from(self.most).unwrap_or(usize::MAX));
                return Err(Unfetched::for_good(format!("a picture of it would take more than {most} of it")));
            }
            let sent = (self.source)(from, to - 1)?;
            if !sent.ranged || sent.bytes.len() as u64 != to - from {
                return Err(Unfetched::for_good("its host sent another range than the one asked for"));
            }
            self.fetched += to - from;
            for (piece, bytes) in (which..run_end).zip(sent.bytes.chunks(PIECE as usize)) {
                pieces.insert(piece, bytes.to_vec());
            }
            which = run_end;
        }
        let mut read = Vec::with_capacity((end - at) as usize);
        for which in first..=last {
            let piece = pieces.get(&which).map(Vec::as_slice).unwrap_or_default();
            let start = which * PIECE;
            let from = at.saturating_sub(start).min(piece.len() as u64) as usize;
            let to = (end - start).min(piece.len() as u64) as usize;
            read.extend_from_slice(piece.get(from..to).unwrap_or_default());
        }
        if read.len() as u64 != end - at {
            return Err(Unfetched::for_good("its host sent less of it than it said there is"));
        }
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::{PIECE, Partial, Sent};
    use crate::http::Unfetched;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A file of `length` bytes, each saying where in it it is.
    fn file(length: u64) -> Vec<u8> {
        (0..length).map(|at| (at % 251) as u8).collect()
    }

    /// What asks a host that answers for ranges for parts of `file`, and
    /// what it was asked for, in order.
    type Asked = Rc<RefCell<Vec<(u64, u64)>>>;
    fn ranged(file: Vec<u8>) -> (impl FnMut(u64, u64) -> Result<Sent, Unfetched>, Asked) {
        let asked: Asked = Rc::default();
        let heard = asked.clone();
        let source = move |first: u64, last: u64| {
            heard.borrow_mut().push((first, last));
            let end = (last + 1).min(file.len() as u64);
            Ok(Sent { bytes: file[first as usize..end as usize].to_vec(), total: Some(file.len() as u64), ranged: true })
        };
        (source, asked)
    }

    #[test]
    fn what_is_read_is_fetched_in_pieces_once_and_no_more_of_the_file_than_that() {
        let whole = file(10 * PIECE + 1_000);
        let (source, asked) = ranged(whole.clone());
        let mut partial = Partial::open(source, 4 * PIECE).unwrap();
        // Opening it fetched its first piece, which says how long it is.
        assert_eq!((partial.length(), partial.fetched()), (whole.len() as u64, PIECE));
        assert_eq!(*asked.borrow(), [(0, PIECE - 1)]);

        // Small reads in what is here ask nobody.
        assert_eq!(partial.read(10, 20).unwrap(), whole[10..30]);
        assert_eq!(partial.read(PIECE - 5, 5).unwrap(), whole[(PIECE - 5) as usize..PIECE as usize]);
        assert_eq!(asked.borrow().len(), 1);
        // Its end, which is where some videos say how they are laid
        // out: the last piece, as long as it is.
        let tail = partial.read(whole.len() as u64 - 100, 500).unwrap();
        assert_eq!(tail, whole[whole.len() - 100..]);
        assert_eq!(asked.borrow().last(), Some(&(10 * PIECE, whole.len() as u64 - 1)));
        // A read across pieces, one of them here already: the run that
        // is missing, in one request.
        let across = partial.read(PIECE - 10, 2 * PIECE as usize).unwrap();
        assert_eq!(across, whole[(PIECE - 10) as usize..(3 * PIECE - 10) as usize]);
        assert_eq!(asked.borrow().last(), Some(&(PIECE, 3 * PIECE - 1)));
        assert_eq!(partial.fetched(), 3 * PIECE + 1_000);
        // Again: nobody is asked.
        let before = asked.borrow().len();
        assert_eq!(partial.read(PIECE - 10, 2 * PIECE as usize).unwrap(), across);
        assert_eq!(asked.borrow().len(), before);
        // Past its end there is nothing.
        assert!(partial.read(whole.len() as u64, 10).unwrap().is_empty());
    }

    #[test]
    fn no_more_is_fetched_than_may_be_and_what_would_take_more_fails_for_good() {
        let whole = file(20 * PIECE);
        let (source, asked) = ranged(whole.clone());
        let mut partial = Partial::open(source, 3 * PIECE).unwrap();
        assert!(partial.read(PIECE, 2 * PIECE as usize).is_ok());
        assert_eq!(partial.fetched(), 3 * PIECE);
        // One piece more would be over: it is not asked for.
        let over = partial.read(5 * PIECE, 1).unwrap_err();
        assert!(!over.passing && over.reason.contains("more than"), "{}", over.reason);
        assert_eq!((partial.fetched(), asked.borrow().len()), (3 * PIECE, 2));
        // What is here still reads.
        assert_eq!(partial.read(0, 4).unwrap(), whole[..4]);
    }

    #[test]
    fn a_host_that_sends_the_file_from_its_start_gives_that_and_nothing_further_in() {
        let whole = file(5 * PIECE);
        // Asked for a range, it sends the start of the file, as far as
        // that is read: twice a piece of it, here.
        let unranged = |total: Option<u64>, read: usize| {
            let whole = whole.clone();
            move |_first: u64, _last: u64| Ok(Sent { bytes: whole[..read].to_vec(), total, ranged: false })
        };
        let mut partial = Partial::open(unranged(Some(whole.len() as u64), 2 * PIECE as usize), 2 * PIECE).unwrap();
        assert_eq!((partial.length(), partial.fetched()), (whole.len() as u64, 2 * PIECE));
        assert_eq!(partial.read(PIECE - 3, 6).unwrap(), whole[(PIECE - 3) as usize..(PIECE + 3) as usize]);
        let further = partial.read(2 * PIECE - 1, 2).unwrap_err();
        assert!(!further.passing);
        // One it sent all of, being short: all of it reads.
        let short = file(1_000);
        let all = short.clone();
        let mut partial =
            Partial::open(move |_, _| Ok(Sent { bytes: all.clone(), total: None, ranged: false }), 2 * PIECE).unwrap();
        assert_eq!(partial.length(), 1_000);
        assert_eq!(partial.read(900, 500).unwrap(), short[900..]);
    }

    #[test]
    fn a_host_that_could_not_be_asked_or_answers_amiss_is_said_so() {
        // Nobody answered: that may pass, and is passed on as it is.
        let nobody = |_: u64, _: u64| Err(Unfetched { reason: "nobody answered".into(), passing: true });
        assert!(Partial::open(nobody, PIECE).is_err_and(|why| why.passing));
        // A range with no word of how long the file is, or another
        // range than was asked for: nothing to go by.
        let no_length = |_: u64, _: u64| Ok(Sent { bytes: file(PIECE), total: None, ranged: true });
        assert!(Partial::open(no_length, PIECE).is_err_and(|why| !why.passing));
        let whole = file(4 * PIECE);
        let mut asked = 0;
        let short_later = move |first: u64, last: u64| {
            asked += 1;
            let end = if asked == 1 { last + 1 } else { last };
            Ok(Sent { bytes: whole[first as usize..end as usize].to_vec(), total: Some(4 * PIECE), ranged: true })
        };
        let mut partial = Partial::open(short_later, 4 * PIECE).unwrap();
        assert!(partial.read(2 * PIECE, 10).is_err_and(|why| !why.passing));
    }
}
