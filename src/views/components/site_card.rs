// SPDX-License-Identifier: MIT

//! A website kept on Nostr (NIP-5A) where it is shown: a card, in the
//! row of the event that is one and under a note that names one.
//!
//! The card is the one the preview of a link has, and as tall, whether
//! the site's manifest is at hand or not, so that a row is as tall
//! before the manifest is found as after. With the manifest it says what
//! the site is called and what it is about; without, what its address
//! calls it. Pressed, it opens the site in the browser, on a host on the
//! web that has it (see [`crate::handlers::site`]).

use cosmic::Element;
use cosmic::iced::mouse;
use cosmic::widget;
use nostr_sdk::prelude::PublicKey;

use crate::fl;
use crate::messages::Message;
use crate::nostr::models::display_name;
use crate::nostr::site::{Site, SiteLink, Which};
use crate::views::components::link_preview::{Page, link_preview_height, page_card};
use crate::views::components::note_row::{RowContext, RowSizes};

/// How tall the card of a site is in a row set in `sizes`: as the
/// preview of a link is.
pub fn site_card_height(sizes: RowSizes) -> f32 {
    link_preview_height(sizes)
}

/// The card of a site of `author`'s, called `name` if it has a name,
/// which is what `site` says if its manifest is at hand, and which hosts
/// on the web know as `label` if they can know it at all. Under a note
/// that names it, whose it is is said too (`by`): in its own row that
/// stands over it.
fn card<'a>(
    author: &PublicKey,
    name: Option<&'a str>,
    site: Option<&'a Site>,
    label: Option<String>,
    by: bool,
    context: &RowContext<'a>,
) -> Element<'a, Message> {
    let whose = display_name(context.profiles, author);
    let opening = label.as_deref().is_some_and(|label| context.site_opening == Some(label));
    let snapshot = site.is_some_and(|site| matches!(site.which, Which::Snapshot(_)));
    let over = match (opening, site) {
        (true, _) => fl!("site-opening"),
        (false, Some(site)) if snapshot && by => fl!("site-snapshot-by", name = whose.as_ref(), files = site.files),
        (false, Some(site)) if snapshot => fl!("site-snapshot", files = site.files),
        (false, Some(site)) if by => fl!("site-card-by", name = whose.as_ref(), files = site.files),
        (false, Some(site)) => fl!("site-card", files = site.files),
        (false, None) => fl!("site-card-unknown", name = whose.as_ref()),
    };
    // What it says it is called; or what its address calls it; or, of
    // one that has no name, whose it is.
    let title = site
        .and_then(|site| site.title.as_deref())
        .or(name)
        .map_or_else(|| fl!("site-of", name = whose.as_ref()).into(), Into::into);
    let card = page_card(
        Page {
            over: over.into(),
            badge: None,
            title,
            description: site.and_then(|site| site.description.as_deref()).map(Into::into),
            leading: None,
            image: None,
            icon: None,
            more: false,
        },
        context,
    );
    match label {
        Some(label) if !context.under_a_menu() => {
            widget::mouse_area(card).on_press(Message::OpenSite(label)).interaction(mouse::Interaction::Pointer).into()
        }
        _ => card,
    }
}

/// The card of the site `link` names, under a note that names it: what
/// `site` says, if its manifest is at hand.
pub fn site_card<'a>(link: &'a SiteLink, site: Option<&'a Site>, context: &RowContext<'a>) -> Element<'a, Message> {
    card(&link.author, link.identifier.as_deref(), site, link.host_label(), true, context)
}

/// The card of `site`, in the row of the event that is it.
pub fn own_site_card<'a>(site: &'a Site, context: &RowContext<'a>) -> Element<'a, Message> {
    card(&site.author, site.name(), Some(site), site.host_label(), false, context)
}
