// SPDX-License-Identifier: MIT

//! The preview of a web page a note links to: a card under the line that
//! links to it (see [`Segment::Preview`](crate::nostr::content::Segment::Preview)), with
//! the picture the page is shared with, the site it is on, its title and a
//! few words about it. A click opens the page.
//!
//! The card is as tall for one page as for another, and as tall while the
//! page is being asked as when it has answered: a row doesn't change height
//! because a preview arrived, or its picture did. A page with nothing to
//! say for itself gets no card, and the room kept for one is given back.
//!
//! A link that answered as a video is no page: its card offers to play it,
//! and pressed, gives way to the video (see
//! [`video_box`](mod@crate::views::components::video_box)).
//!
//! A link to a post on X is one too (see [`crate::x_post`]): its card
//! says who wrote the post, and how it starts, and that there is more to
//! show. Pressed, it gives way to
//! all of the post, drawn as a quoted note is: who wrote it and when,
//! what it says, its pictures, its video, and the post it quotes. That
//! card is as tall as the post is, which is why it is there only once it
//! is asked for: a row grows at its reader's asking, and not otherwise.
//!
//! A link to an item on Stacker News is one as well (see
//! [`crate::stacker_news`]): its card says what was put into it, in
//! sats, where the picture of a page would be, and beside that where it
//! is, what it is called, who posted it, how many answered and how long
//! ago, and what it links to or how it starts. Pressed, it gives way to
//! all of the item: what it links to, which opens that and not Stacker
//! News, what it says, what its poll offers and how many chose each,
//! and the first of what was answered to it.

use std::borrow::Cow;

use cosmic::Element;
use cosmic::iced::widget::svg;
use cosmic::iced::widget::text::Wrapping;
use cosmic::iced::{Alignment, Color, ContentFit, Length, Size, mouse};
use cosmic::widget::{self, container, icon, text};
use nostr_sdk::prelude::EventId;

use crate::fl;
use crate::helpers::{compact_count, relative_time};
use crate::images::{ImageShape, ImageState, LARGEST_ICON, THUMBNAIL_ASPECT};
use crate::messages::Message;
use crate::nostr::content::link_label;
use crate::previews::PreviewState;
use crate::stacker_news::{Item, Reply};
use crate::views::components::note_row::{NOTE_SPACING, RowContext, RowSizes, line_height, note_image, said_elsewhere};
use crate::views::components::video_box::video_box;
use crate::views::components::{
    CARD_BORDER, CARD_RADIUS, MediaPlaceholder, Picture, card_style, fold_icon, spinner, waiting, zap_icon,
};
use crate::x_post::Post;

/// The room between the card's edge and what it says, and between the
/// lines it says it in.
const PREVIEW_PADDING: f32 = 8.0;
const PREVIEW_SPACING: f32 = 2.0;

/// How many lines of a page's description the card shows.
const PREVIEW_DESCRIPTION_LINES: f32 = 2.0;

/// How much dimmer than the text the site and the description are.
pub(super) const PREVIEW_DIM: f32 = 0.7;

/// How wide and tall an icon is shown at the least, in points, however
/// small it came: one made for the corner of a tab is sixteen pixels.
const SMALLEST_ICON: f32 = 24.0;

/// How wide the picture of whoever wrote a post on X is, on the card that
/// shows all of the post, and the gap between it and their name.
const POST_FACE_SIZE: f32 = 20.0;
const POST_FACE_GAP: u16 = 8;

/// The gap between what the line over a card's title says, the words
/// that say a press shows more, and the arrows after them.
const MORE_GAP: u16 = 4;

/// The site a post on X is on, as its card says it.
const POST_SITE: &str = "x.com";

/// The site an item on Stacker News is on, as its card says it.
const ITEM_SITE: &str = "stacker.news";

/// How large the bolt is over what was put into an item on Stacker
/// News, at the left end of its card, and how faint the accent colour
/// is behind them.
const ITEM_BOLT_SIZE: u16 = 20;
const ITEM_BADGE_ALPHA: f32 = 0.12;

