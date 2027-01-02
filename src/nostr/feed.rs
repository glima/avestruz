// SPDX-License-Identifier: MIT

//! A list of notes, newest first: the feed, and the notes on a profile.
//!
//! A list is read in one of three ways, [`FeedMode`]: the notes that start
//! a conversation, those and the replies among them, or the articles.
//! The first two are of one list, and both are kept in order, so that
//! changing between them is showing the other. Articles are another list
//! ([`Listing`]): few among many notes, they are asked for by themselves,
//! and a list that is to show them starts over as one of them.
//!
//! What somebody reposted is listed with what they wrote, where they
//! reposted it (see [`Note::listed_at`]), as a note of its own whatever it
//! answers. A note is listed once, as itself or as one repost of it: the
//! first to come stays where it is. Whoever else reposted one that is
//! listed for that is named with whoever did first, on the same line, as
//! their reposts come ([`Feed::name_reposters`]): the row is no taller
//! for it.
//!
//! What a list shows only changes when its reader says so. Notes that turn
//! up after it was first filled wait beside it, as [`Pending`], until they
//! are asked for.
//!
//! ```mermaid
//! flowchart TD
//!     page["A look at the relays brings the newest page"] --> fresh{"Any note the list doesn't have?"}
//!     fresh -->|"no"| nothing["Nothing waits"]
//!     fresh -->|"yes"| reach{"Does the page reach back to the list's newest note?"}
//!     reach -->|"yes, or the page was not full"| joined["They wait, joined to the list: shown, they go in above it"]
//!     reach -->|"no: more than a page turned up"| detached["They wait, detached: shown, the list starts over from them"]
//! ```
//!
//! A list has no holes: from its newest note to its oldest it has every
//! note the relays gave. Notes that wait and don't reach down to the list
//! would leave one, so showing them starts the list over, and what is
//! older comes back as it is scrolled to its end.
//!
//! That is said of what the relays gave. At its end a list may go on
//! with what the store has, which shows at once and may well have holes:
//! the store has what was asked for before, by whoever asked. The list
//! knows how far back the relays answer for it ([`Feed::vouched`]) and
//! how far back it goes ([`Feed::oldest`]); between the two, the relays
//! are still to be asked, and what they have that the store had not goes
//! in among what is there.
//!
//! ```mermaid
//! flowchart TD
//!     top["The newest note"] --- vouched["Down to here the relays answer for the list: no holes"]
//!     vouched --- tail["Further down: what the store had, shown at once. The relays may have more among these"]
//!     tail --- oldest["The oldest note: the next page of the store starts here"]
//!     relays["A page from the relays, asked from where they answer for"] -->|"moves it down, and puts in what was missing"| vouched
//!     store["A page from the store"] -->|"goes under"| oldest
//! ```
//!
//! How this fits with looking for new notes on a timer is in
//! [`crate::guide::flows`].

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use nostr_sdk::prelude::{EventId, PublicKey};
use serde::{Deserialize, Serialize};

use crate::nostr::models::Note;

/// Which of a list's notes are shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FeedMode {
    /// The notes that start a conversation: no replies.
    #[default]
    Notes,
    /// Those, and the replies among them: everything.
    Replies,
    /// The articles (NIP-23), and nothing else.
    Articles,
}

impl FeedMode {
    /// Every way, in the order they are offered.
    pub const ALL: [Self; 3] = [Self::Notes, Self::Replies, Self::Articles];

    /// The way offered after this one, or before it. They go round:
    /// after the last is the first, and before the first the last.
    pub fn beside(self, after: bool) -> Self {
        let offered = Self::ALL.len();
        let at = Self::ALL.iter().position(|way| *way == self).unwrap_or_default();
        let beside = if after { at + 1 } else { at + offered - 1 } % offered;
        Self::ALL.get(beside).copied().unwrap_or(self)
    }

    /// What a list read this way is made of.
    pub fn listing(self) -> Listing {
        match self {
            Self::Notes | Self::Replies => Listing::Notes,
            Self::Articles => Listing::Articles,
        }
    }
}

/// What a list is made of: what the store and the relays are asked for
/// to fill it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Listing {
    /// What people posted: notes, replies, highlights, articles, and
    /// what they reposted.
    #[default]
    Notes,
    /// Their articles alone.
    Articles,
}

/// Which page of a feed was asked of the relays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedPage {
    /// The newest notes there are.
    Newest,
    /// The notes before the oldest one in the feed.
    Older,
}

/// The order of a feed: newest first, by when each note came to be in it
/// (see [`Note::listed_at`]), and by id among notes of the same second, so
/// the order is the same however the notes arrived.
fn feed_order(note: &Note) -> (Reverse<u64>, EventId) {
    (Reverse(note.listed_at()), note.id)
}

