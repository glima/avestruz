// SPDX-License-Identifier: MIT

//! Handlers for what a client says of itself: the "via" of a note.
//!
//! A note may name the client it was written with, and where that client
//! says what it is: the address of its handler event (NIP-89, kind 31990),
//! which has a name, a picture, a line about it and a website. A press on
//! the "via" of such a note shows that under it.
//!
//! The store is read and the relays are asked at once. What the store has
//! shows as soon as it is read, which is at once for a client seen before;
//! what the relays send replaces it if it is newer, since a client may say
//! something else of itself tomorrow. Which relays: see
//! [`NostrService::fetch_handler`](crate::nostr::client::NostrService::fetch_handler).

use cosmic::prelude::*;
use nostr_sdk::prelude::EventId;

use crate::messages::Message;
use crate::nostr::models::{HandlerAddress, Profile};
use crate::state::{AppModel, HandlerSaid, ViaMenu};

/// What is known of what a client says of itself, which was `known`, now
/// that the store was read (`asked` is false) or the relays were asked,
/// and gave `said`.
///
/// What the store has shows only until the relays answer: theirs is the
/// newest there is, the store's own included. And their having nothing is
/// nothing only if nothing was found before.
fn settled(known: HandlerSaid, asked: bool, said: Option<Box<Profile>>) -> HandlerSaid {
    match (said, asked, known) {
        (Some(said), true, _) | (Some(said), false, HandlerSaid::Asking) => HandlerSaid::Found(said),
        (None, true, HandlerSaid::Asking) => HandlerSaid::Nowhere,
        (_, _, known) => known,
    }
}

impl AppModel {
    /// The "via" of the note `note` was pressed: show what the client at
    /// `address` says of itself under it, or put that away if it is
    /// showing. Any other menu over the list is put away.
    pub fn handle_show_via(&mut self, note: EventId, address: HandlerAddress) -> Task<cosmic::Action<Message>> {
        self.repost_menu = None;
        self.share_menu = None;
        self.reaction_menu = None;
        self.who_menu = None;
        self.seen_menu = None;
        if self.via_menu.take().is_some_and(|menu| menu.note == note) {
            return Task::none();
        }
        let Some(service) = self.nostr.clone() else {
            return Task::none();
        };
        self.via_menu = Some(ViaMenu { note, address: address.clone(), said: HandlerSaid::Asking });
        let loaded = |address: HandlerAddress, asked: bool| {
            move |said: Option<Profile>| {
                cosmic::Action::App(Message::ViaLoaded { address: address.clone(), asked, said: said.map(Box::new) })
            }
        };
        let stored = {
            let (service, at) = (service.clone(), address.clone());
            Task::perform(async move { service.stored_handler(&at).await }, loaded(address.clone(), false))
        };
        let asked = {
            let at = address.clone();
            Task::perform(async move { service.fetch_handler(&at).await }, loaded(address, true))
        };
        Task::batch([stored, asked])
    }

    /// What the client at `address` says of itself was read from the
    /// store, or asked of the relays. Nothing comes of it if that is no
    /// longer what is on show.
    pub fn handle_via_loaded(&mut self, address: &HandlerAddress, asked: bool, said: Option<Box<Profile>>) {
        if let Some(menu) = self.via_menu.as_mut().filter(|menu| &menu.address == address) {
            menu.said = settled(std::mem::replace(&mut menu.said, HandlerSaid::Asking), asked, said);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::settled;
    use crate::nostr::models::Profile;
    use crate::state::HandlerSaid;

    fn saying(name: &str) -> Box<Profile> {
        Box::new(Profile { name: Some(name.to_string()), ..Profile::default() })
    }

    #[test]
    fn what_the_store_has_shows_until_the_relays_answer() {
        let (old, new) = (saying("old"), saying("new"));
        // The store has it: that shows while the relays are asked.
        let stored = settled(HandlerSaid::Asking, false, Some(old.clone()));
        assert_eq!(stored, HandlerSaid::Found(old.clone()));
        // The relays have a newer one: that shows from then on.
        assert_eq!(settled(stored.clone(), true, Some(new.clone())), HandlerSaid::Found(new.clone()));
        // The relays did not answer in time: what the store had stays.
        assert_eq!(settled(stored, true, None), HandlerSaid::Found(old.clone()));
        // The store is read after the relays answered: theirs stays.
        assert_eq!(settled(HandlerSaid::Found(new.clone()), false, Some(old)), HandlerSaid::Found(new.clone()));
        assert_eq!(settled(HandlerSaid::Found(new.clone()), false, None), HandlerSaid::Found(new));
    }

    #[test]
    fn nothing_is_said_to_be_found_only_once_the_relays_were_asked() {
        // The store has nothing: the relays are still being asked.
        assert_eq!(settled(HandlerSaid::Asking, false, None), HandlerSaid::Asking);
        // They have nothing either.
        assert_eq!(settled(HandlerSaid::Asking, true, None), HandlerSaid::Nowhere);
        // And the store, read after that, changes nothing unless it has it.
        assert_eq!(settled(HandlerSaid::Nowhere, false, None), HandlerSaid::Nowhere);
    }
}