/// How large the bolt is before what was put into an item or an answer
/// to it, in the line that says so, and the gap after it.
const ITEM_SATS_BOLT_SIZE: u16 = 12;
const ITEM_SATS_GAP: u16 = 2;

/// How wide the room is for how many of a hundred chose something a
/// poll offers, in points for each point of the text's size, and the
/// gap between that and what was offered.
const POLL_SHARE_TIMES: f32 = 3.0;
const POLL_GAP: u16 = 8;

/// How faint the accent colour is in the bar that lies across what a
/// poll offers, as far across as it was chosen, how round its ends are,
/// and the room between it and what it lies across.
const POLL_BAR_ALPHA: f32 = 0.18;
const POLL_BAR_RADIUS: f32 = 4.0;
const POLL_BAR_PADDING: u16 = 3;

/// How tall the preview of a link is in a row set in `sizes`, whatever the
/// page says: the site, the title and the lines of description, and the
/// room around them.
pub fn link_preview_height(sizes: RowSizes) -> f32 {
    2.0 * (CARD_BORDER + PREVIEW_PADDING)
        + line_height(sizes.preview_site())
        + line_height(sizes.preview_title())
        + PREVIEW_DESCRIPTION_LINES * line_height(sizes.preview_description())
        + 2.0 * PREVIEW_SPACING
}

/// One line of the card, cut where the card ends rather than wrapped.
pub(super) fn cut_line<'a>(line: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(line).width(Length::Fill).clip(true).into()
}

/// What the card of a page says: a link's, an article's.
pub(super) struct Page<'a> {
    /// The small line over its title: where it is, what it is.
    pub over: Cow<'a, str>,
    /// What stands before that line, bold and in the colour of what is
    /// urgent: that it is on now, of what is live.
    pub badge: Option<Cow<'a, str>>,
    pub title: Cow<'a, str>,
    pub description: Option<Cow<'a, str>>,
    /// What stands at the card's left end, where its picture would: in
    /// a square as tall as the card is inside its border. Instead of a
    /// picture, and of an icon.
    pub leading: Option<Element<'a, Message>>,
    /// The picture it is shown with, if it has one.
    pub image: Option<&'a str>,
    /// The icon of its site, which stands where the picture would if
    /// there is none, or none that can be had: small, and whole.
    pub icon: Option<&'a str>,
    /// Whether a press on the card shows more of what it is, where it
    /// is, and does not lead away: the card then says so, at the end of
    /// the line over its title, as a long note does under what it says.
    pub more: bool,
}

/// The room the picture of a card set in `sizes` has, at the card's left
/// end: as tall as the card is inside its border, and as wide as the
/// proportions a picture is cut to make that, to the nearest point.
pub(super) fn picture_room(sizes: RowSizes) -> Size {
    let inside = link_preview_height(sizes) - 2.0 * CARD_BORDER;
    Size::new((inside * THUMBNAIL_ASPECT.0 as f32 / THUMBNAIL_ASPECT.1 as f32).round(), inside)
}

/// How round the corners of that room are, the top left one first and
/// round from there as a clock goes: the two that are against the
/// card's own, inside its border.
pub(super) const PICTURE_CORNERS: [f32; 4] = [CARD_RADIUS - CARD_BORDER, 0.0, 0.0, CARD_RADIUS - CARD_BORDER];

