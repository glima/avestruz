// SPDX-License-Identifier: MIT

//! Opening someone's profile, and following them.
//!
//! A profile is a page: who someone is and what they say of themselves,
//! and under that their notes, newest first. It opens with whatever is
//! known of them already. The event store is asked for the rest and answers
//! within the frame; the relays are asked at the same time, for their notes
//! and for whether they have said something newer of themselves.
//!
//! The notes are a list like the feed's, kept and filled as the feed is
//! (see [`crate::handlers::feed`]).
//!
//! The name at a domain someone gives as theirs (NIP-05) is checked with
//! that domain when their profile is open, and only then: a feed of notes
//! would have a hundred domains asked, and told who reads what.
//!
//! Following and unfollowing change the account's contact list, which is
//! one list everywhere and replaced whole. It is asked of the relays again
//! just before it is changed, one change at a time, and the feed starts
//! over with whoever it then follows.

use cosmic::iced::clipboard;
use cosmic::prelude::*;
use nostr_sdk::prelude::{EventId, PublicKey, ToBech32};

use crate::fl;
use crate::handlers::compose::publish_error_text;
use crate::handlers::feed::fetch_profiles;
use crate::messages::Message;
use crate::nostr::app::App;
use crate::nostr::client::{FetchError, FollowError, PersonLists};
use crate::nostr::models::Note;
use crate::nostr::nip05;
use crate::state::{AppModel, AppOnShow, Enlarged, FollowProblem, Nip05Check, Nip05State, Page, ProfileState, ViewState};
use crate::views::components::{Held, qr_code};

/// Which of the apps somebody recommends shows as its card, now that
/// they are `after` and were `before`, if the one at `shown` did: the
/// same app, wherever it is among them now, and none if it is not.
fn shown_among(shown: Option<AppOnShow>, before: &[App], after: &[App]) -> Option<AppOnShow> {
    let shown = shown?;
    let app = before.get(shown.which)?;
    let which = after.iter().position(|now| now.author == app.author && now.identifier == app.identifier)?;
    Some(AppOnShow { which, ..shown })
}

/// Who `account` follows now, if that is what was just learnt: the
/// `lists` of `person` are its own, the relays were asked for them
/// (`asked`) and not the store alone, and it has a contact list. What
/// the relays were asked for is the newest list any of them has, or
/// the store: who the account follows, wherever that was last changed.
fn follows_now(account: Option<PublicKey>, person: PublicKey, asked: bool, lists: PersonLists) -> Option<Vec<PublicKey>> {
    lists.following.filter(|_| asked && account == Some(person))
}

impl AppModel {
    /// Whether the profile of `public_key` is the page on show.
    fn profile_on_show(&self, public_key: PublicKey) -> bool {
        self.view_state == ViewState::Page && self.profile_on_top().is_some_and(|state| state.public_key == public_key)
    }

    /// The picture on the profile of `person` was clicked: it shows
    /// enlarged, over that profile, until it is clicked again or Escape
    /// is pressed. Not if that profile is not what is on show.
    pub fn handle_enlarge_picture(&mut self, person: PublicKey) {
        self.enlarged = self.profile_on_show(person).then_some((person, Enlarged::Picture));
    }

    /// The code on the profile of `person` was pressed: their key shows
    /// as a QR code, over that profile, as a link to them that another
    /// device takes (`nostr:npub1…`, NIP-21), with the key under it to
    /// copy, until it is clicked away or Escape is pressed. Not if that
    /// profile is not what is on show.
    pub fn handle_show_profile_code(&mut self, person: PublicKey) {
        if !self.profile_on_show(person) {
            return;
        }
        for state in self.profiles_mut().filter(|state| state.public_key == person) {
            state.npub_copied = false;
        }
        let Ok(npub) = person.to_bech32();
        self.enlarged = Some((person, Enlarged::Code(qr_code(&format!("nostr:{npub}")))));
    }

