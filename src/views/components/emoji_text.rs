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
//! Somebody a note names stands in its lines as a pill: their picture,
//! small and round, and their name, on a faint ground with a line
//! around it. The picture is laid over a blank letter as an emoji is
//! ([`EmojiText::with`]); the name is text like the rest, so it wraps
//! with it; and the ground is drawn here, under the text, around the
//! letters that are the pill's ([`EmojiText::pills`]). A pill is never
//! on two lines: nothing in it is where a line may break
//! ([`unbroken`]), so that it goes to the next line whole, and a name
//! too long for that is cut, its last letters fading out, not broken.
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
use std::ops::Range;

use cosmic::iced::core::{
    Border, Clipboard, Color, Event, Font, Layout, Length, Pixels, Point, Rectangle, Shell, Size, Widget, alignment,
};
use cosmic::iced::font::Weight;
use cosmic::iced::widget::text::{LineHeight, Shaping, Wrapping};
use cosmic::iced::widget::{rich_text, span};
use nostr_sdk::prelude::PublicKey;
use unicode_segmentation::UnicodeSegmentation;

use crate::images::{ImageShape, ImageState, ImageStore, LoadedImage};
use crate::nostr::content::{CustomEmoji, Written};
use crate::nostr::mentions::{self, Named};
use crate::nostr::models::{Profile, display_name};
use crate::views::components::{Picture, avatar};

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

/// How many letters of a name a pill shows at the most: a longer one is
/// cut there, so that a pill is never wider than a line.
pub const PILL_NAME_MAX: usize = 24;

/// How much of the colour of the text the last letters of a name that
/// was cut are set in, each in turn: they fade out, which is what says
/// that there was more.
pub const PILL_FADE: [f32; 4] = [0.7, 0.5, 0.3, 0.15];

/// What keeps two letters on one line: nothing shows of it.
const JOINS: char = '\u{2060}';

/// A space no line breaks at.
const KEEPS_TOGETHER: &str = "\u{a0}";

/// How far inside the line it is on a pill's ground ends, above and
/// below, in times the size of the text: two pills, one over the other,
/// do not touch.
const PILL_INSET: f32 = 0.075;

/// How far over the line its letters stand on the middle of a name is,
/// to whoever looks at it, in times the size of the text: between the
/// middle of a capital and the middle of a small letter, which most
/// of a name is. A line of text is taller over that line than under
/// it, for the letters that reach down, and its own middle is higher:
/// a ground in the middle of the line has the name low in it.
const PILL_MIDDLE: f32 = 0.32;

/// How far before the picture a pill's ground starts.
const PILL_LEAD: f32 = 1.0;

/// How far after the name a pill's ground ends, in times the size of
/// the text: as far as the space that ends the name reaches, which
/// keeps that room in the line. Where the pill ends its line the space
/// takes none, and the ground ends as far after the name all the same.
const PILL_TAIL: f32 = 0.28;

/// How much of the colour of the text the ground of a pill is, and the
/// line around it.
const PILL_GROUND_ALPHA: f32 = 0.08;
const PILL_LINE_ALPHA: f32 = 0.16;

/// Whether `letter`, one of a name, is one of a word in a script whose
/// letters no line breaks between: joined to the next of its kind by
/// what they are, and by how they are drawn.
fn in_a_word(letter: &str) -> bool {
    letter.chars().next().is_some_and(|first| first.is_alphanumeric() && u32::from(first) < 0x2E80)
}

/// `name` as it stands in a pill, on one line whatever it is made of:
/// what it starts with, and after it, if it was cut for being longer
/// than [`PILL_NAME_MAX`], its last letters there, one by one, to be set
/// fading out (see [`PILL_FADE`]).
///
/// A space in it is one no line breaks at, and wherever else a line
/// could break, around a hyphen, between two signs or two emoji, there
/// is what keeps the two together. Not between the letters of a word:
/// there no line breaks, and they are drawn by how they follow one
/// another.
pub fn unbroken(name: &str) -> (String, Vec<String>) {
    let mut letters = name.graphemes(true);
    let shown: Vec<&str> = letters.by_ref().take(PILL_NAME_MAX).collect();
    // Whatever is left of it was cut.
    let fading = if letters.next().is_some() { PILL_FADE.len() } else { 0 };
    // Each letter with what keeps it to the one before, where that is
    // needed.
    let mut before: Option<&str> = None;
    let kept: Vec<String> = shown
        .iter()
        .map(|letter| {
            let space = letter.chars().all(char::is_whitespace);
            let glued = before.is_none_or(|before| !(in_a_word(before) && in_a_word(letter)));
            before = Some(letter);
            match (space, glued) {
                (true, _) => KEEPS_TOGETHER.to_string(),
                (false, true) => format!("{JOINS}{letter}"),
                (false, false) => (*letter).to_string(),
            }
        })
        .collect();
    let (start, end) = kept.split_at(kept.len().saturating_sub(fading));
    (start.concat(), end.to_vec())
}

