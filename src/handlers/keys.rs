// SPDX-License-Identifier: MIT

//! The keyboard, on a list: stepping through its rows, opening the one
//! the keyboard is at, showing the notes that wait, and going back.
//!
//! | Key | What it does |
//! |---|---|
//! | `j` | The next row: marked, and put at the top of what is in view |
//! | `k` | The one before |
//! | Home | The very top: its first row is marked |
//! | Page Down, Page Up | A page further down what is on show, or up: most of what is in view, in any view that scrolls |
//! | Enter | Open the marked row: a note's thread; for something told of with no note to it, whose it is; a folded answer in a thread, in full where it is |
//! | `y` | Offer the ways to share the marked note, as the chain link under it does: the arrows up and down choose one, Enter takes it |
//! | Space | The first thing the marked note links to, pictures apart: a video is played, or held if it plays, and so is a live stream that is on; a website kept on Nostr is opened, as a click on its card does; any other link is opened in the browser |
//! | →, ← | Show more of the marked note, a step at each press, and less again: all of it, if it is a long one, as the button under its text does; then all that each card under it has to show, top to bottom (see [`cards`]). The other way goes back through the same, the last first |
//! | `h`, Backspace | Back: what the arrow at the top left of the view does |
//! | Backspace | Out of the composer too, where `h` is a letter: with something written, it asks first whether to keep it as a draft (see [`crate::handlers::compose`]) |
//! | `c` | Write a new note, as the pencil above the feed does |
//! | `r` | Reply to the marked note, as the arrow under it does |
//! | `R` | Offer the ways to pass the marked note on, as its repost action does: see below |
//! | `l` | Offer what to react to the marked note with, as its like does, with the keyboard at the like: → and ← go along what is offered, Enter takes it, and `l` again or Escape puts it away. The last of them is the way to every emoji there is, where what is typed finds one and Enter takes the first found. Not for a note the account reacted to |
//! | `z` | Zap the marked note, as the bolt under it does |
//! | `b` | Bookmark the marked note, or take its bookmark off, as the ribbon under it does |
//! | `B` | Show the bookmarks, over the list on show |
//! | `n` | Show what the account is told of, over the list on show |
//! | `p` | Show the account's own profile, over the list on show |
//! | `a` | Show the profile of whoever wrote the marked note, as a click on their picture does; of something told of with no note to it, whose doing it is |
//! | `s` | Show a page to search on, with the keyboard where the search is typed; on one already, only that |
//! | `.` | Show the notes that wait, as the button over the list does |
//! | `?` | Show what the keys do: a view of its own, which the menu above the feed opens too |
//!
//! The keys are a list's where no widget had a use for them: a text being
//! typed takes them for itself (see [`crate::app`]). They work on
//! whichever list is on show: the feed, a thread, the notes of a
//! profile, the bookmarks, the notes a search found, what the account is
//! told of.
//!
//! A row can be put at the top of what is in view only while there is
//! enough under it: the last rows of a list can't be, and in a thread
//! that fits the popup none can. So where the keyboard is does not go by
//! where the list is scrolled to alone. The row it is at is **marked**,
//! with a bar beside it (see
//! [`Marked`](crate::views::components::Marked)), and each list keeps its
//! own mark: coming back from a thread, the note it was opened from is
//! marked still, and `j` goes on from there.
//!
//! A list that shows has a row marked from the first, before any key is
//! pressed: with none marked, the row at the top of what is in view is,
//! as soon as there is one (see [`AppModel::mark_where_the_view_is`]). A
//! thread starts with the note it was opened for marked. Scrolling by
//! hand does not carry the mark along: it stays where it was put, and
//! the keys go by where the view is once it is out of it. A popup that
//! opens puts it back where the view is, so that it is seen.
//!
//! ```mermaid
//! flowchart TD
//!     any["Anything happened, with the popup open"] --> has{"Is a row of the list on show marked?"}
//!     has -->|"yes"| stays["It stays where it is"]
//!     has -->|"no"| first["The row at the top of what is in view is marked, if there is one"]
//!     opens["The popup opens"] --> seen{"Is the marked row where the view is?"}
//!     seen -->|"yes"| stays
//!     seen -->|"no"| first
//! ```
//!
//! ```mermaid
//! flowchart TD
//!     key["j or k"] --> live{"Is a row marked, and about where the view is?"}
//!     live -->|"yes"| beside["The row after it, or before"]
//!     live -->|"no: nothing marked, or the list was scrolled away from it"| place["The first row below the top of the view, or the last above it"]
//!     beside --> mark["That row is marked, and the list scrolled to put it at the top, as far as it goes"]
//!     place --> mark
//!     open["l, Enter, y, Space or b"] --> which{"Is a row marked, and about where the view is?"}
//!     which -->|"yes"| opened["It is that row: opened, its link copied, its video played or its link followed, bookmarked"]
//!     which -->|"no"| top["The row at the top of the view is marked, and it is that one"]
//! ```
//!
//! While the menu `R` opens is open, the keys are the menu's, and the
//! keyboard is at one of the ways it offers, which is shown as one the
//! pointer is over: the first that can be taken, to begin with.
//!
//! ```mermaid
//! flowchart TD
//!     r["R, on a list"] --> menu["The marked note's repost menu opens, the keyboard at the first way that can be taken"]
//!     menu --> arrows["Arrow down or j, arrow up or k: the next way, or the one before"]
//!     arrows --> menu
//!     menu --> enter["Enter or l: that way is taken, and the menu is put away"]
//!     menu --> away["R again, or Escape: the menu is put away, and nothing done"]
//! ```
//!
//! A mark the list was scrolled away from is not gone back to: a key
//! then goes by what is in view, as it does with nothing marked.

use std::cell::Cell;

use cosmic::prelude::*;
use nostr_sdk::prelude::{EventId, PublicKey};

use crate::handlers::navigation::{scroll_list_by_a_page, scroll_list_to, scroll_list_within};
use crate::helpers::unix_now;
use crate::messages::Message;
use crate::nostr::content::Segment;
use crate::nostr::engagement::Mark;
use crate::nostr::models::Note;
use crate::nostr::outbox::Whereabouts;
use crate::nostr::search::SearchFor;
use crate::nostr::stream::Had;
use crate::nostr::thread::ShownRow;
use crate::previews::PreviewState;
use crate::state::{
    AppModel, Expanded, FeedState, Page, Passing, PasteAs, ReactionMenu, RepostMenu, ShareMenu, Sharing, Step, ViewState,
};
use crate::views::components::{RowHeights, RowSizes, Showing, estimated_note_height, estimated_notification_height};
use crate::views::search::search_input_id;
use crate::views::thread::estimated_row_height;

/// How near, in points, the top of a row may be to the top of what is in
/// view and be the row that is there: where a list is scrolled to is not
/// kept to the last fraction.
const AT_THE_TOP: f32 = 1.0;

/// How much of a row has to show at the top of what is in view, in
/// points, for it to be the row that is there, when none is marked: a
/// row of which only the last line is left is on its way out, and the one
/// under it is what is being looked at.
const SHOWING: f32 = 40.0;

/// What opening a row leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leads {
    /// The thread of this note.
    Thread(EventId),
    /// The profile of this person.
    Profile(PublicKey),
    /// This note in full, which is folded where it is: an answer in a
    /// thread, or something the account is told of.
    Reply(EventId),
}

/// A row of the list on show, or something above its rows that is a
/// place to step to as a row is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Row {
    /// What the row is told apart by, and marked by. `None` for what is
    /// no row of the list.
    key: Option<EventId>,
    /// How far down what the scroller holds it starts.
    start: f32,
    /// What opening it leads to, if anything.
    leads: Option<Leads>,
    /// The note it shows, with its actions under it, if it shows one.
    note: Option<EventId>,
    /// Whose it is: who wrote the note it shows, folded or in full, or
    /// whose doing what it tells of is. Not who passed a note on: a note
    /// somebody reposted is its author's. `None` for what is no row of
    /// the list.
    by: Option<PublicKey>,
}

impl Row {
    /// The row of the note `note`, which `by` wrote, that starts at
    /// `start` and opens its thread.
    fn of_note(note: EventId, by: PublicKey, start: f32) -> Self {
        Self { key: Some(note), start, leads: Some(Leads::Thread(note)), note: Some(note), by: Some(by) }
    }
}

/// The list on show, as the keyboard goes by it.
struct Rows {
    /// Its rows, from the top.
    rows: Vec<Row>,
    /// How far it is scrolled.
    here: f32,
    /// The row the keyboard was last at, if it was at any.
    marked: Option<EventId>,
}

/// Where the keyboard is among `rows`: the row `marked`, if it is one of
/// them and about where the list, scrolled to `here`, shows `view` points
/// of itself. `None` with nothing marked, and with a mark the list was
/// scrolled away from: one whose row starts above what is in view, or
/// below it.
fn marked_row(rows: &[Row], marked: Option<EventId>, here: f32, view: f32) -> Option<usize> {
    let marked = marked?;
    let at = rows.iter().position(|row| row.key == Some(marked))?;
    let start = rows.get(at)?.start;
    (start >= here - AT_THE_TOP && start <= here + view).then_some(at)
}