/// The `limit` newest of what the relays gave for a page, newest first,
/// each once: `written` says when each was written and which it is.
///
/// A page asked of several relays comes back as each relay's newest `limit`,
/// which reach different distances into the past. Keeping only the newest
/// `limit` of them all cuts the page where the busiest relay's answer ends, so
/// the next page, asked from that cut down, leaves no gap in any relay's
/// notes.
///
/// It is what the relays gave that is cut, their events, before any of it
/// is read: an event that brings no note of its own (a repost of a note
/// the page has already) counts as the others do, or the page would
/// reach past where the busiest relay's answer ended.
pub fn newest<T>(given: impl IntoIterator<Item = T>, limit: usize, written: impl Fn(&T) -> (u64, EventId)) -> Vec<T> {
    let mut given: Vec<T> = given.into_iter().collect();
    given.sort_by_key(|one| {
        let (at, id) = written(one);
        (Reverse(at), id)
    });
    given.dedup_by_key(|one| written(one).1);
    given.truncate(limit);
    given
}

/// One page of a list, as the relays gave it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FetchedPage {
    /// The notes it brought, newest first, each once.
    pub notes: Vec<Note>,
    /// When the oldest event the page was made of was written: how far
    /// back the page reaches. Not always the oldest note's time: a repost
    /// of a note the page has already brings none, and neither does one
    /// of a note nobody has, and the page reaches back to them all the
    /// same.
    pub reaches_back_to: Option<u64>,
    /// Whether the relays may have had more than they gave: the page is
    /// as long as was asked for.
    pub full: bool,
}

impl FetchedPage {
    /// Whether this page, the newest there is, leaves no hole above a
    /// list whose newest note came at `known`: it is all there is, or
    /// reaches back that far. As it does to a list that has nothing.
    fn joins(&self, known: Option<u64>) -> bool {
        !self.full || known.is_none_or(|known| self.reaches_back_to.is_some_and(|oldest| oldest <= known))
    }

    /// A page that brought `notes` and reaches no further back than
    /// they do.
    pub fn of(notes: Vec<Note>, full: bool) -> Self {
        let reaches_back_to = notes.iter().map(Note::listed_at).min();
        Self { notes, reaches_back_to, full }
    }
}

/// A feed's notes, newest first, each note once: a note that is there for
/// itself is not there again as somebody's repost, nor the other way
/// about, and the first to come is the one that stays, where it is.
#[derive(Debug, Default)]
pub struct Feed {
    /// Every note.
    notes: Vec<Note>,
    /// Those of them that answer nothing, and those somebody reposted,
    /// whatever they answer, over again: a list shows a run of notes, and
    /// these are not one among the others.
    starters: Vec<Note>,
    ids: HashSet<EventId>,
    /// How far back the pages the relays gave for it reach (see
    /// [`FetchedPage::reaches_back_to`]): from there up, it has what
    /// they had.
    reached: Option<u64>,
    /// How far back the pages the store gave for it reach, if that is
    /// further than its oldest note.
    read: Option<u64>,
}

impl Feed {
    /// The notes `mode` shows, newest first.
    pub fn notes(&self, mode: FeedMode) -> &[Note] {
        match mode {
            FeedMode::Notes => &self.starters,
            // A list of articles has nothing else in it.
            FeedMode::Replies | FeedMode::Articles => &self.notes,
        }
    }

    /// Every note, whichever way the feed is read.
    pub fn all(&self) -> &[Note] {
        &self.notes
    }

    /// How many notes there are, of every kind.
    pub fn len(&self) -> usize {
        self.notes.len()
    }

    /// Whether there is no note at all.
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    /// How far back it goes: where the next page of the store starts.
    /// When its oldest note came to be in it, or further back, if the
    /// pages the store gave reach further than the notes they brought.
    pub fn oldest(&self) -> Option<u64> {
        let oldest = self.notes.last().map(Note::listed_at);
        match (oldest, self.read) {
            (Some(oldest), Some(read)) => Some(oldest.min(read)),
            (oldest, read) => oldest.or(read),
        }
    }

    /// When its newest note came to be in it.
    pub fn newest(&self) -> Option<u64> {
        self.notes.first().map(Note::listed_at)
    }

    /// How far back the relays answer for it: where the next page asked
    /// of them starts. From there up it has what they had. Until they
    /// gave a page that is its newest note, and all of it is still to
    /// be asked about.
    pub fn vouched(&self) -> Option<u64> {
        self.reached.or_else(|| self.newest())
    }

    /// Whether it goes further back than the relays answer for: its end
    /// is what the store had, and the relays may have more among that.
    pub fn has_unvouched(&self) -> bool {
        matches!((self.oldest(), self.vouched()), (Some(oldest), Some(vouched)) if oldest < vouched)
    }

