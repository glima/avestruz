// SPDX-License-Identifier: MIT

//! The bolt of lightning, as its surface shows it: the whole screen,
//! with nothing on it but the bolt. Where the bolt is not, the surface
//! is see-through, and the screen is as it was.
//!
//! The bolt is a picture as large as the surface, made for that size
//! (see [`crate::bolt::svg`]); it is the same picture for as long as the
//! strike lasts, so it is drawn once, and what changes is how strongly
//! it shows.

use cosmic::Element;
use cosmic::iced::Length;
use cosmic::iced::widget::svg::Handle;
use cosmic::widget;

use crate::bolt;
use crate::messages::Message;
use crate::state::Striking;

/// What the bolt's surface shows of `striking` now: nothing until the
/// strike has begun, and once it is over.
pub fn view_bolt(striking: &Striking) -> Element<'_, Message> {
    let Some(strength) = striking.began.and_then(|began| bolt::shown(began.elapsed())) else {
        return widget::Space::new().into();
    };
    let (place, seed) = (striking.place, striking.seed);
    // As large as the surface turns out to be: the picture is made for
    // that, and is the same picture at every look.
    widget::responsive(move |size| {
        let picture = Handle::from_memory(bolt::svg(size.width, size.height, place, seed).into_bytes());
        widget::svg(picture).width(Length::Fill).height(Length::Fill).opacity(strength).into()
    })
    .into()
}
