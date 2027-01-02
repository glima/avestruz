// SPDX-License-Identifier: MIT

//! A conversation: a note, what it answers, and what answers it.
//!
//! A thread is opened for one note, the *focused* one, and gathers the other
//! notes of its conversation as they are found: in the event store first,
//! on the relays after. However many of them are known, they are shown as
//! one list, in reading order: every note under the one it answers, and the
//! answers to one note oldest first.
//!
//! Notes written in the order of their numbers, each answering the one
//! its arrow comes from:
//!
//! ```mermaid
//! flowchart TD
//!     n1["1: the note that started it"] --> n2["2"]
//!     n1 --> n4["4"]
//!     n2 --> n3["3"]
//!     n2 --> n5["5"]
//!     n4 --> n6["6"]
//! ```
//!
//! are read as this list, each set in by how many answers deep it is:
//!
//! | Row | Note | Depth |
//! |---|---|---|
//! | 1 | 1 | 0 |
//! | 2 | 2 | 1 |
//! | 3 | 3 | 2 |
//! | 4 | 5 | 2 |
//! | 5 | 4 | 1 |
//! | 6 | 6 | 2 |
//!
//! A note whose parent is not among the notes known goes under the root
//! of its conversation, if that is known, and to the top if not. The
//! order is the same however the notes arrived: the list is put in order
//! anew each time notes are added ([`Thread::merge`]).
//!
//! # Answers from outside the network
//!
//! An account that has a provider of trust scores has a network (see
//! [`crate::nostr::trust`]), and an answer from somebody outside it is,
//! as often as not, somebody selling something. Such an answer starts
//! *folded*: a line that says who wrote it and why it is folded, and
//! none of what it says, with the answers to it out of sight under it.
//! Whoever reads the thread unfolds it, if they care to.
//!
//! ```mermaid
//! flowchart TD
//!     answer["An answer in the thread"] --> open{"The note the thread was opened for, or one it answers? Shown in full before? Written by whoever started the thread?"}
//!     open -->|"yes"| full["In full"]
//!     open -->|"no"| answered{"Did whoever started the thread, or somebody in the network, answer it, however far down?"}
//!     answered -->|"yes"| full
//!     answered -->|"no"| who{"Is who wrote it in the network?"}
//!     who -->|"yes"| full
//!     who -->|"no"| folded["Folded, and the answers to it out of sight"]
//!     who -->|"not known yet"| waiting{"Are the relays still to answer?"}
//!     waiting -->|"yes"| held["Not shown yet: it is shown one way or the other when they have"]
//!     waiting -->|"no"| full
//! ```
//!
//! An answer nothing is known of yet is kept back until the relays have
//! answered, and not shown in full to be folded a moment later: a row
//! never gets smaller under its reader. That is the first time somebody
//! turns up: who the provider had no card for is remembered from one
//! run to the next, and is folded from the start (see
//! [`Unranked`](crate::nostr::trust::Unranked)). Nor does one that was shown in
//! full get folded afterwards, whatever turns out about who wrote it.
//!
//! Where a thread's notes come from, and which relays are asked, is in
//! [`crate::guide::flows`].

use std::collections::{HashMap, HashSet};

use nostr_sdk::prelude::{EventId, PublicKey};

use crate::nostr::models::Note;

/// One note of a thread, and how many notes up the conversation starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadRow {
    pub note: Note,
    /// How many answers deep the note is: 0 for one that answers nothing
    /// the thread knows.
    pub depth: usize,
}

/// One row of a thread as it is shown: a note in full, or an answer
/// from outside the network, folded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownRow {
    /// Which note it shows.
    pub id: EventId,
    /// Which of the thread's rows that is (see [`Thread::rows`]).
    pub at: usize,
    /// For a folded answer, how many answers are out of sight under it.
    /// `None` for a note in full.
    pub folded: Option<usize>,
}

/// How an answer is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    /// In full.
    Open,
    /// As a line that says who wrote it, with what answers it out of sight.
    Folded,
    /// Not yet: it is not known which of the other two it is to be.
    Held,
}

/// The notes of one conversation, in reading order.
#[derive(Debug)]
pub struct Thread {
    focused: EventId,
    rows: Vec<ThreadRow>,
}

/// The order of the answers to one note: oldest first, and by id among
/// notes of the same second, so the order is the same however they arrived.
fn reading_order(note: &Note) -> (u64, EventId) {
    (note.created_at, note.id)
}

