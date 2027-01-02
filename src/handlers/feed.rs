// SPDX-License-Identifier: MIT

//! Loading the feed and other lists of notes, paging into the past, and
//! authors' profiles.
//!
//! The feed is the notes of the people the account follows. A profile has a
//! list of its own, the notes of one person, and both are kept and filled
//! the same way, as a [`FeedState`]. What the event store already holds of a
//! list shows at once; the relays are then asked for the newest page, and
//! for an older page each time the list is scrolled near its end. Nothing
//! is fetched unasked after that: Refresh pulls the feed's latest.
//!
//! An older page is the store's first, which is there at once, and then
//! the relays', for what they have that the store had not: unless the
//! store is known to have all there was that far back, because the
//! relays gave it before ([`crate::nostr::coverage`]). The list keeps how
//! far back the relays answer for it apart from how far back it goes
//! (see [`crate::nostr::feed`]), and asks them on until the two meet.
//! What they add above the row being read is put in around it: the row
//! stays where it is ([`Held`]).
//!
//! What a list shows is its reader's: it only changes when they say so.
//! The feed is looked at again every so often, and notes that turned up
//! since wait beside it ([`Pending`](crate::nostr::feed::Pending)), offered
//! by a button over the list; pressing it, or Refresh, shows them and goes
//! to the top. Until then nothing is put in above what is being read, and
//! nothing moves.
//!
//! A list is read with replies, without, or as articles alone
//! ([`FeedMode`]), by a choice made above it and kept in the config. Read
//! without replies, a page may bring nothing to show: the list then looks
//! further back on its own, a few pages at most, and after that when
//! asked. Articles are asked for by themselves ([`Listing`]): choosing
//! them, or leaving them, starts every list over as a list of the other.
//!
//! Every list has an id of its own, and whatever is asked for it comes back
//! with that id. An answer whose list is gone by then is dropped: a profile
//! that was closed, a feed that started over.
//!
//! Who the account follows is its contact list (kind 3), read from the store
//! first and then asked of the relays. Whenever that answer changes — another
//! account, or a newer list — the feed starts over, as a new list.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use cosmic::prelude::*;
use cosmic::widget::segmented_button;
use nostr_sdk::prelude::{EventId, PublicKey};

use crate::fl;
use crate::handlers::navigation::scroll_list_to;
use crate::handlers::relays::ALWAYS_READ;
use crate::messages::Message;
use crate::nostr::client::{FEED_PAGE, FetchError, NostrService, Source};
use crate::nostr::feed::{Feed, FeedMode, FeedPage, FetchedPage, Listing};
use crate::nostr::models::{Note, Profile};
use crate::state::{AppModel, FeedState, Page, Trust, ViewState};
use crate::views::components::{Held, RowHeights, RowSizes, estimated_note_height};

/// How long after the feed was looked at for new notes it is not looked at
/// again for the popup opening.
const NEW_NOTES_FRESH: Duration = Duration::from_secs(30);

/// Ask the relays for the profiles of `people`: the account's own, and,
/// for those these don't have, the relays those people write to, which
/// take longer. Each answers when it has one.
pub(crate) fn fetch_profiles(service: NostrService, people: Vec<PublicKey>) -> Task<cosmic::Action<Message>> {
    let arrived = |found| cosmic::Action::App(Message::ProfilesFetched(found));
    let own = {
        let (service, people) = (service.clone(), people.clone());
        Task::perform(async move { service.fetch_profiles(people).await }, arrived)
    };
    let theirs = Task::perform(async move { service.fetch_profiles_where_written(people).await }, arrived);
    Task::batch([own, theirs])
}

/// Whether a page that reaches `back_to` got further back than the
/// moment it was asked from, `until`: whether there is anything before it
/// that asking again from where it ends would bring.
fn went_further_back(back_to: Option<u64>, until: Option<u64>) -> bool {
    match (back_to, until) {
        (Some(back_to), Some(until)) => back_to < until,
        _ => false,
    }
}

/// Which row of a list is being read, and how far under the top of what
/// is in view it starts: the one to keep where it is when rows go in
/// above it (see [`Held`]).
///
/// `starts` is where each row starts, from the top of the list, which is
/// `top` down what its scroller holds; that is scrolled to `here`, and
/// shows `view` of it. The row the keyboard is at (`marked`) is the one
/// being read, if any of it is in view. Otherwise it is the row at the
/// top of what is in view, which keeps everything in view where it is.
fn row_being_read(starts: &[f32], marked: Option<usize>, here: f32, top: f32, view: f32) -> Option<(usize, f32)> {
    let under = |at: usize| starts.get(at).map(|start| top + start - here);
    let in_view = |at: &usize| {
        let ends_under_the_top = under(at + 1).is_none_or(|end| end > 0.0);
        under(*at).is_some_and(|start| start < view) && ends_under_the_top
    };
    let at_the_top = || starts.partition_point(|start| top + start <= here).saturating_sub(1);
    let at = marked.filter(in_view).unwrap_or_else(at_the_top);
    Some((at, under(at)?))
}

/// What a page that was looked further back for brought to its list.
#[derive(Debug, Default, PartialEq, Eq)]
struct Taken {
    /// The people its new notes are shown with.
    people: Vec<PublicKey>,
    /// Those of its notes the list did not have.
    notes: Vec<EventId>,
    /// How many those are.
    added: usize,
    /// How many of those show, as the list is read.
    shown: usize,
}

/// What to do after a page that was looked further back for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Further {
    /// Nothing: there is something to read, or nothing more to be had,
    /// or looking stopped until it is asked for.
    Nothing,
    /// Ask the relays for their next page.
    Relays,
    /// Read the store again, and then ask the relays.
    Store,
}

impl FeedState {
    /// Add `notes`, which belong at the list's end or among what is
    /// there, and keep the row `held` where it is if any of them go in
    /// above it: they are measured before the list is next laid out, and
    /// the view scrolls by what they take (see [`Held`]). A row that is
    /// held already stays the one.
    fn take_older(&mut self, notes: Vec<Note>, mode: FeedMode, held: Option<Held<EventId>>) -> Taken {
        let (before, shown_before) = (self.feed.len(), self.feed.notes(mode).len());
        let fresh: HashSet<EventId> = notes.iter().map(|note| note.id).filter(|id| !self.feed.contains(*id)).collect();
        let people = self.feed.merge(notes);
        if let Some(held) = self.held.get().or(held) {
            let rows = self.feed.notes(mode);
            let above = rows.iter().take_while(|note| note.id != held.key).filter(|note| fresh.contains(&note.id));
            let mut any = false;
            for note in above {
                self.heights.measure_anew(note.id);
                any = true;
            }
            if any {
                self.held.set(Some(held));
            }
        }
        Taken {
            people,
            notes: fresh.into_iter().collect(),
            added: self.feed.len() - before,
            shown: self.feed.notes(mode).len() - shown_before,
        }
    }