/// The spans a pill is made of, for somebody called `name`, in text of
/// `size` whose colour is `color`, each set by `set`, which makes a span
/// of the pill of one: the letter that keeps the place of their picture,
/// their name in `font`, and the space that ends it.
pub fn pill<'a, Link>(
    name: &str,
    size: u16,
    font: Font,
    color: Color,
    set: impl Fn(Span<'a, Link>) -> Span<'a, Link>,
) -> Vec<Span<'a, Link>> {
    let (start, fading) = unbroken(name);
    let faded = fading
        .into_iter()
        .zip(PILL_FADE)
        .map(|(letter, alpha)| span(letter).font(font).color(Color { a: color.a * alpha, ..color }));
    std::iter::once(place(size))
        .chain(std::iter::once(span(start).font(font).color(color)))
        .chain(faded)
        .chain(std::iter::once(span(KEEPS_TOGETHER)))
        .map(set)
        .collect()
}

/// How far under the middle of the line whose top is at `top` the
/// middle of a pill on it is, in `paragraph`, which is text of `size`:
/// as far as takes it to the middle of the name's letters (see
/// [`PILL_MIDDLE`]), and no further than leaves all of the pill in its
/// line. Nothing, of a line that is not there.
fn sunk(paragraph: &Paragraph, top: f32, size: Pixels) -> f32 {
    let line = paragraph.buffer().layout_runs().find(|line| (line.line_top - top).abs() < 0.5);
    line.map_or(0.0, |line| {
        let letters = line.line_y - PILL_MIDDLE * size.0;
        (letters - (line.line_top + line.line_height / 2.0)).clamp(0.0, PILL_INSET * size.0)
    })
}

/// Where the ground of a pill is, whose letters are the spans `pill` of
/// `paragraph`, which is text of `size`: around the picture and the
/// name, a little before the one and after the other, a little less
/// tall than the line they are on, and with the name's letters in its
/// middle (see [`sunk`]). One for each line they are on, which is one,
/// unless the room is narrower than the pill.
fn grounds(paragraph: &Paragraph, pill: Range<usize>, size: Pixels) -> Vec<Rectangle> {
    let mut grounds: Vec<Rectangle> = Vec::new();
    // Not the space that ends it: that takes room or none, by where it
    // falls in its line.
    let letters = pill.start..pill.end.saturating_sub(1);
    for letters in letters.flat_map(|span| paragraph.span_bounds(span)) {
        match grounds.iter_mut().find(|ground| (ground.y - letters.y).abs() < 0.5) {
            Some(ground) => *ground = ground.union(&letters),
            None => grounds.push(letters),
        }
    }
    grounds
        .into_iter()
        .map(|ground| Rectangle {
            x: ground.x - PILL_LEAD,
            y: ground.y + PILL_INSET * size.0 + sunk(paragraph, ground.y, size),
            width: ground.width + PILL_LEAD + size.0 * PILL_TAIL,
            height: (ground.height - 2.0 * PILL_INSET * size.0).max(0.0),
        })
        .collect()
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
    set_out(said, own, None, images, set)
}

/// As [`with_emoji`], of a line that stands for a note or for what
/// somebody says about themselves: those it names by key, as a note
/// does (see [`mentions::named_in`]), are each a pill, with what
/// `profiles` knows of them. `None` if it has neither emoji nor anybody
/// named in it. Nothing in it leads anywhere: a pill here is not
/// clicked, and says so by staying as it is under the pointer.
pub fn with_names<'a, Message: Clone + 'a>(
    said: &str,
    own: &[CustomEmoji],
    profiles: &'a HashMap<PublicKey, Profile>,
    images: &'a ImageStore,
    set: Set,
) -> Option<cosmic::Element<'a, Message>> {
    set_out(said, own, Some(profiles), images, set)
}

