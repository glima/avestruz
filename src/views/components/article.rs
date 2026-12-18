// SPDX-License-Identifier: MIT

//! An article (NIP-23) where it is shown: its card, in a list and under a
//! note that names it, and what stands over and under what it says where
//! it is opened. A classified listing (NIP-99) is shown the same way,
//! and says on the small line of each what it asks and where it is, and
//! that it is gone if it is, where an article says how long it takes to
//! read.
//!
//! The card is the one the preview of a link has, and as tall: the
//! article's picture at its left end, and beside it what it is and how
//! long it takes to read, its title, and the first lines of what sums it
//! up. It is as tall whatever the article says of itself, so a list knows
//! how tall its row is before it is drawn.
//!
//! Opened, an article has its title over it, large; how long it takes to
//! read and when it was last changed; what sums it up, set apart as a
//! quote is; and its picture, as a strip across. Under it are its topics.
//! Between them is what it says, which a note's row shows as it shows
//! any note's text (see [`said`](super::note_row::said)).

use cosmic::Element;
use cosmic::iced::widget::text::{Span, Wrapping};
use cosmic::iced::widget::{rich_text, span};
use cosmic::iced::{Background, Color, ContentFit, Length, border, mouse};
use cosmic::widget::{self, container, text};

use crate::fl;
use crate::helpers::relative_time;
use crate::images::{ImageShape, ImageState, STRIP_ASPECT};
use crate::messages::Message;
use crate::nostr::article::{Article, ArticleLink, Classified, Price};
use crate::nostr::models::{Note, display_name};
use crate::nostr::outbox::Whereabouts;
use crate::views::components::link_preview::{Page, link_preview_height, page_card};
use crate::views::components::note_row::{NOTE_SPACING, RowContext, RowSizes, line_height};
use crate::views::components::{CARD_RADIUS, MediaPlaceholder, waiting};

/// How many times the size of a note's text an opened article's title is
/// set in: as its largest heading is.
const TITLE_SCALE: f32 = 1.5;

/// How much quieter than the text the small print of an article is, and
/// what sums it up.
const QUIET_ALPHA: f32 = 0.65;

/// The bar before what sums an opened article up, and the room between
/// the two.
const SUMMARY_BAR_WIDTH: f32 = 3.0;
const SUMMARY_BAR_ALPHA: f32 = 0.35;
const SUMMARY_GAP: f32 = 10.0;

/// What a character of text is taken to be wide, for its size, where it
/// has not been laid out: as a row takes it.
const CHAR_WIDTH_PER_SIZE: f32 = 0.48;

/// What `price` asks, as it is said: how much, in what, and for each of
/// what if it is asked more than once.
fn asked(price: &Price) -> String {
    let once = format!("{} {}", price.amount, price.currency);
    match &price.per {
        Some(per) => fl!("classified-price-per", price = once.as_str(), per = per.as_str()),
        None => once,
    }
}

/// What a listing says of what it offers, each thing on its own: that
/// it is gone, what it asks, and where it is.
fn offered(listing: &Classified) -> Vec<String> {
    let sold = listing.sold.then(|| fl!("classified-sold"));
    sold.into_iter().chain(listing.price.as_ref().map(asked)).chain(listing.location.clone()).collect()
}

/// What an article is called where it says nothing of that.
fn title(article: &Article) -> String {
    if article.title.is_empty() { fl!("article-untitled") } else { article.title.clone() }
}

/// How tall the card of an article is in a row set in `sizes`: as the
/// preview of a link is.
pub fn article_card_height(sizes: RowSizes) -> f32 {
    link_preview_height(sizes)
}

/// The card of the article `note` is, whose tags said `article`. It opens
/// the article when it is pressed, if it is `pressed` and no menu is open
/// over the list; in the article's own row it is not, and a click on it
/// is a click on the row.
pub fn article_card<'a>(note: &'a Note, article: &'a Article, pressed: bool, context: &RowContext<'a>) -> Element<'a, Message> {
    // Under a note that names it, who wrote it is said too: in its own
    // row that stands over it.
    let name = display_name(context.profiles, &note.author);
    let over = match (&article.classified, pressed) {
        (None, true) => fl!("article-card-by", name = name.as_ref(), minutes = article.minutes),
        (None, false) => fl!("article-card", minutes = article.minutes),
        // What it is, and then what it offers.
        (Some(listing), by) => {
            let what = if by { fl!("classified-card-by", name = name.as_ref()) } else { fl!("classified-card") };
            std::iter::once(what).chain(offered(listing)).collect::<Vec<_>>().join(" \u{b7} ")
        }
    };
    let card = page_card(
        Page {
            over: over.into(),
            badge: None,
            title: if article.title.is_empty() { fl!("article-untitled").into() } else { article.title.as_str().into() },
            description: article.summary.as_deref().map(Into::into),
            leading: None,
            image: article.image.as_deref(),
            icon: None,
            more: false,
        },
        context,
    );
    if !pressed || context.under_a_menu() {
        return card;
    }
    widget::mouse_area(card)
        .on_press(Message::OpenThread(note.id, Whereabouts::default()))
        .interaction(mouse::Interaction::Pointer)
        .into()
}

/// An article a note names that is not at hand: the short form of its
/// address, on a line of its own, which looks for it and opens it.
pub fn article_link<'a>(link: &'a ArticleLink, context: &RowContext<'a>) -> Element<'a, Message> {
    let spans: Vec<Span<'a, ArticleLink>> = vec![span(link.label.as_str()).color(context.accent).link(link.clone())];
    rich_text(spans)
        .size(context.sizes.text())
        .wrapping(Wrapping::WordOrGlyph)
        .width(Length::Fill)
        .on_link_click(Message::OpenArticle)
        .into()
}

