// SPDX-License-Identifier: MIT

//! Searching for people and notes, and opening what is typed by its
//! address.
//!
//! A search page is a page like a thread or a profile: what was typed and
//! what was found stay with it while the popup is closed, and while a
//! thread or a profile opened from it is on show, and are gone when it
//! is left. Nothing of a search is written anywhere: there are no recent
//! searches, and the words are not logged.
//!
//! The relays asked are the account's search relays, as its lists have
//! them (see [`crate::handlers::relays`]): there are no others, and with
//! none set the page says where to set them. People and notes are
//! searched for at once, and the page shows one or the other.
//!
//! What is typed that names a person or a note by its address is opened
//! rather than searched for, and no relay is told. A secret key typed
//! here is cleared, and goes nowhere.

use std::collections::HashSet;

use cosmic::prelude::*;
use nostr_sdk::prelude::{EventId, PublicKey, RelayUrl};

use crate::fl;
use crate::handlers::feed::fetch_error_text;
use crate::handlers::navigation::scroll_list_to;
use crate::messages::Message;
use crate::nostr::client::FetchError;
use crate::nostr::mentions;
use crate::nostr::models::Note;
use crate::nostr::nip05;
use crate::nostr::relay_info::{self, RelayInfo};
use crate::nostr::relay_lists::{Kept, Section};
use crate::nostr::search::{self, Found, SearchFor, Typed};
use crate::state::{AppModel, Page, RelayOlder, SearchPage, SearchProgress};
use crate::views::components::RowHeights;
use crate::views::search::search_input_id;

/// Those of `page`, a page of a relay's notes, that `known`, the notes
/// on show, have not: what goes under them, in the order it came.
fn older_than_known(known: &[Note], page: Vec<Note>) -> Vec<Note> {
    let known: HashSet<EventId> = known.iter().map(|note| note.id).collect();
    let mut seen = HashSet::new();
    page.into_iter().filter(|note| !known.contains(&note.id) && seen.insert(note.id)).collect()
}

impl AppModel {
    /// Those the people of `arrived` name by key in the first line of
    /// what they say about themselves, if a search found them: that line
    /// is what shows of them among the people found, with whoever it
    /// names by name (see [`crate::views::search`]). Not of anybody
    /// else: those named are not asked about what they say in turn.
    pub(crate) fn named_by_those_found(&self, arrived: &[PublicKey]) -> Vec<PublicKey> {
        let found =
            |person: &PublicKey| self.pages.iter().any(|page| matches!(page, Page::Search(page) if page.people.contains(person)));
        arrived
            .iter()
            .filter(|person| found(person))
            .filter_map(|person| self.profiles.get(person)?.about.as_deref()?.lines().next())
            .flat_map(mentions::people_in)
            .collect()
    }

    /// The search page `id`, if that page is still open.
    fn search_page_mut(&mut self, id: u64) -> Option<&mut SearchPage> {
        self.pages.iter_mut().find_map(|page| match page {
            Page::Search(page) if page.id == id => Some(page.as_mut()),
            _ => None,
        })
    }

    /// The account's search relays, as its lists were last read. `None`
    /// until they were.
    pub(crate) fn search_relays(&self) -> Option<Vec<RelayUrl>> {
        let lists = self.relays.lists.as_ref()?;
        let search = lists.of(Section::Search);
        // Not before the private part was looked at: most keep them there.
        (*search.kept() != Kept::Unread).then(|| search.relays())
    }

    /// Show a page to search on, over whatever is on show now, with the
    /// place to type in ready to be typed in. The account's lists are
    /// asked for, its search relays read in full, unless they were
    /// already: they say which relays search.
    pub fn handle_open_search(&mut self) -> Task<cosmic::Action<Message>> {
        self.menu_open = false;
        if self.account.is_none() {
            return Task::none();
        }
        self.feeds_made += 1;
        let opened = self.open_page(Page::Search(Box::new(SearchPage::new(self.feeds_made))));
        let lists = self.load_relay_lists(&[Section::Search]);
        Task::batch([opened, lists, cosmic::widget::text_input::focus(search_input_id())])
    }