/// The row to mark for where the view is, if it is another than the one
/// `marked`: the row at the top of what is in view, in a list scrolled to
/// `here` that shows `view` points of itself, where none is marked or the
/// list was scrolled away from the one that is. `None` if the mark is
/// where the view is already, and if what is at the top is no row to
/// mark: who a profile is of, above their notes.
fn mark_for_view(rows: &[Row], marked: Option<EventId>, here: f32, view: f32) -> Option<EventId> {
    if marked_row(rows, marked, here, view).is_some() {
        return None;
    }
    rows.get(row_at_top(rows, here)?)?.key
}

/// The row at the top of what is in view, in a list scrolled to `here`:
/// the last that starts above where [`SHOWING`] of it would still show.
fn row_at_top(rows: &[Row], here: f32) -> Option<usize> {
    rows.iter().rposition(|row| row.start <= here + SHOWING)
}

/// Which of `rows` a step lands on, and where the list is scrolled to to
/// have it at the top of what is in view. `None` if there is nowhere to
/// go: the keyboard is at the first row, or the last.
///
/// From the row the keyboard is `at`, it is the one after it or before.
/// With no such row it goes by where the list is scrolled to, `here`: the
/// first row below the top of what is in view, or the last one above it.
/// To the top is to where the list starts, with nothing marked.
fn stepped(rows: &[Row], here: f32, at: Option<usize>, step: Step) -> Option<(Option<usize>, f32)> {
    let to = match (step, at) {
        (Step::Top, _) => return (here > AT_THE_TOP || at.is_some()).then_some((None, 0.0)),
        (Step::Next, Some(at)) => at + 1,
        (Step::Next, None) => rows.iter().position(|row| row.start > here + AT_THE_TOP)?,
        (Step::Previous, Some(at)) => at.checked_sub(1)?,
        (Step::Previous, None) => rows.iter().rposition(|row| row.start < here - AT_THE_TOP)?,
    };
    rows.get(to).map(|row| (Some(to), row.start))
}

/// Which of `ways`, the ways a menu offers that can be taken, the
/// keyboard is at after a step from `at`: the next, or the one before,
/// and no further than the first or the last. From none of them, the
/// first, or the last if the step is back.
fn stepped_way<Way: Copy + PartialEq>(ways: &[Way], at: Option<Way>, step: Step) -> Option<Way> {
    let place = at.and_then(|at| ways.iter().position(|way| *way == at));
    let to = match (place, step) {
        (_, Step::Top) | (None, Step::Next) => 0,
        (None, Step::Previous) => ways.len().saturating_sub(1),
        (Some(place), Step::Next) => (place + 1).min(ways.len().saturating_sub(1)),
        (Some(place), Step::Previous) => place.saturating_sub(1),
    };
    ways.get(to).copied()
}

/// What Space does to a note.
#[derive(Debug, PartialEq, Eq)]
enum Pressed {
    /// Play the video at this address, or hold it if it plays.
    Play(String),
    /// Play the sound at this address, or hold it if it plays.
    Hear(String),
    /// Open this address in the browser.
    Open(String),
    /// Look for a host that has the website kept on Nostr that hosts
    /// know by this (NIP-5A), and open it there in the browser.
    Site(String),
}

/// The website kept on Nostr that Space opens, of `note`, as hosts know
/// it: the one the note is, which its row shows as a card and nothing
/// else; or the one it names before it links to anything, whose card
/// comes first in its row. `None` if a link or a video comes first, or
/// if no host can be asked for the site, whose card takes no click
/// either.
fn site_pressed(note: &Note) -> Option<String> {
    if let Some(site) = &note.site {
        return site.host_label();
    }
    for segment in &note.content.segments {
        match segment {
            Segment::Site(which) => return note.content.sites.get(*which)?.host_label(),
            Segment::Link { .. } | Segment::Video(_) => return None,
            // A table or a quote with a link in it: the link comes
            // first.
            Segment::Block(block) => {
                let links = |piece: &Segment| matches!(piece, Segment::Link { .. } | Segment::Video(_));
                if block.cells().flatten().any(links) {
                    return None;
                }
            }
            _ => {}
        }
    }
    None
}

/// What Space does to the live stream `note` names before it links to
/// anything, whose card comes first in its row, at `now`: the stream,
/// while it is on, or what was kept of it, is played, or opened in the
/// browser if it is not had as something played here, as a press on
/// its card does (see [`Stream::had`](crate::nostr::stream::Stream::had)).
/// `None` if a link, a video or a website comes first, or if there is
/// nothing of the stream to be had, whose card takes no click either.
fn stream_pressed(note: &Note, now: u64) -> Option<Pressed> {
    for segment in &note.content.segments {
        match segment {
            Segment::Stream(which) => {
                let link = note.content.streams.get(*which)?;
                return Some(match note.stream_named(link)?.had(now)? {
                    Had::Played(address) => Pressed::Play(address.to_string()),
                    Had::Opened(address) => Pressed::Open(address.to_string()),
                });
            }
            Segment::Link { .. } | Segment::Video(_) | Segment::Site(_) => return None,
            Segment::Block(block) => {
                let links = |piece: &Segment| matches!(piece, Segment::Link { .. } | Segment::Video(_));
                if block.cells().flatten().any(links) {
                    return None;
                }
            }
            _ => {}
        }
    }
    None
}

/// What Space does to `note`. It is for the first thing the note links
/// to that is not a picture, which is shown where it is and has no use
/// for a key. A video is played, and so is sound, and a page that
/// `is_video` says turned out to be a video; a website kept on Nostr is
/// looked for and opened, as a click on its card does (see
/// [`site_pressed`]); anything else is opened in the browser, as a click
/// on the link does. Nothing, of a note that links to nothing.
fn pressed(note: &Note, is_video: impl Fn(&str) -> bool) -> Option<Pressed> {
    if let Some(label) = site_pressed(note) {
        return Some(Pressed::Site(label));
    }
    let first = note.content.first_link.as_ref()?;
    let played = note.content.videos.iter().find(|video| video.url == *first);
    Some(match played {
        Some(sound) if sound.sound => Pressed::Hear(first.clone()),
        None if !is_video(first) => Pressed::Open(first.clone()),
        _ => Pressed::Play(first.clone()),
    })
}

/// Whether an arrow to the side does anything to `note`, which shows
/// in full or not (`shown_in_full`), when it asks for it `in_full` or
/// cut: only to a long note, which has a button for the same, and only
/// if it does not show so already.
fn folds(note: &Note, shown_in_full: bool, in_full: bool) -> bool {
    note.content.whole.is_some() && shown_in_full != in_full
}

/// A card under a note that shows more of what it is of when it is asked
/// to, and as much as a card first does when it is asked again: which
/// note it is under, and which of that note's it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Card {
    /// The card of an app the note names.
    App(EventId, usize),
    /// The card of a page previewed under it that is a post on X, or an
    /// item on Stacker News.
    Post(EventId, usize),
}

/// The cards in the row of `note` that show more when they are asked
/// to, in the order the row has them, top to bottom, when the note
/// shows `in_full` or cut: those that stand in its text, where each was
/// named, and those under it; and where it quotes a note that is at
/// hand, the cards of that one, which is in a card itself. `unfolds`
/// says whether the card of a page is one of them.
///
/// The card of an app is one if the app is at hand, and has anything to
/// say: how much of that its card has room for is told when it is laid
/// out, and not here.
fn cards(note: &Note, in_full: bool, unfolds: &dyn Fn(&str) -> bool) -> Vec<Card> {
    let content = &note.content;
    let app = |which: usize| {
        let named = content.apps.get(which).and_then(|link| note.app_named(link));
        named.map(|_| Card::App(note.id, which))
    };
    let post = |which: usize| content.previews.get(which).filter(|page| unfolds(page)).map(|_| Card::Post(note.id, which));
    // A note that is quoted shows cut, in its card.
    let quoted = |which: usize| -> Vec<Card> {
        let quoted = content.quotes.get(which).and_then(|quote| note.quoted(quote.id));
        quoted.map(|quoted| cards(quoted, false, unfolds)).unwrap_or_default()
    };
    let mut found = Vec::new();
    for segment in content.text(in_full).0 {
        match segment {
            Segment::App(which) => found.extend(app(*which)),
            Segment::Quote(which) => found.extend(quoted(*which)),
            Segment::Preview(which) => found.extend(post(*which)),
            _ => {}
        }
    }
    // Under the text, as the row has them there: the notes it quotes,
    // the apps it names, and the pages it links to.
    for which in (0..note.quotes_shown().count()).filter(|which| content.quote_is_under(*which, in_full)) {
        found.extend(quoted(which));
    }
    found.extend(content.apps_under(in_full).filter_map(|(which, _)| app(which)));
    found.extend(content.previews_under(in_full).filter_map(|(which, _)| post(which)));
    found
}

/// What an arrow to the side folds or unfolds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Folded {
    /// The note itself, which is a long one.
    Note,
    /// One of its cards.
    Card(Card),
}