/// `notes` in reading order: each under the note it answers.
///
/// A note whose parent isn't among them goes under the conversation's root
/// if that is, since it is still part of what the root started. Failing
/// both it stands at the top, among the notes that answer nothing.
fn arrange(mut notes: HashMap<EventId, Note>) -> Vec<ThreadRow> {
    let mut tops: Vec<EventId> = Vec::new();
    let mut answers: HashMap<EventId, Vec<EventId>> = HashMap::new();
    for note in notes.values() {
        let under = note
            .reply_to
            .and_then(|reply| [reply.parent, reply.root].into_iter().find(|id| *id != note.id && notes.contains_key(id)));
        match under {
            Some(parent) => answers.entry(parent).or_default().push(note.id),
            None => tops.push(note.id),
        }
    }
    // Newest first, because they are taken from the end of a stack.
    let newest_first = |ids: &mut Vec<EventId>| {
        ids.sort_by_key(|id| std::cmp::Reverse(notes.get(id).map(reading_order)));
    };
    newest_first(&mut tops);
    answers.values_mut().for_each(newest_first);

    let mut rows = Vec::with_capacity(notes.len());
    let mut next: Vec<(EventId, usize)> = tops.into_iter().map(|id| (id, 0)).collect();
    while let Some((id, depth)) = next.pop() {
        if let Some(below) = answers.remove(&id) {
            next.extend(below.into_iter().map(|id| (id, depth + 1)));
        }
        if let Some(note) = notes.remove(&id) {
            rows.push(ThreadRow { note, depth });
        }
    }
    rows
}

impl Thread {
    /// The thread of the note `focused`, which is all it holds if the note
    /// is at hand, and nothing if not.
    pub fn new(focused: EventId, note: Option<Note>) -> Self {
        let rows = note.filter(|note| note.id == focused).map(|note| ThreadRow { note, depth: 0 }).into_iter().collect();
        Self { focused, rows }
    }

    /// The note the thread was opened for.
    pub fn focused(&self) -> EventId {
        self.focused
    }

    /// The notes, in reading order.
    pub fn rows(&self) -> &[ThreadRow] {
        &self.rows
    }

    /// Whether the note `id` is one of the thread's.
    pub fn contains(&self, id: EventId) -> bool {
        self.rows.iter().any(|row| row.note.id == id)
    }

    /// Which row the focused note is, once it is known.
    pub fn focused_row(&self) -> Option<usize> {
        self.rows.iter().position(|row| row.note.id == self.focused)
    }

    /// Whether a note is known that answers the focused one.
    pub fn has_replies(&self) -> bool {
        self.rows.iter().any(|row| row.note.reply_to.is_some_and(|reply| reply.parent == self.focused))
    }

    /// The rows before the row `at` that it is under, however far up:
    /// the note it answers, the one that answers, and so on.
    fn above(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        let mut depth = self.rows.get(at).map_or(0, |row| row.depth);
        (0..at).rev().filter(move |before| {
            let over = self.rows.get(*before).is_some_and(|row| row.depth < depth);
            if over {
                depth = self.rows.get(*before).map_or(0, |row| row.depth);
            }
            over
        })
    }

    /// Whether any of the rows under the row `at`, however far down,
    /// is one that `speaks`.
    fn answered_by(&self, at: usize, speaks: impl Fn(&Note) -> bool) -> bool {
        let depth = self.rows.get(at).map_or(0, |row| row.depth);
        let under = self.rows.iter().skip(at + 1).take_while(|row| row.depth > depth);
        under.into_iter().any(|row| speaks(&row.note))
    }