    /// The page of the store before `until` was read: what it has goes
    /// in at once. `None` if the list no longer goes back to there: it
    /// started over since, and the page would leave a hole.
    ///
    /// The relays are asked next, for what they have that the store had
    /// not. A page with nothing to show is followed by the next, for a
    /// while: whoever scrolled here has nothing under them to scroll to.
    fn take_store_page(
        &mut self,
        until: u64,
        page: FetchedPage,
        mode: FeedMode,
        held: Option<Held<EventId>>,
    ) -> Option<(Taken, Further)> {
        self.reading_store = false;
        if self.feed.oldest().is_none_or(|oldest| oldest > until) {
            return None;
        }
        let further_back = went_further_back(page.reaches_back_to, Some(until));
        let taken = self.take_older(page.notes, mode, held);
        self.feed.read_back_to(page.reaches_back_to);
        self.store_ended = taken.added == 0 && !further_back;
        let further = if taken.shown > 0 {
            self.barren_pages = 0;
            Further::Relays
        } else if self.store_ended {
            Further::Relays
        } else {
            self.barren_pages = self.barren_pages.saturating_add(1);
            if self.paused() { Further::Relays } else { Further::Store }
        };
        Some((taken, further))
    }

    /// The page the relays have before `until` arrived: what the list
    /// did not have goes in where it belongs, and the relays answer for
    /// the list as far back as the page reaches. `None` if the list
    /// started over since it was asked for.
    ///
    /// While the list goes further back than that, on what the store
    /// had, the relays are asked for their next page at once. Past its
    /// end, a page with nothing to show is followed by the next, for a
    /// while.
    fn take_relay_page(
        &mut self,
        until: Option<u64>,
        page: FetchedPage,
        mode: FeedMode,
        held: Option<Held<EventId>>,
    ) -> Option<(Taken, Further)> {
        self.loading_older = false;
        // Asked from before where they answer for it now: the list
        // started over since, and the page would leave a hole. One asked
        // from there, or from after it, has only what belongs.
        if !matches!((self.feed.vouched(), until), (Some(vouched), Some(until)) if vouched <= until) {
            return None;
        }
        // A page may reach further back than the notes it brought: what
        // it was made of may all be reposts of notes the list has, or
        // notes the store gave already. The relays are then asked on
        // from where the page ends, and have not come to their end.
        let further_back = went_further_back(page.reaches_back_to, until);
        let taken = self.take_older(page.notes, mode, held);
        self.feed.reach(page.reaches_back_to);
        self.end_reached = taken.added == 0 && !further_back;
        let further = if self.end_reached {
            self.barren_pages = 0;
            // What the store has left is all there is: it is read, if it
            // was not, so that the list knows where it ends.
            if self.store_ended { Further::Nothing } else { Further::Store }
        } else if self.feed.has_unvouched() {
            Further::Relays
        } else if taken.shown > 0 {
            self.barren_pages = 0;
            Further::Nothing
        } else {
            self.barren_pages = self.barren_pages.saturating_add(1);
            if self.paused() { Further::Nothing } else { Further::Store }
        };
        Some((taken, further))
    }

    /// Where to ask the relays for their next older page from, if they
    /// are to be asked now, which they then are.
    ///
    /// `covered` says how far back from a moment the store is known to
    /// have all the relays had (see [`crate::nostr::coverage`]): that
    /// far, as far as the store was read, the list is answered for
    /// without asking. The relays are asked from where that ends, if the
    /// list goes further back than that; or if the store has nothing
    /// more, and the next page is theirs to give.
    fn ask_relays_from(&mut self, covered: impl Fn(u64) -> Option<u64>) -> Option<u64> {
        if self.loading_older || self.end_reached {
            return None;
        }
        // The newest page is on its way: it says where they answer from.
        if !self.settled {
            self.older_wanted = true;
            return None;
        }
        let from = self.feed.vouched()?;
        // What the store has no more of, it has all of.
        let read = if self.store_ended { Some(0) } else { self.feed.oldest() };
        if let (Some(start), Some(read)) = (covered(from), read) {
            self.feed.reach(Some(start.max(read)));
        }
        if !self.feed.has_unvouched() && !self.store_ended {
            return None;
        }
        self.loading_older = true;
        self.feed.vouched()
    }
}

impl AppModel {
    /// A new, empty list of notes, with an id no list had before: made
    /// of what the lists are made of now.
    pub(crate) fn new_feed(&mut self) -> FeedState {
        self.feeds_made += 1;
        FeedState::of(self.config.feed_mode.listing(), self.feeds_made)
    }

    /// The list of notes `id`, if it is still there: the feed, or the notes
    /// of an open profile; and either as what is kept aside of it (see
    /// [`FeedState::change_places`]), which what was asked for it still
    /// comes back to.
    fn feed_mut(&mut self, id: u64) -> Option<&mut FeedState> {
        if self.following.id == id {
            return Some(&mut self.following);
        }
        if let Some(aside) = self.following_aside.as_mut().filter(|aside| aside.id == id) {
            return Some(aside);
        }
        self.pages.iter_mut().find_map(|page| match page {
            Page::Profile(profile) => {
                if profile.notes.id == id {
                    Some(&mut profile.notes)
                } else {
                    profile.notes_aside.as_mut().filter(|aside| aside.id == id)
                }
            }
            _ => None,
        })
    }

    /// Whose notes the list `id` is made of. `None` if the list is gone,
    /// and for the feed while who is followed isn't known.
    fn feed_authors(&self, id: u64) -> Option<Vec<PublicKey>> {
        if self.following.id == id || self.following_aside.as_ref().is_some_and(|aside| aside.id == id) {
            return self.follows.clone();
        }
        self.pages.iter().find_map(|page| match page {
            Page::Profile(profile)
                if profile.notes.id == id || profile.notes_aside.as_ref().is_some_and(|aside| aside.id == id) =>
            {
                Some(vec![profile.public_key])
            }
            _ => None,
        })
    }

    /// The event store opened (or didn't). Find out about the account, if
    /// someone is signed in already: who they follow fills the feed.
    pub fn handle_nostr_ready(&mut self, result: Result<NostrService, String>) -> Task<cosmic::Action<Message>> {
        match result {
            Ok(service) => {
                self.nostr = Some(service);
                self.load_account()
            }
            Err(e) => {
                tracing::error!("event store could not be opened: {e}");
                self.error_message = Some(fl!("error-storage", error = e));
                Task::none()
            }
        }
    }

    /// Fill the list `id`: what the store holds of it now, and the newest
    /// page from the relays after.
    pub(crate) fn load_feed(&mut self, id: u64) -> Task<cosmic::Action<Message>> {
        let (Some(service), Some(authors)) = (self.nostr.clone(), self.feed_authors(id)) else {
            return Task::none();
        };
        let Some(state) = self.feed_mut(id) else {
            return Task::none();
        };
        state.filling = true;
        let listing = state.listing;
        let cached = Task::perform(async move { service.cached_feed(listing, &authors, FEED_PAGE).await }, move |result| {
            cosmic::Action::App(Message::FeedCached(id, result))
        });
        Task::batch([cached, self.fetch_feed(id, FeedPage::Newest)])
    }