    /// A page the relays gave for it reaches `back_to`: no page of theirs
    /// that starts after that has anything to add.
    pub fn reach(&mut self, back_to: Option<u64>) {
        if let Some(back_to) = back_to {
            self.reached = Some(self.reached.map_or(back_to, |reached| reached.min(back_to)));
        }
    }

    /// A page the store gave for it reaches `back_to`: the next starts
    /// there.
    pub fn read_back_to(&mut self, back_to: Option<u64>) {
        if let Some(back_to) = back_to {
            self.read = Some(self.read.map_or(back_to, |read| read.min(back_to)));
        }
    }

    /// Whether `page`, the newest the relays have, reaches down to its
    /// newest note, or is all they have: together they are then a list
    /// without a hole, and the relays answer for it as far back as the
    /// page reaches.
    pub fn is_joined_by(&self, page: &FetchedPage) -> bool {
        page.joins(self.newest())
    }

    /// Whether the note `id` is among these.
    pub fn contains(&self, id: EventId) -> bool {
        self.ids.contains(&id)
    }

    /// Keep the `count` newest notes, and let go of the rest.
    fn truncate(&mut self, count: usize) {
        for dropped in self.notes.drain(count.min(self.notes.len())..) {
            self.ids.remove(&dropped.id);
        }
        let ids = &self.ids;
        self.starters.retain(|note| ids.contains(&note.id));
    }

    /// Show those of the notes already here that come again in `notes`
    /// with more of the notes they quote as they come now. Only for a list
    /// nobody can have been reading: a note that gains what it quotes gets
    /// taller. Returns the people the notes that changed are shown with.
    pub fn take_quotes_from(&mut self, notes: &[Note]) -> Vec<PublicKey> {
        let better: HashMap<EventId, &Note> = notes
            .iter()
            .filter(|note| self.ids.contains(&note.id))
            .filter(|note| self.notes.iter().any(|known| known.id == note.id && known.quoted_count() < note.quoted_count()))
            .map(|note| (note.id, note))
            .collect();
        for known in self.notes.iter_mut().chain(self.starters.iter_mut()) {
            if let Some(note) = better.get(&known.id) {
                known.quoted.clone_from(&note.quoted);
            }
        }
        let mut seen = HashSet::new();
        better.values().flat_map(|note| note.people()).filter(|person| seen.insert(*person)).collect()
    }

    /// Name whoever reposted the notes of `notes` that are here already,
    /// listed for somebody's repost of them, with whoever that was: one
    /// that others reposted too says so, where it stands. A note that is
    /// here for itself stays as it is: it has no line to name them on,
    /// and is not to get taller under its reader. Returns those who are
    /// named from now on and were not.
    pub fn name_reposters<'a>(&mut self, notes: impl IntoIterator<Item = &'a Note>) -> Vec<PublicKey> {
        let mut named = Vec::new();
        for note in notes {
            let Some(reposted) = note.repost.as_ref().filter(|_| self.ids.contains(&note.id)) else {
                continue;
            };
            let known = |list: &mut Vec<Note>| {
                let known = list.iter_mut().find(|known| known.id == note.id)?.repost.as_mut()?;
                Some(known.joined_by(reposted.everyone()))
            };
            // Over again among the notes that start a conversation.
            let _ = known(&mut self.starters);
            named.extend(known(&mut self.notes).unwrap_or_default());
        }
        named
    }

    /// Add `notes`, wherever in the order they belong, skipping those already
    /// here, but for who reposted them (see [`Self::name_reposters`]).
    /// Returns the people the notes that were new are shown with, their
    /// authors and those they mention, and whoever is newly named as
    /// having reposted one that was here, each once.
    pub fn merge(&mut self, notes: impl IntoIterator<Item = Note>) -> Vec<PublicKey> {
        let mut people = Vec::new();
        let mut seen = HashSet::new();
        let before = self.notes.len();
        for note in notes {
            if !self.ids.insert(note.id) {
                people.extend(self.name_reposters([&note]).into_iter().filter(|person| seen.insert(*person)));
                continue;
            }
            people.extend(note.people().filter(|person| seen.insert(*person)));
            // What somebody reposted is theirs to show, whatever it
            // answers: it is not their answer to anything.
            if !note.is_reply() || note.repost.is_some() {
                self.starters.push(note.clone());
            }
            self.notes.push(note);
        }
        if self.notes.len() > before {
            self.notes.sort_by_key(feed_order);
            self.starters.sort_by_key(feed_order);
        }
        people
    }
}

/// How many notes wait to be shown at the most. Past that the oldest are
/// let go of: the applet runs for as long as the session does, and may be
/// left alone for all of it. Showing them asks what was made of each, so
/// it is not many more than are worth asking about at once.
const PENDING_MAX: usize = 200;