/// How large an opened article's title is set, in a row set in `sizes`.
fn title_size(sizes: RowSizes) -> f32 {
    (f32::from(sizes.text()) * TITLE_SCALE).round()
}

/// How many lines `chars` characters of text of `size` come to in room
/// `width` wide, near enough.
fn lines(chars: usize, size: f32, width: f32) -> f32 {
    let per_line = ((width / (size * CHAR_WIDTH_PER_SIZE)) as usize).max(1);
    chars.div_ceil(per_line).max(1) as f32
}

/// How tall what stands over an opened article will be, near enough, set
/// in `sizes` in a row `width` wide, with the room between its parts and
/// none around it.
pub fn article_head_height(article: &Article, sizes: RowSizes, width: f32) -> f32 {
    let spacing = f32::from(NOTE_SPACING);
    let size = title_size(sizes);
    let heading = lines(title(article).chars().count(), size, width) * size * 1.4;
    let small = spacing + line_height(sizes.time());
    let summary = article.summary.as_ref().map_or(0.0, |summary| {
        let room = (width - SUMMARY_BAR_WIDTH - SUMMARY_GAP).max(1.0);
        let wrapped: f32 = summary.split('\n').map(|line| lines(line.chars().count(), f32::from(sizes.text()), room)).sum();
        spacing + wrapped * line_height(sizes.text())
    });
    let picture = article.image.as_ref().map_or(0.0, |_| spacing + width / STRIP_ASPECT as f32);
    heading + small + summary + picture
}

/// What stands over the opened article `note` is, whose tags said
/// `article`: its title, how long it takes to read and when it was last
/// changed, what sums it up, and its picture.
pub fn article_head<'a>(note: &'a Note, article: &'a Article, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { images, now, sizes, .. } = *context;
    let on_background: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let quiet = Color { a: QUIET_ALPHA, ..on_background };

    let heading = text(title(article))
        .size(title_size(sizes))
        .font(cosmic::font::bold())
        .wrapping(Wrapping::WordOrGlyph)
        .width(Length::Fill);
    let when = relative_time(now, note.created_at);
    let read = match &article.classified {
        None => fl!("article-read", minutes = article.minutes, when = when.as_str()),
        Some(listing) => {
            let edited = fl!("classified-edited", when = when.as_str());
            offered(listing).into_iter().chain([edited]).collect::<Vec<_>>().join(" \u{b7} ")
        }
    };
    let small = text(read).size(sizes.time()).wrapping(Wrapping::None).class(cosmic::theme::Text::Color(quiet));
    let small = container(small).width(Length::Fill).height(line_height(sizes.time())).clip(true);

    let summary = article.summary.as_deref().map(|summary| {
        let bar = container(widget::Space::new()).width(Length::Fixed(SUMMARY_BAR_WIDTH)).height(Length::Fill).class(
            cosmic::theme::Container::custom(move |_| container::Style {
                background: Some(Background::Color(Color { a: SUMMARY_BAR_ALPHA, ..on_background })),
                border: border::rounded(SUMMARY_BAR_WIDTH / 2.0),
                ..container::Style::default()
            }),
        );
        let said = text(summary)
            .size(sizes.text())
            .wrapping(Wrapping::WordOrGlyph)
            .width(Length::Fill)
            .class(cosmic::theme::Text::Color(quiet));
        // Said after they are pushed: the row is as tall as the words,
        // and the bar fills it.
        widget::Row::new().push(bar).push(said).spacing(SUMMARY_GAP).height(Length::Shrink)
    });

    // A strip as wide as the row, once it is here; the room it will take,
    // until then; nothing, if it can't be had.
    let picture: Option<Element<'a, Message>> =
        article.image.as_deref().and_then(|image| match images.get(image, ImageShape::Strip) {
            ImageState::Ready(loaded) => Some(
                widget::image(loaded.handle.clone())
                    .width(Length::Fill)
                    .height(Length::Shrink)
                    .content_fit(ContentFit::Contain)
                    .border_radius([CARD_RADIUS; 4])
                    .into(),
            ),
            ImageState::Loading => {
                Some(waiting(MediaPlaceholder::new(Some((STRIP_ASPECT * 1_000, 1_000)), 0.0).radius(CARD_RADIUS)))
            }
            ImageState::Failed => None,
        });

    widget::Column::new()
        .push(heading)
        .push(small)
        .push_maybe(summary)
        .push_maybe(picture)
        .spacing(NOTE_SPACING)
        .width(Length::Fill)
        .into()
}

/// How tall the line of an article's topics is, set in `sizes`.
pub fn article_topics_height(article: &Article, sizes: RowSizes) -> f32 {
    if article.topics.is_empty() { 0.0 } else { line_height(sizes.time()) }
}

/// What the opened article is about, under what it says: its topics, on
/// one line that is cut where it ends. Nothing for one that names none.
pub fn article_topics<'a>(article: &Article, context: &RowContext<'a>) -> Option<Element<'a, Message>> {
    if article.topics.is_empty() {
        return None;
    }
    let small = context.sizes.time();
    let topics = article.topics.iter().map(|topic| format!("#{topic}")).collect::<Vec<_>>().join("  ");
    let line = text(topics).size(small).wrapping(Wrapping::None).class(cosmic::theme::Text::Color(context.accent));
    Some(container(line).width(Length::Fill).height(line_height(small)).clip(true).into())
}