    /// What shows enlarged shows only over the profile it is on, while
    /// that is on show: whatever led elsewhere, by a key or otherwise, it
    /// is not there to come back to.
    pub(crate) fn enlarged_stays_on_its_profile(&mut self) {
        if self.enlarged.as_ref().is_some_and(|(person, _)| !self.profile_on_show(*person)) {
            self.enlarged = None;
        }
    }

    /// Whether a profile of `public_key` is open, on show or under other
    /// pages.
    fn profile_is_open(&self, public_key: PublicKey) -> bool {
        self.pages.iter().any(|page| matches!(page, Page::Profile(state) if state.public_key == public_key))
    }

    /// Show the profile of `public_key`, over whatever is on show now.
    pub fn handle_open_profile(&mut self, public_key: PublicKey) -> Task<cosmic::Action<Message>> {
        let Some(service) = self.nostr.clone() else {
            return Task::none();
        };
        if self.profile_on_show(public_key) {
            return Task::none();
        }
        let notes = self.new_feed();
        let list = notes.id;
        let opened = self.open_page(Page::Profile(Box::new(ProfileState::new(public_key, notes))));
        // What they say about themselves, if that is known already.
        let about = self.read_about(public_key);

        // Asked about here and now, whatever was asked before: the store
        // for what it has, and the relays for anything newer.
        self.profiles_requested.insert(public_key);
        let stored = {
            let service = service.clone();
            Task::perform(async move { service.cached_profiles(vec![public_key]).await }, |found| {
                cosmic::Action::App(Message::ProfilesFetched(found))
            })
        };
        let fetched = fetch_profiles(service, vec![public_key]);
        // A domain that didn't answer the last time may answer now.
        if self.nip05.get(&public_key).is_some_and(|check| check.state == Nip05State::Unverified) {
            self.nip05.remove(&public_key);
        }
        // The apps they recommend: what the store has of them at once,
        // and what the relays have when they answer.
        let recommended =
            |asked: bool| move |apps: Vec<App>| cosmic::Action::App(Message::RecommendedApps { person: public_key, asked, apps });
        let (stored_apps, asked_apps) = match self.nostr.clone() {
            Some(service) => {
                let store = service.clone();
                (
                    Task::perform(async move { store.stored_recommended_apps(public_key).await }, recommended(false)),
                    Task::perform(async move { service.fetch_recommended_apps(public_key).await }, recommended(true)),
                )
            }
            None => (Task::none(), Task::none()),
        };
        // Who they follow and which relays they list, likewise.
        let listed =
            |asked: bool| move |lists| cosmic::Action::App(Message::PersonListsLoaded { person: public_key, asked, lists });
        let (stored_lists, asked_lists) = match self.nostr.clone() {
            Some(service) => {
                let store = service.clone();
                (
                    Task::perform(async move { store.stored_person_lists(public_key).await }, listed(false)),
                    Task::perform(async move { service.fetch_person_lists(public_key).await }, listed(true)),
                )
            }
            None => (Task::none(), Task::none()),
        };
        Task::batch([
            opened,
            about,
            stored,
            fetched,
            stored_apps,
            asked_apps,
            stored_lists,
            asked_lists,
            self.load_feed(list),
            self.check_nip05(public_key),
        ])
    }

    /// The row being read among the notes of the profile `state`, if its
    /// reader is among them, past who the person is: the one to keep
    /// where it is when what is above the notes comes to be another
    /// height under them (see [`Held`]).
    fn read_under(&self, state: &ProfileState) -> Option<Held<EventId>> {
        let among_the_notes = state.notes.position.get() >= state.notes_top.get();
        among_the_notes.then(|| self.row_read_in(state.notes.id)).flatten()
    }