    /// Ask the relays for a page of the list `id`, unless that page is
    /// already on its way; or, for an older page, there is nothing older,
    /// or nothing to ask them for yet (see [`FeedState::ask_relays_from`]).
    pub(crate) fn fetch_feed(&mut self, id: u64, page: FeedPage) -> Task<cosmic::Action<Message>> {
        let (Some(service), Some(authors)) = (self.nostr.clone(), self.feed_authors(id)) else {
            return Task::none();
        };
        let Some(state) = self.feed_mut(id) else {
            return Task::none();
        };
        // What this list is made of, which may not be what shows now:
        // one kept aside is still asked for what it is.
        let listing = state.listing;
        let until = match page {
            FeedPage::Newest => {
                if state.refreshing {
                    return Task::none();
                }
                state.refreshing = true;
                None
            }
            FeedPage::Older => {
                let answered_for = state.feed.vouched();
                // Of articles alone the store is not known to have all
                // there is of any stretch: the relays are asked.
                let covered = |at| match listing {
                    Listing::Notes => service.covered_back_from(&authors, at),
                    Listing::Articles => None,
                };
                let Some(from) = state.ask_relays_from(covered) else {
                    return Task::none();
                };
                if answered_for.is_some_and(|before| from < before) {
                    tracing::debug!("list {id}: the store has all there was from {answered_for:?} back to {from}");
                }
                // `until` includes its own second, so notes sharing that
                // second come again and are skipped as known.
                Some(from)
            }
        };
        Task::perform(async move { service.fetch_feed(listing, &authors, until, FEED_PAGE).await }, move |result| {
            cosmic::Action::App(Message::FeedFetched { list: id, page, until, result })
        })
    }

    /// The notes of the list `id` already in the event store were read:
    /// what it shows until the relays answer. Once they have, the list is
    /// what it is, and the store has nothing to add to it, unless they
    /// answered with nothing.
    pub fn handle_feed_cached(&mut self, id: u64, result: Result<Vec<Note>, String>) -> Task<cosmic::Action<Message>> {
        if let Some(state) = self.feed_mut(id) {
            state.filling = false;
        }
        match result {
            Ok(notes) => {
                tracing::info!("list {id}: {} note(s) from the event store", notes.len());
                match self.feed_mut(id) {
                    Some(state) if !state.settled || state.feed.is_empty() => self.merge_notes(id, notes),
                    _ => Task::none(),
                }
            }
            Err(e) => {
                tracing::warn!("list {id} could not be read from the event store: {e}");
                Task::none()
            }
        }
    }

    /// A page of the list `id` arrived from the relays (or didn't): the
    /// newest there is, or the page before the note written at `until`.
    pub fn handle_feed_fetched(
        &mut self,
        id: u64,
        page: FeedPage,
        until: Option<u64>,
        result: Result<FetchedPage, FetchError>,
    ) -> Task<cosmic::Action<Message>> {
        match page {
            FeedPage::Newest => self.handle_newest_fetched(id, result),
            FeedPage::Older => self.handle_older_fetched(id, until, result),
        }
    }

    /// The newest notes of the list `id` arrived from the relays (or
    /// didn't).
    ///
    /// They go into the list itself only while nobody can have been
    /// reading it: when it is empty, or being filled for the first time and
    /// still at its top. After that they wait to be asked for, and what is
    /// on show stays as it is, unless this page was asked for by hand.
    fn handle_newest_fetched(&mut self, id: u64, result: Result<FetchedPage, FetchError>) -> Task<cosmic::Action<Message>> {
        let mode = self.config.feed_mode;
        let Some(state) = self.feed_mut(id) else {
            return Task::none();
        };
        state.refreshing = false;
        let asked_for = std::mem::take(&mut state.show_when_fetched);
        let first = !std::mem::replace(&mut state.settled, true);
        match result {
            Ok(fetched) => {
                let received = fetched.notes.len();
                let unread = state.feed.is_empty() || (first && state.position.get() <= 0.0);
                // A page that leaves no hole above the list is the relays
                // answering for it, as far back as the page reaches. One
                // that does starts the list over, if it is shown.
                let answered_back_to = state.feed.is_joined_by(&fetched).then_some(fetched.reaches_back_to).flatten();
                // What the store had to show came without the quoted notes
                // only the relays have: while nobody can have been
                // reading, it is shown with them.
                let mut people = if unread { state.feed.take_quotes_from(&fetched.notes) } else { Vec::new() };
                // Whoever else reposted a note that is listed for that
                // is named on its line, which is no taller for it.
                people.extend(state.feed.name_reposters(&fetched.notes));
                people.extend(state.pending.offer(&state.feed, fetched));
                state.feed.reach(answered_back_to);
                tracing::info!(
                    "list {id}: {received} note(s) from the relays for Newest, {} not shown yet",
                    state.pending.notes(mode).len()
                );
                // The relays answered: they may have older notes again, if
                // they had none before.
                state.end_reached = false;
                let looked_up = self.look_up_people(people);
                let shown = if asked_for || unread { self.show_new_notes(id) } else { Task::none() };
                Task::batch([looked_up, shown, self.look_back_if_nothing_to_show(id), self.fetch_older_if_wanted(id)])
            }
            Err(e) => {
                // A look in passing that came to nothing is not worth a
                // banner: the next one is a minute away.
                if asked_for || first {
                    tracing::error!("list {id} could not be fetched for Newest: {e:?}");
                    self.error_message = Some(fetch_error_text(e));
                } else {
                    tracing::warn!("list {id}: no new notes could be looked for: {e:?}");
                }
                self.fetch_older_if_wanted(id)
            }
        }
    }

    /// Ask the relays for the older page of the list `id` that was
    /// wanted while they had not answered for its newest, if one was.
    fn fetch_older_if_wanted(&mut self, id: u64) -> Task<cosmic::Action<Message>> {
        let wanted = self.feed_mut(id).is_some_and(|state| std::mem::take(&mut state.older_wanted));
        if wanted { self.fetch_feed(id, FeedPage::Older) } else { Task::none() }
    }

    /// How far down what its scroller holds the list `id` starts: under
    /// who they are, on a profile.
    fn list_top(&self, id: u64) -> f32 {
        self.pages
            .iter()
            .find_map(|page| match page {
                Page::Profile(profile) if profile.notes.id == id => Some(profile.notes_top.get()),
                _ => None,
            })
            .unwrap_or(0.0)
    }

    /// The row of the list `id` that is being read, to keep where it is
    /// when notes go in above it (see [`row_being_read`]).
    pub(crate) fn row_read_in(&self, id: u64) -> Option<Held<EventId>> {
        let state = if self.following.id == id {
            &self.following
        } else {
            self.pages.iter().find_map(|page| match page {
                Page::Profile(profile) if profile.notes.id == id => Some(&profile.notes),
                _ => None,
            })?
        };
        let sizes = RowSizes::new(self.config.note_text_size());
        let rows = state.feed.notes(self.config.feed_mode);
        let starts = state.heights.starts(
            rows,
            |note: &Note| note.id,
            |note, width| estimated_note_height(note, sizes, width, state.expanded.has(&note.id)),
        );
        let marked = state.marked.and_then(|marked| rows.iter().position(|note| note.id == marked));
        let (at, under_the_top) =
            row_being_read(&starts, marked, state.position.get(), self.list_top(id), self.popup_max_height())?;
        Some(Held { key: rows.get(at)?.id, under_the_top })
    }

    /// What a page looked further back for brought the list `id` is in
    /// it: look up the people its new notes are shown with and what was
    /// made of them, and go on as `further` says.
    fn after_older_page(&mut self, id: u64, taken: Taken, further: Further) -> Task<cosmic::Action<Message>> {
        let looked_up = [self.look_up_people(taken.people), self.look_up_engagement(taken.notes)];
        let further = match further {
            Further::Nothing => Task::none(),
            Further::Relays => self.fetch_feed(id, FeedPage::Older),
            Further::Store => self.look_further_back(id),
        };
        Task::batch(looked_up.into_iter().chain([further]))
    }