/// The card of `page`, as tall as [`link_preview_height`] says whatever
/// is in it: its picture at the left end, and beside it the line over
/// its title, its title, and the first lines of what describes it.
pub(super) fn page_card<'a>(page: Page<'a>, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { images, sizes, .. } = *context;
    let height = link_preview_height(sizes);
    // The picture fills the card's left end, top to bottom, cut to the
    // proportions it is asked for in. A picture that can't be had leaves
    // the card to the words.
    let Size { width: across, height: inside } = picture_room(sizes);
    let picture: Option<Element<'a, Message>> = page.image.and_then(|image| match images.get(image, ImageShape::Thumbnail) {
        // Rounded where it is set against the card's own corners, and
        // nowhere else.
        ImageState::Ready(loaded) => Some(
            container(Picture::new(loaded).set_in(PICTURE_CORNERS))
                .width(Length::Fixed(across))
                .height(Length::Fixed(inside))
                .into(),
        ),
        ImageState::Loading => {
            Some(waiting(container(MediaPlaceholder::new(None, inside).corners(PICTURE_CORNERS)).width(Length::Fixed(across))))
        }
        ImageState::Failed => None,
    });
    // Without one, the icon of its site: all of it, in the middle of a
    // square as tall as the card, no larger than an icon is shown and
    // no smaller than can be made out, whatever size it came. The room
    // is kept while it is on its way, and given to the words if it
    // can't be had.
    let icon = || {
        let side = (inside - 2.0 * PREVIEW_PADDING).clamp(1.0, LARGEST_ICON);
        let shown: Element<'a, Message> = match images.get(page.icon?, ImageShape::Icon) {
            ImageState::Ready(loaded) => {
                let (width, height) = (loaded.width.max(1) as f32, loaded.height.max(1) as f32);
                let times = (side.min(width.max(height).max(SMALLEST_ICON)) / width.max(height)).max(0.0);
                widget::image(loaded.handle.clone())
                    .width(Length::Fixed((width * times).round().max(1.0)))
                    .height(Length::Fixed((height * times).round().max(1.0)))
                    .content_fit(ContentFit::Fill)
                    .into()
            }
            ImageState::Loading => spinner(),
            ImageState::Failed => return None,
        };
        Some(container(shown).center_x(Length::Fixed(inside)).center_y(Length::Fixed(inside)).into())
    };
    let leading =
        page.leading.map(|leading| container(leading).center_x(Length::Fixed(inside)).center_y(Length::Fixed(inside)).into());
    let picture = leading.or(picture).or_else(icon);

    let text_color: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let dim = cosmic::theme::Text::Color(Color { a: PREVIEW_DIM, ..text_color });
    let over = cut_line(text(page.over).size(sizes.preview_site()).class(dim).wrapping(Wrapping::None));
    let over: Element<'a, Message> = match page.badge {
        // In the size of the line it starts, and no taller: the card is
        // as tall with it as without.
        Some(badge) => {
            let size = sizes.preview_site();
            let urgent: Color = cosmic::theme::active().cosmic().destructive_text_color().into();
            let badge = text(badge)
                .size(size)
                .font(cosmic::font::bold())
                .class(cosmic::theme::Text::Color(urgent))
                .wrapping(Wrapping::None);
            widget::Row::new()
                .push(badge)
                .push(over)
                .spacing(MORE_GAP)
                .height(Length::Fixed(line_height(size)))
                .align_y(Alignment::Center)
                .into()
        }
        None => over,
    };
    let over: Element<'a, Message> = if page.more {
        // In the size of the line it is at the end of, and no taller:
        // the card is as tall with it as without.
        let size = sizes.preview_site();
        let accent = context.accent;
        let more = text(fl!("note-show-more")).size(size).class(cosmic::theme::Text::Color(accent)).wrapping(Wrapping::None);
        let arrows = icon::icon(fold_icon(false))
            .size(size)
            .class(cosmic::theme::Svg::custom(move |_theme| svg::Style { color: Some(accent) }));
        widget::Row::new()
            .push(over)
            .push(more)
            .push(arrows)
            .spacing(MORE_GAP)
            .height(Length::Fixed(line_height(size)))
            .align_y(Alignment::Center)
            .into()
    } else {
        over
    };
    let title = text(page.title).size(sizes.preview_title()).font(cosmic::font::bold()).wrapping(Wrapping::None);
    let mut words = widget::Column::new().push(over).push(cut_line(title)).spacing(PREVIEW_SPACING);
    if let Some(description) = page.description {
        // As many lines as fit the room it is given, and no part of the
        // next.
        let lines = PREVIEW_DESCRIPTION_LINES * line_height(sizes.preview_description());
        let description = text(description).size(sizes.preview_description()).class(dim).wrapping(Wrapping::WordOrGlyph);
        words = words.push(container(description).width(Length::Fill).height(Length::Fixed(lines)).clip(true));
    }
    let words = container(words).padding(PREVIEW_PADDING).width(Length::Fill).height(Length::Fixed(inside));

    container(widget::Row::new().push_maybe(picture).push(words))
        .padding(CARD_BORDER)
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .class(card_style())
        .into()
}