/// What an arrow to the side does to `note`, which shows in full or cut
/// (`shown_in_full`) and whose cards that show more are `cards`, top to
/// bottom, each showing all it has or not as `unfolded` says: the next
/// thing to show more of, if it asks for that (`in_full`), and the last
/// thing that was, to show less of, if not.
///
/// More is all of the note first, and then all of each card, top to
/// bottom; less is the same the other way, the card furthest down
/// first and the note last. `None` where nothing is left to do.
fn folded(note: &Note, shown_in_full: bool, cards: &[Card], unfolded: impl Fn(&Card) -> bool, in_full: bool) -> Option<Folded> {
    let of_the_note = || folds(note, shown_in_full, in_full).then_some(Folded::Note);
    if in_full {
        of_the_note().or_else(|| cards.iter().find(|card| !unfolded(card)).copied().map(Folded::Card))
    } else {
        cards.iter().rev().find(|card| unfolded(card)).copied().map(Folded::Card).or_else(of_the_note)
    }
}

/// The rows of a page whose list is `top` down the page, under something
/// else: that, at the very top, is a place to step to as a row is, though
/// it is none to mark or open, and the rows of the list follow it.
fn under(top: f32, rows: Vec<Row>) -> Vec<Row> {
    let above = Row { key: None, start: 0.0, leads: None, note: None, by: None };
    std::iter::once(above).chain(rows.into_iter().map(|row| Row { start: top + row.start, ..row })).collect()
}

impl AppModel {
    /// Whether it is being asked what text pasted into the composer is
    /// meant as (see [`crate::handlers::pasting`]): the keys are the
    /// answer's then.
    pub(crate) fn pasting_is_asked(&self) -> bool {
        self.view_state == ViewState::Compose && self.composer.as_ref().is_some_and(|composer| composer.pasting.is_some())
    }

    /// Whether the keys are a list's now: the popup is open, and no menu
    /// is open over what it shows.
    pub(crate) fn keys_are_the_lists(&self) -> bool {
        let over_the_list = self.menu_open
            || self.repost_menu.is_some()
            || self.share_menu.is_some()
            || self.reaction_menu.is_some()
            || self.who_menu.is_some()
            || self.via_menu.is_some()
            || self.seen_menu.is_some();
        self.popup.is_some() && !over_the_list
    }

    /// The list on show, as the keyboard goes by it: where its rows
    /// start, from the top of what its scroller holds, what each leads
    /// to, how far it is scrolled, and which row is marked. `None` where
    /// what is on show is no list.
    ///
    /// A row is as tall as it measured, or as its estimate until it has
    /// been in view: the same heights, by the same estimate, as the list
    /// is laid out with (see [`RowHeights::starts`]).
    fn rows_at_the_keys(&self) -> Option<Rows> {
        let sizes = RowSizes::new(self.config.note_text_size());
        let notes = |notes: &[Note], heights: &RowHeights<EventId>, expanded: &Expanded| -> Vec<Row> {
            let starts = heights.starts(
                notes,
                |note: &Note| note.id,
                |note, width| estimated_note_height(note, sizes, width, expanded.has(&note.id)),
            );
            notes.iter().zip(starts).map(|(note, start)| Row::of_note(note.id, note.author, start)).collect()
        };
        let feed = |state: &FeedState| notes(state.feed.notes(self.config.feed_mode), &state.heights, &state.expanded);
        match self.view_state {
            ViewState::Feed => {
                let state = &self.following;
                Some(Rows { rows: feed(state), here: state.position.get(), marked: state.marked })
            }
            ViewState::Page => Some(match self.pages.last()? {
                Page::Thread(state) => {
                    let listed = &state.shown;
                    let starts = state.heights.starts(
                        listed,
                        |row: &ShownRow| row.id,
                        |row, width| estimated_row_height(state, row, sizes, width),
                    );
                    // The note the thread is for leads nowhere: it is here.
                    let focused = state.thread.focused();
                    let by = |row: &ShownRow| state.thread.rows().get(row.at).map(|written| written.note.author);
                    let row = |row: &ShownRow, start: f32| match (row.folded, by(row)) {
                        // A folded answer shows no note to act on, and
                        // opening it is unfolding it.
                        (Some(_), by) => Row { key: Some(row.id), start, leads: Some(Leads::Reply(row.id)), note: None, by },
                        (None, Some(by)) if row.id == focused => Row { leads: None, ..Row::of_note(row.id, by, start) },
                        (None, Some(by)) => Row::of_note(row.id, by, start),
                        // What is shown is one of the thread's rows.
                        (None, None) => Row { key: Some(row.id), start, leads: None, note: None, by: None },
                    };
                    let rows = listed.iter().zip(starts).map(|(shown, start)| row(shown, start));
                    Rows { rows: rows.collect(), here: state.position.get(), marked: state.marked }
                }
                // Who they are is above their notes, in the same scroller.
                Page::Profile(state) => Rows {
                    rows: under(state.notes_top.get(), feed(&state.notes)),
                    here: state.notes.position.get(),
                    marked: state.notes.marked,
                },
                Page::Bookmarks(page) => {
                    let listed = &page.notes;
                    Rows {
                        rows: notes(&listed.notes, &listed.heights, &listed.expanded),
                        here: listed.position.get(),
                        marked: listed.marked,
                    }
                }
                Page::Search(page) => match page.what {
                    SearchFor::Notes => Rows {
                        rows: notes(&page.notes, &page.heights, &page.expanded),
                        here: page.notes_position.get(),
                        marked: page.marked,
                    },
                    // The people found are not rows that were measured:
                    // there is the top to go to, and no more.
                    SearchFor::People => Rows { rows: Vec::new(), here: page.people_position.get(), marked: None },
                },
                Page::Notifications(page) => {
                    let told = &self.notifications.list;
                    let listed = told.listed(self.notifications_tab());
                    let starts = page.heights.starts(
                        listed,
                        // A place that holds nothing has no row, as in the view.
                        |place: &usize| {
                            told.get(*place).map_or(EventId::from_byte_array([0; 32]), |notification| notification.id)
                        },
                        |place, width| {
                            told.get(*place).map_or(0.0, |notification| {
                                let showing = Showing::of(told.is_folded(&notification.id), page.expanded.has(&notification.id));
                                estimated_notification_height(notification, sizes, width, showing)
                            })
                        },
                    );
                    let rows = listed.iter().zip(starts).map(|(place, start)| match told.get(*place) {
                        // A folded note shows no note to act on, and
                        // opening it is unfolding it.
                        Some(notification) if told.is_folded(&notification.id) => Row {
                            key: Some(notification.id),
                            start,
                            leads: Some(Leads::Reply(notification.id)),
                            note: None,
                            by: Some(notification.who),
                        },
                        // As a click on it leads: to the note it is
                        // about, or to whose doing it is.
                        Some(notification) => Row {
                            key: Some(notification.id),
                            start,
                            leads: Some(notification.about.map_or(Leads::Profile(notification.who), Leads::Thread)),
                            note: notification.note.as_ref().map(|note| note.id),
                            // Who wrote the note it is, or whose doing
                            // it is: the same person.
                            by: Some(notification.who),
                        },
                        None => Row { key: None, start, leads: None, note: None, by: None },
                    });
                    Rows { rows: rows.collect(), here: page.position.get(), marked: page.marked }
                }
            }),
            _ => None,
        }
    }

    /// Where the list on show keeps which of its rows is marked. `None`
    /// where what is on show is no list.
    fn mark_on_show(&mut self) -> Option<&mut Option<EventId>> {
        match self.view_state {
            ViewState::Feed => Some(&mut self.following.marked),
            ViewState::Page => Some(match self.pages.last_mut()? {
                Page::Thread(state) => &mut state.marked,
                Page::Profile(state) => &mut state.notes.marked,
                Page::Bookmarks(page) => &mut page.notes.marked,
                Page::Search(page) => &mut page.marked,
                Page::Notifications(page) => &mut page.marked,
            }),
            _ => None,
        }
    }

    /// Where how far the list on show is scrolled is kept. `None` where
    /// what is on show is no list.
    fn place_on_show(&self) -> Option<&Cell<f32>> {
        match self.view_state {
            ViewState::Feed => Some(&self.following.position),
            ViewState::Page => self.pages.last().map(Page::place),
            _ => None,
        }
    }

    /// See that the list on show has a row marked, if the popup is open
    /// and there is a row to mark: with none marked, the row at the top
    /// of what is in view is, from then on. So a list shows where the
    /// keyboard is from the first, before any key is pressed: as it
    /// opens, as its rows arrive, and after Home.
    ///
    /// `anew` is for a popup that just opened: a mark the list was
    /// scrolled away from, by hand, is then put where the view is, since
    /// the mark is to be seen when the popup is. At any other time a mark
    /// stays where it was put: scrolling does not carry it along.
    pub(crate) fn mark_where_the_view_is(&mut self, anew: bool) {
        if self.popup.is_none() {
            return;
        }
        // Most of the time there is a mark, and nothing to look at.
        if !anew && self.mark_on_show().is_none_or(|mark| mark.is_some()) {
            return;
        }
        let Some(Rows { rows, here, marked }) = self.rows_at_the_keys() else {
            return;
        };
        let to_mark = mark_for_view(&rows, marked, here, self.popup_max_height());
        if let (Some(mark), Some(key)) = (self.mark_on_show(), to_mark) {
            *mark = Some(key);
        }
    }

    /// Have the list on show read from its top, which what it lists just
    /// changed under it: no row is marked, so that its first one is (see
    /// [`Self::mark_where_the_view_is`]), and it is scrolled there. The
    /// place it keeps says so at once, and not only when it is next drawn:
    /// the mark goes by it.
    pub(crate) fn read_from_the_top(&mut self) -> Task<cosmic::Action<Message>> {
        if let Some(mark) = self.mark_on_show() {
            *mark = None;
        }
        if let Some(place) = self.place_on_show() {
            place.set(0.0);
        }
        scroll_list_to(0.0)
    }