    /// The thread as it is shown (see the [module](self)): its notes in
    /// reading order, the answers from outside the network folded, and
    /// nothing of what is under one that is.
    ///
    /// `opened` are the notes that were shown in full already, or that
    /// their reader unfolded: they stay so. `in_network` says whether
    /// somebody is in the account's network, if that is known; with no
    /// network, it says everybody is. An answer it knows nothing of is
    /// kept back while the thread is `waiting` for the relays, and
    /// shown in full once it is not.
    pub fn shown(
        &self,
        opened: &HashSet<EventId>,
        waiting: bool,
        in_network: impl Fn(&PublicKey) -> Option<bool>,
    ) -> Vec<ShownRow> {
        let started_by = self.rows.first().map(|row| row.note.author);
        let speaks = |note: &Note| Some(note.author) == started_by || in_network(&note.author) == Some(true);
        // The note the thread is for, and what it answers, are never
        // folded: what is under a folded answer is out of sight.
        let kept_open: HashSet<usize> = self.focused_row().into_iter().flat_map(|row| self.above(row).chain([row])).collect();
        let fate = |at: usize, row: &ThreadRow| {
            let open = row.depth == 0 || kept_open.contains(&at) || opened.contains(&row.note.id) || speaks(&row.note);
            if open || self.answered_by(at, speaks) {
                return Fate::Open;
            }
            match in_network(&row.note.author) {
                Some(false) => Fate::Folded,
                None if waiting => Fate::Held,
                _ => Fate::Open,
            }
        };

        let mut shown: Vec<ShownRow> = Vec::with_capacity(self.rows.len());
        // How deep the answer is that what follows is out of sight
        // under, and which of the rows shown it is, if it is shown.
        let mut under: Option<(usize, Option<usize>)> = None;
        for (at, row) in self.rows.iter().enumerate() {
            if let Some((depth, folded)) = under {
                if row.depth > depth {
                    if let Some(hidden) = folded.and_then(|folded| shown.get_mut(folded)).and_then(|row| row.folded.as_mut()) {
                        *hidden += 1;
                    }
                    continue;
                }
                under = None;
            }
            match fate(at, row) {
                Fate::Open => shown.push(ShownRow { id: row.note.id, at, folded: None }),
                Fate::Folded => {
                    under = Some((row.depth, Some(shown.len())));
                    shown.push(ShownRow { id: row.note.id, at, folded: Some(0) });
                }
                Fate::Held => under = Some((row.depth, None)),
            }
        }
        shown
    }

    /// Add `notes`, each where it belongs. One that is already here is
    /// replaced: the same note, perhaps showing more of itself, or more of
    /// the notes it quotes. Returns the people that the notes that were
    /// new, or came with more of what they quote, are shown with: their
    /// authors and those they mention, each once.
    pub fn merge(&mut self, notes: impl IntoIterator<Item = Note>) -> Vec<PublicKey> {
        let mut known: HashMap<EventId, Note> =
            std::mem::take(&mut self.rows).into_iter().map(|row| (row.note.id, row.note)).collect();
        let mut people = Vec::new();
        let mut seen = HashSet::new();
        for note in notes {
            if known.get(&note.id).is_none_or(|known| known.quoted_count() < note.quoted_count()) {
                people.extend(note.people().filter(|person| seen.insert(*person)));
            }
            known.insert(note.id, note);
        }
        self.rows = arrange(known);
        people
    }
}

#[cfg(test)]
mod tests {
    use super::Thread;
    use crate::nostr::content;
    use crate::nostr::models::{Note, ReplyTo};
    use nostr_sdk::prelude::{EventId, Keys, Kind, PublicKey};

    fn id(byte: u8) -> EventId {
        EventId::from_byte_array([byte; 32])
    }

    /// The note `byte`, written at `created_at`, answering `parent` in the
    /// conversation `root` started (0 for neither).
    fn note(byte: u8, created_at: u64, root: u8, parent: u8, author: PublicKey) -> Note {
        Note {
            id: id(byte),
            kind: Kind::TextNote,
            author,
            created_at,
            content: content::parse(&format!("note {byte}"), 100),
            reply_to: (root != 0).then(|| ReplyTo { root: id(root), parent: id(parent) }),
            quoted: Vec::new(),
            repost: None,
            client: None,
            work: None,
            article: None,
            site: None,
            sites: Vec::new(),
            apps: Vec::new(),
            streams: Vec::new(),
        }
    }

    /// Each row as (note, depth).
    fn shape(thread: &Thread) -> Vec<(u8, usize)> {
        thread.rows().iter().map(|row| (row.note.id.as_bytes()[0], row.depth)).collect()
    }

    #[test]
    fn every_note_sits_under_the_one_it_answers_oldest_answer_first() {
        let a = Keys::generate().public_key();
        let mut thread = Thread::new(id(3), None);
        // 1 started it. 2 and 4 answer 1; 3 answers 2; 5 answers 3. They
        // arrive in no order.
        thread.merge([
            note(5, 500, 1, 3, a),
            note(4, 400, 1, 1, a),
            note(1, 100, 0, 0, a),
            note(3, 300, 1, 2, a),
            note(2, 200, 1, 1, a),
        ]);

        assert_eq!(shape(&thread), [(1, 0), (2, 1), (3, 2), (5, 3), (4, 1)]);
        assert_eq!(thread.focused_row(), Some(2));
        assert!(thread.contains(id(5)) && !thread.contains(id(9)));
        assert!(thread.has_replies());
    }