/// The card of a link that turned out to be a video: as tall as any
/// preview, saying what it is and where, and playing it when it is
/// pressed.
fn video_offer<'a>(url: &'a str, context: &RowContext<'a>) -> Element<'a, Message> {
    let sizes = context.sizes;
    let inside = link_preview_height(sizes) - 2.0 * CARD_BORDER;
    let play = container(widget::icon::from_name("media-playback-start-symbolic").size(24))
        .center_x(Length::Fixed(inside))
        .center_y(Length::Fixed(inside));

    let text_color: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let dim = cosmic::theme::Text::Color(Color { a: PREVIEW_DIM, ..text_color });
    let site = reqwest::Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_string)).unwrap_or_default();
    let site = text(site).size(sizes.preview_site()).class(dim).wrapping(Wrapping::None);
    let title = text(fl!("video-offer")).size(sizes.preview_title()).font(cosmic::font::bold()).wrapping(Wrapping::None);
    let words = widget::Column::new().push(cut_line(site)).push(cut_line(title)).spacing(PREVIEW_SPACING);
    let words = container(words).padding(PREVIEW_PADDING).width(Length::Fill).center_y(Length::Fixed(inside));

    let card = container(widget::Row::new().push(play).push(words))
        .padding(CARD_BORDER)
        .width(Length::Fill)
        .height(Length::Fixed(link_preview_height(sizes)))
        .class(card_style());
    widget::mouse_area(card).on_press(Message::VideoPress(url.to_string())).interaction(mouse::Interaction::Pointer).into()
}

/// What a post on X says and shows, for a card: who wrote it and how
/// long ago, who it answers, what it says, its pictures and its video.
fn post_said<'a>(post: &'a Post, context: &RowContext<'a>) -> widget::Column<'a, Message, cosmic::Theme> {
    let RowContext { images, now, sizes, .. } = *context;
    let text_color: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let dim = cosmic::theme::Text::Color(Color { a: PREVIEW_DIM, ..text_color });

    // Their picture, round; and the room for it, until it is here or if
    // it can't be had.
    let face: Element<'a, Message> = match post.face.as_deref().map(|face| images.get(face, ImageShape::Circle)) {
        Some(ImageState::Ready(loaded)) => {
            widget::image(loaded.handle.clone()).width(Length::Fixed(POST_FACE_SIZE)).height(Length::Fixed(POST_FACE_SIZE)).into()
        }
        _ => container(MediaPlaceholder::new(None, POST_FACE_SIZE).radius(POST_FACE_SIZE / 2.0))
            .width(Length::Fixed(POST_FACE_SIZE))
            .into(),
    };
    let who = widget::Row::new()
        .push(text(post.name.as_str()).size(sizes.name()).font(cosmic::font::bold()).wrapping(Wrapping::None))
        .push(text(format!("@{}", post.handle)).size(sizes.time()).class(dim).wrapping(Wrapping::None))
        .spacing(POST_FACE_GAP)
        .align_y(Alignment::Center);
    let when = post.created_at.map(|at| text(relative_time(now, at)).size(sizes.time()).wrapping(Wrapping::None));
    let header =
        widget::Row::new().push(face).push(cut_line(who)).push_maybe(when).spacing(POST_FACE_GAP).align_y(Alignment::Center);

    let answers = post.answers.as_deref().map(|answered| {
        let whom = format!("@{answered}");
        text(fl!("post-answers", name = whom.as_str())).size(sizes.time()).class(dim).wrapping(Wrapping::WordOrGlyph)
    });
    let says = (!post.text.is_empty())
        .then(|| text(post.text.as_str()).size(sizes.text()).wrapping(Wrapping::WordOrGlyph).width(Length::Fill));
    let mut column =
        widget::Column::new().push(header).push_maybe(answers).push_maybe(says).spacing(NOTE_SPACING).width(Length::Fill);
    for picture in &post.pictures {
        column = column.push(note_image(picture, context));
    }
    column
        .push_maybe(post.video.as_ref().map(|video| video_box(&video.url, POST_SITE, video.size, &video.posters, false, context)))
}