    /// Have the profiles of `person` that are open show what they say
    /// about themselves as it is known now, read as what a note says is
    /// (see [`Note::about`]): whoever it names is looked up, and so are
    /// the notes it quotes and whatever else it names, in the store and
    /// on the relays, as those of a note being written are. Nothing, if
    /// it is what they show already.
    ///
    /// What they say is above their notes. Under a reader who is among
    /// the notes, the row they are reading is kept where it is.
    pub(crate) fn read_about(&mut self, person: PublicKey) -> Task<cosmic::Action<Message>> {
        let known = self.profiles.get(&person);
        let about = known
            .and_then(|profile| Some((profile.about.as_deref()?.trim(), profile.emoji.as_slice())))
            .filter(|(about, _)| !about.is_empty())
            .map(|(about, emoji)| Note::about(about, emoji, person));
        // What it says, whatever was found of what it names since.
        let says = |about: Option<&Note>| about.map(|about| about.content.clone());
        let changed = self.show_about(person, about.as_ref(), |shown| says(shown) != says(about.as_ref()));
        let (Some(about), true) = (about, changed) else {
            return Task::none();
        };
        let people = self.look_up_people(about.people().collect());
        let named = match self.nostr.clone().filter(|_| about.names_something()) {
            Some(service) => Task::perform(async move { service.quoting(about).await }, move |about| {
                cosmic::Action::App(Message::AboutNamed { person, about: Box::new(about) })
            }),
            None => Task::none(),
        };
        Task::batch([people, named])
    }

    /// What `person` says about themselves came back with the notes it
    /// quotes and whatever else it names, as far as they were found:
    /// their profiles show it so, if that is still what they say.
    pub fn handle_about_named(&mut self, person: PublicKey, about: Note) -> Task<cosmic::Action<Message>> {
        let found = |shown: Option<&Note>| shown.is_some_and(|shown| shown.content == about.content && *shown != about);
        if self.show_about(person, Some(&about), found) { self.look_up_people(about.people().collect()) } else { Task::none() }
    }

    /// Have the open profiles of `person` whose own `gives_way` show
    /// `about` for what they say about themselves, keeping the row that
    /// is being read among their notes where it is. Returns whether any
    /// did.
    fn show_about(&mut self, person: PublicKey, about: Option<&Note>, gives_way: impl Fn(Option<&Note>) -> bool) -> bool {
        let reading: Vec<(u64, Option<Held<EventId>>)> = self
            .pages
            .iter()
            .filter_map(|page| match page {
                Page::Profile(state) if state.public_key == person && gives_way(state.about.as_ref()) => Some(state),
                _ => None,
            })
            .map(|state| (state.notes.id, self.read_under(state)))
            .collect();
        for state in self.profiles_mut() {
            let Some((_, held)) = reading.iter().find(|(list, _)| *list == state.notes.id) else {
                continue;
            };
            state.about = about.cloned();
            if let Some(held) = held {
                state.notes.held.set(Some(*held));
            }
        }
        !reading.is_empty()
    }

    /// Who `person` follows and which relays they list were read from
    /// the store, or asked of the relays (`asked`): their profile says
    /// how many of each, wherever it is open. What the store has shows
    /// only until the relays answer, and not over what they answered.
    ///
    /// How many there are is a line that is there from the first, so
    /// nothing moves for it. The relays themselves, if they are on show
    /// under it, may come to be others: the row being read among the
    /// notes is then kept where it is.
    ///
    /// The account's own, asked of the relays, are who it follows now:
    /// others than the applet knew, if its contact list was changed
    /// from another client since it was last asked. The feed then
    /// starts over with them, as when it is changed from here (see
    /// [`follows_now`] and [`Self::set_follows`]).
    pub fn handle_person_lists_loaded(
        &mut self,
        person: PublicKey,
        asked: bool,
        lists: PersonLists,
    ) -> Task<cosmic::Action<Message>> {
        let reading: Vec<(u64, Option<Held<EventId>>)> = self
            .pages
            .iter()
            .filter_map(|page| match page {
                Page::Profile(state) if state.public_key == person && (asked || !state.lists_asked) => Some(state),
                _ => None,
            })
            .map(|state| {
                let moved = state.relays_shown && state.lists.relays != lists.relays;
                (state.notes.id, if moved { self.read_under(state) } else { None })
            })
            .collect();
        for state in self.profiles_mut() {
            let Some((_, held)) = reading.iter().find(|(list, _)| *list == state.notes.id) else {
                continue;
            };
            state.lists.clone_from(&lists);
            state.lists_asked |= asked;
            if let Some(held) = held {
                state.notes.held.set(Some(*held));
            }
        }
        let account = self.account.as_ref().map(|account| account.public_key);
        match follows_now(account, person, asked, lists) {
            Some(follows) => self.set_follows(follows),
            None => Task::none(),
        }
    }

