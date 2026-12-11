// SPDX-License-Identifier: MIT

//! Which stretches of a list of notes the event store has all of: what
//! was asked of the relays before, and need not be asked again.
//!
//! The store keeps whatever the relays answer with, but it cannot say
//! whether it has every note there is between two moments: it has what
//! was asked for, by whoever asked. A page of a list that came from the
//! relays is the one thing that says so: from where it was asked down to
//! where it reaches, the store now has what the relays had. Each such
//! stretch is kept here, by the people whose notes the list is made of,
//! and stretches that touch are one.
//!
//! A list that is scrolled back through a stretch kept here is read from
//! the store, which answers at once, and the relays are asked from where
//! the stretch ends (see [`crate::handlers::feed`]).
//!
//! ```mermaid
//! flowchart TD
//!     page["A page of a list arrives from the relays"] --> kept["From where it was asked down to where it reaches is kept, for the people the list is of"]
//!     kept --> joined["Stretches that touch become one"]
//!     back["The list is scrolled back to a moment"] --> within{"Is the moment in a stretch that is kept?"}
//!     within -->|"yes"| store["The store has all there is, down to the stretch's start: the relays are not asked"]
//!     within -->|"no"| relays["The relays are asked"]
//!     swept["The store is swept of what is older than a moment"] --> cut["Every stretch is cut there"]
//!     follows["Another person is followed, or one no longer is"] --> other["The list is of other people: nothing is kept for it yet"]
//! ```
//!
//! What is kept says what the relays had when they were asked. A note
//! that came to them later, written with an earlier date, is not looked
//! for again in a stretch that is kept.
//!
//! It is kept in a file of its own inside the store's directory, so that
//! whatever does away with the store does away with what is said of it
//! (see [`crate::nostr::beside_store`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use nostr_sdk::prelude::PublicKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::nostr::beside_store;

/// How many lists stretches are kept for. Past that the one looked at
/// longest ago is let go of: every profile opened is a list.
const LISTS_MAX: usize = 32;

/// The file the stretches are kept in, in the directory of the store.
const FILE: &str = "covered.json";

/// The stretches the store has all of, for one list: each from its
/// oldest second to its newest, both in it. None touch, and they are in
/// no order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Covered {
    spans: Vec<(u64, u64)>,
    /// When the list was last asked about, in seconds: which to let go of.
    used: u64,
}

impl Covered {
    /// Keep the stretch `from..=to`, as one with those it touches.
    fn add(&mut self, mut from: u64, mut to: u64) {
        self.spans.retain(|&(start, end)| {
            let touches = start <= to && from <= end;
            if touches {
                from = from.min(start);
                to = to.max(end);
            }
            !touches
        });
        self.spans.push((from, to));
    }

    /// Where the stretch that has the moment `at` starts.
    fn start_of(&self, at: u64) -> Option<u64> {
        self.spans.iter().find(|&&(start, end)| start <= at && at <= end).map(|&(start, _)| start)
    }

    /// Let go of what is said of `before` and earlier.
    fn forget(&mut self, before: u64) {
        self.spans.retain_mut(|(start, end)| {
            *start = (*start).max(before.saturating_add(1));
            start <= end
        });
    }
}

/// The stretches the store has all of, for every list there are any for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    /// By list: see [`list_of`].
    lists: HashMap<String, Covered>,
    /// The kinds of event the lists were made of when the stretches were
    /// kept: what the relays were asked for, and so what the store has
    /// all of. Nothing, in what was kept before this was.
    #[serde(default)]
    made_of: Vec<u16>,
}

