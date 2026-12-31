// SPDX-License-Identifier: MIT

//! An article (NIP-23) where it is shown: its card, in a list and under a
//! note that names it, and what stands over and under what it says where
//! it is opened. A classified listing (NIP-99) is shown the same way,
//! and says on the small line of each what it asks and where it is, and
//! that it is gone if it is, where an article says how long it takes to
//! read. And so is what is published as a file: a magazine, an issue of
//! one and an ebook (see [`crate::nostr::publication`]) say there which
//! of those they are, who wrote them if they say, and what their file
//! is and how large.
//!
//! The card is the one the preview of a link has, and as tall: the
//! article's picture at its left end, and beside it what it is and how
//! long it takes to read, its title, and the first lines of what sums it
//! up. It is as tall whatever the article says of itself, so a list knows
//! how tall its row is before it is drawn.
//!
//! Opened, an article has its title over it, large; how long it takes to
//! read and when it was last changed; what sums it up, set apart as a
//! quote is; and its picture, as a strip across, which moves if it is
//! one that does. Under it are its topics.
//! Between them is what it says, which a note's row shows as it shows
//! any note's text (see [`said`](super::note_row::said)).
//!
//! An issue and an ebook have a cover where an article has a strip:
//! their picture whole, upright as a cover is, in room that is as large
//! whatever the picture turns out to be. Under it is a line that opens
//! the file in the browser, as a press on the cover does: the file is
//! not read here. An issue names the magazine it is of on a line that
//! opens that, and a magazine its website.

use cosmic::Element;
use cosmic::iced::widget::text::{Span, Wrapping};
use cosmic::iced::widget::{rich_text, span};
use cosmic::iced::{Background, Color, Length, border, mouse};
use cosmic::widget::{self, container, text};

use crate::fl;
use crate::helpers::{readable_size, relative_time};
use crate::images::{ImageShape, ImageState, STRIP_ASPECT};
use crate::messages::Message;
use crate::nostr::article::{Article, ArticleLink, Classified, Price};
use crate::nostr::models::{Note, display_name};
use crate::nostr::outbox::Whereabouts;
use crate::nostr::publication::{MAGAZINE_KIND, Publication, Published};
use crate::views::components::link_preview::{Page, link_preview_height, page_card};
use crate::views::components::note_row::{NOTE_SPACING, RowContext, RowSizes, line_height};
use crate::views::components::{CARD_RADIUS, MediaPlaceholder, Picture, strip_picture, waiting};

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

/// The room the cover of an issue or an ebook has where it is opened:
/// two wide to three tall, as covers are asked to be made. A cover of
/// other proportions is as large as fits in it.
const COVER_WIDTH: f32 = 220.0;
const COVER_HEIGHT: f32 = COVER_WIDTH * 1.5;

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

/// What something published says of itself, each thing on its own:
/// which of the three it is, and which issue; who wrote it, of an
/// ebook that says, or else by whom it was published, if `by` says who
/// that is to be said of; and what its file is and how large.
fn published(publication: &Publication, by: Option<&str>) -> Vec<String> {
    let what = match (publication.what, &publication.issue) {
        (Published::Magazine, _) => fl!("publication-magazine"),
        (Published::Issue, Some(issue)) => fl!("publication-issue-numbered", issue = issue.as_str()),
        (Published::Issue, None) => fl!("publication-issue"),
        (Published::Ebook, _) => fl!("publication-ebook"),
    };
    let authors = Some(publication.authors.join(", ")).filter(|authors| !authors.is_empty());
    // Who wrote a book is not always who put it on Nostr: where it
    // says, that is said, and not the other.
    let what = match by.filter(|_| authors.is_none()) {
        Some(name) => fl!("publication-by", what = what.as_str(), name = name),
        None => what,
    };
    let format = publication.format.map(|format| format.name().to_string());
    let size = publication.size.and_then(|size| usize::try_from(size).ok()).map(readable_size);
    std::iter::once(what).chain(authors).chain(format).chain(size).collect()
}

/// Whether what is published as `publication` has a cover where it is
/// opened: an issue and an ebook, which are made with one. A magazine
/// has what it is known by, which is as often wide as tall, and is
/// shown as an article's picture is.
fn has_cover(publication: Option<&Publication>) -> bool {
    publication.is_some_and(|publication| publication.what != Published::Magazine)
}