    /// Look further back for the list `id`: what the store has before
    /// its last note, which is there at once, and then the relays (see
    /// [`Self::handle_older_cached`]). With nothing more in the store,
    /// the relays at once.
    fn look_further_back(&mut self, id: u64) -> Task<cosmic::Action<Message>> {
        let (Some(service), Some(authors)) = (self.nostr.clone(), self.feed_authors(id)) else {
            return Task::none();
        };
        let Some(state) = self.feed_mut(id) else {
            return Task::none();
        };
        // One that is being read goes on to the relays when it is here.
        if state.reading_store {
            return Task::none();
        }
        let until = match state.feed.oldest() {
            Some(until) if !state.store_ended => until,
            _ => return self.fetch_feed(id, FeedPage::Older),
        };
        state.reading_store = true;
        let listing = state.listing;
        Task::perform(async move { service.cached_page(listing, &authors, Some(until), FEED_PAGE).await }, move |result| {
            cosmic::Action::App(Message::OlderCached { list: id, until, result })
        })
    }

    /// The store was read for the page of the list `id` before `until`
    /// (or could not be): what it has shows at once, and the relays are
    /// asked for what they have that it had not.
    pub fn handle_older_cached(
        &mut self,
        id: u64,
        until: u64,
        result: Result<FetchedPage, String>,
    ) -> Task<cosmic::Action<Message>> {
        let mode = self.config.feed_mode;
        let held = self.row_read_in(id);
        let Some(state) = self.feed_mut(id) else {
            return Task::none();
        };
        let page = result.unwrap_or_else(|e| {
            // As good as nothing there: the relays are asked.
            tracing::warn!("list {id} could not be read from the event store for Older: {e}");
            FetchedPage::default()
        });
        let received = page.notes.len();
        let Some((taken, further)) = state.take_store_page(until, page, mode, held) else {
            return Task::none();
        };
        tracing::info!(
            "list {id}: {received} note(s) from the event store for Older, {} new, {} to show",
            taken.added,
            taken.shown
        );
        self.after_older_page(id, taken, further)
    }

    /// The page of the list `id` before `until`, which is how far back
    /// the relays answered for it, arrived from them (or didn't).
    fn handle_older_fetched(
        &mut self,
        id: u64,
        until: Option<u64>,
        result: Result<FetchedPage, FetchError>,
    ) -> Task<cosmic::Action<Message>> {
        let mode = self.config.feed_mode;
        let held = self.row_read_in(id);
        let Some(state) = self.feed_mut(id) else {
            return Task::none();
        };
        match result {
            Ok(page) => {
                let received = page.notes.len();
                let Some((taken, further)) = state.take_relay_page(until, page, mode, held) else {
                    return Task::none();
                };
                tracing::info!(
                    "list {id}: {received} note(s) from the relays for Older, {} new, {} to show",
                    taken.added,
                    taken.shown
                );
                self.after_older_page(id, taken, further)
            }
            Err(e) => {
                state.loading_older = false;
                tracing::error!("list {id} could not be fetched for Older: {e:?}");
                self.error_message = Some(fetch_error_text(e));
                Task::none()
            }
        }
    }

    /// Whether the list `id` is what the popup shows, or would if it were
    /// open.
    fn list_on_show(&self, id: u64) -> bool {
        match self.view_state {
            ViewState::Feed => self.following.id == id,
            ViewState::Page => self.profile_on_top().is_some_and(|profile| profile.notes.id == id),
            _ => false,
        }
    }

    /// Show the notes that wait for the list `id`, which its reader asked
    /// for, and bring the list to its top, where they are.
    ///
    /// Notes that reach down to the list's newest go in above it. Notes
    /// that may not start the list over: it is then those, and what is
    /// older comes back as the list is scrolled to its end.
    pub fn show_new_notes(&mut self, id: u64) -> Task<cosmic::Action<Message>> {
        let Some(state) = self.feed_mut(id) else {
            return Task::none();
        };
        let (notes, detached) = state.pending.take();
        if notes.is_empty() {
            return Task::none();
        }
        if detached {
            state.feed = Feed::default();
            state.heights = RowHeights::default();
            state.end_reached = false;
            state.store_ended = false;
            state.barren_pages = 0;
            // The relays answer for the list that starts over as far
            // back as these go: they gave them, without a hole.
            state.feed.reach(notes.iter().map(Note::listed_at).min());
        }
        // Where it is read from when it next shows, if it isn't showing;
        // and the keyboard is at the first of them, not where it was.
        // No row is held where it was: its reader asked for the top.
        state.position.set(0.0);
        state.held.set(None);
        state.marked = None;
        let to_top = if self.list_on_show(id) { scroll_list_to(0.0) } else { Task::none() };
        Task::batch([self.merge_notes(id, notes), to_top, self.look_back_if_nothing_to_show(id)])
    }

    /// It is time to look for new notes for the feed. Whatever there is
    /// waits to be asked for.
    pub fn handle_check_for_new_notes(&mut self) -> Task<cosmic::Action<Message>> {
        // Not before the feed was filled once: that is under way, or has
        // nobody to fill it for.
        if !self.following.settled {
            return Task::none();
        }
        self.feed_checked_at = Some(Instant::now());
        // What is new for the account is looked for at the same time.
        Task::batch([self.fetch_feed(self.following.id, FeedPage::Newest), self.check_notifications()])
    }

    /// Look for new notes for the feed now, if that was not done just
    /// now: the popup opened, and whoever opened it is about to look.
    pub(crate) fn check_for_new_notes_if_stale(&mut self) -> Task<cosmic::Action<Message>> {
        match self.feed_checked_at {
            Some(checked) if checked.elapsed() < NEW_NOTES_FRESH => Task::none(),
            _ => self.handle_check_for_new_notes(),
        }
    }

    /// The list `id` was scrolled near its end, or asked to look further
    /// back: the page before its oldest note, however many pages before
    /// brought nothing to show.
    pub fn handle_load_older_notes(&mut self, id: u64) -> Task<cosmic::Action<Message>> {
        if let Some(state) = self.feed_mut(id) {
            state.barren_pages = 0;
        }
        self.look_further_back(id)
    }

    /// Look further back for the list `id` if it has notes and none of
    /// them to show: nothing is there to scroll to the end of, which is
    /// what otherwise asks for the next page.
    fn look_back_if_nothing_to_show(&mut self, id: u64) -> Task<cosmic::Action<Message>> {
        let mode = self.config.feed_mode;
        match self.feed_mut(id) {
            Some(state) if state.feed.notes(mode).is_empty() && !state.feed.is_empty() && !state.paused() => {
                self.look_further_back(id)
            }
            _ => Task::none(),
        }
    }

    /// Which notes the lists show was chosen, above one of them: `chosen`
    /// is that choice in the control. Kept, and shown from now on.
    pub fn handle_select_feed_mode(&mut self, chosen: segmented_button::Entity) -> Task<cosmic::Action<Message>> {
        let Some(mode) = self.feed_modes.data::<FeedMode>(chosen).copied() else {
            return Task::none();
        };
        self.feed_modes.activate(chosen);
        self.choose_feed_mode(mode)
    }

    /// Shift and an arrow to the side were pressed: the choice above the
    /// list goes to the one beside it, after it (the arrow to the right)
    /// or before, as a click on that one does. They go round: after the
    /// last is the first. Nothing where that choice is not on show: it
    /// is above the feed and above a profile's notes, and the keys are a
    /// menu's while one is open.
    pub fn handle_step_feed_mode(&mut self, after: bool) -> Task<cosmic::Action<Message>> {
        let offered = match self.view_state {
            ViewState::Feed => true,
            ViewState::Page => self.profile_on_top().is_some(),
            _ => false,
        };
        if !offered || !self.keys_are_the_lists() {
            return Task::none();
        }
        self.choose_feed_mode(self.config.feed_mode.beside(after))
    }