    #[test]
    fn a_note_whose_parent_is_unknown_goes_under_the_root_or_else_to_the_top() {
        let a = Keys::generate().public_key();
        // 3 answers 2, which nobody has.
        let mut thread = Thread::new(id(3), None);
        thread.merge([note(3, 300, 1, 2, a), note(4, 400, 1, 3, a)]);
        assert_eq!(shape(&thread), [(3, 0), (4, 1)], "neither parent nor root: at the top");

        thread.merge([note(1, 100, 0, 0, a)]);
        assert_eq!(shape(&thread), [(1, 0), (3, 1), (4, 2)], "the root is known: under it");

        thread.merge([note(2, 200, 1, 1, a)]);
        assert_eq!(shape(&thread), [(1, 0), (2, 1), (3, 2), (4, 3)], "the parent turned up");
    }

    #[test]
    fn a_thread_starts_with_its_note_if_that_is_at_hand() {
        let a = Keys::generate().public_key();
        let thread = Thread::new(id(2), Some(note(2, 200, 1, 1, a)));
        assert_eq!(shape(&thread), [(2, 0)]);
        assert_eq!(thread.focused(), id(2));
        assert!(!thread.has_replies());

        let thread = Thread::new(id(2), None);
        assert!(thread.rows().is_empty());
        assert_eq!(thread.focused_row(), None);

        assert!(Thread::new(id(2), Some(note(9, 900, 0, 0, a))).rows().is_empty(), "another note is not its start");
    }

    #[test]
    fn merging_replaces_a_known_note_and_reports_only_the_people_of_new_ones() {
        let (a, b) = (Keys::generate().public_key(), Keys::generate().public_key());
        let mut thread = Thread::new(id(1), Some(note(1, 100, 0, 0, a)));

        let mut fuller = note(1, 100, 0, 0, a);
        fuller.content = content::parse("all of note 1", 100);
        let people = thread.merge([fuller.clone(), note(2, 200, 1, 1, b), note(3, 300, 1, 1, b)]);

        assert_eq!(people, [b], "the author of the new notes, once");
        assert_eq!(thread.rows()[0].note, fuller);
        assert_eq!(shape(&thread), [(1, 0), (2, 1), (3, 1)]);

        // A known note that comes again with a note it quotes: whoever
        // wrote that one is new to the thread.
        let c = Keys::generate().public_key();
        let mut quoting = fuller.clone();
        quoting.quoted = vec![note(9, 50, 0, 0, c)];
        assert_eq!(thread.merge([quoting.clone(), note(2, 200, 1, 1, b)]), [a, c]);
        assert_eq!(thread.rows()[0].note, quoting);
    }

    /// Each row shown as (note, how many answers are folded under it).
    fn shown(
        thread: &Thread,
        opened: &[u8],
        waiting: bool,
        in_network: impl Fn(&PublicKey) -> Option<bool>,
    ) -> Vec<(u8, Option<usize>)> {
        let opened = opened.iter().map(|byte| id(*byte)).collect();
        let rows = thread.shown(&opened, waiting, in_network);
        // Each says which of the thread's rows it is.
        assert!(rows.iter().all(|row| thread.rows()[row.at].note.id == row.id));
        rows.iter().map(|row| (row.id.as_bytes()[0], row.folded)).collect()
    }

    #[test]
    fn an_answer_from_outside_the_network_is_folded_with_what_answers_it() {
        let [me, friend, spammer, other] = [(); 4].map(|()| Keys::generate().public_key());
        let in_network = |person: &PublicKey| Some(*person == friend);
        // 1 is mine. 2 (a friend) and 3 (spam) answer it; 4 and 5 (more
        // spam) answer 3, and 6 answers 5.
        let mut thread = Thread::new(id(1), None);
        thread.merge([
            note(1, 100, 0, 0, me),
            note(2, 200, 1, 1, friend),
            note(3, 300, 1, 1, spammer),
            note(4, 400, 1, 3, other),
            note(5, 500, 1, 3, spammer),
            note(6, 600, 1, 5, other),
        ]);
        assert_eq!(shown(&thread, &[], false, in_network), [(1, None), (2, None), (3, Some(3))]);

        // Unfolded by its reader, the answers to it are judged each for
        // itself: both are folded, one with what answers it.
        assert_eq!(shown(&thread, &[3], false, in_network), [(1, None), (2, None), (3, None), (4, Some(0)), (5, Some(1))]);

        // With no network, nothing is: everybody is said to be in it.
        let all: Vec<(u8, Option<usize>)> = (1..=6).map(|byte| (byte, None)).collect();
        assert_eq!(shown(&thread, &[], false, |_| Some(true)), all);
    }

