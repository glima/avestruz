// SPDX-License-Identifier: MIT

//! Sharing a note: the ways there are, offered under its share action.
//!
//! A note is shared by its address, which says what it is, who wrote it
//! and where it was seen. There are three things to do with that: copy
//! a link that opens in any browser (see [`share_link`]); copy the
//! address as
//! a note names it (`nostr:nevent1…`, NIP-21), which is what to paste
//! into a note of one's own, or give to another client; and open the
//! link in the browser here.
//!
//! What is known by who wrote it and what they called it (an article, a
//! classified listing, a website) is shared by that address (`naddr1…`),
//! which stays the same however often it is changed.

use cosmic::iced::clipboard;
use cosmic::prelude::*;
use nostr_sdk::prelude::EventId;

use crate::messages::Message;
use crate::nostr::models::Note;
use crate::nostr::share::{addressable_share_address, nostr_link, share_address, share_link};
use crate::nostr::site::Which;
use crate::state::{AppModel, ShareMenu, Sharing};

/// What `note` is called where it is shared, if it is known by who wrote
/// it and what they called it: an article, a classified listing, or a
/// website, which is called nothing if it is the one of its author's
/// that has no name.
fn called(note: &Note) -> Option<&str> {
    if let Some(article) = &note.article {
        return Some(article.identifier.as_str());
    }
    match &note.site.as_ref()?.which {
        Which::Named(name) => Some(name),
        Which::Root => Some(""),
        Which::Snapshot(_) => None,
    }
}

impl AppModel {
    /// The address of the note `id` (see [`share_address`]), naming the
    /// relays it was seen on. None of a note that is no longer at hand:
    /// its row is not there to be pressed.
    fn share_address_of(&self, id: EventId) -> Option<String> {
        let note = self.note_at_hand(id)?;
        let seen_on = self.seen_on.get(&id).map(Vec::as_slice).unwrap_or_default();
        Some(match called(&note) {
            Some(identifier) => addressable_share_address(note.kind, note.author, identifier, seen_on),
            None => share_address(note.id, note.author, note.kind, seen_on),
        })
    }

    /// Show the ways to share the note `id` under its share action, or
    /// put them away if they are showing.
    pub fn handle_toggle_share_menu(&mut self, id: EventId) {
        self.repost_menu = None;
        self.reaction_menu = None;
        self.who_menu = None;
        self.via_menu = None;
        self.seen_menu = None;
        let showing = self.share_menu.is_some_and(|menu| menu.note == id);
        self.share_menu = (!showing).then_some(ShareMenu { note: id, at: None });
    }

    /// Share the note `id` the way `how` says: put a link to it on the
    /// clipboard, or its address, and have its row say so; or open the
    /// link in the browser. The ways are put away.
    pub fn handle_share(&mut self, id: EventId, how: Sharing) -> Task<cosmic::Action<Message>> {
        self.share_menu = None;
        let Some(address) = self.share_address_of(id) else {
            return Task::none();
        };
        let copied = match how {
            Sharing::CopyLink => share_link(&address),
            Sharing::CopyAddress => nostr_link(&address),
            Sharing::Open => {
                self.handle_open_url(&share_link(&address));
                return Task::none();
            }
        };
        self.share_copied = Some(id);
        self.picture_copied = None;
        clipboard::write(copied)
    }
}

#[cfg(test)]
mod tests {
    use super::called;
    use crate::nostr::models::Note;
    use nostr_sdk::prelude::{EventBuilder, FinalizeEvent, Keys, Kind, Tag};

    #[test]
    fn what_has_an_address_of_its_own_is_shared_by_it() {
        let keys = Keys::generate();
        let of =
            |kind: u16, tags: Vec<Tag>| Note::from(EventBuilder::new(Kind::Custom(kind), "").tags(tags).finalize(&keys).unwrap());
        let file = || Tag::custom("path", ["/index.html".to_string(), "ab".repeat(32)]);
        // An article, a listing and a site by what they are called; the
        // site without a name by none; and a note and a snapshot by
        // their ids.
        assert_eq!(called(&of(30023, vec![Tag::identifier("on-birds")])), Some("on-birds"));
        assert_eq!(called(&of(30402, vec![Tag::identifier("bicycle")])), Some("bicycle"));
        assert_eq!(called(&of(35128, vec![Tag::identifier("observer"), file()])), Some("observer"));
        assert_eq!(called(&of(15128, vec![file()])), Some(""));
        assert_eq!(called(&of(5128, vec![file()])), None);
        assert_eq!(called(&of(1, vec![])), None);
    }
}
