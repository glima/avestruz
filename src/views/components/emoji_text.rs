// SPDX-License-Identifier: MIT

//! Text with pictures in its lines: the emoji a note brings with it
//! (NIP-30), each where its short code stood.
//!
//! The toolkit's text has no room for a picture in a line. So the text
//! is laid out with a letter kept blank where each emoji stands (see
//! [`place`]), and the pictures are laid over those letters: this widget
//! is the text, and over it one small picture for each emoji that has
//! come. The text wraps as it would with a letter there, the emoji with
//! it, and its lines are no taller for it: an emoji is as tall as a line
//! and no taller.
//!
//! Where the blank letters ended up is asked of the text as it was laid
//! out. The toolkit's text widget keeps that to itself, so the same
//! text is laid out here once more, in the same room, for the asking
//! alone. Only text that has an emoji in it pays for that: text without
//! is the toolkit's widget and nothing else.
//!
//! An emoji that has not come yet leaves its place empty, and one that
//! never will is written as it was (that is seen to by whoever makes the
//! text).
//!
//! A note's text is made of its pieces by its row. What is no note is
//! made here ([`with_emoji`]): a name, what somebody says about
//! themselves, the one line that stands for a note. Text of those that
//! has no emoji in it is not made here at all: it stays what it was.

use cosmic::iced::core::layout;
use cosmic::iced::core::mouse;
use cosmic::iced::core::renderer;
use cosmic::iced::core::text::{self, Paragraph as _, Span};
use cosmic::iced::core::widget::tree::{self, Tree};
use std::collections::HashMap;
use std::convert::Infallible;

use cosmic::iced::core::{
    Clipboard, Color, Event, Font, Layout, Length, Pixels, Point, Rectangle, Shell, Size, Widget, alignment,
};
use cosmic::iced::widget::text::{LineHeight, Shaping, Wrapping};
use cosmic::iced::widget::{rich_text, span};
use nostr_sdk::prelude::PublicKey;

use crate::images::{ImageShape, ImageState, ImageStore, LoadedImage};
use crate::nostr::content::{CustomEmoji, Written};
use crate::nostr::models::{Profile, display_name};
use crate::views::components::Picture;

/// What the text is laid out by, as the renderer has it.
type Paragraph = <cosmic::Renderer as text::Renderer>::Paragraph;

/// The letter that keeps an emoji's place in a line: a dash as wide as
/// the text is tall, in every face there is, which is no blank space, so
/// that a line is neither broken for it nor ends without it.
const KEEPS_PLACE: &str = "\u{2014}";

/// How many times as large as the text the letter that keeps an emoji's
/// place is set: a little less than a line of the text is tall, so that
/// an emoji is larger than a letter and yet clear of the one on the line
/// under it.
const TIMES_THE_TEXT: f32 = 1.2;

/// What keeps the place of an emoji in a line of text of `size`: a letter
/// nobody sees, as wide as a line is tall, on a line no taller than the
/// text's own.
pub fn place<'a, Link>(size: u16) -> Span<'a, Link> {
    let size = f32::from(size);
    span(KEEPS_PLACE)
        .size(size * TIMES_THE_TEXT)
        .line_height(LineHeight::Absolute(Pixels(LineHeight::default().to_absolute(Pixels(size)).0)))
        .color(Color::TRANSPARENT)
}

/// The emoji whose picture is at `url`, on its own: what a reaction says
/// that brings one. In room `side` across and down, which it has from the
/// first: empty until the picture has come, and with `otherwise` in it if
/// it never will.
pub fn alone<'a, Message: Clone + 'a>(
    images: &'a ImageStore,
    url: &str,
    side: f32,
    otherwise: impl FnOnce() -> cosmic::Element<'a, Message>,
) -> cosmic::Element<'a, Message> {
    let shown: cosmic::Element<'a, Message> = match images.get(url, ImageShape::Emoji) {
        ImageState::Ready(picture) => Picture::new(picture).filling().into(),
        ImageState::Loading => cosmic::widget::Space::new().into(),
        ImageState::Failed => otherwise(),
    };
    cosmic::widget::container(shown).center_x(Length::Fixed(side)).center_y(Length::Fixed(side)).into()
}

/// How text that may have emoji in it is set: how large, in which face
/// and colour, whether it wraps, and how wide it is.
#[derive(Debug, Clone, Copy)]
pub struct Set {
    pub size: u16,
    pub font: Font,
    /// The colour of its letters, if not the one text has.
    pub color: Option<Color>,
    pub wrapping: Wrapping,
    pub width: Length,
}