    /// What is typed on the search page `id` changed.
    pub fn handle_search_typed(&mut self, id: u64, typed: String) {
        if let Some(page) = self.search_page_mut(id) {
            page.typed = typed;
        }
    }

    /// Search for what is typed on the search page `id`; or, if that is
    /// the address of a person, a note or an article, open it.
    pub fn handle_search(&mut self, id: u64) -> Task<cosmic::Action<Message>> {
        let Some(page) = self.search_page_mut(id) else {
            return Task::none();
        };
        match search::typed(&page.typed) {
            Typed::Nothing => Task::none(),
            Typed::Secret => {
                // Not left on the screen either.
                page.typed.clear();
                self.error_message = Some(fl!("search-secret"));
                Task::none()
            }
            Typed::Person(person) => self.handle_open_profile(person),
            Typed::Note(note, whereabouts) => self.handle_open_thread(note, whereabouts),
            Typed::Article(article) => self.handle_open_article(article),
            Typed::Site(site) => self.handle_open_site_at(&site),
            Typed::Name(name) => {
                page.naming = Some(name.clone());
                let http = self.http.clone();
                Task::perform(
                    async move {
                        let person = nip05::resolve(&http, &name).await;
                        (name, person)
                    },
                    move |(name, person)| cosmic::Action::App(Message::SearchNamed { page: id, name, person }),
                )
            }
            Typed::Relay(relay) => self.show_relay(id, relay),
            Typed::Words(words) => self.search_for(id, words),
        }
    }

    /// A `nostr:` link was opened somewhere on the desktop, and the
    /// desktop ran this program with it (see [`crate::button`]): the
    /// popup opens, if it is not open, on what `address` names, as it
    /// would if the address were typed where things are searched for. A
    /// link to what is nothing shown here opens nothing; and with nobody
    /// signed in, the popup opens on signing in.
    pub fn handle_open_address(&mut self, address: &str) -> Task<cosmic::Action<Message>> {
        let Some(named) = search::addressed(address) else {
            tracing::warn!("a link opened outside names nothing that is shown here: left alone");
            return Task::none();
        };
        let opened = match self.popup {
            Some(_) => Task::none(),
            None => {
                // Asked for from outside: whatever closed it a moment
                // ago is not this.
                self.popup_unfocused_at = None;
                self.handle_toggle_popup()
            }
        };
        if self.account.is_none() {
            return opened;
        }
        let shown = match named {
            Typed::Person(person) => self.handle_open_profile(person),
            Typed::Note(note, whereabouts) => self.handle_open_thread(note, whereabouts),
            Typed::Article(article) => self.handle_open_article(article),
            Typed::Site(site) => self.handle_open_site_at(&site),
            Typed::Nothing | Typed::Words(_) | Typed::Name(_) | Typed::Relay(_) | Typed::Secret => Task::none(),
        };
        Task::batch([opened, shown])
    }

    /// The domain of `name`, typed on the search page `id`, said whose it
    /// is: their profile opens. Or it didn't, and that is said.
    pub fn handle_search_named(&mut self, id: u64, name: &str, person: Option<PublicKey>) -> Task<cosmic::Action<Message>> {
        let Some(page) = self.search_page_mut(id).filter(|page| page.naming.as_deref() == Some(name)) else {
            return Task::none();
        };
        page.naming = None;
        match person {
            Some(person) => self.handle_open_profile(person),
            None => {
                self.error_message = Some(fl!("search-no-such-name", name = name));
                Task::none()
            }
        }
    }