    /// Have every list show its notes as `mode` has it, and keep that.
    /// Nothing, if they do already.
    fn choose_feed_mode(&mut self, mode: FeedMode) -> Task<cosmic::Action<Message>> {
        let was = self.config.feed_mode;
        if mode == was {
            return Task::none();
        }
        self.config.feed_mode = mode;
        self.save_config("feed mode");
        self.show_feed_mode(was)
    }

    /// Show every list as [`crate::config::Config::feed_mode`] has it,
    /// which just changed from `was`: the control says so, and each list
    /// starts counting pages with nothing to show over again, looking
    /// back at once if it has nothing. The feed, if it is on show, is
    /// read from its top.
    ///
    /// Where the lists are now made of something else (articles, and no
    /// longer what people posted, or the other way about), each gives
    /// way to the list of that (see [`Self::show_other_lists`]).
    pub(crate) fn show_feed_mode(&mut self, was: FeedMode) -> Task<cosmic::Action<Message>> {
        let mode = self.config.feed_mode;
        if let Some(position) = FeedMode::ALL.iter().position(|offered| *offered == mode) {
            self.feed_modes.activate_position(position as u16);
        }
        if mode.listing() != was.listing() {
            return self.show_other_lists();
        }
        let mut lists = vec![self.following.id];
        lists.extend(self.profiles_mut().map(|profile| profile.notes.id));
        let mut tasks = Vec::new();
        for id in lists {
            if let Some(state) = self.feed_mut(id) {
                state.barren_pages = 0;
            }
            tasks.push(self.look_back_if_nothing_to_show(id));
        }
        if self.view_state == ViewState::Feed {
            tasks.push(self.read_from_the_top());
        }
        Task::batch(tasks)
    }

    /// Have every list be the one made of what the lists are now made
    /// of: the feed, and the notes of every open profile. The list that
    /// showed is kept aside, as it is, and the one kept aside the last
    /// time comes back as it was left: its notes, without the store or
    /// the relays being asked for them again, what waited, and for the
    /// feed how far it was read. The relays are asked what is new for
    /// it, which waits to be asked for as ever.
    ///
    /// The first time, there is none to come back: the list is a new
    /// one, filled from the store and then from the relays as any new
    /// list is, and the feed, if it is on show, is read from its top.
    ///
    /// A profile stays where it is scrolled to, as far as its list is
    /// long: what is over its notes is still there.
    fn show_other_lists(&mut self) -> Task<cosmic::Action<Message>> {
        let listing = self.config.feed_mode.listing();
        // Which lists show from here on, and whether each came back.
        let mut lists = Vec::new();
        if self.following.listing != listing {
            let fresh = self.new_feed();
            let came_back = FeedState::change_places(&mut self.following, &mut self.following_aside, fresh);
            lists.push((self.following.id, came_back));
        }
        let open = self.profiles_mut().filter(|profile| profile.notes.listing != listing).count();
        let fresh: Vec<FeedState> = (0..open).map(|_| self.new_feed()).collect();
        for (profile, list) in self.profiles_mut().filter(|profile| profile.notes.listing != listing).zip(fresh) {
            let place = profile.notes.position.get();
            let came_back = FeedState::change_places(&mut profile.notes, &mut profile.notes_aside, list);
            profile.notes.position.set(place);
            lists.push((profile.notes.id, came_back));
        }
        let feed_came_back = lists.iter().any(|(id, came_back)| *id == self.following.id && *came_back);
        let mut tasks = Vec::new();
        for (id, came_back) in lists {
            if !came_back {
                tasks.push(self.load_feed(id));
                continue;
            }
            // It may be read another way than when it was put aside,
            // with or without the replies.
            if let Some(state) = self.feed_mut(id) {
                state.barren_pages = 0;
            }
            tasks.push(self.fetch_feed(id, FeedPage::Newest));
            tasks.push(self.look_back_if_nothing_to_show(id));
        }
        if self.view_state == ViewState::Feed {
            tasks.push(if feed_came_back { self.restore_feed_position() } else { self.read_from_the_top() });
        }
        Task::batch(tasks)
    }

    /// Refresh was pressed: the newest notes of the feed, shown as soon as
    /// they are here, with whatever waited already. While who is followed
    /// isn't known, that is asked first.
    ///
    /// Who is followed is asked again as well: the applet runs for days,
    /// and the account's contact list may have been changed from another
    /// client meanwhile. If it follows others than it did, the feed
    /// starts over with them, as when it is changed from here (see
    /// [`Self::set_follows`]).
    pub fn handle_refresh_feed(&mut self) -> Task<cosmic::Action<Message>> {
        if self.follows.is_none() {
            return self.load_contacts();
        }
        // A new look: what nobody answered for is asked for again.
        self.look_again_for_what_nobody_answered_for();
        self.following.show_when_fetched = true;
        self.feed_checked_at = Some(Instant::now());
        // One may be on its way already, asked for in passing: it will do.
        Task::batch([self.fetch_feed(self.following.id, FeedPage::Newest), self.ask_for_contacts()])
    }

    /// Scroll the feed to where it was left: the scroller has the place of
    /// whatever list it showed last.
    pub(crate) fn restore_feed_position(&self) -> Task<cosmic::Action<Message>> {
        scroll_list_to(self.following.position.get())
    }

    /// Add `notes` to the list `id`, if it is still there, and look up the
    /// people they are shown with (authors, and those mentioned) and what
    /// was made of them.
    pub(crate) fn merge_notes(&mut self, id: u64, notes: Vec<Note>) -> Task<cosmic::Action<Message>> {
        let Some(state) = self.feed_mut(id) else {
            return Task::none();
        };
        let ids: Vec<EventId> = notes.iter().map(|note| note.id).collect();
        let people = state.feed.merge(notes);
        Task::batch([self.look_up_people(people), self.look_up_engagement(ids)])
    }

    /// Look up the profiles of those of `people` who were not asked about
    /// yet: first in the event store, which answers at once.
    pub(crate) fn look_up_people(&mut self, people: Vec<PublicKey>) -> Task<cosmic::Action<Message>> {
        // Without the store nobody is asked about, and nobody counts as
        // asked about either.
        let Some(service) = self.nostr.clone() else {
            return Task::none();
        };
        let people: Vec<PublicKey> = people.into_iter().filter(|person| self.profiles_requested.insert(*person)).collect();
        if people.is_empty() {
            return Task::none();
        }
        Task::perform(
            async move {
                let found = service.cached_profiles(people.clone()).await;
                (people, found)
            },
            |(requested, found)| cosmic::Action::App(Message::ProfilesCached { requested, found }),
        )
    }

    /// Profiles were read from the event store. Ask the relays for the
    /// authors it didn't know.
    pub fn handle_profiles_cached(
        &mut self,
        requested: Vec<PublicKey>,
        found: Vec<(PublicKey, Profile)>,
    ) -> Task<cosmic::Action<Message>> {
        let checked = self.keep_profiles(found);
        let missing: Vec<PublicKey> = requested.into_iter().filter(|author| !self.profiles.contains_key(author)).collect();
        let Some(service) = self.nostr.clone() else {
            return checked;
        };
        if missing.is_empty() {
            return checked;
        }
        Task::batch([checked, fetch_profiles(service, missing)])
    }