/// `said`, set as `set` says, with the emoji of `own` that are written
/// in it each as its picture, as far as those have come (see the
/// [module docs](self)). `None` if none is written in it: it is then
/// text like any other, and whoever asks shows it as they always did.
pub fn with_emoji<'a, Message: Clone + 'a>(
    said: &str,
    own: &[CustomEmoji],
    images: &'a ImageStore,
    set: Set,
) -> Option<cosmic::Element<'a, Message>> {
    let pieces = CustomEmoji::pieces(said, own);
    if !pieces.iter().any(|piece| matches!(piece, Written::Emoji(_))) {
        return None;
    }
    let lettered = |words: String| span(words).font(set.font).color_maybe(set.color);
    let mut spans: Vec<Span<'a, Infallible>> = Vec::with_capacity(pieces.len());
    let mut pictures = Vec::new();
    for piece in pieces {
        let shown = match piece {
            Written::Text(words) => lettered(words.to_string()),
            Written::Emoji(emoji) => match images.get(&emoji.url, ImageShape::Emoji) {
                ImageState::Ready(picture) => {
                    pictures.push((spans.len(), picture));
                    place(set.size)
                }
                ImageState::Loading => place(set.size),
                ImageState::Failed => lettered(emoji.written()),
            },
        };
        spans.push(shown);
    }
    // Nothing in it leads anywhere: there is no link to follow.
    let follow = |never: Infallible| match never {};
    Some(EmojiText::new(spans, set.size, set.width, set.wrapping, follow, pictures).into())
}

/// The name `person` goes by, on one line that is cut where it does not
/// fit, in text of `size` and in `font`: with the emoji of their own it
/// is written with, if it is written with any.
pub fn name<'a, Message: Clone + 'a>(
    profiles: &HashMap<PublicKey, Profile>,
    images: &'a ImageStore,
    person: &PublicKey,
    size: u16,
    font: Font,
) -> cosmic::Element<'a, Message> {
    let set = Set { size, font, color: None, wrapping: Wrapping::None, width: Length::Shrink };
    profiles.get(person).and_then(|profile| with_emoji(profile.name.as_deref()?, &profile.emoji, images, set)).unwrap_or_else(
        || {
            let plain = display_name(profiles, person).into_owned();
            cosmic::widget::text(plain).size(size).font(font).wrapping(Wrapping::None).into()
        },
    )
}

/// The text as it was last laid out here, to be asked where its letters
/// are.
struct Places<Link> {
    spans: Vec<Span<'static, Link>>,
    paragraph: Paragraph,
}

/// Text with the emoji of a note in its lines. See the [module docs](self).
pub struct EmojiText<'a, Link, Message> {
    /// What it says: the same spans the text was made of.
    spans: Vec<Span<'a, Link>>,
    size: Pixels,
    width: Length,
    wrapping: Wrapping,
    /// The text, and after it the picture of each emoji that has come.
    children: Vec<cosmic::Element<'a, Message>>,
    /// Which span keeps the place of each of those pictures.
    places: Vec<usize>,
}