    /// `j`, `k` or Home was pressed: with a list on show, and nothing
    /// over it, the next row, the one before, or the very top goes to the
    /// top of what is in view, as far as the list scrolls, and the row is
    /// marked (see the [module](self)). Anywhere else the keys mean
    /// nothing.
    ///
    /// On a profile, who they are is the first place: `k` from their
    /// first note goes there, and `j` from there to their first note.
    ///
    /// A row below is where the heights of those above it put it, and
    /// those have all been in view, coming down from the top: it lands
    /// exactly. After a jump over rows never shown, a row above may be
    /// off by what its estimate was, as scrolling up to it would be.
    pub fn handle_step_note(&mut self, step: Step) -> Task<cosmic::Action<Message>> {
        // With the repost menu open, or the ways to share, or what to
        // react with on offer, the keys are the menu's.
        if self.repost_menu.is_some() || self.share_menu.is_some() || self.reaction_menu.is_some() {
            return self.handle_step_choice(step);
        }
        if !self.keys_are_the_lists() {
            return Task::none();
        }
        let Some(Rows { rows, here, marked }) = self.rows_at_the_keys() else {
            return Task::none();
        };
        let at = marked_row(&rows, marked, here, self.popup_max_height());
        let Some((to, start)) = stepped(&rows, here, at, step) else {
            return Task::none();
        };
        if let Some(mark) = self.mark_on_show() {
            *mark = to.and_then(|to| rows.get(to)).and_then(|row| row.key);
        }
        // Where it is about to be, said at once: a list with no row
        // marked has the one at the top of what is in view marked (see
        // `mark_where_the_view_is`), and that is told by this.
        if let Some(place) = self.place_on_show() {
            place.set(start);
        }
        scroll_list_to(start)
    }

    /// Page Down or Page Up was pressed where no widget had a use for
    /// it: what is on show goes a page `down` or up, in any view that
    /// scrolls, a list or not. Not while a menu is open over it: the
    /// keys are the menu's then.
    ///
    /// It is scrolling, as by hand: the mark of a list stays where it
    /// was put, and the keys go by where the view is once that is out of
    /// it (see the [module](self)).
    pub fn handle_page(&mut self, down: bool) -> Task<cosmic::Action<Message>> {
        if !self.keys_are_the_lists() {
            return Task::none();
        }
        scroll_list_by_a_page(down)
    }

    /// The row the keyboard is at, for a key that does something to it.
    /// With no row marked where the view is, that is the row at the top
    /// of what is in view, which is marked: it is where the keyboard is
    /// from then on, and when the list is come back to. `None` where the
    /// keys are not a list's, or the list has no row there.
    fn row_at_the_keys(&mut self) -> Option<Row> {
        if !self.keys_are_the_lists() {
            return None;
        }
        let Rows { rows, here, marked } = self.rows_at_the_keys()?;
        let at = marked_row(&rows, marked, here, self.popup_max_height()).or_else(|| row_at_top(&rows, here))?;
        let row = *rows.get(at)?;
        if let (Some(mark), Some(key)) = (self.mark_on_show(), row.key) {
            *mark = Some(key);
        }
        Some(row)
    }

    /// Enter was pressed: open the row the keyboard is at (see
    /// [`Self::row_at_the_keys`]), as a click on it does.
    pub fn handle_open_marked(&mut self) -> Task<cosmic::Action<Message>> {
        // With what to react with on offer, the key takes what the
        // keyboard is at in it.
        if self.reaction_menu.is_some() && self.popup.is_some() {
            return self.take_reaction_at_the_keys();
        }
        // With the repost menu open, the key takes what the keyboard is
        // at in it.
        if let Some(menu) = self.repost_menu.filter(|_| self.popup.is_some()) {
            return match menu.at {
                Some(Passing::Repost) => self.handle_mark(menu.note, Mark::Repost),
                Some(Passing::Quote) => self.handle_compose_quote(menu.note),
                None => Task::none(),
            };
        }
        // And with the ways to share on offer, likewise.
        if let Some(menu) = self.share_menu.filter(|_| self.popup.is_some()) {
            return match menu.at {
                Some(how) => self.handle_share(menu.note, how),
                None => Task::none(),
            };
        }
        // Asked whether what was pasted is meant as a highlight of the
        // page it is from, the key says yes.
        if self.pasting_is_asked() && self.popup.is_some() {
            return self.handle_paste_as(PasteAs::Highlight);
        }
        // Asked whether what was written is kept as a draft, the key
        // says yes: the composer is left as its arrow leaves it.
        let asked = self.view_state == ViewState::Compose && self.composer.as_ref().is_some_and(|composer| composer.leaving);
        if asked && self.popup.is_some() {
            return self.handle_close_composer();
        }
        match self.row_at_the_keys().and_then(|row| row.leads) {
            Some(Leads::Thread(note)) => self.handle_open_thread(note, Whereabouts::default()),
            Some(Leads::Profile(person)) => self.handle_open_profile(person),
            Some(Leads::Reply(answer)) => {
                self.handle_show_reply(answer);
                Task::none()
            }
            None => Task::none(),
        }
    }

    /// `y` was pressed: offer the ways to share the note the keyboard is
    /// at, as the chain link under it does, with the keyboard at the
    /// first of them; or put the offer away, if it is showing.
    pub fn handle_share_marked(&mut self) -> Task<cosmic::Action<Message>> {
        if self.share_menu.take().is_some() {
            return Task::none();
        }
        if let Some(note) = self.row_at_the_keys().and_then(|row| row.note) {
            self.handle_toggle_share_menu(note);
            self.share_menu = Some(ShareMenu { note, at: Sharing::ALL.first().copied() });
        }
        Task::none()
    }

    /// Space was pressed: it is for the first thing the note the keyboard
    /// is at links to, pictures apart (see [`pressed`]). A video, or
    /// sound, is played, or held if it plays, as a press of its play button does;
    /// a website kept on Nostr is looked for and opened, as a click on
    /// its card does; any other link is opened in the browser, as a
    /// click on it does. A live stream the note names first is played,
    /// or held, or opened, as a press on its card does (see
    /// [`stream_pressed`]).
    pub fn handle_play_marked(&mut self) -> Task<cosmic::Action<Message>> {
        let note = self.row_at_the_keys().and_then(|row| row.note).and_then(|note| self.note_at_hand(note));
        let pressed = note.as_ref().and_then(|note| {
            stream_pressed(note, unix_now()).or_else(|| {
                pressed(note, |page| self.videos.opened.contains(page) || matches!(self.previews.get(page), PreviewState::Video))
            })
        });
        match pressed {
            Some(Pressed::Play(url)) => self.handle_video_press(url),
            Some(Pressed::Hear(url)) => {
                self.videos.press_sound(&url);
                Task::none()
            }
            Some(Pressed::Open(url)) => {
                self.handle_open_url(&url);
                Task::none()
            }
            Some(Pressed::Site(label)) => self.handle_open_site(label),
            None => Task::none(),
        }
    }

    /// `c` was pressed: write a new note, as the pencil above the feed
    /// does, from whichever list is on show, with what was written to one
    /// and not published. Not by an account that can't publish.
    pub fn handle_go_to_composer(&mut self) -> Task<cosmic::Action<Message>> {
        if !self.keys_go_elsewhere() {
            return Task::none();
        }
        self.handle_compose_note()
    }

    /// An arrow to the side was pressed: show more of the note the
    /// keyboard is at (the one to the right), or less again (the one to
    /// the left), a step at each press.
    ///
    /// To the right, the first of these that does not show so already:
    /// all of the note, if it is a long one, as the button under its
    /// text does; then all that each of its cards has to show, top to
    /// bottom, as a press on the card does (see [`cards`]). To the left,
    /// back through the same, the last first: the card furthest down
    /// that shows all it has, and when none does, the note cut again.
    /// Nothing, where there is nothing of the kind left to do (see
    /// [`folded`]).
    ///
    /// What grows does so down from where it is, and nothing is
    /// scrolled. What shrinks may leave the row's top above what is in
    /// view, and what is in view further down the list: the list is
    /// then scrolled back to the top of the row, as for a note that is
    /// cut again (see [`Self::handle_collapse_note`]).
    ///
    /// With what to react with on offer, which is a row, the arrows go
    /// along it.
    pub fn handle_fold_marked(&mut self, in_full: bool) -> Task<cosmic::Action<Message>> {
        if self.reaction_menu.is_some() && self.popup.is_some() {
            self.step_reaction(in_full);
            return Task::none();
        }
        let Some(row) = self.row_at_the_keys() else {
            return Task::none();
        };
        let Some(note) = row.note.and_then(|id| self.note_at_hand(id)) else {
            return Task::none();
        };
        let shown_in_full = self.rows_on_show().0.has(&note.id);
        let cards = cards(&note, shown_in_full, &|page| self.previews.unfolds(page));
        let (expanded, _, position) = self.rows_on_show();
        let unfolded = |card: &Card| match card {
            Card::App(note, which) => expanded.has_app(note, *which),
            Card::Post(note, which) => expanded.has_post(note, *which),
        };
        match (folded(&note, shown_in_full, &cards, unfolded, in_full), in_full) {
            (Some(Folded::Note), true) => {
                self.handle_expand_note(note.id);
                Task::none()
            }
            (Some(Folded::Note), false) => self.handle_collapse_note(note.id),
            (Some(Folded::Card(card)), true) => {
                self.toggle_card(card);
                Task::none()
            }
            (Some(Folded::Card(card)), false) => {
                self.toggle_card(card);
                // Where the list is, within what is left of it: at the
                // top of the row, if that was above what is in view.
                scroll_list_within(position.min(row.start))
            }
            (None, _) => Task::none(),
        }
    }