    /// Start the search page `id` over for another search: what the last
    /// one found goes, and the answers that come are to this one. Returns
    /// which search this is.
    fn start_search(page: &mut SearchPage) -> u64 {
        page.serial += 1;
        page.words = None;
        page.relay = None;
        page.relay_info = None;
        page.relay_older = RelayOlder::default();
        page.naming = None;
        page.followed_by = None;
        page.people.clear();
        page.people_heights = RowHeights::default();
        page.notes.clear();
        page.heights = RowHeights::default();
        page.people_position.set(0.0);
        page.notes_position.set(0.0);
        page.marked = None;
        page.people_progress = SearchProgress::Idle;
        page.notes_progress = SearchProgress::Idle;
        page.serial
    }

    /// Show what `relay`, whose address was typed on the search page `id`,
    /// has: the notes it got last, and what it says of itself.
    fn show_relay(&mut self, id: u64, relay: RelayUrl) -> Task<cosmic::Action<Message>> {
        let (Some(service), http) = (self.nostr.clone(), self.http.clone()) else {
            return Task::none();
        };
        let Some(page) = self.search_page_mut(id) else {
            return Task::none();
        };
        let serial = Self::start_search(page);
        page.relay = Some(relay.clone());
        page.what = SearchFor::Notes;
        page.notes_progress = SearchProgress::Searching;

        let notes = {
            let relay = relay.clone();
            Task::perform(async move { service.relay_notes(&relay, None).await.map(Found::Notes) }, move |result| {
                cosmic::Action::App(Message::SearchFound { page: id, serial, what: SearchFor::Notes, result })
            })
        };
        let info = Task::perform(async move { relay_info::fetch(&http, &relay).await }, move |info| {
            cosmic::Action::App(Message::RelayInfoLoaded { page: id, serial, info })
        });
        Task::batch([notes, info, scroll_list_to(0.0)])
    }

    /// How many `person` follows was pressed, on their profile: show who
    /// they are on a page of their own, a search page that has them for
    /// the people it found, in their list's order. Each is looked up, for
    /// their name and picture; and what is typed there next is searched
    /// for as on any search page.
    pub fn handle_open_following(&mut self, person: PublicKey) -> Task<cosmic::Action<Message>> {
        if self.account.is_none() || self.search_on_top().is_some_and(|page| page.followed_by == Some(person)) {
            return Task::none();
        }
        let Some(people) = self.followed_by(person).filter(|people| !people.is_empty()).cloned() else {
            return Task::none();
        };
        self.feeds_made += 1;
        let mut page = SearchPage::new(self.feeds_made);
        page.followed_by = Some(person);
        page.what = SearchFor::People;
        page.people_progress = SearchProgress::Found;
        page.people.clone_from(&people);
        let opened = self.open_page(Page::Search(Box::new(page)));
        let lists = self.load_relay_lists(&[Section::Search]);
        Task::batch([opened, lists, self.look_up_people(people)])
    }

    /// The count of the relays the note `note` was seen on was pressed:
    /// show which they are under it, or put that away if it is showing.
    /// Any other menu over the list is put away.
    pub fn handle_toggle_seen_on(&mut self, note: EventId) {
        self.repost_menu = None;
        self.share_menu = None;
        self.reaction_menu = None;
        self.who_menu = None;
        self.via_menu = None;
        self.seen_menu = if self.seen_menu == Some(note) { None } else { Some(note) };
    }

    /// A relay was pressed, among those a note was seen on: show the
    /// notes it got last on a page of its own, over whatever is on show,
    /// as its address typed on a search page does. The page is a search
    /// page, with the address where the search is typed: another relay,
    /// or anything else, can be asked for from there. Not if the page on
    /// show is of that relay already.
    pub fn handle_open_relay(&mut self, relay: RelayUrl) -> Task<cosmic::Action<Message>> {
        self.seen_menu = None;
        if self.account.is_none() || self.search_on_top().is_some_and(|page| page.relay.as_ref() == Some(&relay)) {
            return Task::none();
        }
        self.feeds_made += 1;
        let id = self.feeds_made;
        let mut page = SearchPage::new(id);
        page.typed = relay.to_string();
        let opened = self.open_page(Page::Search(Box::new(page)));
        // Which relays search is asked as for any search page: what is
        // typed there next may be words.
        let lists = self.load_relay_lists(&[Section::Search]);
        Task::batch([opened, lists, self.show_relay(id, relay)])
    }