    /// Profiles arrived, as they stand now.
    pub fn handle_profiles_fetched(&mut self, found: Vec<(PublicKey, Profile)>) -> Task<cosmic::Action<Message>> {
        tracing::debug!("profiles: {} arrived", found.len());
        self.keep_profiles(found)
    }

    /// Keep `found` as what is known of those people. Those of them whose
    /// profile is open may have a name to check that they hadn't before.
    fn keep_profiles(&mut self, found: Vec<(PublicKey, Profile)>) -> Task<cosmic::Action<Message>> {
        let people: Vec<PublicKey> = found.iter().map(|(person, _)| *person).collect();
        self.profiles.extend(found);
        // And something about themselves that they hadn't said before.
        let said: Vec<_> = people.iter().map(|person| self.read_about(*person)).collect();
        // Those of them a search found show by the first line of that,
        // and whoever it names is to be known, to be named there.
        let named = self.look_up_people(self.named_by_those_found(&people));
        Task::batch(people.into_iter().map(|person| self.check_nip05(person)).chain(said).chain([named]))
    }

    // =========================================================================
    // Who the account follows
    // =========================================================================

    /// Forget who is followed and the feed made of their notes: the account
    /// changed. Anything still on its way for the old one is dropped.
    pub(crate) fn reset_following(&mut self) {
        self.follows = None;
        self.trust = Trust::default();
        self.following = self.new_feed();
        self.following_aside = None;
    }

    /// Find out about the account: who it follows, which fills the feed,
    /// what it says of itself, which is its picture above the feed, and,
    /// if the popup is open, what it has bookmarked. Does nothing until
    /// both the account and the store are there; it is called when either
    /// arrives.
    pub(crate) fn load_account(&mut self) -> Task<cosmic::Action<Message>> {
        let Some(account) = self.account.as_ref().map(|account| account.public_key) else {
            return Task::none();
        };
        Task::batch([
            self.use_account_relays(),
            self.load_contacts(),
            self.look_up_people(vec![account]),
            self.load_bookmarks(),
            self.load_relay_lists(&ALWAYS_READ),
            self.load_trust_provider(),
            self.load_drafts(),
            self.load_notifications(),
        ])
    }

    /// Have the relays the account's relay list says it writes to join
    /// its own: where its lists are, and where what it writes goes. Nothing
    /// waits for it: until they have joined, the relays the config names
    /// are the account's own.
    fn use_account_relays(&self) -> Task<cosmic::Action<Message>> {
        let (Some(service), Some(account)) = (self.nostr.clone(), self.account.as_ref().map(|account| account.public_key)) else {
            return Task::none();
        };
        Task::future(async move {
            service.use_relays_of(Some(account)).await;
        })
        .discard()
    }

    /// Find out who the account follows: from the store now, from the relays
    /// after.
    fn load_contacts(&mut self) -> Task<cosmic::Action<Message>> {
        let (Some(service), Some(account)) = (self.nostr.clone(), self.account.as_ref().map(|account| account.public_key)) else {
            return Task::none();
        };
        let feed = self.following.id;
        Task::perform(async move { service.cached_contacts(account).await }, move |follows| {
            cosmic::Action::App(Message::ContactsLoaded { feed, source: Source::Store, result: Ok(follows) })
        })
    }

    /// Ask the relays who the account follows, for the feed as it is now:
    /// the newest contact list any of them has, or the store.
    fn ask_for_contacts(&self) -> Task<cosmic::Action<Message>> {
        let (Some(service), Some(account)) = (self.nostr.clone(), self.account.as_ref().map(|account| account.public_key)) else {
            return Task::none();
        };
        let feed = self.following.id;
        Task::perform(async move { service.fetch_contacts(account).await }, move |result| {
            cosmic::Action::App(Message::ContactsLoaded { feed, source: Source::Relays, result })
        })
    }

    /// The account's contact list was read from the store, or came back
    /// from the relays, asked for the feed `feed`: if that is not the feed
    /// any more, neither is the answer.
    pub fn handle_contacts_loaded(
        &mut self,
        feed: u64,
        source: Source,
        result: Result<Option<Vec<PublicKey>>, FetchError>,
    ) -> Task<cosmic::Action<Message>> {
        if feed != self.following.id {
            return Task::none();
        }
        match (source, result) {
            // What the store knows shows at once; the relays are asked
            // whether there is a newer list either way.
            (Source::Store, result) => {
                let shown = match result {
                    Ok(Some(follows)) => self.set_follows(follows),
                    _ => Task::none(),
                };
                Task::batch([shown, self.ask_for_contacts()])
            }
            (Source::Relays, Ok(Some(follows))) => self.set_follows(follows),
            // No list anywhere: the account follows nobody.
            (Source::Relays, Ok(None)) => match self.follows {
                None => self.set_follows(Vec::new()),
                Some(_) => Task::none(),
            },
            (Source::Relays, Err(e)) => {
                tracing::error!("the contact list could not be fetched: {e:?}");
                // With a list from the store there is still a feed to show.
                if self.follows.is_none() {
                    self.error_message = Some(fetch_error_text(e));
                }
                Task::none()
            }
        }
    }

    /// A relay answered something it was asked. If what the banner over
    /// the popup says went wrong is that no relay could be reached, that
    /// is no longer so, and the banner is taken down: nobody has to
    /// dismiss news of a network that is back. Anything else it says
    /// stays until it is dismissed.
    pub(crate) fn relays_answered(&mut self) {
        if self.error_message.as_deref().is_some_and(says_no_relay) {
            tracing::info!("a relay answered: what said none could be reached is taken down");
            self.error_message = None;
        }
    }

    /// The account follows `follows`. If that is news, the feed starts over
    /// with them.
    pub(crate) fn set_follows(&mut self, follows: Vec<PublicKey>) -> Task<cosmic::Action<Message>> {
        if self.follows.as_ref() == Some(&follows) {
            return Task::none();
        }
        tracing::info!("following {} account(s)", follows.len());
        // The one kept aside was of the notes of those followed before.
        self.following = self.new_feed();
        self.following_aside = None;
        self.follows = Some(follows);
        // Who is followed is in the account's network, whoever else is.
        Task::batch([self.load_feed(self.following.id), self.judge_notifications()])
    }
}

/// What is said when no relay could be reached, in the user's language.
pub(crate) fn no_relay_text() -> String {
    fl!("error-no-relay")
}

/// Whether `said`, what the banner over the popup says went wrong, is
/// that no relay could be reached: by itself, or as why something else
/// could not be done.
fn says_no_relay(said: &str) -> bool {
    said.contains(&no_relay_text())
}

/// Why a request to the relays failed, in the user's language.
pub(crate) fn fetch_error_text(error: FetchError) -> String {
    match error {
        FetchError::NoRelayReachable => no_relay_text(),
        FetchError::Failed(error) => fl!("error-feed", error = error),
        FetchError::Incomplete => fl!("error-feed", error = fl!("error-relays-incomplete")),
    }
}

#[cfg(test)]
mod tests {
    use super::{Further, row_being_read, went_further_back};
    use crate::nostr::content;
    use crate::nostr::feed::{FeedMode, FetchedPage};
    use crate::nostr::models::{Note, ReplyTo};
    use crate::state::{BARREN_PAGES_MAX, FeedState};
    use crate::views::components::Held;
    use nostr_sdk::prelude::{EventId, Keys, Kind};

