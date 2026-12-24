// SPDX-License-Identifier: MIT

//! Someone's picture, round, or what stands in for it.
//!
//! A picture that moves (a GIF, an animated WebP or PNG) moves here too,
//! wherever an avatar shows: it is drawn by what draws a picture in a
//! note (see [`Picture`]), which shows the frame whose turn it is, and
//! only while it is in view.

use cosmic::Element;
use cosmic::iced::{Alignment, Background, Border, Color, Length};
use cosmic::widget::{container, text};
use nostr_sdk::prelude::PublicKey;

use crate::images::{ImageShape, ImageState, ImageStore, LoadedImage};
use crate::views::components::Picture;

/// A colour of someone's own, from their public key: the same person is the
/// same colour everywhere, before their picture loads and if they have none.
/// Kept to the middle of the range so the white initial reads on it.
fn key_color(public_key: &PublicKey) -> Color {
    let bytes = public_key.to_bytes();
    let channel = |index: usize| 0.25 + 0.45 * f32::from(bytes.get(index).copied().unwrap_or(0)) / 255.0;
    Color::from_rgb(channel(0), channel(1), channel(2))
}

/// `loaded`, a picture that was asked for round
/// ([`ImageShape::Circle`]), `size` across: it comes as its middle
/// square with the corners already transparent, so it only has to be
/// drawn at `size`. One that moves shows the frame whose turn it is.
pub fn round_picture<'a, Message: Clone + 'a>(loaded: &LoadedImage, size: f32) -> Element<'a, Message> {
    container(Picture::new(loaded).filling()).width(Length::Fixed(size)).height(Length::Fixed(size)).into()
}

/// The picture at `picture`, round and `size` across. Until it has loaded,
/// or if there is none, a disc in the person's own colour with the initial
/// of `name`.
pub fn avatar<'a, Message: Clone + 'a>(
    images: &'a ImageStore,
    picture: Option<&str>,
    public_key: &PublicKey,
    name: &str,
    size: f32,
) -> Element<'a, Message> {
    if let Some(ImageState::Ready(loaded)) = picture.map(|url| images.get(url, ImageShape::Circle)) {
        return round_picture(loaded, size);
    }

    let initial: String = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    let fill = key_color(public_key);
    container(text(initial).size(size * 0.45).font(cosmic::font::bold()))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .class(cosmic::theme::Container::custom(move |_theme| container::Style {
            background: Some(Background::Color(fill)),
            text_color: Some(Color::WHITE),
            border: Border { radius: (size / 2.0).into(), ..Border::default() },
            ..Default::default()
        }))
        .into()
}

#[cfg(test)]
mod tests {
    use super::{avatar, key_color};
    use crate::images::{ImageRequest, ImageShape, ImageStore, LoadedImage};
    use cosmic::iced::core::widget::Tree;
    use cosmic::iced::core::{Event, Layout, Point, Rectangle, Shell, clipboard, layout, mouse, window};
    use cosmic::iced::{Length, Size};
    use cosmic::widget::image::Handle;
    use nostr_sdk::prelude::Keys;
    use std::time::{Duration, Instant};

    #[test]
    fn an_avatar_is_as_large_as_it_is_asked_for_and_one_that_moves_asks_for_its_next_frame() {
        let key = Keys::generate().public_key();
        let (mut images, _asked) = ImageStore::new(1_000_000);
        let at = |url: &str| ImageRequest { url: url.to_string(), shape: ImageShape::Circle };
        let frame = || Handle::from_rgba(8, 8, vec![255; 8 * 8 * 4]);
        images.finish(at("https://example.com/still.png"), Ok(LoadedImage::still(frame(), 300, 300)));
        let moving = LoadedImage::moving(vec![(frame(), 100), (frame(), 250)], 300, 300).unwrap();
        images.finish(at("https://example.com/moving.gif"), Ok(moving));

        let renderer = crate::views::components::testing::renderer();
        let room = Rectangle::new(Point::ORIGIN, Size::new(400.0, 400.0));
        // How large the avatar with the picture at `url` is, and when
        // it asks to be drawn again once it is told a frame is to be,
        // if it is where `viewport` shows.
        let told = |url: Option<&str>, viewport: Rectangle| {
            let mut shown: cosmic::Element<'_, ()> = avatar(&images, url, &key, "Somebody", 40.0);
            assert_eq!(shown.as_widget().size().width, Length::Fixed(40.0));
            let mut tree = Tree::new(&shown);
            let node = shown.as_widget_mut().layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, room.size()));
            let now = Instant::now();
            let mut said = Vec::new();
            let mut shell = Shell::new(&mut said);
            shown.as_widget_mut().update(
                &mut tree,
                &Event::Window(window::Event::RedrawRequested(now)),
                Layout::new(&node),
                mouse::Cursor::Unavailable,
                &renderer,
                &mut clipboard::Null,
                &mut shell,
                &viewport,
            );
            let again = match shell.redraw_request() {
                window::RedrawRequest::At(then) => Some(then.saturating_duration_since(now)),
                window::RedrawRequest::NextFrame => Some(Duration::ZERO),
                window::RedrawRequest::Wait => None,
            };
            assert!(said.is_empty(), "no message is sent for it");
            (node.size(), again)
        };

        // One that moves: when its next frame is due, which is within
        // the longest of them.
        let (size, again) = told(Some("https://example.com/moving.gif"), room);
        assert_eq!(size, Size::new(40.0, 40.0));
        assert!(again.is_some_and(|again| again > Duration::ZERO && again <= Duration::from_millis(250)), "{again:?}");
        // Not while it is out of view.
        let elsewhere = Rectangle::new(Point::new(0.0, 1_000.0), room.size());
        assert_eq!(told(Some("https://example.com/moving.gif"), elsewhere), (Size::new(40.0, 40.0), None));
        // One that does not move, one that is not here yet and no
        // picture at all are as large, and ask for nothing.
        for url in [Some("https://example.com/still.png"), Some("https://example.com/not-here.png"), None] {
            assert_eq!(told(url, room), (Size::new(40.0, 40.0), None), "{url:?}");
        }
    }

    #[test]
    fn a_key_always_gives_the_same_colour_and_one_white_reads_on() {
        for _ in 0..50 {
            let key = Keys::generate().public_key();
            let color = key_color(&key);
            assert_eq!(color, key_color(&key));
            for channel in [color.r, color.g, color.b] {
                assert!((0.25..=0.7).contains(&channel), "{channel}");
            }
        }
    }
}