impl<'a, Link, Message> EmojiText<'a, Link, Message>
where
    Link: Clone + PartialEq + 'static,
    Message: Clone + 'a,
{
    /// `spans` as text of `size`, `width` wide, wrapped as `wrapping`
    /// says where it does not fit, a click on a link in it saying what
    /// `follow` makes of it; and `emoji`, each the picture of one and
    /// which span keeps its place (see [`place`]).
    pub fn new(
        spans: Vec<Span<'a, Link>>,
        size: u16,
        width: Length,
        wrapping: Wrapping,
        follow: impl Fn(Link) -> Message + 'a,
        emoji: impl IntoIterator<Item = (usize, &'a LoadedImage)>,
    ) -> Self {
        let text = rich_text(spans.clone()).size(size).wrapping(wrapping).width(width).on_link_click(follow);
        let mut children = vec![text.into()];
        let mut places = Vec::new();
        for (place, picture) in emoji {
            children.push(Picture::new(picture).filling().into());
            places.push(place);
        }
        Self { spans, size: Pixels(f32::from(size)), width, wrapping, children, places }
    }
}

impl<Link, Message> Widget<Message, cosmic::Theme, cosmic::Renderer> for EmojiText<'_, Link, Message>
where
    Link: Clone + PartialEq + 'static,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Places<Link>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Places::<Link> { spans: Vec::new(), paragraph: Paragraph::default() })
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &cosmic::Renderer, limits: &layout::Limits) -> layout::Node {
        use cosmic::iced::core::text::Renderer as _;

        let (state, trees) = (&mut tree.state, &mut tree.children);
        let mut children = self.children.iter_mut().zip(trees.iter_mut());
        let Some((said, said_tree)) = children.next() else {
            return layout::Node::new(Size::ZERO);
        };
        let said = said.as_widget_mut().layout(said_tree, renderer, limits);

        // The same text, in the same room, as the toolkit's widget just
        // laid it out: the room is what it takes it to be.
        let bounds = limits.width(self.width).height(Length::Shrink).max();
        let laid_out = text::Text {
            content: (),
            bounds,
            size: self.size,
            line_height: LineHeight::default(),
            font: renderer.default_font(),
            align_x: text::Alignment::Default,
            align_y: alignment::Vertical::Top,
            shaping: Shaping::Advanced,
            wrapping: self.wrapping,
            ellipsize: text::Ellipsize::default(),
        };
        let places = state.downcast_mut::<Places<Link>>();
        let anew = if places.spans == self.spans {
            match places.paragraph.compare(laid_out) {
                text::Difference::None => false,
                text::Difference::Bounds => {
                    places.paragraph.resize(bounds);
                    false
                }
                text::Difference::Shape => true,
            }
        } else {
            places.spans = self.spans.iter().cloned().map(Span::to_static).collect();
            true
        };
        if anew {
            places.paragraph = Paragraph::with_spans(laid_out.with_content(self.spans.as_slice()));
        }

        // Each picture in the middle of the letter that keeps its place,
        // as large as the letter has room for.
        let size = said.size();
        let mut nodes = vec![said];
        for ((picture, picture_tree), place) in children.zip(&self.places) {
            let node = match places.paragraph.span_bounds(*place).first() {
                Some(letter) => {
                    let room = layout::Limits::new(Size::ZERO, letter.size());
                    let node = picture.as_widget_mut().layout(picture_tree, renderer, &room);
                    let leaves = letter.size() - node.size();
                    node.move_to(Point::new(letter.x + leaves.width / 2.0, letter.y + leaves.height / 2.0))
                }
                // Not in what shows of the text: nowhere.
                None => layout::Node::new(Size::ZERO),
            };
            nodes.push(node);
        }
        layout::Node::with_children(size, nodes)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &cosmic::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // The text hears of a click on a link in it, and a picture that
        // moves of every frame drawn.
        for ((child, tree), layout) in self.children.iter_mut().zip(&mut tree.children).zip(layout.children()) {
            child.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &cosmic::Renderer,
    ) -> mouse::Interaction {
        // What the text makes of where the pointer is: a link, or not.
        match (self.children.first(), tree.children.first(), layout.children().next()) {
            (Some(said), Some(tree), Some(layout)) => {
                said.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
            }
            _ => mouse::Interaction::None,
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut cosmic::Renderer,
        theme: &cosmic::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        for ((child, tree), layout) in self.children.iter().zip(&tree.children).zip(layout.children()) {
            child.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    }
}

impl<'a, Link, Message> From<EmojiText<'a, Link, Message>> for cosmic::Element<'a, Message>
where
    Link: Clone + PartialEq + 'static,
    Message: 'a,
{
    fn from(text: EmojiText<'a, Link, Message>) -> Self {
        cosmic::Element::new(text)
    }
}

#[cfg(test)]
mod tests {
    use super::{EmojiText, TIMES_THE_TEXT, place};
    use crate::images::LoadedImage;
    use cosmic::iced::core::renderer::{Headless, Style};
    use cosmic::iced::core::widget::Tree;
    use cosmic::iced::core::{Rectangle, layout};
    use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
    use cosmic::iced::widget::text::{LineHeight, Span, Wrapping};
    use cosmic::iced::widget::{rich_text, span};
    use cosmic::iced::{Color, Length, Pixels, Size, mouse};
    use cosmic::widget::image::Handle;

    const SIZE: u16 = 13;
    const WIDTH: f32 = 300.0;

    /// A picture `width` by `height`, red all over.
    fn red(width: u32, height: u32) -> LoadedImage {
        LoadedImage::still(Handle::from_rgba(width, height, [255, 0, 0, 255].repeat((width * height) as usize)), width, height)
    }

    /// How tall a line of the text is.
    fn line() -> f32 {
        LineHeight::default().to_absolute(Pixels(f32::from(SIZE))).0
    }

    /// How large `spans` lay out as text [`WIDTH`] wide with `emoji` in
    /// it, and where each of those is.
    fn laid_out(spans: Vec<Span<'_, ()>>, emoji: &[(usize, &LoadedImage)]) -> (Size, Vec<Rectangle>) {
        let renderer = crate::views::components::testing::renderer();
        let mut text: cosmic::Element<'_, ()> =
            EmojiText::new(spans, SIZE, Length::Fill, Wrapping::WordOrGlyph, |()| (), emoji.iter().copied()).into();
        let mut tree = Tree::new(&text);
        let node = text.as_widget_mut().layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, Size::new(WIDTH, 2_000.0)));
        (node.size(), node.children().iter().skip(1).map(layout::Node::bounds).collect())
    }

    /// How tall `spans` lay out as the toolkit's own text, as wide.
    fn plain_height(spans: Vec<Span<'_, ()>>) -> f32 {
        let renderer = crate::views::components::testing::renderer();
        let mut text: cosmic::Element<'_, ()> = rich_text(spans).size(SIZE).width(Length::Fill).into();
        let mut tree = Tree::new(&text);
        text.as_widget_mut()
            .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, Size::new(WIDTH, 2_000.0)))
            .size()
            .height
    }

    #[test]
    fn an_emoji_stands_in_its_line_and_makes_it_no_taller() {
        let picture = red(48, 48);
        let spans = || vec![span("Ideas? "), place(SIZE), span(" and more")];
        let (size, emoji) = laid_out(spans(), &[(1, &picture)]);
        // One line, as tall as one of text alone.
        assert_eq!(size.height, plain_height(vec![span("Ideas? xx and more")]));
        assert!((size.height - line()).abs() < 0.5, "{size:?}");
        // The emoji is on it, after the words before it, square, larger
        // than a letter and no taller than the line.
        let [emoji] = emoji.as_slice() else { panic!("one emoji: {emoji:?}") };
        assert!(emoji.x > 30.0 && emoji.x + emoji.width < 90.0, "{emoji:?}");
        assert!(emoji.y >= 0.0 && emoji.y + emoji.height <= size.height + 0.01, "{emoji:?}");
        assert!((emoji.width - emoji.height).abs() < 0.01, "{emoji:?}");
        let side = f32::from(SIZE) * TIMES_THE_TEXT;
        assert!(emoji.width > f32::from(SIZE) && emoji.width <= side + 0.01, "{emoji:?}: the dash is {side} wide at the most");
        // One that has not come keeps its place: the text is as large.
        assert_eq!(laid_out(spans(), &[]), (size, vec![]));
    }

    #[test]
    fn emoji_wrap_with_the_text_each_onto_its_own_line() {
        let picture = red(20, 20);
        let words = "some words that fill the line up to where it has to be broken ";
        let spans = vec![span(words), place(SIZE), span(words), place(SIZE), span(words), place(SIZE)];
        let (size, emoji) = laid_out(spans, &[(1, &picture), (3, &picture), (5, &picture)]);
        let lines = (size.height / line()).round();
        assert!(lines >= 4.0 && (size.height - lines * line()).abs() < 0.5, "{size:?}: whole lines, none taller");
        // Each further down than the one before, in the text's width, and
        // inside a line.
        assert_eq!(emoji.len(), 3);
        assert!(emoji.windows(2).all(|pair| pair[1].y > pair[0].y), "{emoji:?}");
        for emoji in &emoji {
            assert!(emoji.x >= 0.0 && emoji.x + emoji.width <= WIDTH + 0.01, "{emoji:?}");
            let (top, bottom) = (emoji.y / line(), (emoji.y + emoji.height) / line());
            assert!(bottom - top.floor() <= 1.01, "{emoji:?} is on one line");
        }
    }

    #[test]
    fn an_emoji_is_whole_in_the_room_of_a_letter_whatever_its_shape() {
        let (wide, tall, small) = (red(96, 32), red(32, 96), red(8, 8));
        let spans = vec![place(SIZE), span(" "), place(SIZE), span(" "), place(SIZE)];
        let (_, emoji) = laid_out(spans, &[(0, &wide), (2, &tall), (4, &small)]);
        let [wide, tall, small] = emoji.as_slice() else { panic!("three emoji: {emoji:?}") };
        assert!((wide.width / wide.height - 3.0).abs() < 0.01, "{wide:?}");
        assert!((tall.height / tall.width - 3.0).abs() < 0.01, "{tall:?}");
        // A small one is as large as any: it is what the line has room for.
        assert!((small.width - wide.width).abs() < 0.01 && (small.width - small.height).abs() < 0.01, "{small:?}");
        assert!(tall.height <= line() + 0.01);
    }

    #[test]
    fn the_letter_that_keeps_its_place_is_not_seen_and_the_picture_is() {
        let picture = red(48, 48);
        // What is drawn of `spans` with `emoji` in it: how many points are
        // red, and how many are anything but the background.
        let drawn = |emoji: &[(usize, &LoadedImage)]| {
            let spans: Vec<Span<'_, ()>> = vec![place(SIZE)];
            let text: cosmic::Element<'_, ()> =
                EmojiText::new(spans, SIZE, Length::Fill, Wrapping::WordOrGlyph, |()| (), emoji.iter().copied()).into();
            let mut renderer = crate::views::components::testing::renderer();
            let mut interface = UserInterface::build(text, Size::new(60.0, 30.0), Cache::default(), &mut renderer);
            let style = Style { icon_color: Color::WHITE, text_color: Color::WHITE, scale_factor: 1.0 };
            interface.draw(&mut renderer, &cosmic::Theme::dark(), &style, mouse::Cursor::Unavailable);
            let pixels = renderer.screenshot(Size::new(60, 30), 1.0, Color::BLACK);
            let red = pixels.chunks_exact(4).filter(|pixel| pixel[0] > 200 && pixel[1] < 40 && pixel[2] < 40).count();
            let any = pixels.chunks_exact(4).filter(|pixel| pixel[..3] != [0, 0, 0]).count();
            (red, any)
        };
        // Until its picture comes, nothing: the dash is there and unseen.
        assert_eq!(drawn(&[]), (0, 0));
        // Then the picture, about as large as a line is tall, and nothing else.
        let (red, any) = drawn(&[(0, &picture)]);
        assert!((150..=17 * 17).contains(&red), "{red} points of it");
        assert!(any <= red + 70, "{any} points drawn, {red} of them the picture: only its edge is anything else");
    }

    #[test]
    fn what_is_no_note_shows_its_emoji_too_and_is_left_alone_if_it_has_none() {
        use super::{Set, name, with_emoji};
        use crate::images::{ImageRequest, ImageShape, ImageStore};
        use crate::nostr::content::CustomEmoji;
        use crate::nostr::models::Profile;
        use nostr_sdk::prelude::Keys;
        use std::collections::HashMap;

        let cat = CustomEmoji { shortcode: "cat".into(), url: "https://example.com/cat.png".into() };
        let mut images = ImageStore::new(1_000_000).0;
        let request = ImageRequest { url: cat.url.clone(), shape: ImageShape::Emoji };
        images.begin(&request);
        images.finish(request, Ok(red(32, 32)));
        let set = Set { size: SIZE, font: cosmic::font::bold(), color: None, wrapping: Wrapping::None, width: Length::Shrink };
        let height = |mut text: cosmic::Element<'_, ()>| {
            let renderer = crate::views::components::testing::renderer();
            let mut tree = Tree::new(&text);
            let limits = layout::Limits::new(Size::ZERO, Size::new(WIDTH, 2_000.0));
            text.as_widget_mut().layout(&mut tree, &renderer, &limits).size()
        };

        // None in it, or none of its own: not made here.
        assert!(with_emoji::<()>("liminal :cat:", &[], &images, set).is_none());
        assert!(with_emoji::<()>("liminal :dog:", std::slice::from_ref(&cat), &images, set).is_none());
        // One in it: a line as tall as any, and wider than the words alone.
        let with = height(with_emoji("liminal :cat:", std::slice::from_ref(&cat), &images, set).unwrap());
        let words = height(cosmic::widget::text("liminal").size(SIZE).font(cosmic::font::bold()).into());
        assert_eq!(with.height, words.height);
        assert!(with.width > words.width + f32::from(SIZE) && with.width < words.width + 2.5 * f32::from(SIZE), "{with:?}");

        // A name is one line however long, with its emoji or as plain
        // words, whoever it is of.
        let (them, nobody) = (Keys::generate().public_key(), Keys::generate().public_key());
        let long = format!("{} :cat:", "a very long name ".repeat(20));
        let profile = Profile { name: Some(long), emoji: vec![cat], ..Profile::default() };
        let profiles = HashMap::from([(them, profile)]);
        for person in [them, nobody] {
            let line = height(name(&profiles, &images, &person, SIZE, cosmic::font::bold()));
            assert_eq!(line.height, words.height);
        }
    }
}