    fn id(byte: u8) -> EventId {
        EventId::from_byte_array([byte; 32])
    }

    /// The notes `ids`, each written at ten times its id.
    fn notes(ids: impl IntoIterator<Item = u8>) -> Vec<Note> {
        let author = Keys::generate().public_key();
        ids.into_iter()
            .map(|byte| Note {
                id: id(byte),
                kind: Kind::TextNote,
                author,
                created_at: u64::from(byte) * 10,
                content: content::parse(&format!("note {byte}"), 100),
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
            })
            .collect()
    }

    /// The same, as answers to something.
    fn answers(ids: impl IntoIterator<Item = u8>) -> Vec<Note> {
        let to = Some(ReplyTo { root: id(200), parent: id(200) });
        notes(ids).into_iter().map(|note| Note { reply_to: to.clone(), ..note }).collect()
    }

    fn shown(state: &FeedState) -> Vec<u8> {
        state.feed.notes(FeedMode::Notes).iter().map(|note| note.id.as_bytes()[0]).collect()
    }

    /// A list the relays gave the notes `ids` for, and answered for the
    /// newest of: one that is its reader's.
    fn list_of(ids: impl IntoIterator<Item = u8>) -> FeedState {
        let mut state = FeedState::new(1);
        let page = FetchedPage::of(notes(ids), true);
        state.feed.reach(page.reaches_back_to);
        state.feed.merge(page.notes);
        state.settled = true;
        state
    }

    const MODE: FeedMode = FeedMode::Notes;

    #[test]
    fn the_row_being_read_is_the_marked_one_in_view_or_the_one_at_the_top() {
        // Rows 100 tall, in a view of 300.
        let starts = [0.0, 100.0, 200.0, 300.0, 400.0, 500.0];
        // At the top, nothing marked: the first row, where it is.
        assert_eq!(row_being_read(&starts, None, 0.0, 0.0, 300.0), Some((0, 0.0)));
        // Scrolled to 250: the third row is at the top, 50 of it gone by.
        assert_eq!(row_being_read(&starts, None, 250.0, 0.0, 300.0), Some((2, -50.0)));
        // A marked row in view is the one, wherever in view it is: all of
        // it, its end only, or its start only.
        assert_eq!(row_being_read(&starts, Some(4), 250.0, 0.0, 300.0), Some((4, 150.0)));
        assert_eq!(row_being_read(&starts, Some(2), 250.0, 0.0, 300.0), Some((2, -50.0)));
        assert_eq!(row_being_read(&starts, Some(5), 250.0, 0.0, 300.0), Some((5, 250.0)));
        // One that is not in view is not: gone by, or not come to yet.
        assert_eq!(row_being_read(&starts, Some(1), 250.0, 0.0, 300.0), Some((2, -50.0)));
        assert_eq!(row_being_read(&starts, Some(5), 150.0, 0.0, 300.0), Some((1, -50.0)));
        // Under something 80 tall, as on a profile: with that in view the
        // first row is the one, as far down as it starts.
        assert_eq!(row_being_read(&starts, None, 30.0, 80.0, 300.0), Some((0, 50.0)));
        assert_eq!(row_being_read(&starts, None, 200.0, 80.0, 300.0), Some((1, -20.0)));
        // A list with no rows has none.
        assert_eq!(row_being_read(&[], None, 0.0, 0.0, 300.0), None);
    }

    #[test]
    fn what_the_store_has_shows_at_once_and_the_relays_are_asked_for_the_rest() {
        // The relays gave 9, 8 and 7, and answer for the list that far.
        let mut state = list_of([9, 8, 7]);
        assert_eq!((state.feed.vouched(), state.feed.oldest()), (Some(70), Some(70)));

        // Scrolled near its end, the store is read first: it has 6 and 4,
        // which show at once. The relays do not answer for them yet, and
        // are asked from where they do.
        let page = FetchedPage::of(notes([6, 4]), true);
        let (taken, further) = state.take_store_page(70, page, MODE, None).unwrap();
        assert_eq!((taken.added, taken.shown, further), (2, 2, Further::Relays));
        assert_eq!(shown(&state), [9, 8, 7, 6, 4]);
        assert!(state.feed.has_unvouched());
        assert_eq!(state.ask_relays_from(|_| None), Some(70));
        assert!(state.loading_older);
        // Not twice at once.
        assert_eq!(state.ask_relays_from(|_| None), None);

        // They have 6 and 5: the one the store had not goes in where it
        // belongs, above the row being read, which is held where it is.
        // The list still goes further back than they answer for: they
        // are asked again, at once.
        let reading = Held { key: id(4), under_the_top: 120.0 };
        let page = FetchedPage::of(notes([7, 6, 5]), true);
        let (taken, further) = state.take_relay_page(Some(70), page, MODE, Some(reading)).unwrap();
        assert_eq!((taken.added, taken.shown, taken.notes.as_slice(), further), (1, 1, &[id(5)][..], Further::Relays));
        assert_eq!(shown(&state), [9, 8, 7, 6, 5, 4]);
        assert_eq!(state.held.get(), Some(reading));
        assert_eq!(state.feed.vouched(), Some(50));
        assert_eq!(state.ask_relays_from(|_| None), Some(50));

        // Their next page reaches the list's end and brings one more: now
        // they answer for all of it, there is something new to read, and
        // nothing is asked until the end is near again. The row that is
        // held stays the one, whatever is read by now: it was not put
        // back yet. Nothing went in above it this time.
        let later = Held { key: id(9), under_the_top: 0.0 };
        let page = FetchedPage::of(notes([5, 4, 3]), true);
        let (taken, further) = state.take_relay_page(Some(50), page, MODE, Some(later)).unwrap();
        assert_eq!((taken.added, further), (1, Further::Nothing));
        assert_eq!(shown(&state), [9, 8, 7, 6, 5, 4, 3]);
        assert_eq!(state.held.get(), Some(reading));
        assert!(!state.feed.has_unvouched());
        // The store may have more: it is read before the relays are asked.
        assert_eq!(state.ask_relays_from(|_| None), None);
        assert!(!state.loading_older);
    }

    #[test]
    fn nothing_is_held_when_nothing_goes_in_above_what_is_read() {
        let mut state = list_of([9, 8, 7]);
        let reading = Held { key: id(8), under_the_top: 0.0 };
        // Under it, or already there.
        let (taken, _) = state.take_store_page(70, FetchedPage::of(notes([7, 6]), true), MODE, Some(reading)).unwrap();
        assert_eq!(taken.added, 1);
        assert_eq!(state.held.get(), None);
        // Above it, but an answer, which a list read without them does
        // not show: no row moved.
        state.loading_older = true;
        let page = FetchedPage { reaches_back_to: Some(60), ..FetchedPage::of(answers([85]), true) };
        let (taken, _) = state.take_relay_page(Some(70), page, MODE, Some(reading)).unwrap();
        assert_eq!((taken.added, taken.shown), (1, 0));
        assert_eq!(state.held.get(), None);
    }

