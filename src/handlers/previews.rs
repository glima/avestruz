// SPDX-License-Identifier: MIT

//! Asking the web pages notes link to what they say of themselves.
//!
//! A row whose note links to a web page asks the
//! [`PreviewStore`](crate::previews::PreviewStore) what the page says of
//! itself, which sends the address here as a `LoadPreview`. This is where it
//! is decided whether to fetch the page, and where what it said comes back
//! to.

use cosmic::prelude::*;

use crate::http::Unfetched;
use crate::messages::Message;
use crate::previews::{self, Linked};
use crate::state::AppModel;

impl AppModel {
    /// A view asked what a page says of itself. Fetch its head, unless that
    /// is known or on its way already, or too many others are.
    pub fn handle_load_preview(&mut self, url: String) -> Task<cosmic::Action<Message>> {
        if !self.previews.begin(&url) {
            return Task::none();
        }
        let http = self.http.clone();
        Task::perform(
            async move {
                let result = previews::fetch(http, url.clone()).await;
                (url, result)
            },
            |(url, result)| cosmic::Action::App(Message::PreviewLoaded(url, result)),
        )
    }

    /// A page answered, or didn't. Either way the rows that link to it are
    /// built again: with its preview, with the offer to play it if it
    /// turned out to be a video, or without the room kept for either.
    ///
    /// One that nobody answered for is said in the journal, and asked
    /// again when the popup next opens or Refresh is pressed (see
    /// [`AppModel::look_again_for_what_nobody_answered_for`]).
    pub fn handle_preview_loaded(&mut self, url: String, result: Result<Linked, Unfetched>) {
        match &result {
            // A name that is not one, where a note wrote it as a site's.
            Ok(Linked::Nowhere) => tracing::info!("no host goes by the name of {url}"),
            Ok(_) => {}
            // Why a page that is there has no preview is worth knowing.
            Err(why) if why.passing => tracing::info!("link not previewed for now ({}): {url}", why.reason),
            // Pages that are gone, or say nothing, are ordinary: not worth
            // a banner.
            Err(why) => tracing::debug!("link not previewed ({}): {url}", why.reason),
        }
        self.previews.finish(url, result);
    }

    /// Whoever reads takes a new look: the popup opened, or Refresh was
    /// pressed. The pictures and the pages nobody answered for the last
    /// time are asked for again, by whatever shows them (see
    /// [`crate::images`] and [`crate::previews`]). Not at any other
    /// time: what turns up makes its row taller, under whoever is
    /// reading.
    pub(crate) fn look_again_for_what_nobody_answered_for(&mut self) {
        let (pictures, pages) = (self.images.try_again(), self.previews.try_again());
        if pictures + pages > 0 {
            tracing::info!("{pictures} picture(s) and {pages} page(s) nobody answered for are asked for again");
        }
    }
}