/// All of the post on X at `url`: what it says and shows, the post it
/// quotes in a card of its own, and under those the way to it in the
/// browser and the way back to the card that says how it starts, which
/// is what `fold` asks for.
fn post_card<'a>(post: &'a Post, url: &'a str, fold: Message, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { accent, sizes, .. } = *context;
    let inset = CARD_BORDER + PREVIEW_PADDING;
    let quoted = post
        .quoted
        .as_deref()
        .map(|quoted| container(post_said(quoted, context)).padding(inset).width(Length::Fill).class(card_style()));
    let way = |says: String, message: Message| -> Element<'a, Message> {
        let says = text(says).size(sizes.time()).class(cosmic::theme::Text::Color(accent)).wrapping(Wrapping::None);
        widget::mouse_area(says).on_press(message).interaction(mouse::Interaction::Pointer).into()
    };
    let foot = widget::Row::new()
        .push(way(fl!("video-open"), Message::OpenUrl(url.to_string())))
        .push(widget::Space::new().width(Length::Fill))
        .push(way(fl!("note-show-less"), fold))
        .align_y(Alignment::Center);
    container(post_said(post, context).push_maybe(quoted).push(foot))
        .padding(inset)
        .width(Length::Fill)
        .class(card_style())
        .into()
}

/// A bolt and, after it, how many sats were put into something on
/// Stacker News, in words: in text of `size`, the bolt in `accent`.
fn sats_line<'a>(sats: u64, size: u16, accent: Color) -> Element<'a, Message> {
    let bolt = icon::icon(zap_icon())
        .size(ITEM_SATS_BOLT_SIZE)
        .class(cosmic::theme::Svg::custom(move |_theme| svg::Style { color: Some(accent) }));
    let said = text(fl!("who-sats", sats = compact_count(sats))).size(size).wrapping(Wrapping::None);
    widget::Row::new().push(bolt).push(said).spacing(ITEM_SATS_GAP).align_y(Alignment::Center).into()
}

/// The territories `item` is in, each after its `~`, in one line.
fn territories(item: &Item) -> String {
    item.territories.iter().map(|territory| format!("~{territory}")).collect::<Vec<_>>().join(" ")
}

/// What an item on Stacker News is called, on its card: its title, or
/// of an answer, what it is an answer under.
fn item_title(item: &Item) -> Cow<'_, str> {
    match (&item.title, &item.under) {
        (Some(title), _) => title.as_str().into(),
        (None, Some(under)) => fl!("stacker-under", title = under.as_str()).into(),
        (None, None) => fl!("stacker-comment").into(),
    }
}

/// The card of the item on Stacker News `item` before it is asked for
/// all of it: as tall as the card of any page. What was put into it
/// stands where the picture of a page would; beside that are where it
/// is, what it is called, who posted it, how many answered and how
/// long ago, and what it links to or how it starts.
fn item_gist<'a>(item: &'a Item, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { accent, now, sizes, .. } = *context;
    let text_color: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let dim = cosmic::theme::Text::Color(Color { a: PREVIEW_DIM, ..text_color });

    // What was put into it, large, under a bolt: all of the square,
    // faintly in the accent colour, round where the card is.
    let bolt = icon::icon(zap_icon())
        .size(ITEM_BOLT_SIZE)
        .class(cosmic::theme::Svg::custom(move |_theme| svg::Style { color: Some(accent) }));
    let sats = text(compact_count(item.sats)).size(sizes.preview_title()).font(cosmic::font::bold()).wrapping(Wrapping::None);
    let unit = text(fl!("stacker-sats-unit")).size(sizes.preview_site()).class(dim).wrapping(Wrapping::None);
    let stacked = widget::Column::new().push(bolt).push(sats).push(unit).align_x(Alignment::Center);
    let badge = container(stacked).center(Length::Fill).class(cosmic::theme::Container::custom(move |_theme| container::Style {
        background: Some(cosmic::iced::Background::Color(Color { a: ITEM_BADGE_ALPHA, ..accent })),
        border: cosmic::iced::Border { radius: PICTURE_CORNERS.into(), ..cosmic::iced::Border::default() },
        ..container::Style::default()
    }));

    let over = match territories(item) {
        within if within.is_empty() => ITEM_SITE.to_string(),
        within => format!("{within} \u{b7} {ITEM_SITE}"),
    };
    // Who, how many answers and how long ago, in one line; and under
    // it what it links to, or else how it starts.
    let mut about = vec![format!("@{}", item.by), fl!("stacker-comments", count = item.comments)];
    about.extend(item.created_at.map(|at| relative_time(now, at)));
    let links = item.link.as_deref().and_then(|link| reqwest::Url::parse(link).ok()).map(|link| link_label(&link));
    let starts = links.as_deref().or(Some(item.gist.as_str()).filter(|gist| !gist.is_empty()));
    let description = about.join(" \u{b7} ") + &starts.map(|starts| format!("\n{starts}")).unwrap_or_default();
    page_card(
        Page {
            over: over.into(),
            badge: None,
            title: item_title(item),
            description: Some(description.into()),
            leading: Some(badge.into()),
            image: None,
            icon: None,
            more: true,
        },
        context,
    )
}