    #[test]
    fn with_nothing_in_the_store_the_relays_are_asked_as_they_always_were() {
        let mut state = list_of([9, 8, 7]);
        // Vouched for to its end, and the store not read yet: it is first.
        assert_eq!(state.ask_relays_from(|_| None), None);
        let (taken, further) = state.take_store_page(70, FetchedPage::default(), MODE, None).unwrap();
        assert_eq!((taken.added, further), (0, Further::Relays));
        assert!(state.store_ended);
        assert_eq!(state.ask_relays_from(|_| None), Some(70));

        // A page with something to show: nothing more until the end is near.
        let (_, further) = state.take_relay_page(Some(70), FetchedPage::of(notes([7, 6, 5]), true), MODE, None).unwrap();
        assert_eq!(further, Further::Nothing);
        assert_eq!(state.ask_relays_from(|_| None), Some(50));

        // Pages of answers only, to a list read without them: it looks
        // on by itself, the store first, for a while and no longer.
        let barren = |ids: [u8; 2]| FetchedPage::of(answers(ids), true);
        let (_, further) = state.take_relay_page(Some(50), barren([4, 3]), MODE, None).unwrap();
        assert_eq!((further, state.barren_pages), (Further::Store, 1));
        assert_eq!(state.ask_relays_from(|_| None), Some(30));
        let (_, further) = state.take_relay_page(Some(30), barren([2, 1]), MODE, None).unwrap();
        assert_eq!((further, state.barren_pages), (Further::Store, 2));
        // And pages of nothing but reposts of what is there, each a
        // second further back.
        for from in (6..=9).rev() {
            assert_eq!(state.ask_relays_from(|_| None), Some(from + 1));
            let page = FetchedPage { reaches_back_to: Some(from), ..FetchedPage::default() };
            let (_, further) = state.take_relay_page(Some(from + 1), page, MODE, None).unwrap();
            assert_eq!(further == Further::Nothing, state.barren_pages >= BARREN_PAGES_MAX, "from {from}");
        }
        assert!(state.paused());

        // A page that brings nothing and gets no further back is the end.
        assert_eq!(state.ask_relays_from(|_| None), Some(6));
        let (_, further) = state.take_relay_page(Some(6), FetchedPage::default(), MODE, None).unwrap();
        assert_eq!(further, Further::Nothing);
        assert!(state.end_reached && state.ended() && !state.paused());
        assert_eq!(state.ask_relays_from(|_| None), None);
    }

    #[test]
    fn the_relays_are_not_asked_for_what_the_store_is_known_to_have_all_of() {
        // The store is known to have all there was from 70 back to 40.
        let covered = |at: u64| (40..=70).contains(&at).then_some(40);
        let mut state = list_of([9, 8, 7]);

        // It gives 6 and 5: the relays answered for those before, and
        // are not asked.
        let (_, further) = state.take_store_page(70, FetchedPage::of(notes([6, 5]), true), MODE, None).unwrap();
        assert_eq!(further, Further::Relays);
        assert_eq!(state.ask_relays_from(covered), None);
        assert_eq!((state.feed.vouched(), state.loading_older), (Some(50), false));
        assert!(!state.feed.has_unvouched());

        // Its next page goes past where that ends: the relays are asked
        // from there, and not from where the list was answered for.
        let (_, further) = state.take_store_page(50, FetchedPage::of(notes([4, 2]), true), MODE, None).unwrap();
        assert_eq!(further, Further::Relays);
        assert_eq!(state.ask_relays_from(covered), Some(40));

        // With nothing more in the store, what it is known to have all
        // of is skipped whole: the relays are asked from where it ends.
        let mut state = list_of([9, 8, 7]);
        state.take_store_page(70, FetchedPage::default(), MODE, None).unwrap();
        assert_eq!(state.ask_relays_from(covered), Some(40));
    }

    #[test]
    fn a_page_for_a_list_that_started_over_is_dropped() {
        // Asked for the list of 5, 4 and 3, which has started over since
        // with 9 and 8: neither page belongs under those.
        let mut state = list_of([9, 8]);
        (state.reading_store, state.loading_older) = (true, true);
        assert_eq!(state.take_store_page(30, FetchedPage::of(notes([2]), true), MODE, None), None);
        assert_eq!(state.take_relay_page(Some(30), FetchedPage::of(notes([2]), true), MODE, None), None);
        assert!(!state.reading_store && !state.loading_older, "and another may be asked for");
        assert_eq!(shown(&state), [9, 8]);
        // One asked from where the list ends, or from further up, has
        // only what belongs.
        assert!(state.take_relay_page(Some(90), FetchedPage::of(notes([8, 7]), true), MODE, None).is_some());
        assert_eq!(shown(&state), [9, 8, 7]);
    }

    #[test]
    fn an_older_page_waits_for_the_relays_to_answer_for_the_newest() {
        // What the store had, on show before the relays answered: asking
        // them for what is before it would be asking for the same twice.
        let mut state = FeedState::new(1);
        state.feed.merge(notes([9, 8, 7]));
        assert_eq!(state.ask_relays_from(|_| None), None);
        assert!(state.older_wanted && !state.loading_older);
        // They answered, with a page that left a hole and waits: all of
        // what shows is still to be asked about, from its newest down.
        state.settled = true;
        assert_eq!(state.ask_relays_from(|_| None), Some(90));
    }

    #[test]
    fn when_the_relays_have_no_more_the_store_is_read_to_its_end() {
        let mut state = list_of([9, 8, 7]);
        state.take_store_page(70, FetchedPage::of(notes([6]), true), MODE, None).unwrap();
        assert_eq!(state.ask_relays_from(|_| None), Some(70));
        // The relays have nothing before 70: that is their end, and not
        // yet the list's, which the store may have more of.
        let (_, further) = state.take_relay_page(Some(70), FetchedPage::default(), MODE, None).unwrap();
        assert_eq!(further, Further::Store);
        assert!(state.end_reached && !state.ended());
        let (_, further) = state.take_store_page(60, FetchedPage::default(), MODE, None).unwrap();
        assert_eq!(further, Further::Relays);
        assert_eq!(state.ask_relays_from(|_| None), None);
        assert!(state.ended());
    }

    #[test]
    fn what_says_no_relay_could_be_reached_is_told_from_what_says_anything_else() {
        use super::{fetch_error_text, no_relay_text, says_no_relay};
        use crate::fl;
        use crate::nostr::client::{FetchError, PublishError};

        // By itself, as a list of notes or a thread says it; and as why
        // something else could not be done, as the relays page says it.
        assert!(says_no_relay(&fetch_error_text(FetchError::NoRelayReachable)));
        assert!(says_no_relay(&crate::handlers::compose::publish_error_text(PublishError::NoRelayReachable)));
        assert!(says_no_relay(&fl!("relays-not-read", error = no_relay_text())));
        // What else went wrong is not that, and stays to be dismissed.
        assert!(!says_no_relay(&fetch_error_text(FetchError::Failed("timeout".to_string()))));
        assert!(!says_no_relay(&fetch_error_text(FetchError::Incomplete)));
        assert!(!says_no_relay("the link could not be opened"));
    }

    #[test]
    fn a_page_that_brought_nothing_is_the_end_only_if_it_got_no_further_back() {
        // Asked from 500, it reaches 320: whatever it brought, there may
        // be more before that.
        assert!(went_further_back(Some(320), Some(500)));
        // It reaches no further than where it was asked from, or nothing
        // came at all: asking again would bring the same.
        assert!(!went_further_back(Some(500), Some(500)));
        assert!(!went_further_back(None, Some(500)));
        assert!(!went_further_back(Some(320), None));
    }
}
