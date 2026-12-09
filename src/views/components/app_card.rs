// SPDX-License-Identifier: MIT

//! An app that says what it is on Nostr (NIP-89) where it is shown: a
//! card under a note that names it.
//!
//! The card is the one the preview of a link has, and as tall, whether
//! what the app says is at hand or not, so that a row is as tall before
//! that is found as after. With it, the card has the app's name and what
//! it says it is, and over them who speaks for it and what sorts of
//! thing it is; without, what its address calls it. At its left end is
//! the app's picture, round as a person's is, or a disc with its
//! initial until there is one. Pressed, it opens the app's website in
//! the browser, if it gives one.

use cosmic::Element;
use cosmic::iced::mouse;
use cosmic::widget;

use crate::fl;
use crate::messages::Message;
use crate::nostr::app::{App, AppLink};
use crate::nostr::models::display_name;
use crate::views::components::avatar::avatar;
use crate::views::components::link_preview::{Page, link_preview_height, page_card, page_icon_size};
use crate::views::components::note_row::{RowContext, RowSizes};

/// How tall the card of an app is in a row set in `sizes`: as the
/// preview of a link is.
pub fn app_card_height(sizes: RowSizes) -> f32 {
    link_preview_height(sizes)
}

/// The card of the app `link` names, under a note that names it: what
/// `app` says, if that is at hand.
pub fn app_card<'a>(link: &'a AppLink, app: Option<&'a App>, context: &RowContext<'a>) -> Element<'a, Message> {
    let whose = display_name(context.profiles, &link.address.author);
    let over = match app {
        Some(app) if !app.topics.is_empty() => {
            fl!("app-card-topics", name = whose.as_ref(), topics = app.topics.join(", "))
        }
        Some(_) => fl!("app-card", name = whose.as_ref()),
        None => fl!("app-card-unknown", name = whose.as_ref()),
    };
    let said = app.map(|app| &app.said);
    let title: std::borrow::Cow<'a, str> =
        said.and_then(|said| said.name.as_deref()).map_or_else(|| link.called().into(), Into::into);
    let picture = said.and_then(|said| said.picture.as_deref());
    let icon = avatar(context.images, picture, &link.address.author, &title, page_icon_size(context.sizes));
    let card = page_card(
        Page {
            over: over.into(),
            title,
            description: said.and_then(|said| said.about.as_deref()),
            image: None,
            icon: Some(icon),
        },
        context,
    );
    match said.and_then(|said| said.website.as_ref()) {
        Some(website) if !context.under_a_menu() => widget::mouse_area(card)
            .on_press(Message::OpenUrl(website.url.clone()))
            .interaction(mouse::Interaction::Pointer)
            .into(),
        _ => card,
    }
}