/// How many lines stand under what is said of the opened `article`,
/// each leading somewhere: to its file, or to its website; and to the
/// magazine it is an issue of.
fn leads(article: &Article) -> usize {
    article
        .publication
        .as_ref()
        .map_or(0, |publication| usize::from(publication.file.is_some()) + usize::from(publication.magazine.is_some()))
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
    let over = match (&article.classified, &article.publication, pressed) {
        // What it is, and then what it offers.
        (Some(listing), _, by) => {
            let what = if by { fl!("classified-card-by", name = name.as_ref()) } else { fl!("classified-card") };
            std::iter::once(what).chain(offered(listing)).collect::<Vec<_>>().join(" \u{b7} ")
        }
        (None, Some(publication), by) => published(publication, by.then_some(name.as_ref())).join(" \u{b7} "),
        (None, None, true) => fl!("article-card-by", name = name.as_ref(), minutes = article.minutes),
        (None, None, false) => fl!("article-card", minutes = article.minutes),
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
    let picture = article.image.as_ref().map_or(0.0, |_| {
        spacing + if has_cover(article.publication.as_ref()) { COVER_HEIGHT } else { width / STRIP_ASPECT as f32 }
    });
    let leads = leads(article) as f32 * (spacing + line_height(sizes.text()));
    heading + small + summary + picture + leads
}

/// The cover of an issue or an ebook, which is at `image`, in the room
/// a cover has: the picture, once it is here, as large as fits; that
/// room, until then; nothing, if it can't be had. A press on it opens
/// `file`, if there is one, in the browser.
fn cover<'a>(image: &str, file: Option<&str>, context: &RowContext<'a>) -> Option<Element<'a, Message>> {
    let room =
        |inside: Element<'a, Message>| container(inside).width(Length::Fixed(COVER_WIDTH)).height(Length::Fixed(COVER_HEIGHT));
    match context.images.get(image, ImageShape::Original) {
        ImageState::Ready(loaded) => {
            let cover = room(Picture::new(loaded).set_in([CARD_RADIUS; 4]).into());
            Some(match file.filter(|_| !context.under_a_menu()) {
                Some(file) => widget::mouse_area(cover)
                    .on_press(Message::OpenUrl(file.to_string()))
                    .interaction(mouse::Interaction::Pointer)
                    .into(),
                None => cover.into(),
            })
        }
        ImageState::Loading => Some(waiting(room(MediaPlaceholder::new(None, COVER_HEIGHT).radius(CARD_RADIUS).into()))),
        ImageState::Failed => None,
    }
}

/// A line of the opened article that says `said` and opens `url` in
/// the browser when it is pressed.
fn leading_out<'a>(said: String, url: &str, context: &RowContext<'a>) -> Element<'a, Message> {
    let spans: Vec<Span<'a, String>> = vec![span(said).color(context.accent).underline(true).link(url.to_string())];
    rich_text(spans)
        .size(context.sizes.text())
        .wrapping(Wrapping::WordOrGlyph)
        .width(Length::Fill)
        .on_link_click(Message::OpenUrl)
        .into()
}

/// The lines under what is said of the opened `note`, which is
/// published as `publication`: one that opens its file, or its
/// website, in the browser; and one that opens the magazine it is an
/// issue of, here.
fn leading<'a>(note: &Note, publication: &Publication, context: &RowContext<'a>) -> Vec<Element<'a, Message>> {
    let out = publication.file.as_deref().map(|file| {
        let said = match (publication.what, publication.format) {
            (Published::Magazine, _) => fl!("publication-website"),
            (_, Some(format)) => fl!("publication-open", format = format.name()),
            (_, None) => fl!("publication-open-file"),
        };
        leading_out(said, file, context)
    });
    let magazine = publication.magazine.as_ref().map(|called| {
        let link = ArticleLink {
            kind: MAGAZINE_KIND,
            author: note.author,
            identifier: called.clone(),
            relay: None,
            label: called.clone(),
        };
        let said = fl!("publication-magazine-of", name = called.as_str());
        let spans: Vec<Span<'a, ArticleLink>> = vec![span(said).color(context.accent).underline(true).link(link)];
        rich_text(spans)
            .size(context.sizes.text())
            .wrapping(Wrapping::WordOrGlyph)
            .width(Length::Fill)
            .on_link_click(Message::OpenArticle)
            .into()
    });
    out.into_iter().chain(magazine).collect()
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
    let read = match (&article.classified, &article.publication) {
        (Some(listing), _) => {
            let edited = fl!("classified-edited", when = when.as_str());
            offered(listing).into_iter().chain([edited]).collect::<Vec<_>>().join(" \u{b7} ")
        }
        // When it came out, which may be long before it was put here.
        (None, Some(publication)) => {
            let out = relative_time(now, publication.published_at.unwrap_or(note.created_at));
            let out = fl!("publication-published", when = out.as_str());
            published(publication, None).into_iter().chain([out]).collect::<Vec<_>>().join(" \u{b7} ")
        }
        (None, None) => fl!("article-read", minutes = article.minutes, when = when.as_str()),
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
    // until then; nothing, if it can't be had. Of an issue or an ebook,
    // its cover.
    let picture: Option<Element<'a, Message>> = article.image.as_deref().and_then(|image| {
        if let Some(publication) = article.publication.as_ref().filter(|publication| has_cover(Some(publication))) {
            return cover(image, publication.file.as_deref(), context);
        }
        match images.get(image, ImageShape::Strip) {
            ImageState::Ready(loaded) => Some(strip_picture(loaded, CARD_RADIUS)),
            ImageState::Loading => {
                Some(waiting(MediaPlaceholder::new(Some((STRIP_ASPECT * 1_000, 1_000)), 0.0).radius(CARD_RADIUS)))
            }
            ImageState::Failed => None,
        }
    });
    let leading = article.publication.as_ref().map(|publication| leading(note, publication, context)).unwrap_or_default();

    let mut head = widget::Column::new()
        .push(heading)
        .push(small)
        .push_maybe(summary)
        .push_maybe(picture)
        .spacing(NOTE_SPACING)
        .width(Length::Fill);
    for line in leading {
        head = head.push(line);
    }
    head.into()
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