    /// The end of the notes of the relay the search page `id` shows is
    /// near: ask the relay for the ones before the oldest on show.
    /// Unless that is being asked, or there is no use asking (see
    /// [`RelayOlder`]).
    pub fn handle_load_older_relay_notes(&mut self, id: u64) -> Task<cosmic::Action<Message>> {
        let Some(service) = self.nostr.clone() else {
            return Task::none();
        };
        let Some(page) = self.search_page_mut(id) else {
            return Task::none();
        };
        let waits = page.relay_older != RelayOlder::Unasked || page.notes_progress != SearchProgress::Found;
        let (Some(relay), false) = (page.relay.clone(), waits) else {
            return Task::none();
        };
        // That second's own come again, and are known: a relay may have
        // more of it than the page before brought.
        let Some(until) = page.notes.iter().map(|note| note.created_at).min() else {
            return Task::none();
        };
        page.relay_older = RelayOlder::Asking;
        let serial = page.serial;
        Task::perform(async move { service.relay_notes(&relay, Some(until)).await }, move |result| {
            cosmic::Action::App(Message::OlderRelayNotesLoaded { page: id, serial, result })
        })
    }

    /// The relay the search page `id` shows sent the notes before the
    /// oldest on show, for the showing of it numbered `serial`; or didn't.
    /// They go under what is there: nothing above them moves. With none
    /// that is new, the relay has no more, and is not asked again; nor is
    /// it after it could not be asked, which is said, until it is shown
    /// anew.
    pub fn handle_older_relay_notes_loaded(
        &mut self,
        id: u64,
        serial: u64,
        result: Result<Vec<Note>, FetchError>,
    ) -> Task<cosmic::Action<Message>> {
        let Some(page) = self.search_page_mut(id).filter(|page| page.serial == serial) else {
            return Task::none();
        };
        match result {
            Ok(notes) => {
                let older = older_than_known(&page.notes, notes);
                tracing::debug!("relay: {} older note(s)", older.len());
                page.relay_older = if older.is_empty() { RelayOlder::Ended } else { RelayOlder::Unasked };
                let people: Vec<PublicKey> = older.iter().flat_map(Note::people).collect();
                let ids: Vec<EventId> = older.iter().map(|note| note.id).collect();
                page.notes.extend(older);
                Task::batch([self.look_up_people(people), self.look_up_engagement(ids)])
            }
            Err(e) => {
                tracing::warn!("the relay could not be asked for older notes: {e:?}");
                page.relay_older = RelayOlder::Failed;
                self.error_message = Some(fetch_error_text(e));
                Task::none()
            }
        }
    }

    /// The relay the search page `id` shows said what it is, or didn't.
    pub fn handle_relay_info_loaded(&mut self, id: u64, serial: u64, info: Option<RelayInfo>) {
        if let Some(page) = self.search_page_mut(id).filter(|page| page.serial == serial) {
            page.relay_info = info;
        }
    }

    /// Ask the account's search relays what `words` find, of people and
    /// of notes, for the search page `id`. With no search relays there is
    /// nobody to ask, and the page says so.
    fn search_for(&mut self, id: u64, words: String) -> Task<cosmic::Action<Message>> {
        let Some(service) = self.nostr.clone() else {
            return Task::none();
        };
        let Some(relays) = self.search_relays().filter(|relays| !relays.is_empty()) else {
            return Task::none();
        };
        let Some(page) = self.search_page_mut(id) else {
            return Task::none();
        };
        let serial = Self::start_search(page);
        page.words = Some(words.clone());
        page.people_progress = SearchProgress::Searching;
        page.notes_progress = SearchProgress::Searching;
        tracing::debug!("searching {} relay(s)", relays.len());

        let ask = |what: SearchFor| {
            let (service, relays, words) = (service.clone(), relays.clone(), words.clone());
            Task::perform(async move { service.search(&relays, &words, what).await }, move |result| {
                cosmic::Action::App(Message::SearchFound { page: id, serial, what, result })
            })
        };
        Task::batch([ask(SearchFor::People), ask(SearchFor::Notes), scroll_list_to(0.0)])
    }