/// What [`with_emoji`] and [`with_names`] make: `said` with its emoji,
/// and, where `profiles` are given, with those it names.
fn set_out<'a, Message: Clone + 'a>(
    said: &str,
    own: &[CustomEmoji],
    profiles: Option<&'a HashMap<PublicKey, Profile>>,
    images: &'a ImageStore,
    set: Set,
) -> Option<cosmic::Element<'a, Message>> {
    let pieces = CustomEmoji::pieces(said, own);
    // Whoever it names is looked for only where they would be shown.
    let profiles = profiles.filter(|_| mentions::named_in(said).iter().any(|piece| matches!(piece, Named::Person(_))));
    if profiles.is_none() && !pieces.iter().any(|piece| matches!(piece, Written::Emoji(_))) {
        return None;
    }
    let lettered = |words: &str| span(words.to_string()).font(set.font).color_maybe(set.color);
    let mut spans: Vec<Span<'a, Infallible>> = Vec::with_capacity(pieces.len());
    let mut pictures = Vec::new();
    let mut faces = Vec::new();
    let mut pills = Vec::new();
    for piece in pieces {
        match (piece, profiles) {
            (Written::Text(words), None) => spans.push(lettered(words)),
            // Words, and among them whoever they name.
            (Written::Text(words), Some(profiles)) => {
                let color = set.color.unwrap_or_else(|| cosmic::theme::active().cosmic().on_bg_color().into());
                let heavier = Font { weight: Weight::Semibold, ..set.font };
                for named in mentions::named_in(words) {
                    match named {
                        Named::Words(words) => spans.push(lettered(words)),
                        Named::Person(person) => {
                            let name = display_name(profiles, &person);
                            let picture = profiles.get(&person).and_then(|profile| profile.picture.as_deref());
                            let first = spans.len();
                            faces.push((first, avatar(images, picture, &person, &name, f32::from(set.size))));
                            spans.extend(pill(&name, set.size, heavier, color, |span| span));
                            pills.push(first..spans.len());
                        }
                    }
                }
            }
            (Written::Emoji(emoji), _) => spans.push(match images.get(&emoji.url, ImageShape::Emoji) {
                ImageState::Ready(picture) => {
                    pictures.push((spans.len(), picture));
                    place(set.size)
                }
                ImageState::Loading => place(set.size),
                ImageState::Failed => lettered(&emoji.written()),
            }),
        }
    }
    // Nothing in it leads anywhere: there is no link to follow.
    let follow = |never: Infallible| match never {};
    let text = EmojiText::new(spans, set.size, set.width, set.wrapping, follow, pictures);
    Some(faces.into_iter().fold(text, |text, (place, face)| text.with(place, face)).pills(pills).into())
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
    /// The text, and after it the picture of each emoji that has come,
    /// and whatever else is laid over a letter of it.
    children: Vec<cosmic::Element<'a, Message>>,
    /// Which span keeps the place of each of those.
    places: Vec<usize>,
    /// The spans that are the letters of each pill in it.
    pills: Vec<Range<usize>>,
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
        Self { spans, size: Pixels(f32::from(size)), width, wrapping, children, places, pills: Vec::new() }
    }

    /// With `over` laid over the letter that is the span `place`, in the
    /// middle of it and no larger than it: the picture of somebody the
    /// text names.
    pub fn with(mut self, place: usize, over: impl Into<cosmic::Element<'a, Message>>) -> Self {
        self.children.push(over.into());
        self.places.push(place);
        self
    }

    /// With a ground under each of `pills`, which are the spans that
    /// make one up (see [`pill`]).
    pub fn pills(mut self, pills: Vec<Range<usize>>) -> Self {
        self.pills = pills;
        self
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
        // as large as the letter has room for. The one a pill starts
        // with is in the middle of the pill, which is under that.
        let size = said.size();
        let mut nodes = vec![said];
        for ((picture, picture_tree), place) in children.zip(&self.places) {
            let node = match places.paragraph.span_bounds(*place).first() {
                Some(letter) => {
                    let room = layout::Limits::new(Size::ZERO, letter.size());
                    let node = picture.as_widget_mut().layout(picture_tree, renderer, &room);
                    let leaves = letter.size() - node.size();
                    let in_a_pill = self.pills.iter().any(|pill| pill.start == *place);
                    let sunk = if in_a_pill { sunk(&places.paragraph, letter.y, self.size) } else { 0.0 };
                    node.move_to(Point::new(letter.x + leaves.width / 2.0, letter.y + leaves.height / 2.0 + sunk))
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
        use cosmic::iced::core::Renderer as _;

        // The ground of each pill, under the text: faint, with a line
        // around it, which is in the accent colour while the pointer is
        // over a pill that a click on leads somewhere.
        if !self.pills.is_empty() && layout.bounds().intersects(viewport) {
            let places = tree.state.downcast_ref::<Places<Link>>();
            let from = layout.position() - Point::ORIGIN;
            let accent: Color = theme.cosmic().accent_color().into();
            for pill in &self.pills {
                let grounds: Vec<Rectangle> =
                    grounds(&places.paragraph, pill.clone(), self.size).into_iter().map(|ground| ground + from).collect();
                // Only one that leads somewhere says so.
                let leads = self.spans.get(pill.start).is_some_and(|span| span.link.is_some());
                let pointed_at = leads && grounds.iter().any(|ground| cursor.is_over(*ground));
                let line = if pointed_at { accent } else { Color { a: PILL_LINE_ALPHA, ..style.text_color } };
                for ground in grounds {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: ground,
                            border: Border { color: line, width: 1.0, radius: (ground.height / 2.0).into() },
                            ..renderer::Quad::default()
                        },
                        Color { a: PILL_GROUND_ALPHA, ..style.text_color },
                    );
                }
            }
        }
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
    fn a_name_in_a_pill_has_nothing_in_it_a_line_breaks_at() {
        use super::{JOINS, unbroken};
        let j = JOINS;
        // A word alone is as it is, but for what keeps it to the picture
        // before it.
        assert_eq!(unbroken("fiatjaf"), (format!("{j}fiatjaf"), vec![]));
        // A space is one no line breaks at; around a hyphen, a stroke
        // and an apostrophe the letters are kept together, and so are
        // two signs and two emoji.
        assert_eq!(unbroken("Jimble's Jumble").0, format!("{j}Jimble{j}'{j}s\u{a0}{j}Jumble"));
        assert_eq!(unbroken("well-known/one").0, format!("{j}well{j}-{j}known{j}/{j}one"));
        assert_eq!(unbroken("a  b\tc").0, format!("{j}a\u{a0}\u{a0}{j}b\u{a0}{j}c"));
        assert_eq!(unbroken("\u{26a1}\u{26a1}").0, format!("{j}\u{26a1}{j}\u{26a1}"));
        // Letters a line may break between, as those of Chinese and
        // Japanese: every one kept to the next.
        assert_eq!(unbroken("\u{5c71}\u{7530}").0, format!("{j}\u{5c71}{j}\u{7530}"));
        // What is one letter to whoever reads stays one: a letter with a
        // mark over it written as two, and an emoji made of several.
        assert_eq!(unbroken("e\u{301}a").0, format!("{j}e\u{301}a"));
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        assert_eq!(unbroken(&format!("{family}x")).0, format!("{j}{family}{j}x"));
        // Nothing of it is a plain space, or a break of its own.
        for name in ["Jimble's Jumble", "a - b / c", " lead and trail ", "tab\there\nnewline"] {
            let (start, _) = unbroken(name);
            assert!(!start.contains([' ', '\t', '\n']), "{start:?}");
        }
        assert_eq!(unbroken(""), (String::new(), vec![]));
    }

    #[test]
    fn a_name_too_long_for_a_pill_is_cut_and_its_last_letters_fade_out() {
        use super::{PILL_FADE, PILL_NAME_MAX, unbroken};
        // As long as a pill shows, it is whole and nothing fades.
        let fits = "x".repeat(PILL_NAME_MAX);
        let (start, fading) = unbroken(&fits);
        assert_eq!((start.chars().filter(|c| *c == 'x').count(), fading.len()), (PILL_NAME_MAX, 0));
        // One letter more, and it is cut to as many, the last of which
        // fade, each less of the text's colour than the one before.
        let long = "abcdefghijklmnopqrstuvwxyz0123456789";
        let (start, fading) = unbroken(long);
        assert_eq!(fading.len(), PILL_FADE.len());
        let shown: String =
            start.chars().chain(fading.iter().flat_map(|letter| letter.chars())).filter(|c| *c != super::JOINS).collect();
        assert_eq!(shown, long[..PILL_NAME_MAX]);
        assert!(PILL_FADE.windows(2).all(|pair| pair[0] > pair[1]) && PILL_FADE.iter().all(|alpha| (0.0..1.0).contains(alpha)));
        // Cut between what is one letter to whoever reads, never inside.
        let flags = "\u{1f1e7}\u{1f1f7}".repeat(PILL_NAME_MAX + 3);
        let (start, fading) = unbroken(&flags);
        let shown: String =
            start.chars().chain(fading.iter().flat_map(|letter| letter.chars())).filter(|c| *c != super::JOINS).collect();
        assert_eq!(shown, "\u{1f1e7}\u{1f1f7}".repeat(PILL_NAME_MAX));

        // The spans of a pill: the letter that keeps the picture's place,
        // the name, what fades of it, and the space that ends it.
        let color = Color::from_rgb(0.9, 0.9, 0.9);
        let spans: Vec<Span<'_, ()>> = super::pill(long, SIZE, cosmic::font::default(), color, |span| span.link(()));
        assert_eq!(spans.len(), 1 + 1 + PILL_FADE.len() + 1);
        assert!(spans.iter().all(|span| span.link == Some(())), "all of it leads to them");
        assert_eq!(spans[0].color, Some(Color::TRANSPARENT));
        let faded: Vec<f32> = spans[2..2 + PILL_FADE.len()].iter().map(|span| span.color.unwrap().a).collect();
        assert_eq!(faded, PILL_FADE);
        assert_eq!(super::pill::<()>("short", SIZE, cosmic::font::default(), color, |span| span).len(), 3);
    }

    #[test]
    fn a_pill_is_never_on_two_lines_and_makes_its_line_no_taller() {
        use super::{Places, grounds, pill};
        let names = [
            "Yojimble",
            "Jimble's Jumble",
            "Conduit Market",
            "well-known/one-two-three",
            "\u{5c71}\u{7530}\u{592a}\u{90ce}\u{306e}\u{9577}\u{3044}\u{540d}\u{524d}",
            "A Very Long Name That Just Goes On And On",
        ];
        let color = Color::WHITE;
        // How tall the text is in a room `width` wide, and where the
        // ground of each pill is, on each line the pill is on.
        let laid_out = |width: f32| {
            let mut spans: Vec<Span<'_, ()>> = vec![span("Any shops that deliver here? ")];
            let mut pills = Vec::new();
            for name in names {
                let first = spans.len();
                spans.extend(pill(name, SIZE, cosmic::font::default(), color, |span| span));
                pills.push(first..spans.len());
                spans.push(span(" and "));
            }
            let renderer = crate::views::components::testing::renderer();
            let text = EmojiText::new(spans, SIZE, Length::Fill, Wrapping::WordOrGlyph, |()| (), []).pills(pills.clone());
            let mut text: cosmic::Element<'_, ()> = text.into();
            let mut tree = Tree::new(&text);
            let limits = layout::Limits::new(Size::ZERO, Size::new(width, 2_000.0));
            let size = text.as_widget_mut().layout(&mut tree, &renderer, &limits).size();
            let places = tree.state.downcast_ref::<Places<()>>();
            let grounds: Vec<Vec<Rectangle>> =
                pills.into_iter().map(|pill| grounds(&places.paragraph, pill, Pixels(f32::from(SIZE)))).collect();
            (size.height, grounds)
        };
        // How wide each is, where there is room for all of them on a line.
        let (height, whole) = laid_out(4_000.0);
        assert!((height - line()).abs() < 0.5, "{height}");
        let across: Vec<f32> = whole.iter().map(|grounds| grounds.iter().map(|ground| ground.width).sum()).collect();
        let widest = across.iter().copied().fold(0.0, f32::max);
        // The longest name there is to show makes a pill narrower than
        // the narrowest row.
        assert!(widest < 300.0, "{across:?}");

        // In rooms of many widths, so that a line would end at every
        // place in every pill, were one to be broken: each is on one
        // line, whole, wherever there is room for it.
        for width in (widest.ceil() as u32..widest.ceil() as u32 + 180).step_by(3) {
            let (height, pills) = laid_out(width as f32);
            // Every line as tall as one of text alone.
            let lines = height / line();
            assert!((lines - lines.round()).abs() < 0.01, "{height} at {width}");
            for ((grounds, name), across) in pills.iter().zip(names).zip(&across) {
                let [ground] = grounds.as_slice() else { panic!("{name:?} is on {} lines at {width}", grounds.len()) };
                // Inside its line, and as wide as it is anywhere.
                assert!(
                    ground.height < line() && (ground.width - across).abs() < 0.5,
                    "{name:?}: {ground:?} at {width}, {across} wide alone"
                );
            }
        }
    }

    #[test]
    fn a_pill_has_the_letters_of_its_name_in_its_middle_and_is_all_in_its_line() {
        use super::{PILL_MIDDLE, Places, grounds, pill};
        for size in [9_u16, 11, 13, 14, 20, 28] {
            let mut spans: Vec<Span<'_, ()>> = vec![span("gm ")];
            let first = spans.len();
            spans.extend(pill("David Pinkerton", size, cosmic::font::default(), Color::WHITE, |span| span));
            let pills = vec![first..spans.len()];
            let side = f32::from(size);
            let face: cosmic::Element<'_, ()> = cosmic::widget::Space::new().width(side).height(side).into();
            let text =
                EmojiText::new(spans, size, Length::Shrink, Wrapping::None, |()| (), []).with(first, face).pills(pills.clone());
            let mut text: cosmic::Element<'_, ()> = text.into();
            let renderer = crate::views::components::testing::renderer();
            let mut tree = Tree::new(&text);
            let limits = layout::Limits::new(Size::ZERO, Size::new(2_000.0, 2_000.0));
            let node = text.as_widget_mut().layout(&mut tree, &renderer, &limits);
            let places = tree.state.downcast_ref::<Places<()>>();
            let [ground] = grounds(&places.paragraph, pills[0].clone(), Pixels(side))[..] else { panic!("one line") };
            let line = node.size().height;

            // All of it in its line, which is no taller for it.
            assert!(ground.y >= 0.0 && ground.y + ground.height <= line + 0.01, "{ground:?} in {line} at {size}");
            // The middle of the name's letters, which is under the middle
            // of the line, is nearer the pill's middle than the line's:
            // the pill is where the letters are.
            let stands_on = places.paragraph.buffer().layout_runs().next().expect("a line").line_y;
            let letters = stands_on - PILL_MIDDLE * side;
            let off = |middle: f32| (letters - middle).abs();
            assert!(off(ground.center_y()) <= off(line / 2.0), "{ground:?}, letters at {letters} in {line} at {size}");
            assert!(ground.center_y() >= line / 2.0);
            // And the picture is in the middle of the pill.
            let picture = node.children()[1].bounds();
            assert!((picture.center_y() - ground.center_y()).abs() < 0.01, "{picture:?} in {ground:?} at {size}");
        }
    }

    #[test]
    fn a_line_that_names_somebody_by_key_shows_them_in_a_pill_and_is_no_taller() {
        use super::{Set, with_names};
        use crate::nostr::mentions::by_key;
        use crate::nostr::models::Profile;
        use nostr_sdk::prelude::Keys;
        use std::collections::HashMap;

        let friend = Keys::generate().public_key();
        let profiles = HashMap::from([(friend, Profile { name: Some("fiatjaf".into()), ..Profile::default() })]);
        let images = crate::images::ImageStore::new(1 << 20).0;
        let set = Set { size: SIZE, font: cosmic::font::default(), color: None, wrapping: Wrapping::None, width: Length::Shrink };
        // Nobody named, and no emoji: text like any other, which whoever
        // asks shows as they always did.
        assert!(with_names::<()>("gm to all", &[], &profiles, &images, set).is_none());
        assert!(with_names::<()>("nostr: is how it starts", &[], &profiles, &images, set).is_none());

        // Somebody named: one line, as tall as one of text alone, whether
        // they are known or not.
        let stranger = Keys::generate().public_key();
        for named in [friend, stranger] {
            let said = format!("gm {} and all", by_key(&named));
            let mut shown = with_names::<()>(&said, &[], &profiles, &images, set).expect("somebody is named");
            let renderer = crate::views::components::testing::renderer();
            let mut tree = Tree::new(&shown);
            let limits = layout::Limits::new(Size::ZERO, Size::new(2_000.0, 2_000.0));
            let node = shown.as_widget_mut().layout(&mut tree, &renderer, &limits);
            assert!((node.size().height - line()).abs() < 0.5, "{:?}", node.size());
            // The text, and over it their picture, or what stands for it.
            assert_eq!(node.children().len(), 2);
            // Nowhere near as wide as the line with their key written
            // out, whatever the letters are drawn in.
            let mut written: cosmic::Element<'_, ()> =
                cosmic::widget::text(said.clone()).size(SIZE).wrapping(Wrapping::None).into();
            let mut laid_out = Tree::new(&written);
            let written = written.as_widget_mut().layout(&mut laid_out, &renderer, &limits);
            assert!(node.size().width < written.size().width / 2.0, "{:?} of {:?}", node.size(), written.size());
        }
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