    /// Have `card` show all it has, or as much as a card first does if
    /// it shows all: as a press on it does.
    fn toggle_card(&mut self, card: Card) {
        match card {
            Card::App(note, which) => self.handle_toggle_app_card(note, which),
            Card::Post(note, which) => self.handle_toggle_post_card(note, which),
        }
    }

    /// `r` was pressed: reply to the note the keyboard is at, as the
    /// arrow under it does. Not by an account that can't publish.
    pub fn handle_reply_marked(&mut self) -> Task<cosmic::Action<Message>> {
        match self.row_at_the_keys().and_then(|row| row.note) {
            Some(note) => self.handle_compose_reply(note),
            None => Task::none(),
        }
    }

    /// `z` was pressed: zap the note the keyboard is at, as the bolt
    /// under it does. Nothing, if its author has nowhere to be zapped.
    pub fn handle_zap_marked(&mut self) -> Task<cosmic::Action<Message>> {
        match self.row_at_the_keys().and_then(|row| row.note) {
            Some(note) => self.handle_zap_note(note),
            None => Task::none(),
        }
    }

    /// `R` was pressed: offer the ways to pass on the note the keyboard
    /// is at, as its repost action does, with the keyboard at the first
    /// that can be taken; or put the offer away, if it is showing. Not
    /// to an account that can't publish.
    pub fn handle_repost_marked(&mut self) -> Task<cosmic::Action<Message>> {
        if self.repost_menu.take().is_some() || !self.can_publish() {
            return Task::none();
        }
        if let Some(note) = self.row_at_the_keys().and_then(|row| row.note) {
            let reposted = self.engagement.get(&note).is_some_and(|engagement| engagement.reposted);
            self.reaction_menu = None;
            self.share_menu = None;
            self.repost_menu = Some(RepostMenu { note, at: Passing::open_to(reposted).first().copied() });
        }
        Task::none()
    }

    /// `l` was pressed: offer what to react to the note the keyboard is
    /// at with, as its like does, with the keyboard at the first of them,
    /// which is the like; or put the offer away, if it is showing. Not to
    /// an account that can't publish, and not for a note it reacted to: a
    /// note is reacted to once.
    pub fn handle_react_marked(&mut self) -> Task<cosmic::Action<Message>> {
        if self.reaction_menu.take().is_some() || !self.can_publish() {
            return Task::none();
        }
        if let Some(note) = self.row_at_the_keys().and_then(|row| row.note) {
            let reacted = self.engagement.get(&note).is_some_and(|engagement| engagement.reaction.is_some());
            if !reacted {
                self.repost_menu = None;
                self.share_menu = None;
                self.reaction_menu = Some(ReactionMenu { at: Some(0), ..ReactionMenu::new(note) });
            }
        }
        Task::none()
    }

    /// An arrow up or down was pressed, or `j` or `k` with a menu open:
    /// the keyboard goes to the next of the ways the repost menu offers,
    /// or the one before; or to the next of what is offered to react
    /// with. Nothing, with no such menu open.
    pub fn handle_step_choice(&mut self, step: Step) -> Task<cosmic::Action<Message>> {
        if self.reaction_menu.is_some() && self.popup.is_some() {
            self.step_reaction(step == Step::Next);
            return Task::none();
        }
        if let Some(menu) = self.repost_menu.filter(|_| self.popup.is_some()) {
            let reposted = self.engagement.get(&menu.note).is_some_and(|engagement| engagement.reposted);
            self.repost_menu = Some(RepostMenu { at: stepped_way(Passing::open_to(reposted), menu.at, step), ..menu });
        }
        if let Some(menu) = self.share_menu.filter(|_| self.popup.is_some()) {
            self.share_menu = Some(ShareMenu { at: stepped_way(&Sharing::ALL, menu.at, step), ..menu });
        }
        Task::none()
    }

    /// `b` was pressed: bookmark the note the keyboard is at, or take its
    /// bookmark off if it has one, as the ribbon under it does.
    pub fn handle_bookmark_marked(&mut self) -> Task<cosmic::Action<Message>> {
        match self.row_at_the_keys().and_then(|row| row.note) {
            Some(note) => self.handle_bookmark(note),
            None => Task::none(),
        }
    }

    /// Whether a list is on show for the keys that go elsewhere from one:
    /// the feed, or a page opened over it. Not the composer or a zap,
    /// which a stray key would put away, nor where nobody is signed in.
    fn keys_go_elsewhere(&self) -> bool {
        self.keys_are_the_lists() && matches!(self.view_state, ViewState::Feed | ViewState::Page)
    }

    /// `B` was pressed: show the bookmarks, as the menu does. Not over
    /// the bookmarks themselves: one way back is enough.
    pub fn handle_go_to_bookmarks(&mut self) -> Task<cosmic::Action<Message>> {
        let there = self.view_state == ViewState::Page && matches!(self.pages.last(), Some(Page::Bookmarks(_)));
        if !self.keys_go_elsewhere() || there {
            return Task::none();
        }
        self.handle_open_bookmarks()
    }

    /// `s` was pressed: show a page to search on, as the magnifying glass
    /// above the feed does, with the keyboard in the place to type in.
    /// Over one already, the keyboard is put there and no other is
    /// opened.
    pub fn handle_go_to_search(&mut self) -> Task<cosmic::Action<Message>> {
        if !self.keys_go_elsewhere() {
            return Task::none();
        }
        match self.pages.last() {
            Some(Page::Search(_)) if self.view_state == ViewState::Page => cosmic::widget::text_input::focus(search_input_id()),
            _ => self.handle_open_search(),
        }
    }

    /// `n` was pressed: show what the account is told of, as the bell
    /// above the feed does. Not over that itself: one way back is enough.
    pub fn handle_go_to_notifications(&mut self) -> Task<cosmic::Action<Message>> {
        let there = self.view_state == ViewState::Page && matches!(self.pages.last(), Some(Page::Notifications(_)));
        if !self.keys_go_elsewhere() || there {
            return Task::none();
        }
        self.handle_open_notifications()
    }

    /// `p` was pressed: show the profile of the account itself, as a
    /// click on its picture above the feed does. Not if it is open
    /// already, on show or under what is: one of it is enough.
    pub fn handle_go_to_own_profile(&mut self) -> Task<cosmic::Action<Message>> {
        match &self.account {
            Some(account) if self.keys_go_elsewhere() => self.handle_open_profile(account.public_key),
            _ => Task::none(),
        }
    }

    /// `a` was pressed: show the profile of whoever wrote the note the
    /// keyboard is at, as a click on their picture in its row does. A
    /// note somebody reposted is its author's, and not theirs; something
    /// the account is told of with no note to it is whose doing it is.
    /// Not if that profile is open already, on show or under what is.
    pub fn handle_go_to_author(&mut self) -> Task<cosmic::Action<Message>> {
        match self.row_at_the_keys().and_then(|row| row.by) {
            Some(author) => self.handle_open_profile(author),
            None => Task::none(),
        }
    }

    /// `?` was pressed: show what the keys do, in the view that says so.
    pub fn handle_show_keys(&mut self) -> Task<cosmic::Action<Message>> {
        if self.keys_go_elsewhere() {
            self.handle_open_keys();
        }
        Task::none()
    }

    /// `.` was pressed: show the notes that wait for the list on show, as
    /// the button over it does. They are at its top, which is where it
    /// goes, and no row is marked.
    pub fn handle_show_waiting(&mut self) -> Task<cosmic::Action<Message>> {
        if !self.keys_are_the_lists() {
            return Task::none();
        }
        let state = match self.view_state {
            ViewState::Feed => Some(&mut self.following),
            ViewState::Page => match self.pages.last_mut() {
                Some(Page::Profile(state)) => Some(&mut state.notes),
                _ => None,
            },
            _ => None,
        };
        let Some(state) = state.filter(|state| !state.pending.is_empty()) else {
            return Task::none();
        };
        state.marked = None;
        let id = state.id;
        self.show_new_notes(id)
    }

    /// Backspace was pressed, or is `held` down: go back, as `h` does;
    /// and out of the composer too, which `h` is not, since Backspace
    /// asks before anything written is lost (see
    /// [`Self::handle_abandon_composer`]). Not out of the composer while
    /// it is held: one press, one answer.
    pub fn handle_backspace(&mut self, held: bool) -> Task<cosmic::Action<Message>> {
        match self.view_state {
            ViewState::Compose if !self.keys_are_the_lists() || held => Task::none(),
            // Asked whether what was pasted is meant as a highlight, the
            // key says no: the text alone.
            ViewState::Compose if self.pasting_is_asked() => self.handle_paste_as(PasteAs::Text),
            ViewState::Compose => self.handle_abandon_composer(),
            _ => self.handle_go_back(),
        }
    }