/// The notes that turned up for a list after it was first filled: newer
/// than its newest, or missing from among the others. They wait here until
/// the reader asks for them, so that what is being read stays as it is.
///
/// A list has no holes: from its newest note down to its oldest, it has
/// every note the relays gave. Notes that wait may not reach all the way
/// down to the list's newest (a page from the relays is only so long, and
/// there may have been more than a page since). They are then
/// [detached](Self::is_detached), and showing them starts the list over
/// from them rather than leave a hole behind.
#[derive(Debug, Default)]
pub struct Pending {
    /// The notes, newest first, without a hole among them.
    notes: Feed,
    /// There may be notes between these and the list's newest that are not
    /// here.
    detached: bool,
}

impl Pending {
    /// The notes that wait, as `mode` shows them, newest first.
    pub fn notes(&self, mode: FeedMode) -> &[Note] {
        self.notes.notes(mode)
    }

    /// Whether nothing waits.
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    /// Whether there may be more notes between these and the list's newest
    /// than are here: there are then at least as many new notes as wait.
    pub fn is_detached(&self) -> bool {
        self.detached
    }

    /// Take in `page`, the newest notes the relays have for the list whose
    /// notes are `feed`. Those `feed` doesn't have wait from now on.
    /// Returns the people the ones that are new here are shown with.
    ///
    /// A page that is not full is everything there is. A full one reaches
    /// as far back as its oldest note, and whatever is known to be newer
    /// than that, it joins up with. If it stops short of the notes that
    /// already wait, those are let go of: the page is newer, and a hole
    /// between the two could not be shown.
    pub fn offer(&mut self, feed: &Feed, page: FetchedPage) -> Vec<PublicKey> {
        let (joins_the_list, joins_what_waits) = (page.joins(feed.newest()), page.joins(self.notes.newest()));
        let fresh: Vec<Note> = page.notes.into_iter().filter(|note| !feed.contains(note.id)).collect();
        if fresh.is_empty() {
            return Vec::new();
        }
        if joins_the_list {
            self.detached = false;
        } else if !joins_what_waits {
            self.notes = Feed::default();
            self.detached = true;
        } else if self.notes.is_empty() {
            self.detached = true;
        }
        let people = self.notes.merge(fresh);
        if self.notes.len() > PENDING_MAX {
            self.notes.truncate(PENDING_MAX);
            self.detached = true;
        }
        people
    }

    /// Have `note` wait with the rest: one the reader wrote, on its way to
    /// being shown with them.
    pub fn add(&mut self, note: Note) {
        self.notes.merge([note]);
    }

    /// Stop waiting: the notes, newest first, and whether they were
    /// detached from the list they are for.
    pub fn take(&mut self) -> (Vec<Note>, bool) {
        let taken = std::mem::take(self);
        (taken.notes.notes, taken.detached)
    }
}

#[cfg(test)]
mod tests {
    use super::{Feed, FeedMode, FetchedPage, Listing, PENDING_MAX, Pending, newest};
    use crate::nostr::content;
    use crate::nostr::models::{Note, ReplyTo};
    use nostr_sdk::prelude::{EventId, Keys, Kind, PublicKey, ToBech32};

    fn author() -> PublicKey {
        Keys::generate().public_key()
    }

    #[test]
    fn the_way_beside_another_is_the_next_offered_and_they_go_round() {
        assert_eq!(FeedMode::Notes.beside(true), FeedMode::Replies);
        assert_eq!(FeedMode::Replies.beside(true), FeedMode::Articles);
        assert_eq!(FeedMode::Articles.beside(true), FeedMode::Notes);
        assert_eq!(FeedMode::Notes.beside(false), FeedMode::Articles);
        assert_eq!(FeedMode::Articles.beside(false), FeedMode::Replies);
        assert_eq!(FeedMode::Replies.beside(false), FeedMode::Notes);
    }

    /// When a note was written, and which it is: what a page is cut by.
    fn written(note: &Note) -> (u64, EventId) {
        (note.created_at, note.id)
    }