/// Whoever wrote something on Stacker News, in a line: their picture,
/// round, the name they go by, `beside` it, and at the end of the line
/// how long ago `created_at` was.
fn item_by<'a>(
    by: &'a str,
    face: Option<&'a str>,
    beside: Option<Element<'a, Message>>,
    created_at: Option<u64>,
    context: &RowContext<'a>,
) -> Element<'a, Message> {
    let RowContext { images, now, sizes, .. } = *context;
    // Their picture; and the room for it, until it is here or if it
    // can't be had.
    let face: Element<'a, Message> = match face.map(|face| images.get(face, ImageShape::Circle)) {
        Some(ImageState::Ready(loaded)) => {
            widget::image(loaded.handle.clone()).width(Length::Fixed(POST_FACE_SIZE)).height(Length::Fixed(POST_FACE_SIZE)).into()
        }
        _ => container(MediaPlaceholder::new(None, POST_FACE_SIZE).radius(POST_FACE_SIZE / 2.0))
            .width(Length::Fixed(POST_FACE_SIZE))
            .into(),
    };
    let name = text(format!("@{by}")).size(sizes.name()).font(cosmic::font::bold()).wrapping(Wrapping::None);
    let who = widget::Row::new().push(name).push_maybe(beside).spacing(POST_FACE_GAP).align_y(Alignment::Center);
    let when = created_at.map(|at| text(relative_time(now, at)).size(sizes.time()).wrapping(Wrapping::None));
    widget::Row::new().push(face).push(cut_line(who)).push_maybe(when).spacing(POST_FACE_GAP).align_y(Alignment::Center).into()
}

/// An answer to an item on Stacker News, in a card of its own: who
/// wrote it, what was put into it and how long ago, what it says, and
/// how many answered it in turn.
fn item_reply<'a>(reply: &'a Reply, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { accent, sizes, .. } = *context;
    let text_color: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let dim = cosmic::theme::Text::Color(Color { a: PREVIEW_DIM, ..text_color });
    let sats = (reply.sats > 0).then(|| sats_line(reply.sats, sizes.time(), accent));
    let says = (!reply.said.segments.is_empty()).then(|| said_elsewhere(&reply.said, context));
    let answered = (reply.replies > 0)
        .then(|| text(fl!("stacker-replies", count = reply.replies)).size(sizes.time()).class(dim).wrapping(Wrapping::None));
    let said = widget::Column::new()
        .push(item_by(&reply.by, reply.face.as_deref(), sats, reply.created_at, context))
        .push_maybe(says)
        .push_maybe(answered)
        .spacing(NOTE_SPACING)
        .width(Length::Fill);
    container(said).padding(CARD_BORDER + PREVIEW_PADDING).width(Length::Fill).class(card_style()).into()
}