    #[test]
    fn what_whoever_started_it_or_somebody_in_the_network_answered_is_not_folded() {
        let [me, friend, stranger, other] = [(); 4].map(|()| Keys::generate().public_key());
        let in_network = |person: &PublicKey| Some(*person == friend);
        // 2 and 5 are a stranger's. I answered 2 myself (3), and a friend
        // answered an answer to 5 (7, under 6).
        let mut thread = Thread::new(id(1), None);
        thread.merge([
            note(1, 100, 0, 0, me),
            note(2, 200, 1, 1, stranger),
            note(3, 300, 1, 2, me),
            note(5, 500, 1, 1, stranger),
            note(6, 600, 1, 5, other),
            note(7, 700, 1, 6, friend),
            note(8, 800, 1, 5, other),
        ]);
        // Both stay open, and so does 6, which the friend answered; 8,
        // which nobody did, is folded.
        let rows = shown(&thread, &[], false, in_network);
        assert_eq!(rows, [(1, None), (2, None), (3, None), (5, None), (6, None), (7, None), (8, Some(0))]);

        // What whoever started the thread wrote is never folded, whoever
        // they are: a thread of a stranger's is read for what they say.
        let mut theirs = Thread::new(id(1), None);
        theirs.merge([note(1, 100, 0, 0, stranger), note(2, 200, 1, 1, other), note(3, 300, 1, 1, stranger)]);
        assert_eq!(shown(&theirs, &[], false, in_network), [(1, None), (2, Some(0)), (3, None)]);
    }

    #[test]
    fn the_note_a_thread_is_for_and_what_it_answers_are_never_folded() {
        let [me, stranger] = [(); 2].map(|()| Keys::generate().public_key());
        // Opened for 3, a stranger's answer to a stranger's answer.
        let mut thread = Thread::new(id(3), None);
        thread.merge([
            note(1, 100, 0, 0, me),
            note(2, 200, 1, 1, stranger),
            note(3, 300, 1, 2, stranger),
            note(4, 400, 1, 3, stranger),
            note(5, 500, 1, 1, stranger),
        ]);
        let rows = shown(&thread, &[], false, |_| Some(false));
        assert_eq!(rows, [(1, None), (2, None), (3, None), (4, Some(0)), (5, Some(0))]);

        // Notes that answer nothing the thread knows stand at its top,
        // and are not answers to fold.
        let mut loose = Thread::new(id(9), None);
        loose.merge([note(3, 300, 1, 2, stranger), note(5, 500, 7, 6, stranger)]);
        assert_eq!(shown(&loose, &[], false, |_| Some(false)), [(3, None), (5, None)]);
    }

    #[test]
    fn an_answer_nothing_is_known_of_is_kept_back_until_the_relays_have_answered() {
        let [me, friend, stranger] = [(); 3].map(|()| Keys::generate().public_key());
        let in_network = |person: &PublicKey| (*person == friend).then_some(true);
        let mut thread = Thread::new(id(1), None);
        thread.merge([
            note(1, 100, 0, 0, me),
            note(2, 200, 1, 1, stranger),
            note(3, 300, 1, 2, stranger),
            note(4, 400, 1, 1, friend),
        ]);
        // While they are still to answer: neither it nor what is under
        // it, and no row in its place.
        assert_eq!(shown(&thread, &[], true, in_network), [(1, None), (4, None)]);
        // They answered, and nothing was said of who wrote it: in full.
        assert_eq!(shown(&thread, &[], false, in_network), [(1, None), (2, None), (3, None), (4, None)]);
        // What was shown in full stays so, whatever turns out later.
        assert_eq!(shown(&thread, &[2], false, |_| Some(false)), [(1, None), (2, None), (3, Some(0)), (4, Some(0))]);
        // A thread with nothing in it shows nothing.
        assert!(Thread::new(id(1), None).shown(&Default::default(), true, in_network).is_empty());
    }

    #[test]
    fn answers_of_the_same_second_keep_one_order() {
        let a = Keys::generate().public_key();
        let mut one_way = Thread::new(id(1), None);
        one_way.merge([note(1, 100, 0, 0, a), note(2, 200, 1, 1, a), note(3, 200, 1, 1, a)]);
        let mut another = Thread::new(id(1), None);
        another.merge([note(3, 200, 1, 1, a), note(2, 200, 1, 1, a), note(1, 100, 0, 0, a)]);
        assert_eq!(shape(&one_way), shape(&another));
        assert_eq!(shape(&one_way), [(1, 0), (2, 1), (3, 1)]);
    }
}