    /// Show the people the search page `id` found, or the notes, where
    /// that list was left.
    pub fn handle_search_show(&mut self, id: u64, what: SearchFor) -> Task<cosmic::Action<Message>> {
        let Some(page) = self.search_page_mut(id) else {
            return Task::none();
        };
        if page.what == what {
            return Task::none();
        }
        page.what = what;
        let position = page.position().get();
        if self.search_on_top().is_some_and(|on_top| on_top.id == id) { scroll_list_to(position) } else { Task::none() }
    }

    /// The search relays answered the search page `id`, for the search it
    /// numbered `serial`, with the people or the notes they found; or
    /// didn't. An answer to a search that another has replaced is dropped.
    pub fn handle_search_found(
        &mut self,
        id: u64,
        serial: u64,
        what: SearchFor,
        result: Result<Found, FetchError>,
    ) -> Task<cosmic::Action<Message>> {
        let followed: HashSet<PublicKey> = self.follows.iter().flatten().copied().collect();
        let Some(page) = self.search_page_mut(id).filter(|page| page.serial == serial) else {
            return Task::none();
        };
        match result {
            Ok(Found::People(people)) => {
                tracing::debug!("search: {} people found", people.len());
                // Whoever the account follows first: a name is anyone's to take.
                page.people = search::followed_first(people.iter().map(|(person, _)| *person).collect(), &followed);
                page.people_progress = SearchProgress::Found;
                self.handle_profiles_fetched(people)
            }
            Ok(Found::Notes(notes)) => {
                tracing::debug!("search: {} note(s) found", notes.len());
                let people: Vec<PublicKey> = notes.iter().flat_map(Note::people).collect();
                let ids: Vec<EventId> = notes.iter().map(|note| note.id).collect();
                page.notes = notes;
                page.notes_progress = SearchProgress::Found;
                Task::batch([self.look_up_people(people), self.look_up_engagement(ids)])
            }
            Err(e) => {
                tracing::warn!("the search for {what:?} did not go through: {e:?}");
                let failed = SearchProgress::Failed(fetch_error_text(e));
                match what {
                    SearchFor::People => page.people_progress = failed,
                    SearchFor::Notes => page.notes_progress = failed,
                }
                Task::none()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use nostr_sdk::prelude::{EventBuilder, FinalizeEvent, Keys, Kind};

    use super::older_than_known;
    use crate::nostr::models::Note;

    #[test]
    fn a_page_of_a_relays_notes_adds_only_what_is_not_on_show() {
        let keys = Keys::generate();
        let said = |words: &str| Note::from(EventBuilder::new(Kind::TextNote, words).finalize(&keys).unwrap());
        let (first, second, third) = (said("first"), said("second"), said("third"));
        let ids = |notes: &[Note]| notes.iter().map(|note| note.id).collect::<Vec<_>>();

        // The page starts with the second the last one ended with: what
        // is on show of it comes again, and is left out. So is what the
        // relay sends twice.
        let known = [first.clone(), second.clone()];
        let page = vec![second.clone(), third.clone(), third.clone()];
        assert_eq!(ids(&older_than_known(&known, page)), [third.id]);
        // Nothing new: the relay has no more.
        assert!(older_than_known(&known, vec![second, first]).is_empty());
        assert!(older_than_known(&known, Vec::new()).is_empty());
    }
}
