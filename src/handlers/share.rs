// SPDX-License-Identifier: MIT

//! Sharing a note: copying a link to it that anyone can open, or opening
//! that link.

use cosmic::iced::clipboard;
use cosmic::prelude::*;
use nostr_sdk::prelude::EventId;

use crate::messages::Message;
use crate::nostr::share::{article_share_link, share_link};
use crate::state::AppModel;

impl AppModel {
    /// The link to the note `id` that anyone can open (see
    /// [`share_link`]), naming the relays it was seen on. None to a note
    /// that is no longer at hand: its row is not there to be pressed.
    fn share_link_to(&self, id: EventId) -> Option<String> {
        let note = self.note_at_hand(id)?;
        let seen_on = self.seen_on.get(&id).map(Vec::as_slice).unwrap_or_default();
        Some(match &note.article {
            Some(article) => article_share_link(note.kind, note.author, &article.identifier, seen_on),
            None => share_link(note.id, note.author, note.kind, seen_on),
        })
    }

    /// Open the link to the note `id` in the browser: the one a press of
    /// its share action copies, without the copying.
    pub fn handle_open_share_link(&mut self, id: EventId) {
        if let Some(link) = self.share_link_to(id) {
            self.handle_open_url(&link);
        }
    }

    /// Put a link to the note `id` on the clipboard, and have its row say
    /// so.
    pub fn handle_copy_share_link(&mut self, id: EventId) -> Task<cosmic::Action<Message>> {
        let Some(link) = self.share_link_to(id) else {
            return Task::none();
        };
        self.share_copied = Some(id);
        self.picture_copied = None;
        clipboard::write(link)
    }
}