    /// `h` was pressed, or Backspace: go back, as the arrow at the top
    /// left of the view on show does. Not out of the composer: an `h`
    /// that was meant for its text, pressed when the keyboard was not in
    /// it, would put it away. Backspace leaves it, in a way of its own
    /// (see [`Self::handle_backspace`]).
    pub fn handle_go_back(&mut self) -> Task<cosmic::Action<Message>> {
        if !self.keys_are_the_lists() {
            return Task::none();
        }
        match self.view_state {
            ViewState::Page => self.handle_close_page(),
            ViewState::Settings | ViewState::Relays | ViewState::Keys => self.show_list_view(),
            ViewState::Media => self.handle_close_media(),
            ViewState::Zap => self.handle_close_zap(),
            ViewState::Feed | ViewState::Login | ViewState::Compose => Task::none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Card, Folded, Leads, Pressed, Row, cards, folded, folds, mark_for_view, marked_row, pressed, row_at_top, stepped,
        stepped_way, stream_pressed, under,
    };
    use crate::nostr::content::{self, FEED_NOTE_MAX_CHARS};
    use crate::nostr::models::Note;
    use crate::state::{Passing, Sharing, Step};
    use nostr_sdk::prelude::{EventId, Keys, Kind};

    /// A note that says `said`.
    fn note(said: &str) -> Note {
        Note {
            id: id(7),
            kind: Kind::TextNote,
            author: Keys::generate().public_key(),
            created_at: 0,
            content: content::parse(said, FEED_NOTE_MAX_CHARS),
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

    #[test]
    fn the_keyboard_goes_along_what_is_offered_to_react_with_and_no_further() {
        use crate::state::ReactionMenu;
        // The like, three emoji, and the way to the rest: five.
        let offered = 5;
        let step = |at, forward| ReactionMenu::stepped(at, offered, forward);
        // It opens at the like; right and left go along the row, and
        // stop at either end.
        assert_eq!(step(Some(0), true), Some(1));
        assert_eq!(step(Some(3), true), Some(4));
        assert_eq!(step(Some(4), true), Some(4));
        assert_eq!(step(Some(1), false), Some(0));
        assert_eq!(step(Some(0), false), Some(0));
        // A menu a click opened has the keyboard at nothing: right comes
        // to the first, and left to the last.
        assert_eq!(step(None, true), Some(0));
        assert_eq!(step(None, false), Some(4));
        // Fewer offered than there were, and none at all.
        assert_eq!(ReactionMenu::stepped(Some(4), 2, false), Some(0));
        assert_eq!(ReactionMenu::stepped(Some(4), 2, true), Some(1));
        assert_eq!(ReactionMenu::stepped(None, 0, true), None);
        // As a click opens it, the keyboard is at nothing.
        let note = nostr_sdk::prelude::EventId::from_byte_array([1; 32]);
        assert_eq!(ReactionMenu::new(note).at, None);
    }

    #[test]
    fn the_keyboard_goes_through_the_ways_a_repost_menu_offers_and_no_further() {
        use Passing::{Quote, Repost};
        let both = Passing::open_to(false);
        assert_eq!(both, [Repost, Quote]);
        // It opens at the first; down and up go between them, and stop
        // at either end.
        assert_eq!(stepped_way(both, Some(Repost), Step::Next), Some(Quote));
        assert_eq!(stepped_way(both, Some(Quote), Step::Next), Some(Quote));
        assert_eq!(stepped_way(both, Some(Quote), Step::Previous), Some(Repost));
        assert_eq!(stepped_way(both, Some(Repost), Step::Previous), Some(Repost));
        assert_eq!(stepped_way(both, Some(Quote), Step::Top), Some(Repost));
        // A menu a click opened has the keyboard at nothing: down comes
        // to the first, and up to the last.
        assert_eq!(stepped_way(both, None, Step::Next), Some(Repost));
        assert_eq!(stepped_way(both, None, Step::Previous), Some(Quote));

        // A note that was reposted can only be quoted: the keyboard is
        // never at what can't be taken.
        let quote_only = Passing::open_to(true);
        assert_eq!(quote_only, [Quote]);
        assert_eq!(stepped_way(quote_only, Some(Quote), Step::Previous), Some(Quote));
        assert_eq!(stepped_way(quote_only, Some(Repost), Step::Next), Some(Quote));
        assert_eq!(stepped_way::<Passing>(&[], None, Step::Next), None);

        // The ways to share are gone through the same way, and all of
        // them can always be taken.
        let ways = &Sharing::ALL;
        assert_eq!(stepped_way(ways, Some(Sharing::CopyLink), Step::Next), Some(Sharing::CopyAddress));
        assert_eq!(stepped_way(ways, Some(Sharing::Open), Step::Next), Some(Sharing::Open));
        assert_eq!(stepped_way(ways, Some(Sharing::CopyLink), Step::Previous), Some(Sharing::CopyLink));
        assert_eq!(stepped_way(ways, None, Step::Next), Some(Sharing::CopyLink));
    }

    #[test]
    fn space_plays_a_note_whose_first_link_is_a_video_and_opens_any_other_first_link() {
        let (video, other) = ("https://cdn.example.com/one.mp4", "https://cdn.example.com/two.mp4");
        let (page, picture) = ("https://example.com/watch/this", "https://example.com/a/picture.jpg");
        let play = |url: &str| Some(Pressed::Play(url.to_string()));
        let open = |url: &str| Some(Pressed::Open(url.to_string()));

        // The first of its videos, whatever comes after it.
        assert_eq!(pressed(&note(&format!("watch {video} and {other} and {page}")), |_| false), play(video));
        // A link first: it is followed, though a video comes after.
        assert_eq!(pressed(&note(&format!("read {page} then watch {video}")), |_| false), open(page));
        // A picture is not what the key is for, wherever it stands.
        assert_eq!(pressed(&note(&format!("{picture} then watch {video}")), |_| false), play(video));
        assert_eq!(pressed(&note(&format!("{picture} and read {page}")), |_| false), open(page));

        // A link that does not say what it is: played, if it turned out
        // to be a video, and followed if not.
        assert_eq!(pressed(&note(&format!("see {page}")), |_| true), play(page));
        assert_eq!(pressed(&note(&format!("see {page}")), |_| false), open(page));
        // A YouTube link is a video from the start.
        let youtube = "https://youtu.be/aqz-KE-bpKQ";
        assert_eq!(pressed(&note(&format!("{youtube} and {page}")), |_| false), play(youtube));

        // Sound is played as sound, first or not.
        let sound = "https://cdn.example.com/said.mp3";
        let hear = Some(Pressed::Hear(sound.to_string()));
        assert_eq!(pressed(&note(&format!("{picture} then hear {sound} and watch {video}")), |_| false), hear);
        assert_eq!(pressed(&note(&format!("watch {video} then hear {sound}")), |_| false), play(video));

        // Nothing linked to but pictures, or nothing at all: nothing done.
        assert_eq!(pressed(&note(&format!("only words, and {picture}")), |_| true), None);
        assert_eq!(pressed(&note("only words"), |_| true), None);
    }

    #[test]
    fn space_opens_a_website_kept_on_nostr_as_a_click_on_its_card_does() {
        use crate::nostr::site::{NAMED_SITE_KIND, Site, Which, host_label};
        use nostr_sdk::prelude::{Coordinate, Nip19Coordinate, ToBech32};
        let author = Keys::generate().public_key();
        let page = "https://example.com/watch/this";
        let open = Some(Pressed::Open(page.to_string()));
        let naming = |name: &str| {
            let address = Coordinate::new(NAMED_SITE_KIND, author).identifier(name);
            format!("nostr:{}", Nip19Coordinate::new(address, Vec::new()).to_bech32().unwrap())
        };
        let named = naming("decks");
        let known_as = host_label(&author, &Which::Named("decks".into()));
        let site = |label: &Option<String>| label.clone().map(Pressed::Site);
        assert!(known_as.is_some());

        // The note that is the site: its row is the card, and the key
        // is for that.
        let is_one =
            |which: Which| Note { site: Some(Site { author, which, title: None, description: None, files: 52 }), ..note("") };
        assert_eq!(pressed(&is_one(Which::Named("decks".into())), |_| false), site(&known_as));
        assert_eq!(pressed(&is_one(Which::Root), |_| false), site(&host_label(&author, &Which::Root)));

        // A note that names one: its card is the first thing there, and
        // what comes after it waits.
        assert_eq!(pressed(&note(&format!("my decks {named}")), |_| false), site(&known_as));
        assert_eq!(pressed(&note(&format!("my decks {named} and {page}")), |_| false), site(&known_as));
        // A link before it comes first, as it always did: in a table too.
        assert_eq!(pressed(&note(&format!("read {page} then {named}")), |_| false), open);
        assert_eq!(pressed(&note(&format!("| a |\n|---|\n| {page} |\n\n{named}")), |_| false), open);

        // One no host can be asked for takes no click, and no key: the
        // key is for what the note links to besides.
        let unasked = naming("Not A Host's Name");
        assert_eq!(pressed(&note(&format!("{unasked} or {page}")), |_| false), open);
        assert_eq!(pressed(&note(&unasked), |_| false), None);
    }

    #[test]
    fn space_plays_a_live_stream_as_a_press_on_its_card_does() {
        use crate::nostr::stream::Stream;
        use nostr_sdk::prelude::{Event, EventBuilder, FinalizeEvent, Nip19Coordinate, Tag, ToBech32};
        let keys = Keys::generate();
        let event = |status: &str, streaming: &str| {
            EventBuilder::new(Kind::LiveEvent, "")
                .tags([Tag::identifier("music"), Tag::custom("status", [status]), Tag::custom("streaming", [streaming])])
                .finalize(&keys)
                .unwrap()
        };
        let (playlist, page) = ("https://example.com/live/index.m3u8", "https://example.com/watch/this");
        let live = event("live", playlist);
        let named = format!("nostr:{}", Nip19Coordinate::new(live.coordinate().unwrap(), []).to_bech32().unwrap());
        let naming = |text: &str, event: &Event| note(text).with_streams(&[Stream::of(event).unwrap()]);
        let now = live.created_at.as_secs();
        let play = Some(Pressed::Play(playlist.to_string()));
        let open = Some(Pressed::Open(page.to_string()));

        // One that is on is played; one that is had as a page is opened.
        assert_eq!(stream_pressed(&naming(&format!("on now {named}"), &live), now), play);
        assert_eq!(stream_pressed(&naming(&format!("on now {named} and {page}"), &live), now), play);
        assert_eq!(stream_pressed(&naming(&named, &event("live", page)), now), open);
        // A link before it comes first, and is none of this.
        assert_eq!(stream_pressed(&naming(&format!("read {page} then {named}"), &live), now), None);
        // One that is over with nothing kept, one that is to come, and
        // one whose event is not at hand take no key, as they take no
        // click.
        assert_eq!(stream_pressed(&naming(&named, &event("ended", playlist)), now), None);
        assert_eq!(stream_pressed(&naming(&named, &event("planned", playlist)), now), None);
        assert_eq!(stream_pressed(&naming(&named, &live), now + 2 * 60 * 60), None, "not said to be on for too long");
        assert_eq!(stream_pressed(&note(&named), now), None);
        assert_eq!(stream_pressed(&note("only words"), now), None);
    }

    #[test]
    fn an_arrow_to_the_side_shows_all_of_a_long_note_or_cuts_it_and_nothing_else() {
        let long = note(&"a word and another ".repeat(200));
        assert!(long.content.whole.is_some());
        // The one to the right, of a note that shows cut; the one to the
        // left, of one that shows in full. Not what it shows already.
        assert!(folds(&long, false, true) && folds(&long, true, false));
        assert!(!folds(&long, true, true) && !folds(&long, false, false));
        // A note that is all there has nothing to show or cut.
        let short = note("only words");
        for (shown, asked) in [(false, true), (true, false), (true, true), (false, false)] {
            assert!(!folds(&short, shown, asked));
        }
    }

    #[test]
    fn the_cards_of_a_note_that_show_more_are_told_in_the_order_its_row_has_them() {
        use crate::nostr::app::App;
        use nostr_sdk::prelude::{EventBuilder, FinalizeEvent, Nip19Coordinate, Tag, ToBech32};
        use std::collections::HashMap;

        let event = EventBuilder::new(Kind::Custom(31990), r#"{"name":"An app"}"#)
            .tag(Tag::identifier("app"))
            .finalize(&Keys::generate())
            .unwrap();
        let app = App::of(&event).unwrap();
        let named = format!("nostr:{}", Nip19Coordinate::new(event.coordinate().unwrap(), []).to_bech32().unwrap());
        let (post, item, page) =
            ("https://x.com/somebody/status/20", "https://stacker.news/items/42", "https://example.com/a/page");
        // The card of a page shows more if it is of a post or an item
        // that answered: these two did.
        let unfolds = |page: &str| page == post || page == item;
        let told = |note: &Note, in_full: bool| cards(note, in_full, &unfolds);

        // Where each stands in the text, top to bottom. A page as any
        // other has a card that is all there.
        let naming =
            note(&format!("first\n{post}\nthen {named}\nand\n{page}\nand\n{item}")).with_apps(std::slice::from_ref(&app));
        assert_eq!(naming.content.previews, [page, item], "the last two pages are previewed");
        assert_eq!(told(&naming, false), [Card::App(id(7), 0), Card::Post(id(7), 1)]);
        let both = note(&format!("first\n{post}\nthen {named}\nand\n{item}")).with_apps(std::slice::from_ref(&app));
        assert_eq!(told(&both, false), [Card::Post(id(7), 0), Card::App(id(7), 0), Card::Post(id(7), 1)]);
        // An app that is not at hand has a card that says so, and no
        // more; and a page that has not answered has none yet.
        let unknown = note(&format!("first\n{post}\nthen {named}"));
        assert_eq!(told(&unknown, false), [Card::Post(id(7), 0)]);
        assert_eq!(cards(&both, false, &|_| false), [Card::App(id(7), 0)]);

        // Past where a long note is cut they are under its text, the
        // apps before the pages; in full, where they stand again.
        let filler = "a word and another ".repeat(200);
        let long = note(&format!("{filler}\n{post}\nthen {named}\nand\n{item}")).with_apps(std::slice::from_ref(&app));
        assert!(long.content.whole.is_some());
        assert_eq!(told(&long, false), [Card::App(id(7), 0), Card::Post(id(7), 0), Card::Post(id(7), 1)]);
        assert_eq!(told(&long, true), [Card::Post(id(7), 0), Card::App(id(7), 0), Card::Post(id(7), 1)]);

        // A note that is quoted is in a card of its own, where it was
        // named: its cards are told there, by the note they are of.
        let quoted = Note { id: id(8), ..note(&format!("quoted\n{item}")) };
        let address = nostr_sdk::prelude::EventId::to_bech32(&quoted.id).unwrap();
        let quoting = note(&format!("{post}\nsee nostr:{address}\nand {named}")).with_apps(std::slice::from_ref(&app));
        assert_eq!(told(&quoting, false), [Card::Post(id(7), 0), Card::App(id(7), 0)], "one that is not at hand is a link");
        let quoting = quoting.with_quoted(&HashMap::from([(quoted.id, quoted)]));
        assert_eq!(told(&quoting, false), [Card::Post(id(7), 0), Card::Post(id(8), 0), Card::App(id(7), 0)]);
    }

    #[test]
    fn the_arrows_to_the_side_go_through_a_note_and_its_cards_and_back_the_last_first() {
        use std::collections::HashSet;

        let (first, second) = (Card::Post(id(7), 0), Card::App(id(7), 0));
        // What each press does, of a note that starts cut and with its
        // cards as they first are: told, and done.
        let pressed = |note: &Note, keys: &[bool]| -> Vec<Option<Folded>> {
            let (mut in_full, mut unfolded) = (false, HashSet::new());
            let mut done = Vec::new();
            for to_the_right in keys {
                let does = folded(note, in_full, &[first, second], |card| unfolded.contains(card), *to_the_right);
                match does {
                    Some(Folded::Note) => in_full = *to_the_right,
                    Some(Folded::Card(card)) if *to_the_right => assert!(unfolded.insert(card)),
                    Some(Folded::Card(card)) => assert!(unfolded.remove(&card)),
                    None => {}
                }
                done.push(does);
            }
            assert!(!in_full && unfolded.is_empty(), "all is as it was");
            done
        };
        let (more, less) = (true, false);
        let (note_itself, one, other) = (Some(Folded::Note), Some(Folded::Card(first)), Some(Folded::Card(second)));

        // A long one: all of it, then each card down the row, and no
        // further; and back, the last first, and no further.
        let long = note(&"a word and another ".repeat(200));
        assert_eq!(
            pressed(&long, &[more, more, more, more, less, less, less, less]),
            [note_itself, one, other, None, other, one, note_itself, None]
        );
        // Back from anywhere on the way.
        assert_eq!(pressed(&long, &[more, more, less, more, less, less]), [note_itself, one, one, one, one, note_itself]);
        // One that is all there: its cards alone.
        let short = note("only words");
        assert_eq!(pressed(&short, &[more, more, more, less, less, less]), [one, other, None, other, one, None]);

        // Whatever was pressed by hand, more is the first that does not
        // show all, and less the last that does.
        let only = |card: Card| move |asked: &Card| *asked == card;
        assert_eq!(folded(&short, false, &[first, second], only(second), more), one);
        assert_eq!(folded(&short, false, &[first, second], only(second), less), other);
        assert_eq!(folded(&long, true, &[first, second], only(first), less), one);
        // And with no cards it is the note alone, as it was.
        assert_eq!(folded(&long, false, &[], |_| false, more), note_itself);
        assert_eq!(folded(&long, true, &[], |_| false, less), note_itself);
        assert_eq!(folded(&short, false, &[], |_| false, more), None);
    }

    fn id(byte: u8) -> EventId {
        EventId::from_byte_array([byte; 32])
    }

    /// Rows of notes that start at `starts`, the first of them note 1.
    fn rows(starts: &[f32]) -> Vec<Row> {
        let by = Keys::generate().public_key();
        starts.iter().enumerate().map(|(nth, start)| Row::of_note(id(nth as u8 + 1), by, *start)).collect()
    }

    /// Where a step from `here` leads with no row marked: where the list
    /// is scrolled to.
    fn scrolled(rows: &[Row], here: f32, step: Step) -> Option<f32> {
        stepped(rows, here, None, step).map(|(_, start)| start)
    }

    #[test]
    fn a_step_puts_the_next_note_or_the_one_before_at_the_top_of_what_is_in_view() {
        // Four rows, of 100, 250, 80 and 300 points.
        let rows = rows(&[0.0, 100.0, 350.0, 430.0]);

        // From the top, down a note at a time, and no further than the last.
        assert_eq!(scrolled(&rows, 0.0, Step::Next), Some(100.0));
        assert_eq!(scrolled(&rows, 100.0, Step::Next), Some(350.0));
        assert_eq!(scrolled(&rows, 350.0, Step::Next), Some(430.0));
        assert_eq!(scrolled(&rows, 430.0, Step::Next), None);
        assert_eq!(scrolled(&rows, 600.0, Step::Next), None, "part of the way down the last note");

        // And back up, no further than the first.
        assert_eq!(scrolled(&rows, 430.0, Step::Previous), Some(350.0));
        assert_eq!(scrolled(&rows, 100.0, Step::Previous), Some(0.0));
        assert_eq!(scrolled(&rows, 0.0, Step::Previous), None);

        // Part of the way down a note, the next is the one under it, and
        // the one before is the top of the note itself.
        assert_eq!(scrolled(&rows, 180.0, Step::Next), Some(350.0));
        assert_eq!(scrolled(&rows, 180.0, Step::Previous), Some(100.0));

        // Where the list is scrolled to is not kept to the last fraction.
        assert_eq!(scrolled(&rows, 99.6, Step::Next), Some(350.0));
        assert_eq!(scrolled(&rows, 100.4, Step::Previous), Some(0.0));

        assert_eq!(scrolled(&[], 0.0, Step::Next), None);
        assert_eq!(scrolled(&[], 0.0, Step::Previous), None);
    }

    #[test]
    fn the_row_stepped_to_is_the_one_that_is_marked() {
        let rows = rows(&[0.0, 100.0, 350.0, 430.0]);
        assert_eq!(stepped(&rows, 0.0, None, Step::Next), Some((Some(1), 100.0)));
        assert_eq!(stepped(&rows, 430.0, None, Step::Previous), Some((Some(2), 350.0)));
    }

    #[test]
    fn from_a_marked_row_a_step_is_to_the_row_beside_it_wherever_the_list_can_scroll_to() {
        // A thread that fits the popup: it is not scrolled at all, and
        // none of its rows but the first is ever at the top.
        let rows = rows(&[0.0, 100.0, 350.0, 430.0]);
        assert_eq!(stepped(&rows, 0.0, Some(1), Step::Next), Some((Some(2), 350.0)));
        assert_eq!(stepped(&rows, 0.0, Some(2), Step::Next), Some((Some(3), 430.0)));
        assert_eq!(stepped(&rows, 0.0, Some(3), Step::Next), None, "the last row");
        assert_eq!(stepped(&rows, 0.0, Some(3), Step::Previous), Some((Some(2), 350.0)));
        assert_eq!(stepped(&rows, 0.0, Some(1), Step::Previous), Some((Some(0), 0.0)));
        assert_eq!(stepped(&rows, 0.0, Some(0), Step::Previous), None, "the first row");
    }

    #[test]
    fn home_goes_to_the_very_top_from_anywhere_but_there_and_marks_nothing() {
        // Nothing itself, that is: a list with no row marked has its
        // first one marked from there (see `mark_for_view`).
        let rows = rows(&[0.0, 100.0, 350.0]);
        assert_eq!(stepped(&rows, 350.0, Some(2), Step::Top), Some((None, 0.0)));
        assert_eq!(stepped(&rows, 12.0, None, Step::Top), Some((None, 0.0)));
        assert_eq!(stepped(&rows, 0.0, None, Step::Top), None);
        assert_eq!(stepped(&rows, 0.4, None, Step::Top), None, "as good as there");
        // At the top with a row marked, as in a list that doesn't scroll:
        // the mark goes.
        assert_eq!(stepped(&rows, 0.0, Some(1), Step::Top), Some((None, 0.0)));
    }

    #[test]
    fn the_keyboard_is_at_the_marked_row_while_the_list_is_about_where_it_is() {
        let rows = rows(&[0.0, 100.0, 350.0, 430.0]);
        let view = 600.0;
        // Put at the top of what is in view, or under it, in view.
        assert_eq!(marked_row(&rows, Some(id(3)), 350.0, view), Some(2));
        assert_eq!(marked_row(&rows, Some(id(3)), 0.0, view), Some(2));
        assert_eq!(marked_row(&rows, Some(id(3)), 349.6, view), Some(2), "not kept to the last fraction");
        // The list scrolled on past it, or back up from it out of view.
        assert_eq!(marked_row(&rows, Some(id(3)), 400.0, view), None);
        assert_eq!(marked_row(&rows, Some(id(4)), 0.0, 300.0), None);
        // Nothing marked, and a mark whose row the list no longer has.
        assert_eq!(marked_row(&rows, None, 0.0, view), None);
        assert_eq!(marked_row(&rows, Some(id(9)), 0.0, view), None);
    }

    #[test]
    fn with_nothing_marked_the_row_opened_is_the_one_at_the_top_of_what_is_in_view() {
        let rows = rows(&[0.0, 100.0, 350.0, 430.0]);
        assert_eq!(row_at_top(&rows, 0.0), Some(0));
        assert_eq!(row_at_top(&rows, 100.0), Some(1), "put there by a step");
        assert_eq!(row_at_top(&rows, 180.0), Some(1), "part of the way down it");
        // With only its last line left, it is the one under it.
        assert_eq!(row_at_top(&rows, 330.0), Some(2));
        assert_eq!(row_at_top(&[], 0.0), None);
    }

    #[test]
    fn a_list_with_no_row_marked_where_it_shows_has_the_one_at_the_top_marked() {
        let rows = rows(&[0.0, 100.0, 350.0, 430.0]);
        let view = 600.0;
        // Nothing marked: a list that just got its rows, or one gone to
        // the top of by Home. The row at the top of what is in view.
        assert_eq!(mark_for_view(&rows, None, 0.0, view), Some(id(1)));
        assert_eq!(mark_for_view(&rows, None, 180.0, view), Some(id(2)), "part of the way down it");
        assert_eq!(mark_for_view(&rows, None, 330.0, view), Some(id(3)), "only its last line is left");
        // A mark the list no longer has a row for.
        assert_eq!(mark_for_view(&rows, Some(id(9)), 100.0, view), Some(id(2)));
        // A mark the list was scrolled away from, as a popup that opens
        // finds it: it is put where the view is.
        assert_eq!(mark_for_view(&rows, Some(id(1)), 350.0, view), Some(id(3)));
        assert_eq!(mark_for_view(&rows, Some(id(4)), 0.0, 300.0), Some(id(1)));
        // A mark that is where the view is stays.
        assert_eq!(mark_for_view(&rows, Some(id(3)), 100.0, view), None);
        assert_eq!(mark_for_view(&rows, Some(id(2)), 100.0, view), None);
        // No rows, no mark.
        assert_eq!(mark_for_view(&[], None, 0.0, view), None);

        // Who someone is, above their notes, is no row to mark: at the
        // top of their page nothing is, until their notes are come to.
        let rows = under(300.0, self::rows(&[0.0, 120.0, 200.0]));
        assert_eq!(mark_for_view(&rows, None, 0.0, view), None);
        assert_eq!(mark_for_view(&rows, None, 300.0, view), Some(id(1)));
    }

    #[test]
    fn on_a_page_whose_list_is_under_something_the_top_is_a_place_and_the_rows_follow_it() {
        // Who someone is takes 300, and their notes are 120, 80 and 200 tall.
        let rows = under(300.0, rows(&[0.0, 120.0, 200.0]));
        let starts: Vec<f32> = rows.iter().map(|row| row.start).collect();
        assert_eq!(starts, [0.0, 300.0, 420.0, 500.0]);
        // The top is no row: nothing to mark, nothing to open, and
        // nobody's.
        assert_eq!((rows[0].key, rows[0].leads, rows[0].by), (None, None, None));
        assert_eq!((rows[1].key, rows[1].leads), (Some(id(1)), Some(Leads::Thread(id(1)))));
        // A note's row is whoever wrote it, wherever it stands.
        let author = Keys::generate().public_key();
        assert_eq!(Row::of_note(id(9), author, 0.0).by, Some(author));
        assert_eq!(under(300.0, vec![Row::of_note(id(9), author, 0.0)])[1].by, Some(author));

        // From the very top, the first note; from there, back to the top.
        assert_eq!(stepped(&rows, 0.0, None, Step::Next), Some((Some(1), 300.0)));
        assert_eq!(stepped(&rows, 300.0, Some(1), Step::Previous), Some((Some(0), 0.0)));
        assert_eq!(stepped(&rows, 300.0, Some(1), Step::Next), Some((Some(2), 420.0)));
        // Part of the way down who they are, their first note is next.
        assert_eq!(scrolled(&rows, 150.0, Step::Next), Some(300.0));
        assert_eq!(scrolled(&rows, 150.0, Step::Previous), Some(0.0));

        // With no notes yet, there is only the top.
        let alone = under(300.0, Vec::new());
        assert_eq!(alone.len(), 1);
        assert_eq!(stepped(&alone, 0.0, None, Step::Next), None);
    }
}