/// What the poll of an item on Stacker News offers, a line each: how
/// many of a hundred who chose anything chose it, and what it is, with
/// a bar across the line as far as that many of a hundred are of it.
fn item_poll<'a>(item: &'a Item, context: &RowContext<'a>) -> Option<Element<'a, Message>> {
    let RowContext { accent, sizes, .. } = *context;
    if item.poll.is_empty() {
        return None;
    }
    let all: u64 = item.poll.iter().map(|choice| choice.chosen).sum();
    let share = Length::Fixed(f32::from(sizes.text()) * POLL_SHARE_TIMES);
    let mut lines = widget::Column::new().spacing(PREVIEW_SPACING).width(Length::Fill);
    for choice in &item.poll {
        let of_a_hundred = (choice.chosen * 100).checked_div(all).unwrap_or_default();
        let chosen = text(format!("{of_a_hundred}%"))
            .size(sizes.text())
            .font(cosmic::font::bold())
            .wrapping(Wrapping::None)
            .width(share)
            .align_x(Alignment::End);
        let offered = text(choice.offered.as_str()).size(sizes.text()).wrapping(Wrapping::WordOrGlyph).width(Length::Fill);
        let line = container(widget::Row::new().push(chosen).push(offered).spacing(POLL_GAP)).padding(POLL_BAR_PADDING);
        // Over the line, and faint enough to be read through: the
        // line is as tall as what it says, and the bar as tall as it.
        let across = u16::try_from(of_a_hundred.min(100)).unwrap_or(100);
        let bar = container(widget::Space::new()).width(Length::FillPortion(across.max(1))).height(Length::Fill).class(
            cosmic::theme::Container::custom(move |_theme| container::Style {
                background: Some(cosmic::iced::Background::Color(Color { a: POLL_BAR_ALPHA, ..accent })),
                border: cosmic::iced::Border { radius: POLL_BAR_RADIUS.into(), ..cosmic::iced::Border::default() },
                ..container::Style::default()
            }),
        );
        let rest = (across < 100).then(|| widget::Space::new().width(Length::FillPortion(100 - across.max(1))));
        let bar = (across > 0).then(|| widget::Row::new().push(bar).push_maybe(rest));
        lines = lines.push(cosmic::iced::widget::stack(std::iter::once(line.into()).chain(bar.map(Into::into))));
    }
    let text_color: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let dim = cosmic::theme::Text::Color(Color { a: PREVIEW_DIM, ..text_color });
    Some(lines.push(text(fl!("stacker-votes", count = all)).size(sizes.time()).class(dim).wrapping(Wrapping::None)).into())
}

/// All of the item on Stacker News at `url`: who posted it, where and
/// when; what it is called; what it links to, which opens that; what
/// it says; what its poll offers; what was put into it and how many
/// answered; the first of those answers, each in a card of its own; and
/// under those the way to it in the browser and the way back to the
/// card it was, which is what `fold` asks for.
fn item_card<'a>(item: &'a Item, url: &'a str, fold: Message, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { accent, sizes, .. } = *context;
    let text_color: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let dim = cosmic::theme::Text::Color(Color { a: PREVIEW_DIM, ..text_color });
    let inset = CARD_BORDER + PREVIEW_PADDING;

    let within = Some(territories(item)).filter(|within| !within.is_empty());
    let within = within.map(|within| text(within).size(sizes.time()).class(dim).wrapping(Wrapping::None).into());
    let title =
        text(item_title(item)).size(sizes.text()).font(cosmic::font::bold()).wrapping(Wrapping::WordOrGlyph).width(Length::Fill);
    // Where the item leads, of one that is a link: there, and not to
    // Stacker News.
    let leads = item.link.as_deref().map(|link| {
        let label = reqwest::Url::parse(link).ok().map_or_else(|| link.to_string(), |link| link_label(&link));
        let says = text(label).size(sizes.text()).class(cosmic::theme::Text::Color(accent)).wrapping(Wrapping::WordOrGlyph);
        widget::mouse_area(says).on_press(Message::OpenUrl(link.to_string())).interaction(mouse::Interaction::Pointer)
    });
    let says = (!item.said.segments.is_empty()).then(|| said_elsewhere(&item.said, context));

    // What was put into it, and what else there is to say of it in
    // figures, in one line.
    let mut counted = vec![fl!("stacker-comments", count = item.comments)];
    counted.extend((item.boost > 0).then(|| fl!("stacker-boost", sats = compact_count(item.boost))));
    counted.extend(item.bounty.map(|bounty| fl!("stacker-bounty", sats = compact_count(bounty))));
    let counted = text(format!("\u{b7} {}", counted.join(" \u{b7} "))).size(sizes.time()).class(dim).wrapping(Wrapping::None);
    let figures = widget::Row::new()
        .push(sats_line(item.sats, sizes.time(), accent))
        .push(cut_line(counted))
        .spacing(MORE_GAP)
        .align_y(Alignment::Center);

    let way = |says: String, message: Message| -> Element<'a, Message> {
        let says = text(says).size(sizes.time()).class(cosmic::theme::Text::Color(accent)).wrapping(Wrapping::None);
        widget::mouse_area(says).on_press(message).interaction(mouse::Interaction::Pointer).into()
    };
    let foot = widget::Row::new()
        .push(way(fl!("video-open"), Message::OpenUrl(url.to_string())))
        .push(widget::Space::new().width(Length::Fill))
        .push(way(fl!("note-show-less"), fold))
        .align_y(Alignment::Center);

    let mut column = widget::Column::new()
        .push(item_by(&item.by, item.face.as_deref(), within, item.created_at, context))
        .push(title)
        .push_maybe(leads)
        .push_maybe(says)
        .push_maybe(item_poll(item, context))
        .push(figures)
        .spacing(NOTE_SPACING)
        .width(Length::Fill);
    for reply in &item.replies {
        column = column.push(item_reply(reply, context));
    }
    container(column.push(foot)).padding(inset).width(Length::Fill).class(card_style()).into()
}

