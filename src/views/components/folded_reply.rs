// SPDX-License-Identifier: MIT

//! The row of a note that is folded: one from outside the account's
//! network, in a thread (see [`crate::nostr::thread`]) or among what the
//! account is told of (see [`crate::nostr::notifications`]).
//!
//! It says who wrote the note and why it is folded, and nothing of what
//! it says: an answer
//! from outside the network is, as often as not, somebody selling
//! something. A click anywhere on it shows it in full.
//!
//! Nor is the picture of whoever wrote it fetched, which would tell
//! their server that the answer was seen: they have the disc with their
//! initial that everybody has until their picture is there.
//!
//! The row is one height, whoever wrote it and whatever is under it,
//! and that is known before it is laid out
//! ([`folded_reply_height`]): a list that counts on it never moves.

use cosmic::iced::core::text::Wrapping;
use cosmic::iced::widget::svg;
use cosmic::iced::{Alignment, Color, Length, mouse};
use cosmic::prelude::*;
use cosmic::widget::{self, container, icon, text};

use crate::fl;
use crate::messages::Message;
use crate::nostr::models::{Note, display_name};
use crate::views::components::emoji_text;
use crate::views::components::note_row::{
    NOTE_ACTION_DIM, NOTE_AVATAR_GAP, NOTE_AVATAR_SIZE, NOTE_DIVIDER_HEIGHT, NOTE_PADDING_TOP, NOTE_SPACING, RowContext,
    RowSizes, line_height,
};
use crate::views::components::{avatar, shield_icon};

/// How tall what a folded row says is, set in `sizes`: the picture, or
/// the two lines beside it, whichever is taller.
fn said_height(sizes: RowSizes) -> f32 {
    NOTE_AVATAR_SIZE.max(line_height(sizes.name()) + line_height(sizes.time()))
}

/// How tall the row of a folded answer is, set in `sizes`: what it says,
/// with the room over it and the line under it that every row has.
pub fn folded_reply_height(sizes: RowSizes) -> f32 {
    f32::from(NOTE_PADDING_TOP) + said_height(sizes) + f32::from(NOTE_SPACING) + NOTE_DIVIDER_HEIGHT
}

/// The row of `note`, which somebody outside the account's network
/// wrote: who wrote it, that it is from outside the network, and at its
/// end `beside`, in small print: in a thread, how many answers are out
/// of sight under it; among the notifications, when it was written. A
/// click shows it in full, but not while a menu is open over the list.
pub fn folded_reply<'a>(note: &'a Note, beside: String, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { profiles, images, sizes, .. } = *context;
    let on_background: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let quiet = Color { a: NOTE_ACTION_DIM, ..on_background };
    let quietly = move |handle: icon::Handle| {
        icon::icon(handle).size(sizes.time()).class(cosmic::theme::Svg::custom(move |_theme| svg::Style { color: Some(quiet) }))
    };
    let small = |said: String| text(said).size(sizes.time()).wrapping(Wrapping::None).class(cosmic::theme::Text::Color(quiet));

    let name = display_name(profiles, &note.author);
    let picture = avatar(images, None, &note.author, &name, NOTE_AVATAR_SIZE);
    let why = widget::Row::new()
        .push(quietly(shield_icon()))
        .push(small(fl!("thread-outside-network")))
        .spacing(4)
        .align_y(Alignment::Center);
    let who = widget::Column::new()
        .push(emoji_text::name(profiles, images, &note.author, sizes.name(), cosmic::font::bold()))
        .push(why);
    let said = widget::Row::new()
        .push(picture)
        // The name takes the room the rest leaves, and is cut rather
        // than wrapped when it doesn't fit.
        .push(container(who).width(Length::Fill).clip(true))
        .push(small(beside))
        .push(quietly(icon::from_name("pan-down-symbolic").handle()))
        .spacing(NOTE_AVATAR_GAP)
        .align_y(Alignment::Center);

    let row = widget::Column::new()
        .push(container(said).height(Length::Fixed(said_height(sizes))).align_y(Alignment::Center).clip(true))
        .push(widget::divider::horizontal::default())
        .spacing(NOTE_SPACING)
        .padding([NOTE_PADDING_TOP, 0, 0, 0])
        .width(Length::Fill);
    let area = widget::mouse_area(row);
    if context.under_a_menu() {
        area.into()
    } else {
        area.on_press(Message::ShowReply(note.id)).interaction(mouse::Interaction::Pointer).into()
    }
}