    /// How many relays `person` lists was pressed, on their profile: show
    /// which they are under it, or put that away if it is showing.
    pub fn handle_toggle_profile_relays(&mut self, person: PublicKey) {
        for state in self.profiles_mut().filter(|state| state.public_key == person) {
            state.relays_shown = !state.relays_shown && state.lists.relays.as_ref().is_some_and(|relays| !relays.is_empty());
        }
    }

    /// Who `person` follows, as their profile knows it: the account's
    /// own follows for its own profile, which are the ones it has now;
    /// and for anyone else what their contact list says, as far as it
    /// was found.
    pub(crate) fn followed_by(&self, person: PublicKey) -> Option<&Vec<PublicKey>> {
        let own = self.account.as_ref().is_some_and(|account| account.public_key == person);
        let listed = self.pages.iter().rev().find_map(|page| match page {
            Page::Profile(state) if state.public_key == person => state.lists.following.as_ref(),
            _ => None,
        });
        if own { self.follows.as_ref().or(listed) } else { listed }
    }

    /// The apps `person` recommends were read from the store, or asked
    /// of the relays (`asked`): their profile lists them, wherever it is
    /// open. What the store has shows only until the relays answer, and
    /// not over what they answered already.
    ///
    /// The list is above their notes. If it comes to be there, or to be
    /// another, under a reader who is among the notes by then, the row
    /// they are reading is kept where it is (see [`Held`]).
    pub fn handle_recommended_apps(&mut self, person: PublicKey, asked: bool, apps: Vec<App>) -> Task<cosmic::Action<Message>> {
        let changed = |state: &ProfileState| state.public_key == person && (asked || state.apps.is_empty()) && state.apps != apps;
        // Which of their profiles change, and the row being read in
        // each whose reader is past where the list is.
        let reading: Vec<(u64, Option<Held<EventId>>)> = self
            .pages
            .iter()
            .filter_map(|page| match page {
                Page::Profile(state) if changed(state) => Some(state),
                _ => None,
            })
            .map(|state| (state.notes.id, self.read_under(state)))
            .collect();
        if reading.is_empty() {
            return Task::none();
        }
        for state in self.profiles_mut() {
            let Some((_, held)) = reading.iter().find(|(list, _)| *list == state.notes.id) else {
                continue;
            };
            state.app_shown = shown_among(state.app_shown, &state.apps, &apps);
            state.apps.clone_from(&apps);
            if let Some(held) = held {
                state.notes.held.set(Some(*held));
            }
        }
        // Who speaks for each is named on its card.
        self.look_up_people(apps.iter().map(|app| app.author).collect())
    }

    /// The `which`th of the apps `person` recommends was pressed, on
    /// their profile: its card shows under them, as much as a card first
    /// shows; or is put away, if it is the one that showed.
    pub fn handle_show_recommended_app(&mut self, person: PublicKey, which: usize) {
        for state in self.profiles_mut().filter(|state| state.public_key == person) {
            state.app_shown = match state.app_shown {
                Some(shown) if shown.which == which => None,
                _ if which < state.apps.len() => Some(AppOnShow { which, in_full: false }),
                _ => None,
            };
        }
    }