/// The name of the list made of the notes of `authors`, in whatever
/// order they are given: the same people, the same list.
fn list_of(authors: &[PublicKey]) -> String {
    let mut authors: Vec<&PublicKey> = authors.iter().collect();
    authors.sort_unstable();
    authors.dedup();
    let mut hash = Sha256::new();
    for author in authors {
        hash.update(author.as_bytes());
    }
    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Coverage {
    /// The store has all there is of the list of `authors` from `from` to
    /// `to`: the relays were asked, at `now`, and that is what they had.
    pub fn add(&mut self, authors: &[PublicKey], from: u64, to: u64, now: u64) {
        if from > to || authors.is_empty() {
            return;
        }
        let covered = self.lists.entry(list_of(authors)).or_default();
        covered.add(from, to);
        covered.used = now;
        while self.lists.len() > LISTS_MAX {
            let Some(oldest) = self.lists.iter().min_by_key(|(_, covered)| covered.used).map(|(list, _)| list.clone()) else {
                break;
            };
            self.lists.remove(&oldest);
        }
    }

    /// How far back from the moment `at` the store has all there is of
    /// the list of `authors`: where the stretch that has `at` starts.
    /// `None` if no stretch has it.
    pub fn back_from(&self, authors: &[PublicKey], at: u64) -> Option<u64> {
        self.lists.get(&list_of(authors))?.start_of(at)
    }

    /// The store was swept of what was written at `before` and earlier:
    /// nothing is said of that any more.
    pub fn forget(&mut self, before: u64) {
        for covered in self.lists.values_mut() {
            covered.forget(before);
        }
        self.lists.retain(|_, covered| !covered.spans.is_empty());
    }

    /// Where the stretches of the store in `store` are kept.
    pub fn path_in(store: &Path) -> PathBuf {
        store.join(FILE)
    }

    /// What `path` says of lists made of events of the kinds `made_of`,
    /// or nothing if it says nothing that can be read: the relays are
    /// then asked, as they would be without it.
    ///
    /// Nothing either if what it says is of lists made of other kinds:
    /// a stretch the relays were asked for without a kind is not one the
    /// store has all of, now that lists are made of that kind too.
    pub async fn load(path: &Path, made_of: &[u16]) -> Self {
        let kept: Self = beside_store::load(path).await;
        if kept.made_of == made_of { kept } else { Self { lists: HashMap::new(), made_of: made_of.to_vec() } }
    }

    /// Write this to `path`, whole or not at all.
    pub async fn save(&self, path: &Path) -> std::io::Result<()> {
        beside_store::save(self, path).await
    }
}

#[cfg(test)]
mod tests {
    use super::{Coverage, LISTS_MAX};
    use nostr_sdk::prelude::{Keys, PublicKey};

    fn people(count: usize) -> Vec<PublicKey> {
        (0..count).map(|_| Keys::generate().public_key()).collect()
    }

    #[test]
    fn stretches_that_touch_are_one() {
        let authors = people(3);
        let mut coverage = Coverage::default();
        coverage.add(&authors, 400, 500, 1);
        coverage.add(&authors, 100, 200, 1);
        // Neither has the moments between them, nor those around.
        assert_eq!(coverage.back_from(&authors, 500), Some(400));
        assert_eq!(coverage.back_from(&authors, 400), Some(400));
        assert_eq!(coverage.back_from(&authors, 150), Some(100));
        assert_eq!(coverage.back_from(&authors, 300), None);
        assert_eq!(coverage.back_from(&authors, 501), None);
        assert_eq!(coverage.back_from(&authors, 99), None);

        // A page asked from where another reached shares that second with
        // it: the two are one stretch. So are all three, once what lies
        // between is there.
        coverage.add(&authors, 300, 400, 1);
        assert_eq!(coverage.back_from(&authors, 500), Some(300));
        coverage.add(&authors, 200, 300, 1);
        assert_eq!(coverage.back_from(&authors, 500), Some(100));
        assert_eq!(coverage.lists.values().next().unwrap().spans, [(100, 500)]);

        // A stretch the wrong way about is none.
        coverage.add(&authors, 900, 800, 1);
        assert_eq!(coverage.back_from(&authors, 850), None);
    }

    #[test]
    fn a_list_is_the_people_it_is_made_of() {
        let authors = people(3);
        let mut coverage = Coverage::default();
        coverage.add(&authors, 100, 200, 1);
        // In whatever order they come, and however often.
        let again = [authors[2], authors[0], authors[1], authors[0]];
        assert_eq!(coverage.back_from(&again, 150), Some(100));
        // With one more, or one fewer, it is another list: of the first
        // nothing is known for the newcomer, and what is known for three
        // is not asked for two.
        let more: Vec<PublicKey> = authors.iter().copied().chain(people(1)).collect();
        assert_eq!(coverage.back_from(&more, 150), None);
        assert_eq!(coverage.back_from(&authors[..2], 150), None);
        // And of nobody's notes there is no list.
        coverage.add(&[], 100, 200, 1);
        assert_eq!(coverage.back_from(&[], 150), None);
    }

    #[test]
    fn a_sweep_cuts_what_is_kept() {
        let (one, other) = (people(1), people(2));
        let mut coverage = Coverage::default();
        coverage.add(&one, 100, 500, 1);
        coverage.add(&other, 100, 200, 1);
        // Swept of 300 and earlier: one stretch starts after it, and the
        // other is gone, and its list with it.
        coverage.forget(300);
        assert_eq!(coverage.back_from(&one, 500), Some(301));
        assert_eq!(coverage.back_from(&one, 300), None);
        assert_eq!(coverage.back_from(&other, 150), None);
        assert_eq!(coverage.lists.len(), 1);
    }

    #[test]
    fn only_so_many_lists_are_kept() {
        let mut coverage = Coverage::default();
        let lists: Vec<Vec<PublicKey>> = (0..=LISTS_MAX).map(|_| people(1)).collect();
        for (at, list) in lists.iter().enumerate() {
            coverage.add(list, 100, 200, at as u64);
        }
        assert_eq!(coverage.lists.len(), LISTS_MAX);
        // The one asked about longest ago went.
        assert_eq!(coverage.back_from(&lists[0], 150), None);
        assert_eq!(coverage.back_from(&lists[1], 150), Some(100));
        assert_eq!(coverage.back_from(&lists[LISTS_MAX], 150), Some(100));
    }

    #[test]
    fn what_is_kept_is_read_back() {
        let directory = std::env::temp_dir().join(format!("avestruz-test-coverage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = Coverage::path_in(&directory);
        let authors = people(2);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            // Nothing there: nothing is known.
            let nothing = Coverage::load(&path, &[1, 6]).await;
            assert_eq!(nothing.back_from(&authors, 150), None);
            let mut coverage = nothing;
            coverage.add(&authors, 100, 200, 7);
            coverage.save(&path).await.unwrap();
            assert_eq!(Coverage::load(&path, &[1, 6]).await, coverage);
            // Lists are made of something more than when that was kept:
            // the relays were never asked for it, and are asked again.
            let of_more = Coverage::load(&path, &[1, 6, 21]).await;
            assert_eq!(of_more.back_from(&authors, 150), None);
            assert_ne!(of_more, coverage);
            // And so with what was kept before it said what of.
            tokio::fs::write(&path, br#"{"lists":{"ab":{"spans":[[100,200]],"used":7}}}"#).await.unwrap();
            let nothing_kept = Coverage { lists: std::collections::HashMap::new(), made_of: vec![1, 6] };
            assert_eq!(Coverage::load(&path, &[1, 6]).await, nothing_kept);
            // What can't be read is as good as nothing.
            tokio::fs::write(&path, b"{ not json").await.unwrap();
            assert_eq!(Coverage::load(&path, &[1, 6]).await.back_from(&authors, 150), None);
        });
        let _ = std::fs::remove_dir_all(&directory);
    }
}
