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

use std::borrow::Cow;

use cosmic::Element;
use cosmic::iced::widget::text::Wrapping;
use cosmic::iced::widget::{Stack, svg};
use cosmic::iced::{Alignment, Color, ContentFit, Length, mouse};
use cosmic::widget::{self, container, icon, text};
use nostr_sdk::prelude::EventId;

use crate::fl;
use crate::helpers::relative_time;
use crate::images::{ImageShape, ImageState, LARGEST_ICON, THUMBNAIL_ASPECT};
use crate::messages::Message;
use crate::previews::PreviewState;
use crate::views::components::note_row::{NOTE_SPACING, RowContext, RowSizes, line_height, note_image};
use crate::views::components::video_box::video_box;
use crate::views::components::{CARD_BORDER, CARD_RADIUS, MediaPlaceholder, card_style, fold_icon};
use crate::x_post::Post;

/// The room between the card's edge and what it says, and between the
/// lines it says it in.
const PREVIEW_PADDING: f32 = 8.0;
const PREVIEW_SPACING: f32 = 2.0;

/// How many lines of a page's description the card shows.
const PREVIEW_DESCRIPTION_LINES: f32 = 2.0;

/// How much dimmer than the text the site and the description are.
pub(super) const PREVIEW_DIM: f32 = 0.7;

/// How wide and tall the spinner is that turns where a card, or the
/// picture of one, is on its way.
const SPINNER_SIZE: f32 = 24.0;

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

/// `room`, which is kept for what is on its way, with a spinner turning
/// in its middle: it is as large with it as without, so nothing moves
/// for it. The spinner asks to be drawn again for as long as it is in a
/// row that is built, which is one in view, and takes nothing once what
/// it waits for is there.
fn waiting<'a>(room: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let spinner = container(widget::indeterminate_circular().size(SPINNER_SIZE)).center(Length::Fill);
    Stack::new().push(room).push(spinner).into()
}

/// One line of the card, cut where the card ends rather than wrapped.
pub(super) fn cut_line<'a>(line: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(line).width(Length::Fill).clip(true).into()
}

/// What the card of a page says: a link's, an article's.
pub(super) struct Page<'a> {
    /// The small line over its title: where it is, what it is.
    pub over: Cow<'a, str>,
    pub title: Cow<'a, str>,
    pub description: Option<&'a str>,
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

/// The card of `page`, as tall as [`link_preview_height`] says whatever
/// is in it: its picture at the left end, and beside it the line over
/// its title, its title, and the first lines of what describes it.
pub(super) fn page_card<'a>(page: Page<'a>, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { images, sizes, .. } = *context;
    let height = link_preview_height(sizes);
    // The picture fills the card's left end, top to bottom, cut to the
    // proportions it is asked for in. A picture that can't be had leaves
    // the card to the words.
    let inside = height - 2.0 * CARD_BORDER;
    let across = (inside * THUMBNAIL_ASPECT.0 as f32 / THUMBNAIL_ASPECT.1 as f32).round();
    let left_corners = [CARD_RADIUS - CARD_BORDER, 0.0, 0.0, CARD_RADIUS - CARD_BORDER];
    let picture: Option<Element<'a, Message>> = page.image.and_then(|image| match images.get(image, ImageShape::Thumbnail) {
        ImageState::Ready(loaded) => Some(
            widget::image(loaded.handle.clone())
                .width(Length::Fixed(across))
                .height(Length::Fixed(inside))
                .content_fit(ContentFit::Fill)
                .border_radius(left_corners)
                .into(),
        ),
        ImageState::Loading => Some(waiting(container(MediaPlaceholder::new(None, inside)).width(Length::Fixed(across)))),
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
            ImageState::Loading => widget::indeterminate_circular().size(SPINNER_SIZE).into(),
            ImageState::Failed => return None,
        };
        Some(container(shown).center_x(Length::Fixed(inside)).center_y(Length::Fixed(inside)).into())
    };
    let picture = picture.or_else(icon);

    let text_color: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let dim = cosmic::theme::Text::Color(Color { a: PREVIEW_DIM, ..text_color });
    let over = cut_line(text(page.over).size(sizes.preview_site()).class(dim).wrapping(Wrapping::None));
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
    column.push_maybe(post.video.as_ref().map(|video| video_box(&video.url, POST_SITE, video.size, &video.posters, context)))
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
                    title: post.name.as_str().into(),
                    description: Some(post.gist.as_str()).filter(|gist| !gist.is_empty()),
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
        PreviewState::Nothing => return None,
    };

    let card = page_card(
        Page {
            over: preview.site.as_str().into(),
            title: preview.title.as_str().into(),
            description: preview.description.as_deref(),
            image: preview.image.as_deref(),
            icon: preview.icon.as_deref(),
            more: false,
        },
        context,
    );
    Some(widget::mouse_area(card).on_press(Message::OpenUrl(url.to_string())).interaction(mouse::Interaction::Pointer).into())
}