    /// Show all that the app on show on the profile of `person` says of
    /// itself; or, if it shows that, as much as a card first does.
    pub fn handle_toggle_recommended_app_card(&mut self, person: PublicKey) {
        for state in self.profiles_mut().filter(|state| state.public_key == person) {
            if let Some(shown) = state.app_shown.as_mut() {
                shown.in_full = !shown.in_full;
            }
        }
    }

    /// Copy the `npub` of `public_key`, whose profile is on show.
    pub fn handle_copy_npub(&mut self, public_key: PublicKey) -> Task<cosmic::Action<Message>> {
        for state in self.profiles_mut().filter(|state| state.public_key == public_key) {
            state.npub_copied = true;
        }
        let Ok(npub) = public_key.to_bech32();
        clipboard::write(npub)
    }

    // =========================================================================
    // Names at a domain (NIP-05)
    // =========================================================================

    /// Ask the domain in the name `person` gives as theirs whether it is,
    /// if their profile is open and that name was not asked about yet.
    pub(crate) fn check_nip05(&mut self, person: PublicKey) -> Task<cosmic::Action<Message>> {
        if !self.profile_is_open(person) {
            return Task::none();
        }
        let Some(name) = self.profiles.get(&person).and_then(|profile| profile.nip05.clone()) else {
            return Task::none();
        };
        if self.nip05.get(&person).is_some_and(|check| check.name == name) {
            return Task::none();
        }
        self.nip05.insert(person, Nip05Check { name: name.clone(), state: Nip05State::Checking });
        let http = self.http.clone();
        Task::perform(
            async move {
                let verified = nip05::verify(&http, person, &name).await;
                (name, verified)
            },
            move |(name, verified)| cosmic::Action::App(Message::Nip05Checked { person, name, verified }),
        )
    }

    /// The domain in `name` said whether it is the name of `person`. If
    /// they gave another name since, this answer is not about it.
    pub fn handle_nip05_checked(&mut self, person: PublicKey, name: &str, verified: bool) {
        if let Some(check) = self.nip05.get_mut(&person).filter(|check| check.name == name) {
            check.state = if verified { Nip05State::Verified } else { Nip05State::Unverified };
        }
    }

    // =========================================================================
    // Following
    // =========================================================================

    /// Follow `person` (`follow`), or stop following them. `first_list`
    /// when the account agreed to a first contact list being written.
    pub fn handle_follow(&mut self, person: PublicKey, follow: bool, first_list: bool) -> Task<cosmic::Action<Message>> {
        let (Some(service), Some(account)) = (self.nostr.clone(), self.account.as_ref().map(|account| account.public_key)) else {
            return Task::none();
        };
        if !self.can_publish() || self.follow_pending.is_some() || person == account {
            return Task::none();
        }
        self.follow_pending = Some(person);
        for state in self.profiles_mut().filter(|state| state.public_key == person) {
            state.follow_problem = None;
        }
        let signer = self.signer.clone();
        Task::perform(async move { service.set_following(&signer, account, person, follow, first_list).await }, move |result| {
            cosmic::Action::App(Message::FollowChanged { account, person, result })
        })
    }