    /// A note whose id is `id` repeated, written at `created_at`.
    fn note(id: u8, created_at: u64, author: PublicKey) -> Note {
        Note {
            id: EventId::from_byte_array([id; 32]),
            kind: Kind::TextNote,
            author,
            created_at,
            content: content::parse(&format!("note {id}"), 100),
            reply_to: None,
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

    fn ids(notes: &[Note]) -> Vec<u8> {
        notes.iter().map(|note| note.id.as_bytes()[0]).collect()
    }

    #[test]
    fn a_note_that_comes_again_with_what_it_quotes_is_shown_with_it() {
        let (a, b) = (author(), author());
        let mut feed = Feed::default();
        let answer = Note {
            reply_to: Some(ReplyTo { root: EventId::from_byte_array([9; 32]), parent: EventId::from_byte_array([9; 32]) }),
            ..note(2, 20, a)
        };
        feed.merge([note(1, 10, a), answer.clone(), note(3, 30, a)]);

        // The same notes from the relays: the first with the note it
        // quotes, the others as they were; and one the feed doesn't have.
        let quoting = Note { quoted: vec![note(7, 5, b)], ..note(1, 10, a) };
        let people = feed.take_quotes_from(&[
            quoting.clone(),
            answer,
            note(3, 30, a),
            Note { quoted: vec![note(8, 6, b)], ..note(4, 40, a) },
        ]);

        assert_eq!(people, [a, b], "whoever the note that changed is shown with");
        assert_eq!(ids(feed.all()), [3, 2, 1], "nothing is added, and nothing moves");
        for shown in [feed.notes(FeedMode::Replies), feed.notes(FeedMode::Notes)] {
            assert_eq!(shown.iter().find(|note| note.id == quoting.id), Some(&quoting), "in every way the list is read");
        }

        // A copy that has no more to show changes nothing, and nobody.
        assert!(feed.take_quotes_from(&[quoting, note(3, 30, a)]).is_empty());
        assert!(feed.take_quotes_from(&[note(1, 10, a)]).is_empty(), "nor does one with less take anything away");
        assert_eq!(feed.all().iter().map(|note| note.quoted.len()).collect::<Vec<_>>(), [0, 0, 1]);
    }

    #[test]
    fn a_page_is_its_newest_notes_each_once() {
        let a = author();
        // Two relays answer: one busy (recent notes), one quiet (older ones),
        // and both know note 5.
        let busy = [note(5, 500, a), note(4, 400, a), note(3, 300, a)];
        let quiet = [note(5, 500, a), note(2, 200, a), note(1, 100, a)];

        let page = newest(busy.into_iter().chain(quiet), 3, written);

        // Cut where the busy relay's answer ends: 2 and 1 wait for the next page.
        assert_eq!(ids(&page), [5, 4, 3]);
    }

    #[test]
    fn notes_of_the_same_second_keep_one_order() {
        let a = author();
        let one_way = newest([note(1, 100, a), note(2, 100, a), note(3, 100, a)], 10, written);
        let another = newest([note(3, 100, a), note(1, 100, a), note(2, 100, a)], 10, written);
        assert_eq!(ids(&one_way), ids(&another));
    }

    #[test]
    fn merging_keeps_the_feed_newest_first_and_skips_known_notes() {
        let (a, b) = (author(), author());
        let mut feed = Feed::default();

        assert_eq!(feed.merge([note(2, 200, a), note(4, 400, a)]), [a]);
        assert_eq!(ids(feed.notes(FeedMode::Replies)), [4, 2]);

        // An older page and a newer note arrive together; note 2 is known.
        let new_authors = feed.merge([note(1, 100, b), note(2, 200, a), note(5, 500, b)]);
        assert_eq!(ids(feed.notes(FeedMode::Replies)), [5, 4, 2, 1]);
        assert_eq!(new_authors, [b], "only the authors of new notes, each once");
        assert_eq!(feed.oldest(), Some(100));
        assert_eq!(feed.len(), 4);
    }

    #[test]
    fn merging_reports_the_people_new_notes_mention_too() {
        let (a, b, mentioned) = (author(), author(), author());
        let mut feed = Feed::default();
        let mut reply = note(1, 100, a);
        reply.content =
            content::parse(&format!("hey nostr:{} and nostr:{}", mentioned.to_bech32().unwrap(), b.to_bech32().unwrap()), 100);

        assert_eq!(feed.merge([reply, note(2, 200, b)]), [a, mentioned, b], "each person once, in the order met");
    }

    #[test]
    fn replies_show_among_the_notes_or_not_at_all() {
        let a = author();
        let mut feed = Feed::default();
        let answer = |id: u8, created_at: u64, to: u8| {
            let parent = EventId::from_byte_array([to; 32]);
            Note { reply_to: Some(ReplyTo { root: parent, parent }), ..note(id, created_at, a) }
        };

        feed.merge([note(1, 100, a), answer(2, 200, 1), note(3, 300, a)]);
        // An older page, with a reply and a note in it.
        feed.merge([answer(4, 50, 1), note(5, 40, a)]);

        assert_eq!(ids(feed.notes(FeedMode::Replies)), [3, 2, 1, 4, 5], "everything, in order");
        assert_eq!(ids(feed.notes(FeedMode::Notes)), [3, 1, 5], "what starts a conversation, in order");
        // A list of articles is made of nothing else, and shows all it has.
        assert_eq!(ids(feed.notes(FeedMode::Articles)), [3, 2, 1, 4, 5]);
        assert_eq!(FeedMode::ALL.map(FeedMode::listing), [Listing::Notes, Listing::Notes, Listing::Articles]);
        assert_eq!(ids(feed.all()), [3, 2, 1, 4, 5]);
        assert_eq!((feed.len(), feed.oldest()), (5, Some(40)));

        // A comment is a reply whatever it is about, even something that
        // can't be named as a note is.
        feed.merge([Note { kind: Kind::Comment, ..note(6, 400, a) }]);
        assert_eq!(ids(feed.notes(FeedMode::Replies)), [6, 3, 2, 1, 4, 5]);
        assert_eq!(ids(feed.notes(FeedMode::Notes)), [3, 1, 5]);
    }

    #[test]
    fn merging_nothing_new_reports_no_authors() {
        let a = author();
        let mut feed = Feed::default();
        feed.merge([note(1, 100, a)]);
        assert!(feed.merge([note(1, 100, a)]).is_empty());
        assert!(Feed::default().oldest().is_none());
    }

    /// A feed of the notes `ids`, each written at ten times its id.
    fn feed_of(ids: impl IntoIterator<Item = u8>, author: PublicKey) -> Feed {
        let mut feed = Feed::default();
        feed.merge(ids.into_iter().map(|id| note(id, u64::from(id) * 10, author)));
        feed
    }

    /// The notes `ids` as a page from the relays, each written at ten times
    /// its id.
    fn page(ids: impl IntoIterator<Item = u8>, author: PublicKey) -> Vec<Note> {
        ids.into_iter().map(|id| note(id, u64::from(id) * 10, author)).collect()
    }

    #[test]
    fn notes_a_list_does_not_have_wait_and_the_list_stays_as_it_is() {
        let a = author();
        let feed = feed_of([1, 2, 3], a);
        let mut pending = Pending::default();

        // The relays' newest page: two notes the feed has, two it hasn't.
        let people = pending.offer(&feed, FetchedPage::of(page([2, 3, 4, 5], a), false));

        assert_eq!(ids(pending.notes(FeedMode::Replies)), [5, 4]);
        assert_eq!(people, [a]);
        assert!(!pending.is_detached());
        assert_eq!(ids(feed.all()), [3, 2, 1], "nothing was added to the feed");

        // The same page again brings nothing new, and one more note joins.
        assert!(pending.offer(&feed, FetchedPage::of(page([2, 3, 4, 5], a), false)).is_empty());
        pending.offer(&feed, FetchedPage::of(page([4, 5, 6], a), false));
        assert_eq!(ids(pending.notes(FeedMode::Replies)), [6, 5, 4]);

        let (notes, detached) = pending.take();
        assert_eq!((ids(&notes), detached), (vec![6, 5, 4], false));
        assert!(pending.is_empty());
    }

    #[test]
    fn a_note_that_arrives_late_waits_too() {
        let a = author();
        // The feed has 1, 3 and 5; a relay that was behind now has 2.
        let feed = feed_of([1, 3, 5], a);
        let mut pending = Pending::default();
        pending.offer(&feed, FetchedPage::of(page([1, 2, 3, 5], a), false));
        assert_eq!(ids(pending.notes(FeedMode::Replies)), [2]);
        assert!(!pending.is_detached());
    }

    #[test]
    fn a_full_page_that_stops_short_of_the_list_is_detached_from_it() {
        let a = author();
        let feed = feed_of([1, 2, 3], a);
        let mut pending = Pending::default();

        // A full page of notes all newer than the feed's newest: there may
        // have been more in between.
        pending.offer(&feed, FetchedPage::of(page([7, 8, 9], a), true));
        assert!(pending.is_detached());
        assert_eq!(ids(pending.notes(FeedMode::Replies)), [9, 8, 7]);

        // The next full page reaches back among those that wait: it joins
        // them, and they are still short of the feed.
        pending.offer(&feed, FetchedPage::of(page([9, 10, 11], a), true));
        assert_eq!(ids(pending.notes(FeedMode::Replies)), [11, 10, 9, 8, 7]);
        assert!(pending.is_detached());

        // One that stops short of those that wait takes their place.
        pending.offer(&feed, FetchedPage::of(page([20, 21], a), true));
        assert_eq!(ids(pending.notes(FeedMode::Replies)), [21, 20]);
        assert!(pending.is_detached());
    }

    #[test]
    fn a_page_that_reaches_the_list_joins_what_waits_to_it() {
        let a = author();
        let feed = feed_of([1, 2, 3], a);
        let mut pending = Pending::default();

        // Full, and its oldest note is one the feed has: no hole.
        pending.offer(&feed, FetchedPage::of(page([3, 4, 5], a), true));
        assert!(!pending.is_detached());

        // Detached, and then a page that is all there is: joined up again.
        pending.offer(&feed, FetchedPage::of(page([8, 9], a), true));
        assert!(pending.is_detached());
        pending.offer(&feed, FetchedPage::of(page([1, 2, 3, 4, 5, 6, 7, 8, 9], a), false));
        assert!(!pending.is_detached());
        assert_eq!(ids(pending.notes(FeedMode::Replies)), [9, 8, 7, 6, 5, 4]);
    }

    #[test]
    fn what_waits_is_counted_as_the_list_is_read() {
        let a = author();
        let feed = feed_of([1], a);
        let mut pending = Pending::default();
        let parent = EventId::from_byte_array([1; 32]);
        let answer = Note { reply_to: Some(ReplyTo { root: parent, parent }), ..note(3, 30, a) };

        pending.offer(&feed, FetchedPage::of(vec![note(2, 20, a), answer, note(4, 40, a)], false));

        assert_eq!(ids(pending.notes(FeedMode::Replies)), [4, 3, 2]);
        assert_eq!(ids(pending.notes(FeedMode::Notes)), [4, 2]);
    }

    #[test]
    fn only_so_many_notes_wait() {
        let a = author();
        let feed = Feed::default();
        let mut pending = Pending::default();
        let many = (0..PENDING_MAX as u64 + 20).map(|at| {
            let mut bytes = [0; 32];
            bytes[..8].copy_from_slice(&at.to_be_bytes());
            Note { id: EventId::from_byte_array(bytes), ..note(0, 1_000 + at, a) }
        });

        pending.offer(&feed, FetchedPage::of(many.collect(), false));

        let waiting = pending.notes(FeedMode::Replies);
        assert_eq!(waiting.len(), PENDING_MAX);
        assert_eq!(waiting.first().map(|note| note.created_at), Some(1_000 + PENDING_MAX as u64 + 19), "the newest stay");
        assert!(pending.is_detached(), "the oldest were let go of: a hole");
        assert_eq!(pending.notes(FeedMode::Notes).len(), PENDING_MAX);
    }

    #[test]
    fn a_note_of_ones_own_waits_with_the_rest() {
        let a = author();
        let mut pending = Pending::default();
        pending.offer(&feed_of([1], a), FetchedPage::of(page([2], a), false));
        pending.add(note(3, 30, a));
        assert_eq!(ids(&pending.take().0), [3, 2]);
    }

    #[test]
    fn what_somebody_reposted_stands_where_they_reposted_it_and_starts_a_conversation_of_its_own() {
        let (a, friend) = (author(), author());
        let mut feed = Feed::default();
        // An old note reposted lately, and an answer reposted: both are
        // what the friend posted, and no answers of theirs.
        let old = note(1, 10, a).reposted(friend, 300);
        let answer = Note {
            reply_to: Some(ReplyTo { root: EventId::from_byte_array([9; 32]), parent: EventId::from_byte_array([9; 32]) }),
            ..note(2, 20, a)
        };
        let people = feed.merge([note(3, 200, a), old, answer.clone().reposted(friend, 100), answer.clone()]);

        assert_eq!(ids(feed.notes(FeedMode::Replies)), [1, 3, 2], "by when each came to be there");
        assert_eq!(ids(feed.notes(FeedMode::Notes)), [1, 3, 2], "a repost is among the notes, whatever it reposts");
        assert_eq!((feed.newest(), feed.oldest()), (Some(300), Some(100)));
        assert!(people.contains(&friend) && people.contains(&a), "who reposted is shown with it");
        // The answer came as a repost first, and is not there again for
        // itself; nor is a note the list has there again as a repost.
        assert_eq!(feed.len(), 3);
        assert!(feed.merge([note(3, 200, a).reposted(friend, 400)]).is_empty());
        assert_eq!(ids(feed.all()), [1, 3, 2], "what is being read stays where it is");
        assert_eq!(feed.all()[1].repost, None);

        // An answer that is there for itself is one still.
        let mut feed = Feed::default();
        feed.merge([answer]);
        assert!(feed.notes(FeedMode::Notes).is_empty());
    }

    #[test]
    fn everyone_who_reposted_a_note_is_named_with_whoever_it_is_listed_for_and_it_stays_where_it_is() {
        let (a, friend, second, third) = (author(), author(), author(), author());
        let mut feed = Feed::default();
        feed.merge([note(1, 10, a).reposted(friend, 300), note(2, 200, a), note(3, 250, a)]);
        let reposters = |feed: &Feed, id: u8, mode: FeedMode| {
            let note = feed.notes(mode).iter().find(|note| note.id == EventId::from_byte_array([id; 32])).unwrap();
            note.repost.as_ref().map(|repost| repost.everyone().collect::<Vec<_>>())
        };

        // An older repost of it, on a page further back, and a newer one,
        // that turns up later: each is named after whoever came first,
        // and is to be looked up; the note is listed when it was.
        assert_eq!(feed.merge([note(1, 10, a).reposted(second, 100)]), [second]);
        assert_eq!(feed.merge([note(1, 10, a).reposted(third, 900), note(4, 50, a)]), [third, a]);
        assert_eq!(ids(feed.all()), [1, 3, 2, 4]);
        assert_eq!(feed.all()[0].listed_at(), 300);
        for mode in [FeedMode::Notes, FeedMode::Replies] {
            assert_eq!(reposters(&feed, 1, mode), Some(vec![friend, second, third]), "{mode:?}");
        }
        // Each once, whoever it is listed for among them: a page that
        // comes again names nobody anew.
        let again = [note(1, 10, a).reposted(third, 900), note(1, 10, a).reposted(friend, 300)];
        assert!(feed.merge(again.clone()).is_empty() && feed.name_reposters(&again).is_empty());
        assert_eq!(reposters(&feed, 1, FeedMode::Notes), Some(vec![friend, second, third]));
        // One repost that names several, as a page gives it.
        let mut several = note(1, 10, a).reposted(second, 100);
        several.repost.as_mut().unwrap().joined_by([a, friend]);
        assert_eq!(feed.name_reposters([&several]), [a]);

        // A note that is there for itself stays so: nobody is named over
        // it, and its row is as tall as it was.
        assert!(feed.merge([note(2, 200, a).reposted(friend, 400)]).is_empty());
        assert!(feed.name_reposters([&note(3, 250, a).reposted(friend, 400)]).is_empty());
        assert_eq!((reposters(&feed, 2, FeedMode::Notes), reposters(&feed, 3, FeedMode::Notes)), (None, None));
        // Nor is anybody named over one that is not there.
        assert!(feed.name_reposters([&note(9, 5, a).reposted(friend, 6)]).is_empty());
        assert_eq!(feed.len(), 4);
    }

    #[test]
    fn a_list_reaches_as_far_back_as_the_pages_it_was_filled_from() {
        let a = author();
        let mut feed = feed_of([5, 4, 3], a);
        // Nothing the relays gave yet: all of it is to be asked about,
        // from its newest note down.
        assert_eq!((feed.oldest(), feed.vouched()), (Some(30), Some(50)));
        assert!(feed.has_unvouched());
        // The relays gave a page that reaches as far back as it goes.
        feed.reach(Some(30));
        assert_eq!(feed.vouched(), Some(30));
        assert!(!feed.has_unvouched());
        // A page that reached further back than the notes it brought:
        // the next one starts where it ended.
        feed.reach(Some(12));
        assert_eq!(feed.vouched(), Some(12));
        // One that did not get as far changes nothing, and none says nothing.
        feed.reach(Some(25));
        feed.reach(None);
        assert_eq!((feed.oldest(), feed.vouched()), (Some(30), Some(12)));
        assert!(!feed.has_unvouched());

        // A note the store had, from further back: the list goes on to
        // there, and the relays do not answer for that yet.
        feed.merge([note(1, 5, a)]);
        assert_eq!((feed.oldest(), feed.vouched()), (Some(5), Some(12)));
        assert!(feed.has_unvouched());
        // The store read further than the notes it gave: its next page
        // starts there, and so far the relays are to be asked.
        feed.read_back_to(Some(3));
        feed.read_back_to(Some(4));
        feed.read_back_to(None);
        assert_eq!(feed.oldest(), Some(3));
        feed.reach(Some(4));
        assert!(feed.has_unvouched());
        feed.reach(Some(3));
        assert!(!feed.has_unvouched());
        // A list with nothing in it is answered for by nobody, and is
        // not short of anything.
        assert_eq!((Feed::default().vouched(), Feed::default().has_unvouched()), (None, false));

        // The newest page joins a list it reaches down to, or that it
        // is all there is for; a full one that stops short does not.
        let list = feed_of([5, 4], a);
        let page = |notes: Vec<Note>, full: bool| FetchedPage::of(notes, full);
        assert!(list.is_joined_by(&page(vec![note(7, 70, a), note(5, 50, a)], true)));
        assert!(!list.is_joined_by(&page(vec![note(7, 70, a), note(6, 60, a)], true)));
        assert!(list.is_joined_by(&page(vec![note(7, 70, a), note(6, 60, a)], false)));
        assert!(Feed::default().is_joined_by(&page(vec![note(7, 70, a)], true)));

        // A page says how far back it reaches by its notes, unless it is told.
        assert_eq!(FetchedPage::of(vec![note(2, 20, a), note(1, 10, a).reposted(a, 90)], true).reaches_back_to, Some(20));
        assert_eq!(FetchedPage::of(Vec::new(), false).reaches_back_to, None);

        // Notes that wait are those the list has not, a repost of one it
        // has being none; and they join it by how far the page reaches.
        let feed = feed_of([1, 2, 3], a);
        let mut pending = Pending::default();
        let again = note(2, 20, a).reposted(a, 95);
        pending.offer(&feed, FetchedPage { notes: vec![note(9, 90, a), again], reaches_back_to: Some(25), full: true });
        assert_eq!(ids(pending.notes(FeedMode::Replies)), [9]);
        assert!(!pending.is_detached(), "the page reaches back to what the list has");
    }
}