/// The preview of the page at `url`, the `which`th of those previewed
/// under the note `note`: the card, once the page has said what it is;
/// the room the card will take, until then; and nothing, if the page has
/// nothing to say.
pub fn link_preview<'a>(note: EventId, which: usize, url: &'a str, context: &RowContext<'a>) -> Option<Element<'a, Message>> {
    let RowContext { previews, sizes, .. } = *context;
    let height = link_preview_height(sizes);
    let preview = match previews.get(url) {
        PreviewState::Ready(preview) => preview,
        PreviewState::Loading => return Some(waiting(MediaPlaceholder::new(None, height).radius(CARD_RADIUS))),
        PreviewState::Video => return Some(video_offer(url, context)),
        PreviewState::Post(post) if context.expanded.has_post(&note, which) => {
            return Some(post_card(post, url, Message::TogglePostCard(note, which), context));
        }
        PreviewState::Post(post) => {
            // As tall as the card of any page, until it is asked for
            // all of the post.
            let card = page_card(
                Page {
                    over: format!("@{} \u{b7} {POST_SITE}", post.handle).into(),
                    badge: None,
                    title: post.name.as_str().into(),
                    description: Some(post.gist.as_str()).filter(|gist| !gist.is_empty()).map(Cow::Borrowed),
                    leading: None,
                    image: post.picture(),
                    icon: None,
                    more: true,
                },
                context,
            );
            return Some(
                widget::mouse_area(card)
                    .on_press(Message::TogglePostCard(note, which))
                    .interaction(mouse::Interaction::Pointer)
                    .into(),
            );
        }
        PreviewState::Item(item) if context.expanded.has_post(&note, which) => {
            return Some(item_card(item, url, Message::TogglePostCard(note, which), context));
        }
        PreviewState::Item(item) => {
            // As tall as the card of any page, until it is asked for
            // all of the item.
            return Some(
                widget::mouse_area(item_gist(item, context))
                    .on_press(Message::TogglePostCard(note, which))
                    .interaction(mouse::Interaction::Pointer)
                    .into(),
            );
        }
        PreviewState::Nothing => return None,
    };

    let card = page_card(
        Page {
            over: preview.site.as_str().into(),
            badge: None,
            title: preview.title.as_str().into(),
            description: preview.description.as_deref().map(Cow::Borrowed),
            leading: None,
            image: preview.image.as_deref(),
            icon: preview.icon.as_deref(),
            more: false,
        },
        context,
    );
    Some(widget::mouse_area(card).on_press(Message::OpenUrl(url.to_string())).interaction(mouse::Interaction::Pointer).into())
}