    /// The contact list of `account` was changed for `person`, or wasn't.
    /// Changed, the feed starts over with whoever is followed now.
    pub fn handle_follow_changed(
        &mut self,
        account: PublicKey,
        person: PublicKey,
        result: Result<Vec<PublicKey>, FollowError>,
    ) -> Task<cosmic::Action<Message>> {
        if self.follow_pending == Some(person) {
            self.follow_pending = None;
        }
        // Whoever signed out meanwhile took their follows with them.
        if self.account.as_ref().map(|account| account.public_key) != Some(account) {
            return Task::none();
        }
        let problem = match result {
            Ok(follows) => {
                tracing::info!("the contact list changed: following {} account(s)", follows.len());
                return self.set_follows(follows);
            }
            Err(FollowError::NoList) => FollowProblem::NoList,
            Err(FollowError::Fetch(e)) => {
                tracing::error!("the contact list could not be asked for: {e:?}");
                let why = match e {
                    FetchError::NoRelayReachable => fl!("profile-follow-unreachable"),
                    FetchError::Incomplete => fl!("error-relays-incomplete"),
                    FetchError::Failed(error) => error,
                };
                FollowProblem::Failed(fl!("profile-follow-error", error = why))
            }
            Err(FollowError::Publish(e)) => {
                tracing::error!("the contact list did not go out: {e:?}");
                FollowProblem::Failed(fl!("profile-follow-error", error = publish_error_text(e)))
            }
        };
        let mut told = false;
        for state in self.profiles_mut().filter(|state| state.public_key == person) {
            state.follow_problem = Some(problem.clone());
            told = true;
        }
        // Asked for somewhere else than on their profile: among the
        // people a search found.
        if !told {
            self.error_message = Some(match problem {
                FollowProblem::NoList => fl!("follow-no-list-elsewhere"),
                FollowProblem::Failed(why) => why,
            });
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::{follows_now, shown_among};
    use crate::nostr::app::App;
    use crate::nostr::client::PersonLists;
    use crate::state::AppOnShow;
    use nostr_sdk::prelude::{EventBuilder, FinalizeEvent, Keys, Kind, Tag};

    #[test]
    fn who_the_account_follows_is_what_the_relays_say_of_its_own_lists_and_nothing_else() {
        let (account, other, followed) =
            (Keys::generate().public_key(), Keys::generate().public_key(), Keys::generate().public_key());
        let lists = |following: Option<Vec<_>>| PersonLists { following, relays: None };
        // Its own, asked of the relays: who it follows, were it nobody.
        assert_eq!(follows_now(Some(account), account, true, lists(Some(vec![followed]))), Some(vec![followed]));
        assert_eq!(follows_now(Some(account), account, true, lists(Some(vec![]))), Some(vec![]));
        // Not what the store alone has, which is what the applet knew;
        // not a list that was not found, which is no word that there
        // is none; and not anybody else's, nor with nobody signed in.
        assert_eq!(follows_now(Some(account), account, false, lists(Some(vec![followed]))), None);
        assert_eq!(follows_now(Some(account), account, true, lists(None)), None);
        assert_eq!(follows_now(Some(account), other, true, lists(Some(vec![followed]))), None);
        assert_eq!(follows_now(None, account, true, lists(Some(vec![followed]))), None);
    }

    #[test]
    fn the_app_on_show_stays_the_one_it_was_when_the_list_of_them_changes() {
        let maker = Keys::generate();
        let app = |called: &str| {
            let event = EventBuilder::new(Kind::Custom(31990), "{}").tag(Tag::identifier(called)).finalize(&maker).unwrap();
            App::of(&event).unwrap()
        };
        let (reader, player, editor) = (app("reader"), app("player"), app("editor"));
        let before = [reader.clone(), player.clone()];
        let shown = Some(AppOnShow { which: 1, in_full: true });
        // Another came before it: it is the same app, further on, and
        // shows as much as it did.
        let after = [editor.clone(), reader.clone(), player.clone()];
        assert_eq!(shown_among(shown, &before, &after), Some(AppOnShow { which: 2, in_full: true }));
        // The same list: as it was.
        assert_eq!(shown_among(shown, &before, &before), shown);
        // It is no longer among them: none shows.
        assert_eq!(shown_among(shown, &before, &[editor, reader]), None);
        // None showed, or what showed was not there: none shows.
        assert_eq!(shown_among(None, &before, &after), None);
        assert_eq!(shown_among(Some(AppOnShow { which: 5, in_full: false }), &before, &after), None);
    }
}
