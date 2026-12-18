// SPDX-License-Identifier: MIT

//! A live stream (NIP-53) where it is shown: a card, under a note that
//! names one.
//!
//! The card is the one the preview of a link has, and as tall, whether
//! the stream's event is at hand or not, so that a row is as tall
//! before the event is found as after. With the event it shows the
//! picture that stands for the stream and says what it is called;
//! whether it is on, in the colour of what is urgent, with how many are
//! there and how long ago it started, or that it is over or yet to
//! come; and what it is about, or else whose it is.
//!
//! Pressed, one that has something to play gives way to it, where the
//! card was: the stream, while it is on, and what was kept of it once
//! it is over, in the room and with the bar any video has (see
//! [`video_box`](mod@crate::views::components::video_box)). That is the
//! one time the row changes height, and at its reader's pressing, as
//! for a link that turned out to be a video. One that is not had as
//! something played here is opened in the browser, and one with nothing
//! to be had takes no press (see [`Had`]).

use std::borrow::Cow;

use cosmic::Element;
use cosmic::iced::mouse;
use cosmic::widget;

use crate::fl;
use crate::helpers::{compact_count, relative_time};
use crate::messages::Message;
use crate::nostr::models::display_name;
use crate::nostr::stream::{Had, Status, Stream, StreamLink};
use crate::views::components::link_preview::{Page, link_preview_height, page_card};
use crate::views::components::note_row::{RowContext, RowSizes};
use crate::views::components::video_box::video_box;

/// How tall the card of a stream is in a row set in `sizes`: as the
/// preview of a link is.
pub fn stream_card_height(sizes: RowSizes) -> f32 {
    link_preview_height(sizes)
}

/// What the card of `stream` says over what the stream is called, at
/// `now`, apart from that it is on: how many are there and how long ago
/// it started, of one that is on; or that it is to come, or over, and
/// whether there is anything kept of it to play.
fn over(stream: &Stream, now: u64) -> String {
    match stream.status(now) {
        Status::Live => {
            let watching = stream.watching.map(|watching| fl!("stream-watching", count = compact_count(watching)));
            let started = stream
                .starts
                .filter(|starts| *starts <= now)
                .map(|starts| fl!("stream-started", ago = relative_time(now, starts)));
            let said: Vec<String> = watching.into_iter().chain(started).collect();
            if said.is_empty() { fl!("stream-card") } else { said.join(" \u{b7} ") }
        }
        Status::Planned => fl!("stream-planned"),
        Status::Ended if stream.had(now).is_some() => fl!("stream-recorded"),
        Status::Ended => fl!("stream-ended"),
    }
}

/// The card of the stream `link` names, under a note that names it:
/// what `stream` says, if its event is at hand; or, once it was pressed
/// and has something to play, what plays that.
pub fn stream_card<'a>(link: &'a StreamLink, stream: Option<&'a Stream>, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { profiles, videos, now, .. } = *context;
    let Some(stream) = stream else {
        // Its event was not found: what its address calls it.
        let called = Some(link.identifier.as_str()).filter(|called| !called.is_empty());
        let unknown = Page {
            over: fl!("stream-card").into(),
            badge: None,
            title: called.map_or_else(|| Cow::Borrowed(link.label.as_str()), Cow::Borrowed),
            description: Some(fl!("stream-unknown").into()),
            leading: None,
            image: None,
            icon: None,
            more: false,
        };
        return page_card(unknown, context);
    };
    let plays = stream.plays(now);
    let whose = display_name(profiles, &stream.host);
    let title: Cow<'a, str> = match &stream.title {
        Some(title) => title.as_str().into(),
        None => fl!("stream-of", name = whose.as_ref()).into(),
    };
    // Played where its card was, once it was pressed: with the picture
    // that stands for it until it has one of its own.
    if let Some(url) = plays.filter(|url| videos.opened.contains(*url)) {
        return video_box(url, title, None, stream.image.as_slice(), false, context);
    }
    // What it is about, unless that is what it is called over again;
    // or else whose it is.
    let about = stream.summary.as_deref().filter(|summary| Some(*summary) != stream.title.as_deref());
    let card = page_card(
        Page {
            over: over(stream, now).into(),
            badge: (stream.status(now) == Status::Live).then(|| fl!("stream-live").into()),
            title,
            description: Some(about.map_or_else(|| fl!("stream-by", name = whose.as_ref()).into(), Cow::Borrowed)),
            leading: None,
            image: stream.image.as_deref(),
            icon: None,
            more: false,
        },
        context,
    );
    let pressed = match stream.had(now).filter(|_| !context.under_a_menu()) {
        Some(Had::Played(url)) => Message::VideoPress(url.to_string()),
        Some(Had::Opened(url)) => Message::OpenUrl(url.to_string()),
        None => return card,
    };
    widget::mouse_area(card).on_press(pressed).interaction(mouse::Interaction::Pointer).into()
}
