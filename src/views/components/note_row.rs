// SPDX-License-Identifier: MIT

//! One note as a row of a list: who wrote it and when, what it says, its
//! images, its videos, the notes it quotes, and a preview of the web page
//! it links to.
//! The feed, a thread and the notes on a profile are lists of these.
//!
//! The author's picture sits beside their name, and what they wrote runs
//! under both, the full width of the list. Set in beside the picture, a
//! note would leave a margin as wide as the picture empty all the way down.
//!
//! How large a row is set is the reader's to say, in the settings: see
//! [`RowSizes`].
//!
//! A long note is cut, and says so with a button under its text that
//! shows the rest where the note is, in its row: nothing above the row
//! moves, and what is under it makes room. Under all of the text the
//! button shows less again. See [`Reading`].

use std::cell::LazyCell;
use std::collections::HashMap;
use std::ops::Range;

use cosmic::Element;
use cosmic::iced::font::{Style as FontStyle, Weight};
use cosmic::iced::widget::Stack;
use cosmic::iced::widget::text::{Shaping, Span, Wrapping};
use cosmic::iced::widget::{rich_text, span, svg};
use cosmic::iced::{Alignment, Background, Border, Color, Font, Length, Point, border, mouse};
use cosmic::widget::menu::menu_button;
use cosmic::widget::popover::{Position, popover};
use cosmic::widget::{self, button, container, icon, text};
use nostr_sdk::prelude::{EventId, PublicKey, RelayUrl};

use crate::fl;
use crate::helpers::{compact_count, relative_time, truncate_chars};
use crate::images::{ImageShape, ImageState, ImageStore, LoadedImage};
use crate::messages::Message;
use crate::nostr::app::AppLink;
use crate::nostr::article::ArticleLink;
use crate::nostr::bookmarks::Bookmarks;
use crate::nostr::content::{Content, Highlight, NoteImage, NoteVideo, Quote, Segment, Source, link_label};
use crate::nostr::engagement::{Did, Engagement, Left, Reaction};
use crate::nostr::markdown::{Align, Block, Style};
use crate::nostr::models::{Client, Note, Profile, Repost, display_name};
use crate::nostr::outbox::Whereabouts;
use crate::previews::{PreviewState, PreviewStore};
use crate::state::{Expanded, HandlerSaid, Passing, ReactionMenu, RepostMenu, ShareMenu, Sharing, ViaMenu, WHO_SHOWN, WhoMenu};
use crate::video::Videos;
use crate::views::components::app_card::{AppShown, LABEL_ALPHA, LABEL_GAP, Showing, app_card, app_card_height, pill};
use crate::views::components::article::{
    article_card, article_card_height, article_head, article_head_height, article_link, article_topics, article_topics_height,
};
use crate::views::components::emoji_text::{self, EmojiText};
use crate::views::components::site_card::{own_site_card, site_card, site_card_height};
use crate::views::components::table_grid::{TABLE_CELL_PADDING_X, TABLE_CELL_PADDING_Y, TABLE_LINE, TableGrid, column_widths};
use crate::views::components::{
    MENU_GAP, MENU_WIDTH, Marked, MediaPlaceholder, POPUP_MAX_WIDTH, Picture, ScrollPosition, avatar, bookmark_icon, fold_icon,
    like_icon, link_icon, link_preview, link_preview_height, menu_at, quote_link, quoted_note, quoted_note_height, reaction_menu,
    relays_icon, reply_icon, repost_icon, shown_size, sound_box, sound_height, stream_card, stream_card_height, video_box,
    video_height, waiting, zap_icon,
};

/// The sizes a row is set in, all from one: the size of a note's text,
/// which the settings keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowSizes {
    text: u16,
}

impl RowSizes {
    /// The sizes that go with note text of size `text`.
    pub fn new(text: u16) -> Self {
        Self { text }
    }

    /// What a note says.
    pub(super) fn text(self) -> u16 {
        self.text
    }

    /// Who wrote it: as large as what they wrote, and bold.
    pub(super) fn name(self) -> u16 {
        self.text
    }

    /// How long ago: small print.
    pub(super) fn time(self) -> u16 {
        self.text.saturating_sub(2)
    }

    /// The count beside an action.
    fn action_text(self) -> u16 {
        self.text.saturating_sub(1)
    }

    /// The icon of an action.
    fn action_icon(self) -> u16 {
        self.text + 1
    }

    /// The site a previewed page is on: small print, as the time is.
    pub(super) fn preview_site(self) -> u16 {
        self.time()
    }

    /// The title of a previewed page: as large as what the note says, and
    /// bold.
    pub(super) fn preview_title(self) -> u16 {
        self.text
    }

    /// The few words about a previewed page: a little smaller than what
    /// the note says.
    pub(super) fn preview_description(self) -> u16 {
        self.text.saturating_sub(1)
    }
}

/// What a row is told of the account's bookmarks.
#[derive(Clone, Copy)]
pub enum Bookmarking<'a> {
    /// The account keeps none: nobody is signed in with a key, which
    /// reading and writing them takes.
    Unavailable,
    /// What it has bookmarked is not known yet.
    Unknown,
    /// What it has bookmarked, and the one note whose bookmark is being
    /// put on (`true`) or taken off just now.
    Known { bookmarks: &'a Bookmarks, pending: Option<(EventId, bool)> },
    /// Its bookmarks could not be read: why, in the user's language.
    Unreadable(&'a str),
}

impl Bookmarking<'_> {
    /// Whether the note `id` shows as bookmarked: as the change on its way
    /// will leave it, if one is, and as the bookmarks have it otherwise.
    /// `None` for an account that keeps no bookmarks.
    fn shows(self, id: &EventId) -> Option<bool> {
        match self {
            Self::Unavailable => None,
            Self::Unknown | Self::Unreadable(_) => Some(false),
            Self::Known { pending: Some((changing, to)), .. } if changing == *id => Some(to),
            Self::Known { bookmarks, .. } => Some(bookmarks.has(id)),
        }
    }
}

/// What a row is told of reacting to notes.
#[derive(Clone, Copy)]
pub struct Reacting<'a> {
    /// What to react with is on offer, for one note, if it is.
    pub menu: Option<&'a ReactionMenu>,
    /// The emoji offered first: the ones the reader reacts with most.
    pub suggested: &'a [String],
}

impl Reacting<'_> {
    /// Nothing on offer, and nothing to offer.
    pub const NONE: Self = Self { menu: None, suggested: &[] };
}

/// What every row of a list is built with, beside its own note.
#[derive(Clone, Copy)]
pub struct RowContext<'a> {
    /// What is known about note authors.
    pub profiles: &'a HashMap<PublicKey, Profile>,
    /// Avatars and the images in notes.
    pub images: &'a ImageStore,
    /// What the web pages notes link to say of themselves.
    pub previews: &'a PreviewStore,
    /// The video that plays, if one does.
    pub videos: &'a Videos,
    /// What was made of the notes seen.
    pub engagement: &'a HashMap<EventId, Engagement>,
    /// The relays each note was seen on, for the notes seen on any.
    pub seen_on: &'a HashMap<EventId, Vec<RelayUrl>>,
    /// Now, in seconds since the Unix epoch: what "5m" is counted from.
    pub now: u64,
    /// The colour links, mentions and the account's own likes and reposts
    /// are set in.
    pub accent: Color,
    /// Whether the account can publish: reply to a note, repost it, like
    /// it.
    pub can_publish: bool,
    /// The repost menu that is open, if one is.
    pub repost_menu: Option<RepostMenu>,
    /// The ways to share a note that are on offer, if any are.
    pub share_menu: Option<ShareMenu>,
    /// Who left something on a note, if that is on show.
    pub who: Option<&'a WhoMenu>,
    /// What the client a note was written with says of itself, if that
    /// is on show.
    pub via: Option<&'a ViaMenu>,
    /// The note the relays it was seen on are on show of, if one's are.
    pub seen: Option<EventId>,
    /// What there is to react with, and whether it is on offer.
    pub reacting: Reacting<'a>,
    /// The long notes whose rows show all they say.
    pub expanded: &'a Expanded,
    /// The row the keyboard is at, in this list, if it is at any: the one
    /// that is marked.
    pub marked: Option<EventId>,
    /// The note a share link to which was copied just now, if one was.
    pub share_copied: Option<EventId>,
    /// The website kept on Nostr that is being opened, if one is: the
    /// name hosts on the web know it by.
    pub site_opening: Option<&'a str>,
    /// The picture that was copied just now, if one was: where it is.
    pub picture_copied: Option<&'a str>,
    /// A menu that is no row's own is open over the list: the one behind
    /// the cog.
    pub menu_open: bool,
    /// What the account has bookmarked.
    pub bookmarking: Bookmarking<'a>,
    /// How large the row is set.
    pub sizes: RowSizes,
}

impl RowContext<'_> {
    /// Whether a menu is open over the list: a row's own, or the one
    /// behind the cog. A click beside it is to put it away, and no more.
    pub(super) fn under_a_menu(&self) -> bool {
        self.repost_menu.is_some()
            || self.share_menu.is_some()
            || self.who.is_some()
            || self.via.is_some()
            || self.seen.is_some()
            || self.reacting.menu.is_some()
            || self.menu_open
            || self.videos.speed_menu()
    }
}

/// Space above a row's content, and between its parts.
pub(super) const NOTE_PADDING_TOP: u16 = 8;
pub(super) const NOTE_SPACING: u16 = 4;

/// How wide the author's picture is, and the gap between it and their
/// name.
pub(super) const NOTE_AVATAR_SIZE: f32 = 32.0;
pub(super) const NOTE_AVATAR_GAP: u16 = 8;

/// A note's image is shown as wide as the note, from one edge to the
/// other, unless it is narrower than that itself (see [`shown_size`]), with
/// its corners rounded this much. Until it has loaded it is given the room
/// it will take, if the note says its size, and this height if not.
const NOTE_IMAGE_RADIUS: f32 = 6.0;
const NOTE_IMAGE_FALLBACK_HEIGHT: f32 = 180.0;

/// How much of the text's colour what a note quotes is set in, and how
/// much of it stands behind code.
const QUIET_TEXT_ALPHA: f32 = 0.65;
const BEHIND_CODE_ALPHA: f32 = 0.12;

/// The corners of what stands behind code, and how far it reaches past
/// the code at either side. It takes no room: the text is where it would
/// be without it.
const CODE_RADIUS: f32 = 3.0;
const CODE_PADDING: [f32; 2] = [0.0, 2.0];

/// Lines of code that stand apart: the room around them, and the corners
/// of what is behind them.
const CODE_BLOCK_PADDING: u16 = 8;
const CODE_BLOCK_RADIUS: f32 = 6.0;

/// How much larger than the text the headings of the first three levels
/// are. The others are as large as the text, and bold as these.
const HEADING_SCALES: [f32; 3] = [1.5, 1.3, 1.15];

/// The bar a highlighted passage stands behind: how wide it is, how
/// strong its colour, and how far the passage is from it.
const HIGHLIGHT_BAR_WIDTH: f32 = 3.0;
const HIGHLIGHT_BAR_ALPHA: f32 = 0.6;
const HIGHLIGHT_GAP: f32 = 10.0;

/// How much of the text's colour the bar is that what a note quotes
/// stands beside: it is as wide as a highlight's, and as far from what
/// it is beside.
const QUOTE_BAR_ALPHA: f32 = 0.35;

/// A rule between two parts of a note: how thick, and how much of the
/// text's colour.
const RULE_HEIGHT: f32 = 1.0;
const RULE_ALPHA: f32 = 0.35;

/// How much of the text's colour the line under the first row of a table
/// is, and the lines under the others.
const TABLE_HEAD_LINE_ALPHA: f32 = 0.5;
const TABLE_LINE_ALPHA: f32 = 0.2;

/// How many letters wide someone's name is taken to be, in a cell of a
/// table, before it is known who they are.
const MENTION_WIDTH_CHARS: usize = 12;

/// How wide a letter of code is, as a share of its size: all of them are.
const CODE_CHAR_WIDTH_PER_SIZE: f32 = 0.6;

/// The line of actions under a note: how much room each action has around
/// it.
const NOTE_ACTION_PADDING: [u16; 2] = [2, 6];

/// How wide each action is, count and all, so that the same action sits at
/// the same place in every row whatever the counts are. Narrow enough
/// that the four of them and what is at the right end of the line all
/// have their room in the narrowest popup, at the largest size.
const NOTE_ACTION_WIDTH: f32 = 60.0;

/// How much dimmer than the text an action is that hasn't been taken.
pub(super) const NOTE_ACTION_DIM: f32 = 0.6;

/// The gap between an action's icon and the count beside it.
const NOTE_ACTION_GAP: f32 = 4.0;

/// How wide a figure of a count is, as a share of the count's size, at
/// the most.
const FIGURE_WIDTH_PER_SIZE: f32 = 0.65;

/// How much of why the bookmarks could not be read is said to whoever
/// points at the bookmark action.
const BOOKMARK_REASON_MAX_CHARS: usize = 120;

/// The thickness of the line under a row.
pub(super) const NOTE_DIVIDER_HEIGHT: f32 = 1.0;

/// The button under a long note's text, which shows more of it or less:
/// the room above and under its label, the room before the label and
/// after the arrows beside it, and the gap between the two. Less room
/// after than before: the arrows are drawn well inside the square they
/// are given, and what shows on either side is then the same.
const FOLD_PADDING_Y: u16 = 3;
const FOLD_PADDING_BEFORE: u16 = 12;
const FOLD_PADDING_AFTER: u16 = 8;
const FOLD_GAP: f32 = 4.0;

/// How much of what a long note says is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reading {
    /// Cut, and no more to be had here: a note quoted in another, whose
    /// own view has the rest.
    Quoted,
    /// Cut, with a button under it that shows the rest: a row, as it
    /// first shows.
    Cut,
    /// All of it, with a button under it that cuts it again: a row that
    /// was asked for the rest.
    Whole,
}

impl Reading {
    /// How the row of a note is read: all of it if `in_full`.
    fn of_row(in_full: bool) -> Self {
        if in_full { Self::Whole } else { Self::Cut }
    }
}

/// What [`estimated_note_height`] assumes of text it hasn't seen laid out:
/// how tall a line is and how wide a character is on average, both as a
/// share of the text's size. Read off rows laid out with the real text
/// renderer; `the_estimate_is_close_to_the_measured_row` holds them to it.
const LINE_HEIGHT_PER_SIZE: f32 = 1.4;
const CHAR_WIDTH_PER_SIZE: f32 = 0.48;

/// How wide a list is taken to be before it has been laid out once: as
/// wide as the popup opens, less the room around the list.
const UNMEASURED_LIST_WIDTH: f32 = POPUP_MAX_WIDTH - 26.0;

/// How tall a line of text of `size` is.
pub(super) fn line_height(size: u16) -> f32 {
    f32::from(size) * LINE_HEIGHT_PER_SIZE
}

/// How tall the line of actions under a note is: its icons or its counts,
/// whichever are taller, and the room around them.
fn action_height(sizes: RowSizes) -> f32 {
    f32::from(sizes.action_icon()).max(line_height(sizes.action_text())) + 2.0 * f32::from(NOTE_ACTION_PADDING[0])
}

/// How tall the button under a long note's text is: its label, and the
/// room above and under it.
fn fold_height(sizes: RowSizes) -> f32 {
    line_height(sizes.action_text()).max(f32::from(sizes.action_icon())) + 2.0 * f32::from(FOLD_PADDING_Y)
}

/// How tall what `note` says will be, near enough, set in `sizes` in room
/// `width` wide and read as `reading` says, with the space above each
/// part of it: each line of its text wrapped at a typical line length,
/// the button under a long one, each image at the height it will be
/// shown, each video in the room it has, each note it quotes as its card
/// or its link, and the preview of a page it links to, which is the
/// height it is.
pub(super) fn said_height(note: &Note, sizes: RowSizes, width: f32, reading: Reading) -> f32 {
    let spacing = f32::from(NOTE_SPACING);

    let chars_per_line = ((width / (f32::from(sizes.text()) * CHAR_WIDTH_PER_SIZE)) as usize).max(1);
    let (segments, line_chars) = note.content.text(reading == Reading::Whole);
    // The lines of its text, of which there are none where all of it
    // stands apart.
    let lines: usize = match segments.iter().all(Segment::stands_apart) {
        true => 0,
        false => line_chars.iter().map(|chars| chars.div_ceil(chars_per_line).max(1)).sum(),
    };
    // What stands apart, and the room between the parts.
    let played = |video: &NoteVideo| if video.sound { sound_height() } else { video_height(video.size, width) };
    // A note it quotes and an article it names: each as its card, or as
    // its link. A website it names: as a card, as tall with its
    // manifest at hand as without.
    let quote = |quote: &Quote| {
        note.quoted(quote.id).map_or(line_height(sizes.text()), |quoted| quoted_note_height(quoted, sizes, width))
    };
    let article = |link: &ArticleLink| note.article_named(link).map_or(line_height(sizes.text()), |_| article_card_height(sizes));
    let apart: f32 = segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Block(block) => Some(block_height(block, sizes, width)),
            Segment::Picture(which) => note.content.images.get(*which).map(|image| image_height(image, width)),
            Segment::Video(which) => note.content.videos.get(*which).map(played),
            Segment::App(_) => Some(app_card_height(sizes, width)),
            Segment::Quote(which) => note.content.quotes.get(*which).map(quote),
            Segment::Article(which) => note.content.articles.get(*which).map(article),
            Segment::Site(_) => Some(site_card_height(sizes)),
            Segment::Stream(_) => Some(stream_card_height(sizes)),
            Segment::Preview(_) => Some(link_preview_height(sizes)),
            _ => None,
        })
        .sum();
    let between = parts(segments).count().saturating_sub(1) as f32 * spacing;
    let text = if segments.is_empty() { 0.0 } else { spacing + lines as f32 * line_height(sizes.text()) + apart + between };
    let fold = if note.content.whole.is_some() && reading != Reading::Quoted { spacing + fold_height(sizes) } else { 0.0 };
    // The pictures and the videos that do not stand in the text.
    let in_full = reading == Reading::Whole;
    let images: f32 = note.content.images_under(in_full).map(|image| spacing + image_height(image, width)).sum();
    let videos: f32 = note.content.videos_under(in_full).map(|video| spacing + played(video)).sum();
    // The notes it quotes, the articles and the websites it names, that
    // do not stand in the text; and the website it is.
    let under = |which: &usize, is_under: fn(&Content, usize, bool) -> bool| is_under(&note.content, *which, in_full);
    let quotes: f32 = note
        .quotes_shown()
        .enumerate()
        .filter(|(which, _)| under(which, Content::quote_is_under))
        .map(|(_, named)| spacing + quote(named))
        .sum();
    let named: f32 = note
        .articles_shown()
        .enumerate()
        .filter(|(which, _)| under(which, Content::article_is_under))
        .map(|(_, link)| spacing + article(link))
        .sum();
    let sites_under = note.sites_shown().enumerate().filter(|(which, _)| under(which, Content::site_is_under)).count();
    let sites = (sites_under + usize::from(note.site.is_some())) as f32 * (spacing + site_card_height(sizes));
    // The live streams, each a card as tall as a website's until it is
    // played.
    let streams_under = note.streams_shown().enumerate().filter(|(which, _)| under(which, Content::stream_is_under)).count();
    let streams = streams_under as f32 * (spacing + stream_card_height(sizes));
    // And the apps that do not stand in the text, likewise.
    let apps = note.content.apps_under(in_full).count() as f32 * (spacing + app_card_height(sizes, width));
    // An article itself: its card, where it is listed; and where it is
    // opened, what stands over what it says and under it.
    let article = note.article.as_ref().map_or(0.0, |article| match article.whole {
        false => spacing + article_card_height(sizes),
        true => {
            let topics = article_topics_height(article, sizes);
            spacing + article_head_height(article, sizes, width) + if topics > 0.0 { spacing + topics } else { 0.0 }
        }
    });
    // And the previews that do not.
    let preview = note.content.previews_under(in_full).count() as f32 * (spacing + link_preview_height(sizes));
    let highlight = note.content.highlight.as_ref().map_or(0.0, |highlight| spacing + highlight_height(highlight, sizes, width));
    article + text + fold + highlight + images + videos + quotes + named + sites + streams + apps + preview
}

/// How tall the picture `image` is shown in room `width` wide: as tall as
/// it is for as wide, if what links to it says its size, and as tall as
/// the room one is kept otherwise.
fn image_height(image: &NoteImage, width: f32) -> f32 {
    image.size.map_or(NOTE_IMAGE_FALLBACK_HEIGHT, |size| shown_size(size, width).height)
}

/// How tall what stands apart from a note's text will be, near enough:
/// lines of code wrapped at how many of its letters fit, a rule, a
/// table of rows a line of text tall each, and what is quoted, its
/// lines wrapped in the room beside its bar.
fn block_height(block: &Block<Vec<Segment>>, sizes: RowSizes, width: f32) -> f32 {
    let line = line_height(sizes.text());
    match block {
        Block::Code(code) => {
            let around = 2.0 * f32::from(CODE_BLOCK_PADDING);
            let per_line = (((width - around) / (f32::from(sizes.text()) * CODE_CHAR_WIDTH_PER_SIZE)) as usize).max(1);
            let lines: usize = code.split('\n').map(|line| line.chars().count().div_ceil(per_line).max(1)).sum();
            lines as f32 * line + around
        }
        Block::Rule => RULE_HEIGHT,
        Block::Table(table) => {
            // Each column as wide as the longest of its cells would be, or
            // as it comes out where they don't all fit; each row as many
            // lines as the cell of it that wraps most.
            let letter = f32::from(sizes.text()) * CHAR_WIDTH_PER_SIZE;
            let wide = |cell: &Vec<Segment>| {
                cell.iter().map(|piece| piece.words(&|_| "@".repeat(MENTION_WIDTH_CHARS)).chars().count()).sum::<usize>() as f32
                    * letter
            };
            let mut natural = vec![0.0_f32; table.columns.len()];
            for row in &table.rows {
                for (widest, cell) in natural.iter_mut().zip(row) {
                    *widest = widest.max(wide(cell));
                }
            }
            let room = (width - 2.0 * TABLE_CELL_PADDING_X * natural.len() as f32).max(0.0);
            let widths = column_widths(&natural, room);
            let lines: f32 = table
                .rows
                .iter()
                .map(|row| {
                    row.iter().zip(&widths).map(|(cell, width)| (wide(cell) / width.max(1.0)).ceil().max(1.0)).fold(1.0, f32::max)
                })
                .sum();
            let rows = table.rows.len() as f32;
            lines * line + rows * 2.0 * TABLE_CELL_PADDING_Y + (rows - 1.0).max(0.0) * TABLE_LINE
        }
        Block::Quote(quoted) => {
            let room = (width - HIGHLIGHT_BAR_WIDTH - HIGHLIGHT_GAP).max(1.0);
            let per_line = ((room / (f32::from(sizes.text()) * CHAR_WIDTH_PER_SIZE)) as usize).max(1);
            let said: String = quoted.iter().map(|piece| piece.words(&|_| "@".repeat(MENTION_WIDTH_CHARS))).collect();
            let lines: usize = said.split('\n').map(|line| line.chars().count().div_ceil(per_line).max(1)).sum();
            lines as f32 * line
        }
    }
}

/// `beside`, with a bar of `colour` down its left side, as tall as it
/// is.
fn beside_a_bar<'a>(beside: impl Into<Element<'a, Message>>, colour: Color) -> Element<'a, Message> {
    // Of a width that is said, not found: a row gives what fills its
    // height the height of the rest only if it knows how wide it is.
    let bar = container(widget::Space::new()).width(Length::Fixed(HIGHLIGHT_BAR_WIDTH)).height(Length::Fill).class(
        cosmic::theme::Container::custom(move |_| container::Style {
            background: Some(Background::Color(colour)),
            border: border::rounded(HIGHLIGHT_BAR_WIDTH / 2.0),
            ..container::Style::default()
        }),
    );
    // A row takes after its children, and the bar would fill any
    // height: said after it is pushed, so the row is as tall as what
    // it is beside.
    widget::Row::new().push(bar).push(beside).spacing(HIGHLIGHT_GAP).height(Length::Shrink).into()
}

/// How tall a note's row will be, near enough, before it has been laid out,
/// set in `sizes` in a list `width` wide: what the note says, all of it
/// if a long one shows `in_full`, and around it the room above, the
/// author's picture or their name beside it, whichever is taller, the
/// line of actions, and the line under the row. The list replaces this
/// with the measured height once the row has been in view.
pub fn estimated_note_height(note: &Note, sizes: RowSizes, width: f32, in_full: bool) -> f32 {
    let width = if width > 0.0 { width } else { UNMEASURED_LIST_WIDTH };
    let spacing = f32::from(NOTE_SPACING);
    let header = NOTE_AVATAR_SIZE.max(line_height(sizes.name()));
    // Who reposted it, over one that is here for that.
    let reposted = note.repost.as_ref().map_or(0.0, |_| reposted_by_height(sizes) + spacing);
    f32::from(NOTE_PADDING_TOP)
        + reposted
        + header
        + said_height(note, sizes, width, Reading::of_row(in_full))
        + spacing
        + action_height(sizes)
        + spacing
        + NOTE_DIVIDER_HEIGHT
}

/// A link on a line of its own, in text of `size`: a picture that could
/// not be shown, a website.
pub fn link_line<'a>(url: &'a str, label: &'a str, accent: Color, size: u16) -> Element<'a, Message> {
    let spans: Vec<Span<'a, String>> = vec![span(label).color(accent).underline(true).link(url.to_string())];
    rich_text(spans).size(size).wrapping(Wrapping::WordOrGlyph).width(Length::Fill).on_link_click(Message::OpenUrl).into()
}

/// `picture`, saying that it was copied, in text of `size`. Said over its
/// corner, where it takes no room: the left one, which is over the
/// picture however narrow that is.
pub fn said_copied<'a>(picture: Element<'a, Message>, size: u16) -> Element<'a, Message> {
    let said =
        container(text(fl!("picture-copied")).size(size)).padding([2, 8]).class(cosmic::theme::Container::custom(|theme| {
            let cosmic = theme.cosmic();
            container::Style {
                background: Some(Background::Color(cosmic.accent_color().into())),
                text_color: Some(cosmic.on_accent_color().into()),
                border: Border { radius: cosmic.corner_radii.radius_s.into(), ..Border::default() },
                ..container::Style::default()
            }
        }));
    Stack::new().push(picture).push(container(said).padding(8)).into()
}

/// One of a note's images: the picture, once it is here; the room it will
/// take, until then, with what the note says it looks like from far off
/// in it, if it says that and how large the picture is; and if it can't
/// be had, the link it came as.
pub(super) fn note_image<'a>(image: &'a NoteImage, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { images, accent, sizes, .. } = *context;
    match images.get(&image.url, ImageShape::Original) {
        ImageState::Ready(loaded) => {
            // As wide as the room there is, and no wider than it is.
            // A click on a picture is a click on the row: it opens the
            // note, as one on its text does. The picture takes none
            // itself but one with the right button, which copies it.
            let picture = Picture::new(loaded).radius(NOTE_IMAGE_RADIUS).on_right_press(Message::CopyPicture(image.url.clone()));
            if context.picture_copied != Some(image.url.as_str()) {
                return picture.into();
            }
            said_copied(picture.into(), sizes.time())
        }
        ImageState::Loading => waiting(match (image.size, &image.blur) {
            // Laid out as the picture will be: by the size the note says.
            (Some((width, height)), Some(blur)) => Picture::of(images.blur(blur), width, height).radius(NOTE_IMAGE_RADIUS).into(),
            _ => Element::from(MediaPlaceholder::new(image.size, NOTE_IMAGE_FALLBACK_HEIGHT).radius(NOTE_IMAGE_RADIUS)),
        }),
        ImageState::Failed => link_line(&image.url, &image.label, accent, sizes.text()),
    }
}

/// Where a click on part of a note's text leads.
#[derive(Debug, Clone, PartialEq, Eq)]
enum NoteLink {
    /// To a web page, in the browser.
    Web(String),
    /// To someone mentioned, on their profile.
    Profile(PublicKey),
}

impl NoteLink {
    /// Where a click on `segment` leads, if anywhere.
    fn of(segment: &Segment) -> Option<Self> {
        match segment {
            Segment::Link { url, .. } => Some(Self::Web(url.clone())),
            Segment::Mention(public_key) => Some(Self::Profile(*public_key)),
            Segment::Text(_)
            | Segment::Styled { .. }
            | Segment::Hashtag(_)
            | Segment::Emoji(_)
            | Segment::Reference(_)
            | Segment::Picture(_)
            | Segment::Video(_)
            | Segment::App(_)
            | Segment::Quote(_)
            | Segment::Article(_)
            | Segment::Site(_)
            | Segment::Stream(_)
            | Segment::Preview(_)
            | Segment::Block(_) => None,
        }
    }

    /// What following the link asks of the app.
    fn follow(self) -> Message {
        match self {
            Self::Web(url) => Message::OpenUrl(url),
            Self::Profile(public_key) => Message::OpenProfile(public_key),
        }
    }
}

/// What text a note marks is set in, beside the size and the face all
/// its text has: the faces of what is stressed and of code, and the
/// colours of what is quiet and of what is behind code.
struct Faces {
    text: Font,
    code: Font,
    quiet: Color,
    behind_code: Color,
    /// The colour of the text itself: what lines are drawn in, thinned.
    on_background: Color,
}

impl Faces {
    /// As the theme has them now. Asked for once for a note that marks
    /// something, and not at all for one that doesn't.
    fn of_the_theme() -> Self {
        let theme = cosmic::theme::active();
        let on_background: Color = theme.cosmic().on_bg_color().into();
        Self {
            text: cosmic::font::default(),
            code: cosmic::font::mono(),
            quiet: Color { a: QUIET_TEXT_ALPHA, ..on_background },
            behind_code: Color { a: BEHIND_CODE_ALPHA, ..on_background },
            on_background,
        }
    }

    /// The face somebody's name is set in, in the pill a mention is:
    /// the text's, a little heavier.
    fn named(&self) -> Font {
        Font { weight: Weight::Semibold, ..self.text }
    }

    /// `text` as a span set in `style`, in text of `size`.
    fn styled<'a>(&self, text: &'a str, style: Style, size: u16) -> Span<'a, NoteLink> {
        let mut font = if style.code { self.code } else { self.text };
        if style.bold {
            font.weight = Weight::Bold;
        }
        if style.italic {
            font.style = FontStyle::Italic;
        }
        let shown = span(text).font(font).strikethrough(style.strike).color_maybe(style.quiet.then_some(self.quiet));
        // A heading is larger, and its line as much taller.
        let larger = style.heading.checked_sub(1).and_then(|level| HEADING_SCALES.get(usize::from(level)));
        let shown = match larger {
            Some(scale) => shown.size(f32::from(size) * scale),
            None => shown,
        };
        if style.code {
            shown.background(self.behind_code).border(border::rounded(CODE_RADIUS)).padding(CODE_PADDING)
        } else {
            shown
        }
    }
}

/// The parts what a note says is shown in, one under the other: each
/// stretch of its text, and each thing that stands apart from it.
fn parts(segments: &[Segment]) -> impl Iterator<Item = &[Segment]> {
    segments.chunk_by(|one, next| !one.stands_apart() && !next.stands_apart())
}

/// The lines of a note's text as they are made up: the spans they are
/// said in, and what is in them that is no letter.
struct Spanned<'a> {
    spans: Vec<Span<'a, NoteLink>>,
    /// The emoji of the note's own that have come, each with the span
    /// that keeps its place.
    emoji: Vec<(usize, &'a LoadedImage)>,
    /// The picture of each of those the text names, with the span that
    /// keeps its place.
    faces: Vec<(usize, Element<'a, Message>)>,
    /// The spans that make up the pill each of them is named in.
    pills: Vec<Range<usize>>,
}

/// How many times as large as the text the picture in a pill is across.
const PILL_FACE_TIMES: f32 = 1.0;

/// The pieces `segments` of a note's text, as spans: links and mentions
/// can be clicked, and links and hashtags are set in `accent`; what the
/// note marks is set as it marks it. Somebody it names is a pill: their
/// picture and their name (see [`emoji_text::pill`]). `stressed`, all of
/// it is bold: what says what the columns of a table are.
fn spanned<'a>(segments: &'a [Segment], context: &RowContext<'a>, faces: &LazyCell<Faces>, stressed: bool) -> Spanned<'a> {
    let RowContext { profiles, images, previews, accent, sizes, .. } = *context;
    let bold = Style { bold: true, ..Style::default() };
    let mut said = Spanned { spans: Vec::with_capacity(segments.len()), emoji: Vec::new(), faces: Vec::new(), pills: Vec::new() };
    for segment in segments {
        // What the note wrote as the name of a site, which turned out
        // to be the name of none when its page was asked for: no link,
        // and as it was written.
        if let Segment::Link { url, written: Some(written), .. } = segment
            && previews.is_nowhere(url)
        {
            let style = Style { bold: written.style.bold || stressed, ..written.style };
            said.spans.push(if style.is_plain() {
                span(written.text.as_str())
            } else {
                faces.styled(&written.text, style, sizes.text())
            });
            continue;
        }
        let link = NoteLink::of(segment);
        let linked = |shown: Span<'a, NoteLink>| match link.clone() {
            Some(link) => shown.link(link),
            None => shown,
        };
        let shown = match segment {
            Segment::Text(text) if stressed => faces.styled(text, bold, sizes.text()),
            Segment::Text(text) => span(text.as_str()),
            Segment::Styled { text, style } => faces.styled(text, Style { bold: style.bold || stressed, ..*style }, sizes.text()),
            Segment::Link { label, .. } => span(label.as_str()).color(accent).underline(true),
            // Their picture, over the letter that keeps its place, and
            // their name: all of it leads to them.
            Segment::Mention(public_key) => {
                let name = display_name(profiles, public_key);
                let picture = profiles.get(public_key).and_then(|profile| profile.picture.as_deref());
                let side = (f32::from(sizes.text()) * PILL_FACE_TIMES).round();
                let first = said.spans.len();
                said.faces.push((first, avatar(images, picture, public_key, &name, side)));
                said.spans.extend(emoji_text::pill(&name, sizes.text(), faces.named(), faces.on_background, linked));
                said.pills.push(first..said.spans.len());
                continue;
            }
            Segment::Hashtag(tag) => span(format!("#{tag}")).color(accent),
            Segment::Reference(reference) => span(reference.as_str()).color(accent),
            // An emoji of the note's own: its place is kept for its
            // picture, which is laid over it. One whose picture can't be
            // had is written as it was.
            Segment::Emoji(emoji) => match images.get(&emoji.url, ImageShape::Emoji) {
                ImageState::Failed => span(emoji.written()),
                ImageState::Ready(picture) => {
                    said.emoji.push((said.spans.len(), picture));
                    emoji_text::place(sizes.text())
                }
                ImageState::Loading => emoji_text::place(sizes.text()),
            },
            // What stands apart is no part of a line of text.
            Segment::Block(_)
            | Segment::Picture(_)
            | Segment::Video(_)
            | Segment::App(_)
            | Segment::Quote(_)
            | Segment::Article(_)
            | Segment::Site(_)
            | Segment::Stream(_)
            | Segment::Preview(_) => span(""),
        };
        said.spans.push(linked(shown));
    }
    said
}

/// The pieces `segments` of a note's text as text of the note's size,
/// `width` wide (see [`spanned`]), with the emoji the note brings each
/// where it stands, as far as their pictures have come, and those it
/// names each in a pill.
fn lines<'a>(
    segments: &'a [Segment],
    context: &RowContext<'a>,
    faces: &LazyCell<Faces>,
    stressed: bool,
    width: Length,
) -> Element<'a, Message> {
    let size = context.sizes.text();
    let Spanned { spans, emoji, faces, pills } = spanned(segments, context, faces, stressed);
    // Text with nothing in it but letters is text and nothing else.
    if emoji.is_empty() && faces.is_empty() {
        return rich_text(spans).size(size).wrapping(Wrapping::WordOrGlyph).width(width).on_link_click(NoteLink::follow).into();
    }
    let text = EmojiText::new(spans, size, width, Wrapping::WordOrGlyph, NoteLink::follow, emoji);
    faces.into_iter().fold(text, |text, (place, face)| text.with(place, face)).pills(pills).into()
}

/// What stands apart from a note's text: lines of code, on what stands
/// behind code, from one edge to the other; a rule; a table; what is
/// quoted, beside a bar that runs down all of it.
fn block<'a>(block: &'a Block<Vec<Segment>>, context: &RowContext<'a>, faces: &LazyCell<Faces>) -> Element<'a, Message> {
    let sizes = context.sizes;
    match block {
        Block::Code(code) => {
            let behind = faces.behind_code;
            container(text(code.as_str()).size(sizes.text()).font(faces.code).wrapping(Wrapping::WordOrGlyph))
                .padding(CODE_BLOCK_PADDING)
                .width(Length::Fill)
                .class(cosmic::theme::Container::custom(move |_| container::Style {
                    background: Some(Background::Color(behind)),
                    border: border::rounded(CODE_BLOCK_RADIUS),
                    ..container::Style::default()
                }))
                .into()
        }
        Block::Rule => {
            let line = faces.on_background;
            container(widget::Space::new().width(Length::Fill).height(RULE_HEIGHT))
                .class(cosmic::theme::Container::custom(move |_| container::Style {
                    background: Some(Background::Color(Color { a: RULE_ALPHA, ..line })),
                    ..container::Style::default()
                }))
                .into()
        }
        Block::Table(table) => {
            let columns = table
                .columns
                .iter()
                .map(|align| match align {
                    Align::Left => Alignment::Start,
                    Align::Middle => Alignment::Center,
                    Align::Right => Alignment::End,
                })
                .collect();
            let cells = table
                .rows
                .iter()
                .enumerate()
                .flat_map(|(row, cells)| cells.iter().map(move |cell| (row == 0, cell)))
                .map(|(head, cell)| lines(cell, context, faces, head, Length::Shrink))
                .collect();
            let line = faces.on_background;
            TableGrid::new(columns, cells, Color { a: TABLE_HEAD_LINE_ALPHA, ..line }, Color { a: TABLE_LINE_ALPHA, ..line })
                .into()
        }
        Block::Quote(quoted) => {
            let bar = Color { a: QUOTE_BAR_ALPHA, ..faces.on_background };
            beside_a_bar(lines(quoted, context, faces, false, Length::Fill), bar)
        }
    }
}

/// What `note` says, the `segments` of it: its text as rich text, and
/// what stands apart from the text between the stretches of it, one
/// under the other, in the order they were written: a picture, a video
/// and the card of an app where each was linked.
fn note_text<'a>(segments: &'a [Segment], note: &'a Note, context: &RowContext<'a>) -> Element<'a, Message> {
    text_of(segments, &note.content, Some(note), context)
}

/// What `content` says that is no note's: what is written somewhere
/// else, and shown as a note's text is (an item on Stacker News, see
/// [`link_preview`](mod@crate::views::components::link_preview)). Its
/// text, and where each was linked its pictures, its videos, and what
/// it sets apart as code or a table. What only a note has under its
/// text is left out: the card of an app, a note that is quoted, the
/// preview of a page.
pub(super) fn said_elsewhere<'a>(content: &'a Content, context: &RowContext<'a>) -> Element<'a, Message> {
    text_of(&content.segments, content, None, context)
}

/// The `segments` of `content`, as [`note_text`] says, which is what
/// `note` says if it is a note's.
fn text_of<'a>(
    segments: &'a [Segment],
    content: &'a Content,
    note: Option<&'a Note>,
    context: &RowContext<'a>,
) -> Element<'a, Message> {
    let faces = LazyCell::<Faces>::new(Faces::of_the_theme);
    if !segments.iter().any(Segment::stands_apart) {
        return lines(segments, context, &faces, false, Length::Fill);
    }
    let mut column = widget::Column::new().spacing(NOTE_SPACING).width(Length::Fill);
    for part in parts(segments) {
        column = column.push_maybe(match part {
            [Segment::Block(apart)] => Some(block(apart, context, &faces)),
            [Segment::Picture(which)] => content.images.get(*which).map(|image| note_image(image, context)),
            [Segment::Video(which)] => content.videos.get(*which).map(|video| note_video(video, context)),
            [Segment::App(which)] => note.zip(content.apps.get(*which)).map(|(note, link)| note_app(note, *which, link, context)),
            [Segment::Quote(which)] => note.zip(content.quotes.get(*which)).map(|(note, quote)| note_quote(note, quote, context)),
            [Segment::Article(which)] => {
                note.zip(content.articles.get(*which)).map(|(note, link)| note_article(note, link, context))
            }
            [Segment::Site(which)] => {
                note.zip(content.sites.get(*which)).map(|(note, link)| site_card(link, note.site_named(link), context))
            }
            [Segment::Stream(which)] => {
                note.zip(content.streams.get(*which)).map(|(note, link)| stream_card(link, note.stream_named(link), context))
            }
            [Segment::Preview(which)] => {
                note.zip(content.previews.get(*which)).and_then(|(note, page)| note_preview(note, *which, page, context))
            }
            text => Some(lines(text, context, &faces, false, Length::Fill)),
        });
    }
    column.into()
}

/// The card of the `which`th app `note` names, which `link` is the
/// address of: all the app says, if that card was asked for all of it
/// in this list.
fn note_app<'a>(note: &'a Note, which: usize, link: &'a AppLink, context: &RowContext<'a>) -> Element<'a, Message> {
    let showing = Showing { in_full: context.expanded.has_app(&note.id, which), toggle: Message::ToggleAppCard(note.id, which) };
    app_card(AppShown::named(link, note.app_named(link)), showing, context)
}

/// One of the notes `note` quotes: its card, if it was at hand, and
/// else the link it is.
fn note_quote<'a>(note: &'a Note, quote: &'a Quote, context: &RowContext<'a>) -> Element<'a, Message> {
    match note.quoted(quote.id) {
        Some(quoted) => quoted_note(quoted, context),
        None => quote_link(quote, context),
    }
}

/// One of the articles `note` names: its card, if it was at hand, and
/// else the link it is.
fn note_article<'a>(note: &'a Note, link: &'a ArticleLink, context: &RowContext<'a>) -> Element<'a, Message> {
    match note.article_named(link).and_then(|named| Some((named, named.article.as_ref()?))) {
        Some((named, article)) => article_card(named, article, true, context),
        None => article_link(link, context),
    }
}

/// The preview of `page`, the `which`th of those `note` has: its card,
/// or the video it turned out to be, once that was played. Nothing, if
/// the page has nothing to say.
fn note_preview<'a>(note: &'a Note, which: usize, page: &'a str, context: &RowContext<'a>) -> Option<Element<'a, Message>> {
    if context.videos.opened.contains(page) {
        let label = reqwest::Url::parse(page).map_or_else(|_| page.to_string(), |url| link_label(&url));
        Some(video_box(page, label, None, &[], true, context))
    } else {
        link_preview(note.id, which, page, context)
    }
}

/// One of a note's videos: what plays it, or what plays what is sound
/// alone.
fn note_video<'a>(video: &'a NoteVideo, context: &RowContext<'a>) -> Element<'a, Message> {
    if video.sound {
        return sound_box(&video.url, &video.label, context);
    }
    // A page that shows a video is called what it calls itself, once
    // it has said; a file by its address.
    let label = match video.page.then(|| context.previews.get(&video.url)) {
        Some(PreviewState::Ready(page)) => page.title.as_str(),
        _ => video.label.as_str(),
    };
    video_box(&video.url, label, video.size, &video.posters, !video.page, context)
}

/// How tall the passage a highlight marks will be, near enough, with
/// where it is from under it: its lines wrapped at a typical line length
/// in the room the bar leaves, and one line of small print.
fn highlight_height(highlight: &Highlight, sizes: RowSizes, width: f32) -> f32 {
    let room = (width - HIGHLIGHT_BAR_WIDTH - HIGHLIGHT_GAP).max(1.0);
    let per_line = ((room / (f32::from(sizes.text()) * CHAR_WIDTH_PER_SIZE)) as usize).max(1);
    let lines: usize = match highlight.text.is_empty() {
        true => 0,
        false => highlight.text.split('\n').map(|line| line.chars().count().div_ceil(per_line).max(1)).sum(),
    };
    let passage = lines as f32 * line_height(sizes.text());
    let source = highlight.source.as_ref().map_or(0.0, |_| line_height(sizes.time()));
    let between = if lines > 0 && highlight.source.is_some() { f32::from(NOTE_SPACING) } else { 0.0 };
    passage + between + source
}

/// The passage a highlight marks (NIP-84): slanted, behind a bar in the
/// accent colour, as something read and not said; and under it, in small
/// print, where it is from, which leads there. It is shown as it was
/// marked: nothing in it is a link, a mention or a mark.
fn highlighted<'a>(highlight: &'a Highlight, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { profiles, accent, sizes, .. } = *context;
    let on_background: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let quiet = Color { a: QUIET_TEXT_ALPHA, ..on_background };
    let mut column = widget::Column::new().spacing(NOTE_SPACING).width(Length::Fill);
    if !highlight.text.is_empty() {
        let mut slanted = cosmic::font::default();
        slanted.style = FontStyle::Italic;
        let passage =
            text(highlight.text.as_str()).size(sizes.text()).font(slanted).wrapping(Wrapping::WordOrGlyph).width(Length::Fill);
        column = column.push(beside_a_bar(passage, Color { a: HIGHLIGHT_BAR_ALPHA, ..accent }));
    }
    let small = sizes.time();
    let from = |said: String| -> Element<'a, Message> {
        text(said).size(small).wrapping(Wrapping::None).class(cosmic::theme::Text::Color(quiet)).into()
    };
    // One line, cut where it doesn't fit: a row's height is told before
    // it is drawn.
    let one_line = |line: Element<'a, Message>| container(line).width(Length::Fill).height(line_height(small)).clip(true);
    column = column.push_maybe(highlight.source.as_ref().map(|source| -> Element<'a, Message> {
        match source {
            Source::Web { url, label } => {
                let spans: Vec<Span<'a, String>> = vec![
                    span(fl!("note-highlight-from")).color(quiet),
                    span(" "),
                    span(label.as_str()).color(accent).underline(true).link(url.clone()),
                ];
                one_line(rich_text(spans).size(small).wrapping(Wrapping::None).on_link_click(Message::OpenUrl).into()).into()
            }
            Source::Article { author } => {
                let name = display_name(profiles, author);
                opening_profile(one_line(from(fl!("note-highlight-from-article", name = name.as_ref()))), *author)
            }
            Source::Named(what) => one_line(from(fl!("note-highlight-from-named", what = what.as_str()))).into(),
        }
    }));
    column.into()
}

/// The button under the text of the long note `id`: it shows the rest of
/// the note where it is, in a row that shows it cut, and cuts it again in
/// one that shows it `in_full`. In the middle of the row, as tall at
/// every size as [`fold_height`] says; the way to more stands out as a
/// button does, and the way back is no louder than the actions under it.
fn fold_button<'a>(id: EventId, in_full: bool, context: &RowContext<'a>) -> Element<'a, Message> {
    let sizes = context.sizes;
    let (label, message) = match in_full {
        true => (fl!("note-show-less"), Message::CollapseNote(id)),
        false => (fl!("note-show-more"), Message::ExpandNote(id)),
    };
    let mut label = text(label).size(sizes.action_text()).wrapping(Wrapping::None);
    let mut arrows = icon::icon(fold_icon(in_full)).size(sizes.action_icon());
    if in_full {
        let text_color: Color = cosmic::theme::active().cosmic().on_bg_color().into();
        let dim = Color { a: NOTE_ACTION_DIM, ..text_color };
        label = label.class(cosmic::theme::Text::Color(dim));
        arrows = arrows.class(cosmic::theme::Svg::custom(move |_theme| svg::Style { color: Some(dim) }));
    }
    // As tall as the button, so that the label is in the middle of it: a
    // button puts what is in it at its top.
    let content = widget::Row::new().push(label).push(arrows).spacing(FOLD_GAP).height(Length::Fill).align_y(Alignment::Center);
    let fold = button::custom(content)
        .padding([0, FOLD_PADDING_AFTER, 0, FOLD_PADDING_BEFORE])
        .height(Length::Fixed(fold_height(sizes)))
        .class(if in_full { cosmic::theme::Button::Text } else { cosmic::theme::Button::Standard })
        .on_press(message);
    container(fold).center_x(Length::Fill).into()
}

/// `row`, the row of the note `id`, opening that note's thread when it is
/// clicked anywhere that doesn't lead somewhere of its own (a link, a
/// picture, the author). Not while a menu is open over the list: a click on
/// a row beside the menu was meant to put the menu away, and that is all
/// it does.
pub fn opening_thread<'a>(row: Element<'a, Message>, id: EventId, context: &RowContext<'_>) -> Element<'a, Message> {
    let area = widget::mouse_area(row);
    if context.under_a_menu() {
        area.into()
    } else {
        area.on_press(Message::OpenThread(id, Whereabouts::default())).interaction(mouse::Interaction::Pointer).into()
    }
}

/// `row`, the row told apart by `id`, with a bar beside it in the accent
/// colour if it is the one the keyboard is at (see [`Marked`]). The bar is
/// beside the row and takes no room: a row is the same size marked and
/// not.
pub fn marking<'a>(row: Element<'a, Message>, id: EventId, context: &RowContext<'_>) -> Element<'a, Message> {
    Marked::new(row, (context.marked == Some(id)).then_some(context.accent)).into()
}

/// One of a note's actions, to be pressed: its icon in `color`, the count
/// beside it when there is something to count, and what pressing it does,
/// if anything.
fn action_button<'a>(
    icon_handle: icon::Handle,
    count: u64,
    color: Color,
    tooltip: String,
    on_press: Option<Message>,
    sizes: RowSizes,
) -> Element<'a, Message> {
    let picture = icon::icon(icon_handle)
        .size(sizes.action_icon())
        .class(cosmic::theme::Svg::custom(move |_theme| svg::Style { color: Some(color) }));
    action_showing(picture.into(), count, color, tooltip, on_press, sizes)
}

/// As [`action_button`], with `picture` where its icon would be: what is
/// no icon, as the emoji a note was reacted to with.
fn action_showing<'a>(
    picture: Element<'a, Message>,
    count: u64,
    color: Color,
    tooltip: String,
    on_press: Option<Message>,
    sizes: RowSizes,
) -> Element<'a, Message> {
    let mut content = widget::Row::new().push(picture).spacing(NOTE_ACTION_GAP).align_y(Alignment::Center);
    if count > 0 {
        content = content.push(text(compact_count(count)).size(sizes.action_text()).class(cosmic::theme::Text::Color(color)));
    }
    let action = button::custom(content).padding(NOTE_ACTION_PADDING).class(cosmic::theme::Button::Text).on_press_maybe(on_press);
    widget::tooltip(action, text(tooltip).size(12), widget::tooltip::Position::Top).into()
}

/// `action`, one of a note's actions, in the room every action is given.
fn action_cell<'a>(action: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(action).width(Length::Fixed(NOTE_ACTION_WIDTH)).into()
}

/// What the repost action offers for the note `id`: reposting it as it is,
/// which is done once (`reposted`) and not again, or quoting it in a note
/// of one's own. The one the keyboard is `at`, if it is at one, is shown
/// as one the pointer is over.
fn repost_menu<'a>(id: EventId, reposted: bool, at: Option<Passing>) -> Element<'a, Message> {
    let offered = [Passing::Repost, Passing::Quote];
    menu_at(
        [
            (repost_icon(), fl!("note-repost"), (!reposted).then_some(Message::Repost(id))),
            (icon::from_name("edit-symbolic").handle(), fl!("note-quote"), Some(Message::ComposeQuote(id))),
        ],
        at.and_then(|at| offered.iter().position(|way| *way == at)),
        MENU_WIDTH,
    )
}

/// How wide the list of who left something on a note is, how tall one of
/// them is in it, and how tall the list is at the most: more of them are
/// scrolled to.
const WHO_WIDTH: f32 = 240.0;
const WHO_ROW_HEIGHT: f32 = 30.0;
const WHO_MAX_HEIGHT: f32 = 8.0 * WHO_ROW_HEIGHT;

/// How wide the picture of one of them is.
const WHO_AVATAR_SIZE: f32 = 20.0;

/// The heart a like is, filled, `size` across and in `accent`.
fn heart<'a>(size: u16, accent: Color) -> Element<'a, Message> {
    icon::icon(like_icon(true))
        .size(size)
        .class(cosmic::theme::Svg::custom(move |_theme| svg::Style { color: Some(accent) }))
        .into()
}

/// What one of those who left something on a note left, at the right end
/// of their line: the emoji they reacted with, or a heart; how much they
/// zapped; and nothing for a repost, which is all the list says.
fn who_did<'a>(did: &Did, context: &RowContext<'a>) -> Option<Element<'a, Message>> {
    let small = context.sizes.action_text();
    match did {
        Did::Reposted => None,
        Did::Reacted(Reaction::Emoji(emoji)) => Some(text(emoji.clone()).size(small).shaping(Shaping::Advanced).into()),
        Did::Reacted(Reaction::Custom(emoji)) => {
            let heart = move || heart(small, context.accent);
            Some(emoji_text::alone(context.images, &emoji.url, line_height(small), heart))
        }
        Did::Reacted(Reaction::Like) => Some(heart(small, context.accent)),
        Did::Zapped(sats) => Some(text(fl!("who-sats", sats = compact_count(*sats))).size(small).wrapping(Wrapping::None).into()),
    }
}

/// Who left something on a note, under the count of them: what the list
/// is of, and each of them on a line, with their picture, their name and
/// what they left. A press on one opens their profile. Until the store
/// has been read it says so, and if nobody did, that.
fn who_menu<'a>(menu: &'a WhoMenu, context: &RowContext<'a>) -> Element<'a, Message> {
    let title = match menu.what {
        Left::Reposts => fl!("who-reposted"),
        Left::Reactions => fl!("who-reacted"),
        Left::Zaps => fl!("who-zapped"),
    };
    let note = |said: String| -> Element<'a, Message> {
        container(text(said).size(12).wrapping(Wrapping::WordOrGlyph)).padding([4, 8]).width(Length::Fill).into()
    };
    let body: Element<'a, Message> = match &menu.people {
        None => note(fl!("who-reading")),
        Some(people) if people.is_empty() => note(fl!("who-nobody")),
        Some(people) => {
            let mut lines = people.iter().take(WHO_SHOWN).fold(widget::Column::new(), |lines, doer| {
                let (name, picture) = match &doer.who {
                    Some(who) => (
                        emoji_text::name(context.profiles, context.images, who, 13, cosmic::font::default()),
                        Some(avatar(
                            context.images,
                            context.profiles.get(who).and_then(|profile| profile.picture.as_deref()),
                            who,
                            "",
                            WHO_AVATAR_SIZE,
                        )),
                    ),
                    None => (text(fl!("who-unsaid")).size(13).wrapping(Wrapping::None).into(), None),
                };
                let picture = picture.unwrap_or_else(|| widget::Space::new().width(Length::Fixed(WHO_AVATAR_SIZE)).into());
                let mut line =
                    vec![picture, widget::Space::new().width(8).into(), container(name).width(Length::Fill).clip(true).into()];
                line.extend(who_did(&doer.did, context));
                let line = menu_button(line).height(Length::Fixed(WHO_ROW_HEIGHT)).padding([2, 8]);
                lines.push(line.on_press_maybe(doer.who.map(Message::OpenProfile)))
            });
            let more = people.len().saturating_sub(WHO_SHOWN);
            if more > 0 {
                lines = lines.push(note(fl!("who-more", count = more)));
            }
            container(widget::scrollable(lines)).max_height(WHO_MAX_HEIGHT).into()
        }
    };
    let title = container(text(title).size(12).font(cosmic::font::bold()).wrapping(Wrapping::None)).padding([4, 8]);
    container(widget::Column::new().push(title).push(body))
        .padding(4)
        .width(Length::Fixed(WHO_WIDTH))
        .class(cosmic::theme::Container::Dropdown)
        .into()
}

/// `action`, one of a note's actions that counts what others left on it,
/// with who they were under it for whoever asks: a click on it with the
/// right button shows them, and one anywhere else puts them away. `own`
/// is what the action itself opens under it, if it opens something and
/// that is open, and what closing it says.
fn counted<'a>(
    action: Element<'a, Message>,
    note: &Note,
    what: Left,
    context: &RowContext<'a>,
    own: Option<(Option<Element<'a, Message>>, Message)>,
) -> Element<'a, Message> {
    // Under the action, from its left edge; over it, where the popup has
    // no room left under.
    let under = Point::new(0.0, action_height(context.sizes) + MENU_GAP);
    let action = widget::mouse_area(action).on_right_press(Message::ShowWho(note.id, what));
    let who = context.who.filter(|menu| menu.note == note.id && menu.what == what);
    let (own, own_closes) = own.unwrap_or((None, Message::CloseWho));
    let action = popover(action).position(Position::Point(under));
    match (who, own) {
        (Some(who), _) => action.on_close(Message::CloseWho).popup(who_menu(who, context)).into(),
        (None, Some(own)) => action.on_close(own_closes).popup(own).into(),
        (None, None) => action.on_close(own_closes).into(),
    }
}

/// The reaction action of `note`: a heart, with how many reacted. Pressed,
/// it offers what to react with under it (see
/// [`reaction_menu`](mod@crate::views::components::reaction_menu)), over
/// it where there is no room under, and a click anywhere else puts the
/// offer away. Once the account has reacted it shows what with, in
/// `accent`: the heart filled, or the emoji in the icon's place, set no
/// taller than the line. Once is enough: it can't be pressed again.
fn reaction_action<'a>(note: &Note, engagement: &Engagement, context: &RowContext<'a>, dim: Color) -> Element<'a, Message> {
    let sizes = context.sizes;
    let count = engagement.likes as u64;
    let react = (context.can_publish && engagement.reaction.is_none()).then_some(Message::ToggleReactionMenu(note.id));
    let action = match &engagement.reaction {
        Some(Reaction::Emoji(emoji)) => {
            let shown = text(emoji.clone())
                .size(sizes.action_text())
                .shaping(Shaping::Advanced)
                .class(cosmic::theme::Text::Color(context.accent));
            action_showing(shown.into(), count, context.accent, fl!("note-reacted"), react, sizes)
        }
        // One it brought with it, as another client let it: its picture.
        Some(Reaction::Custom(emoji)) => {
            let heart = move || heart(sizes.action_icon(), context.accent);
            let shown = emoji_text::alone(context.images, &emoji.url, f32::from(sizes.action_icon()), heart);
            action_showing(shown, count, context.accent, fl!("note-reacted"), react, sizes)
        }
        Some(Reaction::Like) => action_button(like_icon(true), count, context.accent, fl!("note-reacted"), react, sizes),
        None => action_button(like_icon(false), count, dim, fl!("note-react"), react, sizes),
    };

    let menu = context.reacting.menu.filter(|menu| menu.note == note.id);
    let menu = menu.map(|menu| reaction_menu(menu, context.reacting.suggested));
    counted(action, note, Left::Reactions, context, Some((menu, Message::CloseReactionMenu)))
}

/// What a relay is called: its address without the scheme, which is the
/// same for nearly all of them, and without a slash at its end.
pub fn relay_name(relay: &RelayUrl) -> &str {
    let address = relay.as_str();
    address.split_once("://").map_or(address, |(_, name)| name).trim_end_matches('/')
}

/// How wide the list of the relays a note was seen on is, how tall each
/// of its lines, and how tall the list may be: past that it scrolls.
const SEEN_WIDTH: f32 = 240.0;
const SEEN_ROW_HEIGHT: f32 = 28.0;
const SEEN_MAX_HEIGHT: f32 = 8.0 * SEEN_ROW_HEIGHT;

/// The relays a note was seen on, under the count of them: how many, and
/// each on a line, by its address without the scheme. A press on one
/// shows the notes that relay got last, on a page of its own.
fn seen_menu<'a>(relays: &[RelayUrl]) -> Element<'a, Message> {
    let title =
        container(text(fl!("note-seen-on", count = relays.len())).size(12).font(cosmic::font::bold()).wrapping(Wrapping::None))
            .padding([4, 8]);
    let lines = relays.iter().fold(widget::Column::new(), |lines, relay| {
        // Cut where the list ends: an address is as long as it likes.
        let name =
            container(text(relay_name(relay).to_string()).size(13).wrapping(Wrapping::None)).width(Length::Fill).clip(true);
        let line = menu_button(vec![name.into()]).height(Length::Fixed(SEEN_ROW_HEIGHT)).padding([2, 8]);
        lines.push(line.on_press(Message::OpenRelay(relay.clone())))
    });
    let lines = container(widget::scrollable(lines)).max_height(SEEN_MAX_HEIGHT);
    container(widget::Column::new().push(title).push(lines))
        .padding(4)
        .width(Length::Fixed(SEEN_WIDTH))
        .class(cosmic::theme::Container::Dropdown)
        .into()
}

/// How many relays `note` was seen on, the `relays`, for the right end of
/// its line of actions, set as an action is so that it lines up with
/// them. A press on it shows which relays they were under it, over the
/// list, where it takes no room, and over it where there is none under;
/// a press on it again, or anywhere else, puts them away.
fn seen_on<'a>(note: &Note, relays: &[RelayUrl], color: Color, context: &RowContext<'a>) -> Element<'a, Message> {
    let count = action_button(
        relays_icon(),
        relays.len() as u64,
        color,
        fl!("note-seen-on", count = relays.len()),
        Some(Message::ToggleSeenOn(note.id)),
        context.sizes,
    );
    // From its left edge, as the lists under the other counts are: the
    // popup keeps what does not fit to its right inside itself.
    let under = Point::new(0.0, action_height(context.sizes) + MENU_GAP);
    let count = popover(count).position(Position::Point(under)).on_close(Message::CloseSeenOn);
    match context.seen == Some(note.id) {
        true => count.popup(seen_menu(relays)).into(),
        false => count.into(),
    }
}

/// How wide the room is that is kept at the right end of a line of
/// actions for how many relays the note was seen on: its icon and a count
/// of two figures. Kept before that is known as after, so that the
/// bookmark beside it stays where it is when it comes. The icon is at
/// its left, where it is in every row, however many figures follow.
fn seen_on_width(sizes: RowSizes) -> f32 {
    let count = 2.0 * f32::from(sizes.action_text()) * FIGURE_WIDTH_PER_SIZE;
    2.0 * f32::from(NOTE_ACTION_PADDING[1]) + f32::from(sizes.action_icon()) + NOTE_ACTION_GAP + count
}

/// How wide the ways to share a note are offered: as wide as the longest
/// of them is said.
const SHARE_MENU_WIDTH: f32 = 230.0;

/// The ways to share the note `id`, under its share action: copy a link
/// to it that opens in any browser, copy its address as a note names
/// it, or open the link in the browser. The one the keyboard is `at`, if
/// it is at one, is shown as one the pointer is over.
fn share_menu<'a>(id: EventId, at: Option<Sharing>) -> Element<'a, Message> {
    let offered = Sharing::ALL.map(|how| {
        let (picture, label) = match how {
            Sharing::CopyLink => (link_icon(), fl!("note-share-link")),
            Sharing::CopyAddress => (icon::from_name("edit-copy-symbolic").handle(), fl!("note-share-address")),
            Sharing::Open => (icon::from_name("web-browser-symbolic").handle(), fl!("note-share-open")),
        };
        (picture, label, Some(Message::Share(id, how)))
    });
    menu_at(offered, at.and_then(|at| Sharing::ALL.iter().position(|how| *how == at)), SHARE_MENU_WIDTH)
}

/// The share action of `note`: two links of a chain, which offer the
/// ways to share the note under them (see [`share_menu`]), over the
/// list, where they take no room; a press on it again, or anywhere else,
/// puts them away. Once a link or the address was copied it is a tick,
/// in `accent`, until the popup closes or something of another note is
/// copied.
fn share_action<'a>(note: &Note, context: &RowContext<'a>, dim: Color) -> Element<'a, Message> {
    let press = Some(Message::ToggleShareMenu(note.id));
    let action = if context.share_copied == Some(note.id) {
        let tick = icon::from_name("object-select-symbolic").handle();
        action_button(tick, 0, context.accent, fl!("note-share-copied"), press, context.sizes)
    } else {
        action_button(link_icon(), 0, dim, fl!("note-share"), press, context.sizes)
    };
    // From its left edge, as the lists under the counts are: the popup
    // keeps what does not fit to its right inside itself.
    let under = Point::new(0.0, action_height(context.sizes) + MENU_GAP);
    let action = popover(action).position(Position::Point(under)).on_close(Message::CloseShareMenu);
    match context.share_menu.filter(|menu| menu.note == note.id) {
        Some(menu) => action.popup(share_menu(note.id, menu.at)).into(),
        None => action.into(),
    }
}

/// The bookmark action of `note`: a ribbon, filled and in `accent` when the
/// account has the note bookmarked, which pressing it changes. It shows
/// the change at once, while the changed list is on its way. `None` for an
/// account that keeps no bookmarks.
///
/// It can always be pressed, and what a press does, if anything, is the
/// handler's to say: a press that found nothing to press would open the
/// note's thread instead, as a click anywhere else on the row does.
fn bookmark_action<'a>(note: &Note, context: &RowContext<'a>, dim: Color) -> Option<Element<'a, Message>> {
    let bookmarked = context.bookmarking.shows(&note.id)?;
    let tooltip = match context.bookmarking {
        Bookmarking::Unreadable(why) => {
            let why = truncate_chars(why.lines().next().unwrap_or_default(), BOOKMARK_REASON_MAX_CHARS);
            fl!("note-bookmark-unreadable", error = why.as_ref())
        }
        _ if bookmarked => fl!("note-bookmark-remove"),
        _ => fl!("note-bookmark"),
    };
    let color = if bookmarked { context.accent } else { dim };
    Some(action_button(bookmark_icon(bookmarked), 0, color, tooltip, Some(Message::Bookmark(note.id)), context.sizes))
}

/// What is at the right end of a note's line of actions: copying a link
/// to the note, bookmarking it, and how many relays it was seen on, once
/// that is known.
///
/// They are set as the actions at the left are: each in a cell with its
/// icon at the cell's left, the cells one after another, so that the
/// icons are as far apart at this end as at the other, and in the same
/// place in every row. The last cell is the room kept for the relays
/// (see [`seen_on_width`]), which ends at the row's edge: its count
/// grows towards it. Where the row is too narrow for cells that wide,
/// the first two are as wide as there is room for.
fn actions_at_the_end<'a>(note: &Note, context: &RowContext<'a>, dim: Color) -> Element<'a, Message> {
    let sizes = context.sizes;
    let cell = |action: Element<'a, Message>| container(action).width(Length::Fill).max_width(NOTE_ACTION_WIDTH);
    let bookmark = bookmark_action(note, context, dim);
    let cells = if bookmark.is_some() { 2.0 } else { 1.0 };
    let seen = context.seen_on.get(&note.id).filter(|relays| !relays.is_empty());
    let seen = container(widget::Row::new().push_maybe(seen.map(|relays| seen_on(note, relays, dim, context))))
        .width(Length::Fixed(seen_on_width(sizes)));
    let actions = widget::Row::new().push(cell(share_action(note, context, dim))).push_maybe(bookmark.map(cell)).push(seen);
    // No wider than the cells are at their widest, and at the row's end.
    let widest = cells * NOTE_ACTION_WIDTH + seen_on_width(sizes);
    container(container(actions).max_width(widest)).width(Length::Fill).align_x(Alignment::End).into()
}

/// The line of actions under a note: answer it, repost or quote it, react
/// to it, zap it. Each says how many did (for zaps, how many sats); the
/// account's own repost and like are in `accent`. Reposting opens a menu
/// under the action, which a click anywhere else puts away. An account that
/// can't publish sees the counts of the first three and can press none.
/// Anyone can zap an author who has a Lightning address. At the right end,
/// copying a link to the note, bookmarking it, and, once that is known,
/// how many relays it was seen on.
fn note_actions<'a>(note: &Note, context: &RowContext<'a>) -> Element<'a, Message> {
    let engagement = context.engagement.get(&note.id).cloned().unwrap_or_default();
    let text_color: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let dim = Color { a: NOTE_ACTION_DIM, ..text_color };
    let can = |message: Message| context.can_publish.then_some(message);
    let sizes = context.sizes;

    let repost = action_button(
        repost_icon(),
        engagement.reposts as u64,
        if engagement.reposted { context.accent } else { dim },
        fl!("note-repost-how"),
        can(Message::ToggleRepostMenu(note.id)),
        sizes,
    );
    // Its menu opens under it, and so does who reposted.
    let menu = context.repost_menu.filter(|menu| menu.note == note.id);
    let menu = menu.map(|menu| repost_menu(note.id, engagement.reposted, menu.at));
    let repost = counted(repost, note, Left::Reposts, context, Some((menu, Message::CloseRepostMenu)));

    let can_be_zapped = context.profiles.get(&note.author).is_some_and(|profile| profile.lightning.is_some());
    widget::Row::new()
        .push(action_cell(action_button(
            reply_icon(),
            engagement.replies as u64,
            dim,
            fl!("note-reply"),
            can(Message::ComposeReply(note.id)),
            sizes,
        )))
        .push(action_cell(repost))
        .push(action_cell(reaction_action(note, &engagement, context, dim)))
        .push(action_cell(counted(
            action_button(
                zap_icon(),
                engagement.zap_sats,
                dim,
                if can_be_zapped { fl!("note-zap") } else { fl!("note-zap-unavailable") },
                can_be_zapped.then_some(Message::ZapNote(note.id)),
                sizes,
            ),
            note,
            Left::Zaps,
            context,
            None,
        )))
        .push(actions_at_the_end(note, context, dim))
        // As tall with counts as without: a count is taller than an icon,
        // and the first one to arrive must not make the row grow.
        .height(Length::Fixed(action_height(sizes)))
        .align_y(Alignment::Center)
        .into()
}

/// `part`, a part of a note's row that stands for its author, opening
/// their profile when it is clicked.
pub(super) fn opening_profile<'a>(part: impl Into<Element<'a, Message>>, author: PublicKey) -> Element<'a, Message> {
    widget::mouse_area(part).on_press(Message::OpenProfile(author)).interaction(mouse::Interaction::Pointer).into()
}

/// `column`, with what `note` says under what is in it already: its text,
/// as much of it as `reading` says, with the button that shows more of a
/// long one or less; its images, its videos, the notes it quotes (each as
/// a card if it is at hand, and as a link if not), and the preview of the
/// page it links to.
///
/// A page that turned out to be a video, and was played, has the room of
/// a video from then on in place of its card: the one time a row changes
/// height under its reader, and at their pressing.
pub(super) fn said<'a>(
    mut column: widget::Column<'a, Message, cosmic::Theme>,
    note: &'a Note,
    context: &RowContext<'a>,
    reading: Reading,
) -> widget::Column<'a, Message, cosmic::Theme> {
    let in_full = reading == Reading::Whole;
    // An article is its card where it is listed, and has what it says of
    // itself over what it says where it is opened.
    if let Some(article) = &note.article {
        column = column.push(match article.whole {
            // In a row of its own a click on it is a click on the row.
            false => article_card(note, article, reading == Reading::Quoted, context),
            true => article_head(note, article, context),
        });
    }
    let (segments, _) = note.content.text(in_full);
    if !segments.is_empty() {
        column = column.push(note_text(segments, note, context));
    }
    if note.content.whole.is_some() && reading != Reading::Quoted {
        column = column.push(fold_button(note.id, in_full, context));
    }
    // The passage a highlight marks, under what was said of it.
    if let Some(highlight) = &note.content.highlight {
        column = column.push(highlighted(highlight, context));
    }
    // The pictures and the videos that do not stand in the text: those
    // linked past where it is cut, and those in a table.
    for image in note.content.images_under(in_full) {
        column = column.push(note_image(image, context));
    }
    for video in note.content.videos_under(in_full) {
        column = column.push(note_video(video, context));
    }
    // The notes it quotes and the articles it names that do not stand
    // in the text, likewise.
    for (_, quote) in note.quotes_shown().enumerate().filter(|(which, _)| note.content.quote_is_under(*which, in_full)) {
        column = column.push(note_quote(note, quote, context));
    }
    for (_, link) in note.articles_shown().enumerate().filter(|(which, _)| note.content.article_is_under(*which, in_full)) {
        column = column.push(note_article(note, link, context));
    }
    // The website it is, and those it names that do not stand in the
    // text.
    if let Some(site) = &note.site {
        column = column.push(own_site_card(site, context));
    }
    for (_, link) in note.sites_shown().enumerate().filter(|(which, _)| note.content.site_is_under(*which, in_full)) {
        column = column.push(site_card(link, note.site_named(link), context));
    }
    // The live streams that do not stand in the text, likewise.
    for (_, link) in note.streams_shown().enumerate().filter(|(which, _)| note.content.stream_is_under(*which, in_full)) {
        column = column.push(stream_card(link, note.stream_named(link), context));
    }
    // The apps that do not stand in the text, as the pictures that
    // don't.
    for (which, link) in note.content.apps_under(in_full) {
        column = column.push(note_app(note, which, link, context));
    }
    // The previews that do not stand in the text, likewise.
    for (which, page) in note.content.previews_under(in_full) {
        column = column.push_maybe(note_preview(note, which, page, context));
    }
    // What an opened article is about, under all of it.
    column.push_maybe(note.article.as_ref().filter(|article| article.whole).and_then(|article| article_topics(article, context)))
}

/// One row: the author's picture, and beside it who they are and how long
/// ago they wrote; under those, as wide as the row, what the note says and
/// the line of actions; and under it all a line that sets the row apart
/// from the next. The picture and the name lead to the author's profile.
///
/// The row of a long note that shows in full keeps how far its top is
/// above what is in view, for showing less of it to scroll back by (see
/// [`Expanded`]).
pub fn note_row<'a>(note: &'a Note, context: &RowContext<'a>) -> Element<'a, Message> {
    let above = context.expanded.above(&note.id);
    let reading = Reading::of_row(above.is_some());
    // Over a note that is here because somebody reposted it, who did.
    let top = widget::Column::new()
        .push_maybe(note.repost.as_ref().map(|repost| reposted_by(repost, context)))
        .push(who_and_when(note, context))
        .spacing(NOTE_SPACING)
        .width(Length::Fill);
    let body = said(top, note, context, reading).push(note_actions(note, context));

    let row = widget::Column::new()
        .push(body)
        .push(widget::divider::horizontal::default())
        .spacing(NOTE_SPACING)
        .padding([NOTE_PADDING_TOP, 0, 0, 0])
        .width(Length::Fill);
    match above {
        // Over the row and not in it: what is in the row has space
        // between its parts, and this is no part to set apart.
        Some(above) => widget::Column::new().push(ScrollPosition::new(above)).push(row).into(),
        None => row.into(),
    }
}

/// What `note` says, all of it, and nothing else of a row: neither who
/// says it nor the line of actions. What somebody says about
/// themselves, on their profile (see [`Note::about`]).
pub fn note_said<'a>(note: &'a Note, context: &RowContext<'a>) -> Element<'a, Message> {
    said(widget::Column::new().spacing(NOTE_SPACING).width(Length::Fill), note, context, Reading::Whole).into()
}

/// A note that is being written, as its row would show it once it is out:
/// who writes it, and all it says. Without the line of actions and the
/// line under a row: there is nothing to act on yet, and no row after it.
pub fn note_being_written<'a>(note: &'a Note, context: &RowContext<'a>) -> Element<'a, Message> {
    let column = widget::Column::new().push(who_and_when(note, context)).spacing(NOTE_SPACING).width(Length::Fill);
    said(column, note, context, Reading::Whole).into()
}

/// How tall the line over a reposted note is: its words or its icon,
/// whichever is taller.
fn reposted_by_height(sizes: RowSizes) -> f32 {
    line_height(sizes.time()).max(f32::from(sizes.time()))
}

/// How many of those who reposted a note are named over it: the rest
/// are counted.
const REPOSTERS_NAMED: usize = 3;

/// What stands for the names in the words that say who reposted a note,
/// while those are put together: nothing anybody is called.
const NAMES_HERE: &str = "\u{1}";

/// The line over a note that is listed because somebody reposted it: the
/// two arrows of a repost and who it was, in small print and quietly.
/// Everyone of those the list is of who reposted it, the first to have
/// come first, as far as [`REPOSTERS_NAMED`], and how many more there
/// are. Each name leads to that person's profile.
fn reposted_by<'a>(repost: &Repost, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { profiles, sizes, .. } = *context;
    let on_background: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let quiet = Color { a: NOTE_ACTION_DIM, ..on_background };
    let arrows = icon::icon(repost_icon())
        .size(sizes.time())
        .class(cosmic::theme::Svg::custom(move |_theme| svg::Style { color: Some(quiet) }));
    let said = |words: String| text(words).size(sizes.time()).wrapping(Wrapping::None).class(cosmic::theme::Text::Color(quiet));
    // The words around the names, as the language has them, with the
    // names where it has them.
    let more = repost.also.len().saturating_sub(REPOSTERS_NAMED - 1);
    let words = match more {
        0 => fl!("note-reposted-by", name = NAMES_HERE),
        more => fl!("note-reposted-by-more", name = NAMES_HERE, count = more),
    };
    let (before, after) = words.split_once(NAMES_HERE).unwrap_or(("", words.as_str()));
    let mut who = widget::Row::new().push(said(before.to_string()));
    for (place, person) in repost.everyone().take(REPOSTERS_NAMED).enumerate() {
        if place > 0 {
            who = who.push(said(", ".to_string()));
        }
        who = who.push(opening_profile(said(display_name(profiles, &person).into_owned()), person));
    }
    let who = who.push(said(after.to_string()));
    // One line, cut where it doesn't fit, and no taller than it is said
    // to be: the row's height is told before it is drawn.
    widget::Row::new()
        .push(arrows)
        .push(container(who).width(Length::Fill).clip(true))
        .spacing(NOTE_ACTION_GAP)
        .align_y(Alignment::Center)
        .height(reposted_by_height(sizes))
        .into()
}

/// How wide what a client says of itself is, under the "via" of a note;
/// how large its picture is there; and how much of the line about it
/// shows, in characters: it is a card, and no page.
const VIA_WIDTH: f32 = 280.0;
const VIA_PICTURE_SIZE: f32 = 40.0;
const VIA_ABOUT_MAX_CHARS: usize = 280;

/// The room in a small rounded label after the name of who wrote a
/// note, around its words: above and under them no more than leaves it
/// shorter than the name, which is two sizes larger, so that the line is
/// no taller for it.
const AFTER_NAME_PADDING: [f32; 2] = [1.0, 7.0];

/// A small rounded label after the name of who wrote a note, as those of
/// an app's card are: what it `says` in small print, in `ink`, on one
/// line, on what the labels of a card are on.
fn after_name<'a>(says: String, ink: Color, context: &RowContext<'a>) -> container::Container<'a, Message, cosmic::Theme> {
    let on_background: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let size = context.sizes.time();
    container(text(says).size(size).wrapping(Wrapping::None).class(cosmic::theme::Text::Color(ink)))
        .padding(AFTER_NAME_PADDING)
        .class(pill(Color { a: LABEL_ALPHA, ..on_background }, line_height(size) + 2.0 * AFTER_NAME_PADDING[0]))
}

/// What is written quietly in a label after a name.
fn quiet_ink() -> Color {
    let on_background: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    Color { a: NOTE_ACTION_DIM, ..on_background }
}

/// What `note` says it was written with, `client`, as a label after its
/// author's name: "via" and its name.
///
/// A client that says where it says what it is (see
/// [`HandlerAddress`](crate::nostr::models::HandlerAddress))
/// has it in the accent, as a link is, and a press on it shows that under
/// it, over the list, where it takes no room; one anywhere else puts it
/// away. One that only gives its name has it quietly, and nothing to
/// press.
fn via<'a>(note: &'a Note, client: &'a Client, context: &RowContext<'a>) -> Element<'a, Message> {
    let said = fl!("note-via", client = client.name.as_str());
    let Some(address) = &client.handler else {
        return after_name(said, quiet_ink(), context).into();
    };
    let pressed = widget::mouse_area(after_name(said, context.accent, context))
        .on_press(Message::ShowVia(note.id, address.clone()))
        .interaction(mouse::Interaction::Pointer);
    let under = popover(pressed).position(Position::Bottom).on_close(Message::CloseVia);
    match context.via.filter(|menu| menu.note == note.id) {
        Some(menu) => under.popup(via_card(menu, &client.name, context)).into(),
        None => under.into(),
    }
}

/// What a client says of itself, as `menu` has it: its picture, its name
/// and its website, and under those the line about it. `named` is what
/// the note called it, which stands in until it is known what it calls
/// itself, and if it doesn't say. Until the relays have answered it says
/// that they are being asked, and if none has it, that.
fn via_card<'a>(menu: &'a ViaMenu, named: &'a str, context: &RowContext<'a>) -> Element<'a, Message> {
    let note = |said: String| -> Element<'a, Message> { text(said).size(12).wrapping(Wrapping::WordOrGlyph).into() };
    let body: Element<'a, Message> = match &menu.said {
        HandlerSaid::Asking => note(fl!("via-asking", client = named)),
        HandlerSaid::Nowhere => note(fl!("via-nowhere", client = named)),
        HandlerSaid::Found(said) => {
            let name = said.name.as_deref().unwrap_or(named);
            let picture = avatar(context.images, said.picture.as_deref(), &menu.address.author, name, VIA_PICTURE_SIZE);
            let mut lines = widget::Column::new()
                .push(container(text(name).size(14).font(cosmic::font::bold()).wrapping(Wrapping::None)).clip(true))
                .spacing(2)
                .width(Length::Fill);
            if let Some(website) = &said.website {
                lines = lines.push(link_line(&website.url, &website.label, context.accent, 12));
            }
            let head = widget::Row::new().push(picture).push(lines).spacing(8).align_y(Alignment::Center);
            let about = said.about.as_deref().map(|about| note(truncate_chars(about, VIA_ABOUT_MAX_CHARS).into_owned()));
            widget::Column::new().push(head).push_maybe(about).spacing(8).into()
        }
    };
    container(body).padding(12).width(Length::Fixed(VIA_WIDTH)).class(cosmic::theme::Container::Dropdown).into()
}

/// The work that was done for a note (NIP-13, see
/// [`work_of`](crate::nostr::models::work_of)), as a label after its
/// author's name, quietly: "PoW" and how many `bits`. Whoever points at
/// it is told what that is.
fn work<'a>(bits: u8, context: &RowContext<'a>) -> Element<'a, Message> {
    let said = after_name(fl!("note-work", bits = bits), quiet_ink(), context);
    widget::tooltip(said, text(fl!("note-work-tip", bits = bits)).size(12), widget::tooltip::Position::Bottom).into()
}

/// The first line of a row: the picture of who wrote `note`, their name,
/// what it says it was written with, if it says, the work that was done
/// for it, if any was, and how long ago they wrote it.
fn who_and_when<'a>(note: &'a Note, context: &RowContext<'a>) -> Element<'a, Message> {
    let RowContext { profiles, images, now, sizes, .. } = *context;
    let name = display_name(profiles, &note.author);
    let picture = profiles.get(&note.author).and_then(|profile| profile.picture.as_deref());
    let author_picture = opening_profile(avatar(images, picture, &note.author, &name, NOTE_AVATAR_SIZE), note.author);
    // After the name, each a small label of its own, shorter than the
    // name: the line is no taller for them, and they are what is cut
    // first when it all doesn't fit. What it was written with, and the
    // work that was done for it, if any.
    let via = note.client.as_ref().map(|client| via(note, client, context));
    let work = note.work.map(|bits| work(bits, context));
    let labels = (via.is_some() || work.is_some())
        .then(|| widget::Row::new().push_maybe(via).push_maybe(work).spacing(LABEL_GAP).align_y(Alignment::Center));
    let who = widget::Row::new()
        .push(opening_profile(emoji_text::name(profiles, images, &note.author, sizes.name(), cosmic::font::bold()), note.author))
        .push_maybe(labels)
        .spacing(NOTE_AVATAR_GAP)
        .align_y(Alignment::Center);

    widget::Row::new()
        .push(author_picture)
        // The name takes the room the time leaves, and is cut rather than
        // wrapped when it doesn't fit.
        .push(container(who).width(Length::Fill).clip(true))
        .push(text(relative_time(now, note.created_at)).size(sizes.time()).wrapping(Wrapping::None))
        .spacing(NOTE_AVATAR_GAP)
        .align_y(Alignment::Center)
        .into()
}

#[cfg(test)]
mod tests {
    use super::{
        Bookmarking, NOTE_ACTION_WIDTH, NOTE_SPACING, NoteLink, Reacting, RowContext, RowSizes, SEEN_WIDTH,
        estimated_note_height, fold_height, note_being_written, note_row, note_said, opening_thread, relay_name, seen_on_width,
    };
    use crate::emoji::Group;
    use crate::http::Unfetched;
    use crate::images::{ImageRequest, ImageShape, ImageStore, LoadedImage};
    use crate::messages::Message;
    use crate::nostr::bookmarks::Bookmarks;
    use crate::nostr::content::{self, FEED_NOTE_MAX_CHARS};
    use crate::nostr::engagement::{Did, Doer, Engagement, Left, Reaction};
    use crate::nostr::models::{Client, HandlerAddress, Note, Profile};
    use crate::nostr::outbox::Whereabouts;
    use crate::previews::{LinkPreview, Linked, PreviewStore};
    use crate::state::{EmojiPicker, Expanded, HandlerSaid, ReactionMenu, RepostMenu, ShareMenu, Sharing, ViaMenu, WhoMenu};
    use crate::video::{Playback, Videos};
    use crate::views::components::article::article_card_height;
    use crate::views::components::{LIST_MAX_WIDTH, link_preview_height, shown_size, sound_height, video_height};
    use cosmic::iced::core::widget::Tree;
    use cosmic::iced::core::{clipboard, layout};
    use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
    use cosmic::iced::widget::text::Wrapping;
    use cosmic::iced::{Color, Event, Length, Point, Rectangle, Size, Vector, mouse};
    use cosmic::widget::image::Handle;
    use nostr_sdk::prelude::{
        Event as Signed, EventBuilder, EventId, FinalizeEvent, Keys, Kind, Nip19Coordinate, Nip19Event, RelayUrl, Tag, ToBech32,
    };
    use std::collections::HashMap;

    #[test]
    fn a_click_on_a_mention_or_a_link_leads_where_it_says() {
        let someone = Keys::generate().public_key();
        let said = note(&format!("hey nostr:{} look at https://example.com/page #birds", someone.to_bech32().unwrap()));

        let led: Vec<String> = said
            .content
            .segments
            .iter()
            .filter_map(NoteLink::of)
            .map(|link| match link.follow() {
                Message::OpenProfile(public_key) => format!("profile {}", public_key.to_hex()),
                Message::OpenUrl(url) => format!("web {url}"),
                other => panic!("nowhere a note leads: {other:?}"),
            })
            .collect();

        // The plain text and the hashtag lead nowhere.
        assert_eq!(led, [format!("profile {}", someone.to_hex()), "web https://example.com/page".to_string()]);
    }

    fn note(text: &str) -> Note {
        Note {
            id: EventId::from_byte_array([7; 32]),
            kind: Kind::TextNote,
            author: Keys::generate().public_key(),
            created_at: 0,
            content: content::parse(text, FEED_NOTE_MAX_CHARS),
            reply_to: None,
            quoted: Vec::new(),
            repost: None,
            client: None,
            work: None,
            article: None,
            site: None,
            sites: Vec::new(),
            apps: Vec::new(),
            streams: Vec::new(),
        }
    }

    /// A store with nothing in it: every picture is still loading.
    fn no_images() -> ImageStore {
        ImageStore::new(1_000_000).0
    }

    /// How wide the list is in a popup at its widest, and the size note
    /// text is set in unless the settings say otherwise.
    const WIDTH: f32 = LIST_MAX_WIDTH;
    const SIZE: u16 = 13;

    /// How tall the real row for `note` lays out, in a list as wide as the
    /// popup's, with the real text renderer.
    fn measured_height(note: &Note) -> f32 {
        measured_height_with(note, &no_images(), SIZE, WIDTH)
    }

    fn measured_height_with(note: &Note, images: &ImageStore, size: u16, width: f32) -> f32 {
        measured_height_in(note, images, &no_previews(), size, width)
    }

    /// A store that was asked about no page yet: every preview is still
    /// loading.
    fn no_previews() -> PreviewStore {
        PreviewStore::new().0
    }

    /// A store that knows what the page at `url` says of itself, which may
    /// be nothing.
    fn previews_knowing(url: &str, preview: Option<LinkPreview>) -> PreviewStore {
        let mut previews = no_previews();
        assert!(previews.begin(&url.to_string()));
        previews.finish(url.to_string(), preview.map(Linked::Page).ok_or_else(|| Unfetched::for_good("it says nothing")));
        previews
    }

    fn measured_height_in(note: &Note, images: &ImageStore, previews: &PreviewStore, size: u16, width: f32) -> f32 {
        measured_height_playing(note, images, previews, &Videos::default(), size, width)
    }

    /// As [`measured_height_in`], with `videos` as the model has them.
    fn measured_height_playing(
        note: &Note,
        images: &ImageStore,
        previews: &PreviewStore,
        videos: &Videos,
        size: u16,
        width: f32,
    ) -> f32 {
        measured_height_among(note, images, previews, videos, &Expanded::default(), size, width)
    }

    /// How tall the row of `note` lays out with the note shown in full,
    /// if it is a long one.
    fn measured_height_in_full(note: &Note, size: u16, width: f32) -> f32 {
        let mut expanded = Expanded::default();
        expanded.expand(note.id);
        measured_height_among(note, &no_images(), &no_previews(), &Videos::default(), &expanded, size, width)
    }

    /// As [`measured_height_playing`], with the long notes among
    /// `expanded` in full.
    fn measured_height_among(
        note: &Note,
        images: &ImageStore,
        previews: &PreviewStore,
        videos: &Videos,
        expanded: &Expanded,
        size: u16,
        width: f32,
    ) -> f32 {
        measured(note, images, previews, videos, expanded, size, width, false)
    }

    /// How tall `note` lays out: as its row, or as it shows while it is
    /// `being_written`.
    #[allow(clippy::too_many_arguments)]
    fn measured(
        note: &Note,
        images: &ImageStore,
        previews: &PreviewStore,
        videos: &Videos,
        expanded: &Expanded,
        size: u16,
        width: f32,
        being_written: bool,
    ) -> f32 {
        let renderer = crate::views::components::testing::renderer();
        let profiles = HashMap::new();
        let engagement = HashMap::new();
        let seen_on = HashMap::new();
        let context = RowContext {
            profiles: &profiles,
            images,
            previews,
            videos,
            engagement: &engagement,
            seen_on: &seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: None,
            share_menu: None,
            who: None,
            via: None,
            seen: None,
            reacting: Reacting::NONE,
            expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking: Bookmarking::Unavailable,
            menu_open: false,
            sizes: RowSizes::new(size),
        };
        let mut element = if being_written { note_being_written(note, &context) } else { note_row(note, &context) };
        let mut tree = Tree::new(element.as_widget());
        let limits = layout::Limits::new(Size::ZERO, Size::new(width, f32::INFINITY));
        element.as_widget_mut().layout(&mut tree, &renderer, &limits).size().height
    }

    /// A highlight of `passage`, with what `tags` say of it, as a note.
    fn highlight(passage: &str, tags: &[&[&str]]) -> Note {
        let tags: Vec<Vec<String>> = tags.iter().map(|tag| tag.iter().map(|field| (*field).to_string()).collect()).collect();
        let tags: Vec<&[String]> = tags.iter().map(Vec::as_slice).collect();
        Note {
            kind: Kind::Highlight,
            content: content::parse_highlight(passage, &tags, FEED_NOTE_MAX_CHARS, &content::Tagged::default()),
            ..note("")
        }
    }

    #[test]
    fn the_estimate_of_a_highlight_is_close_to_the_measured_row() {
        let line = "Information does not just want to be free, it longs to be free.";
        let author = Keys::generate().public_key().to_hex();
        let article = format!("30023:{author}:on-reading");
        for marked in [
            // A line from a page, one from a book, one from an article,
            // and one from nowhere it says.
            highlight(line, &[&["r", "https://example.com/essays/a-cypherpunks-manifesto", "source"]]),
            highlight(line, &[&["r", "A Cypherpunk's Manifesto"]]),
            highlight(line, &[&["a", &article]]),
            highlight(line, &[]),
            // A paragraph, and several; with something said of it.
            highlight(&format!("{line} ").repeat(8), &[&["r", "https://example.com/essay"]]),
            highlight(
                &format!("{line}\n\n").repeat(5),
                &[&["comment", "this, exactly: read all of it"], &["r", "https://example.com/essay"]],
            ),
            // Nothing marked that is text: where it is from, alone.
            highlight("", &[&["r", "https://example.com/talk.mp3"]]),
        ] {
            for (size, width) in [(10, 394.0), (13, 394.0), (24, 394.0), (10, 614.0), (13, 614.0), (18, 614.0), (24, 614.0)] {
                let estimated = estimated_note_height(&marked, RowSizes::new(size), width, false);
                let measured = measured_height_with(&marked, &no_images(), size, width);
                assert!(
                    (estimated - measured).abs() <= measured * 0.3,
                    "estimated {estimated}, measured {measured} at size {size}, width {width}, for {:?}",
                    marked.content.highlight
                );
            }
        }
        // The passage is as tall as its lines, whatever stands beside it:
        // the bar fills the height the passage has, and adds none.
        let short = measured_height(&highlight("one line", &[]));
        let plain = measured_height(&note("one line"));
        assert!((short - plain).abs() < 2.0, "{short} marked, {plain} said");

        // And the bar is as tall as the passage: it is there to be seen.
        let marked = highlight(&"a passage that goes on for some lines ".repeat(12), &[]);
        let renderer = crate::views::components::testing::renderer();
        let (profiles, engagement, seen_on) = (HashMap::new(), HashMap::new(), HashMap::new());
        let (images, previews, videos, expanded) = (no_images(), no_previews(), Videos::default(), Expanded::default());
        let context = RowContext {
            profiles: &profiles,
            images: &images,
            previews: &previews,
            videos: &videos,
            engagement: &engagement,
            seen_on: &seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: None,
            share_menu: None,
            who: None,
            via: None,
            seen: None,
            reacting: Reacting::NONE,
            expanded: &expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking: Bookmarking::Unavailable,
            menu_open: false,
            sizes: RowSizes::new(SIZE),
        };
        let mut passage = super::highlighted(marked.content.highlight.as_ref().unwrap(), &context);
        let mut tree = Tree::new(passage.as_widget());
        let limits = layout::Limits::new(Size::ZERO, Size::new(WIDTH, f32::INFINITY));
        let laid_out = passage.as_widget_mut().layout(&mut tree, &renderer, &limits);
        let beside: Vec<Size> = laid_out.children()[0].children().iter().map(layout::Node::size).collect();
        assert!(beside[1].height > 2.0 * super::line_height(SIZE), "several lines: {:?}", beside[1]);
        assert_eq!((beside[0].width, beside[0].height), (super::HIGHLIGHT_BAR_WIDTH, beside[1].height));
    }

    #[test]
    fn what_a_note_was_written_with_makes_its_row_no_taller() {
        let plain = note("gm");
        // A short name, and one too long for the line with the longest
        // there may be: it is cut, and wraps nowhere.
        let address = HandlerAddress { author: Keys::generate().public_key(), identifier: "app".to_string(), relay: None };
        // Named and no more, or with where it says what it is, which makes
        // the name something to press.
        let clients = ["jumble".to_string(), "W".repeat(33)]
            .into_iter()
            .flat_map(|name| [None, Some(address.clone())].map(|handler| Client { name: name.clone(), handler }));
        for client in clients {
            let named = Note { client: Some(client.clone()), ..plain.clone() };
            for (size, width) in [(10, WIDTH), (13, WIDTH), (24, WIDTH), (13, 200.0)] {
                let (with, without) = (
                    measured_height_with(&named, &no_images(), size, width),
                    measured_height_with(&plain, &no_images(), size, width),
                );
                assert!((with - without).abs() < 0.01, "{with} with {client:?}, {without} without, at size {size} in {width}");
                let sizes = RowSizes::new(size);
                assert!(
                    (estimated_note_height(&named, sizes, width, false) - estimated_note_height(&plain, sizes, width, false))
                        .abs()
                        < 0.01
                );
            }
        }
    }

    #[test]
    fn the_work_done_for_a_note_makes_its_row_no_taller() {
        let plain = note("gm");
        let client = Client { name: "W".repeat(33), handler: None };
        // After the name alone, and after a name of a client that takes
        // the whole line: it is cut, and wraps nowhere.
        for worked in [Note { work: Some(24), ..plain.clone() }, Note { work: Some(255), client: Some(client), ..plain.clone() }]
        {
            for (size, width) in [(10, WIDTH), (13, WIDTH), (24, WIDTH), (13, 200.0)] {
                let (with, without) = (
                    measured_height_with(&worked, &no_images(), size, width),
                    measured_height_with(&plain, &no_images(), size, width),
                );
                assert!(
                    (with - without).abs() < 0.01,
                    "{with} with {:?}, {without} without, at size {size} in {width}",
                    worked.work
                );
                let sizes = RowSizes::new(size);
                assert!(
                    (estimated_note_height(&worked, sizes, width, false) - estimated_note_height(&plain, sizes, width, false))
                        .abs()
                        < 0.01
                );
            }
        }
    }

    #[test]
    fn a_press_on_the_via_of_a_note_asks_what_its_client_says_of_itself() {
        let address = HandlerAddress { author: Keys::generate().public_key(), identifier: "app".to_string(), relay: None };
        let named = |handler: Option<HandlerAddress>| Note {
            client: Some(Client { name: "Some client or other".to_string(), handler }),
            ..note("gm")
        };
        // Down the row at each of a few places along its first line, past
        // the picture and the name: whether that asks for it.
        let asked = |note: &Note, via: Option<&ViaMenu>| -> Vec<Message> {
            (120..400)
                .step_by(20)
                .flat_map(|x| pressed_down_showing(note, None, via, mouse::Button::Left, x as f32))
                .filter(|message| matches!(message, Message::ShowVia(..) | Message::CloseVia))
                .collect()
        };

        let pointing = named(Some(address.clone()));
        let came = asked(&pointing, None);
        assert!(!came.is_empty(), "the via of a client that says where it says what it is can be pressed");
        for message in came {
            assert!(matches!(message, Message::ShowVia(id, at) if id == pointing.id && at == address));
        }
        // One that only gives its name has nothing to press.
        assert_eq!(asked(&named(None), None).len(), 0);

        // With it on show, in each of its states, it lays out, and a
        // press beside it, on the row, puts it away.
        let told = Profile::from_content(
            r#"{"name":"Some client","about":"What it is, at some length.","picture":"https://example.com/icon.png","website":"https://example.com"}"#,
        );
        for said in [HandlerSaid::Asking, HandlerSaid::Nowhere, HandlerSaid::Found(Box::new(told))] {
            let menu = ViaMenu { note: pointing.id, address: address.clone(), said };
            let beside = pressed_down_showing(&pointing, None, Some(&menu), mouse::Button::Left, WIDTH - 4.0);
            assert!(beside.iter().any(|message| matches!(message, Message::CloseVia)), "{:?}: {beside:?}", menu.said);
        }
    }

    #[test]
    fn a_reposted_note_says_who_reposted_it_in_a_line_as_tall_as_it_is_said_to_be() {
        let said = note("worth passing on");
        let reposted = said.clone().reposted(Keys::generate().public_key(), 0);
        for size in [10, 13, 18, 24] {
            let sizes = RowSizes::new(size);
            let line = super::reposted_by_height(sizes) + f32::from(NOTE_SPACING);
            let (with, without) = (
                measured_height_with(&reposted, &no_images(), size, WIDTH),
                measured_height_with(&said, &no_images(), size, WIDTH),
            );
            assert!((with - without - line).abs() < 0.5, "{with} with it, {without} without, at size {size}");
            // And the room the row is given before it is drawn counts it.
            let estimated =
                estimated_note_height(&reposted, sizes, WIDTH, false) - estimated_note_height(&said, sizes, WIDTH, false);
            assert!((estimated - line).abs() < 0.01, "{estimated} estimated, at size {size}");
        }
        // A name too long for the row is cut, not wrapped.
        let narrow =
            measured_height_with(&reposted, &no_images(), SIZE, 120.0) - measured_height_with(&said, &no_images(), SIZE, 120.0);
        assert!((narrow - super::reposted_by_height(RowSizes::new(SIZE)) - f32::from(NOTE_SPACING)).abs() < 0.5, "{narrow}");
    }

    #[test]
    fn everyone_who_reposted_a_note_is_named_in_the_one_line_each_leading_to_their_profile() {
        use nostr_sdk::prelude::PublicKey;
        let said = note("worth passing on");
        let people: Vec<PublicKey> = (0..5).map(|_| Keys::generate().public_key()).collect();
        let by_one = said.clone().reposted(people[0], 0);
        // By how many of them, the first of them first.
        let by = |many: usize| {
            let mut reposted = by_one.clone();
            reposted.repost.as_mut().unwrap().joined_by(people[1..many].iter().copied());
            reposted
        };
        // Whoever a press somewhere on the row leads to, of those who
        // reposted it, from its left end to its right.
        let led_to = |reposted: &Note| {
            let mut led_to: Vec<PublicKey> = Vec::new();
            for x in (0..WIDTH as u32).step_by(3) {
                for message in pressed_down(reposted, None, mouse::Button::Left, x as f32) {
                    if let Message::OpenProfile(person) = message
                        && people.contains(&person)
                        && !led_to.contains(&person)
                    {
                        led_to.push(person);
                    }
                }
            }
            led_to
        };
        for many in 1..=people.len() {
            let reposted = by(many);
            // As tall as with one, however many: in a narrow row too,
            // where they don't all fit.
            for width in [WIDTH, 120.0] {
                let (several, one) = (
                    measured_height_with(&reposted, &no_images(), SIZE, width),
                    measured_height_with(&by_one, &no_images(), SIZE, width),
                );
                assert!((several - one).abs() < 0.01, "{several} by {many}, {one} by one, {width} wide");
            }
            // As many as are named, in the order their reposts came; the
            // rest are counted.
            let named = many.min(super::REPOSTERS_NAMED);
            assert_eq!(led_to(&reposted), people[..named], "by {many}");
        }
    }

    #[test]
    fn a_note_being_written_shows_whole_and_without_what_a_row_ends_with() {
        let me = Keys::generate().public_key();
        let being_written = |text: &str| {
            let note = Note::being_written(text, &[], me, 0);
            measured(&note, &no_images(), &no_previews(), &Videos::default(), &Expanded::default(), SIZE, WIDTH, true)
        };

        // Short of the line of actions, the line under the row and the room
        // above it: there is nothing to act on, and no row after it.
        let less = measured_height(&note("gm")) - being_written("gm");
        assert!((20.0..60.0).contains(&less), "{less} shorter than the row");
        // What is marked shows as it marks it, here as in a row.
        let marked = "# gm\n| a | b |\n|---|---|\n| 1 | 2 |";
        assert_eq!(measured_height(&note(marked)) - being_written(marked), less);

        // A long one shows all it says, with nothing to press for the
        // rest: as tall as its row in full, less what that ends with and
        // the button that shows less.
        let long = "the quick brown fox jumps over the lazy dog ".repeat(60);
        let (cut, in_full) = (measured_height(&note(&long)), measured_height_in_full(&note(&long), SIZE, WIDTH));
        assert!(in_full > cut + 100.0, "{in_full} in full, {cut} cut");
        let whole = being_written(&long);
        assert!(whole > cut && whole < in_full - less, "{whole} being written, {in_full} in full");
    }

    /// How tall `said` lays out on its own, in text of `size`, `width` wide.
    fn text_height(said: &str, size: u16, width: f32) -> f32 {
        let renderer = crate::views::components::testing::renderer();
        let mut element: cosmic::Element<'_, Message> =
            cosmic::widget::text(said).size(size).wrapping(Wrapping::WordOrGlyph).width(Length::Fill).into();
        let mut tree = Tree::new(element.as_widget());
        let limits = layout::Limits::new(Size::ZERO, Size::new(width, f32::INFINITY));
        element.as_widget_mut().layout(&mut tree, &renderer, &limits).size().height
    }

    #[test]
    fn a_note_is_as_wide_as_its_row() {
        // What a note says wraps as it would with the whole width of the
        // row to itself: nothing is set in beside the author's picture.
        let said = "wide ".repeat(60);
        let row = |text: &str| measured_height_with(&note(text), &no_images(), SIZE, 300.0);
        let alone = |text: &str| text_height(text.trim(), SIZE, 300.0);

        assert!(alone(&said) > 3.0 * alone("wide"), "several lines: {}", alone(&said));
        let (in_row, by_itself) = (row(&said) - row("wide"), alone(&said) - alone("wide"));
        assert!((in_row - by_itself).abs() < 0.01, "{in_row} in the row, {by_itself} alone");
        // A little narrower, and it would take another line.
        assert!(text_height(said.trim(), SIZE, 300.0 - 40.0) > alone(&said));
    }

    #[test]
    fn larger_text_makes_a_taller_row() {
        let said = note(&"the quick brown fox jumps over the lazy dog ".repeat(6));
        let heights: Vec<f32> =
            [10, 13, 18, 24].into_iter().map(|size| measured_height_with(&said, &no_images(), size, WIDTH)).collect();
        assert!(heights.windows(2).all(|pair| pair[0] < pair[1]), "{heights:?}");
    }

    #[test]
    fn a_longer_note_makes_a_taller_row() {
        let short = note("gm");
        let long = note(&"the quick brown fox jumps over the lazy dog ".repeat(12));
        let lines = note("one\ntwo\nthree\nfour\nfive");

        assert!(measured_height(&long) > measured_height(&short) + 60.0);
        assert!(measured_height(&lines) > measured_height(&short) + 50.0);
    }

    #[test]
    fn a_very_long_note_is_cut_in_the_feed() {
        let long = note(&"word ".repeat(200));
        let endless = note(&"word ".repeat(5_000));
        assert_eq!(measured_height(&long), measured_height(&endless));
    }

    /// What comes of clicking the row of `note` at `point`, in a list as
    /// wide as the popup's with room under the row: the row as a list
    /// shows it, opening the note's thread, with the repost menu open on
    /// the note or not, for an account that has `reposted` it or not, and
    /// with `previews` of the pages it links to.
    fn clicked(note: &Note, previews: &PreviewStore, menu_open: bool, reposted: bool, point: Point) -> Vec<Message> {
        clicked_by(note, previews, menu_open, reposted, Bookmarking::Unavailable, &HashMap::new(), point)
    }

    /// As [`clicked`], by an account that keeps bookmarks as `bookmarking`
    /// says, in a row whose note was seen on the relays `seen_on` says.
    fn clicked_by(
        note: &Note,
        previews: &PreviewStore,
        menu_open: bool,
        reposted: bool,
        bookmarking: Bookmarking<'_>,
        seen_on: &HashMap<EventId, Vec<RelayUrl>>,
        point: Point,
    ) -> Vec<Message> {
        let (profiles, images) = (HashMap::new(), no_images());
        let made = Engagement { reposts: usize::from(reposted), reposted, ..Engagement::default() };
        let engagement = HashMap::from([(note.id, made)]);
        let videos = Videos::default();
        let expanded = Expanded::default();
        let context = RowContext {
            profiles: &profiles,
            images: &images,
            previews,
            videos: &videos,
            engagement: &engagement,
            seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: menu_open.then_some(RepostMenu::of(note.id)),
            share_menu: None,
            who: None,
            via: None,
            seen: None,
            reacting: Reacting::NONE,
            expanded: &expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking,
            menu_open: false,
            sizes: RowSizes::new(SIZE),
        };
        clicked_in(note, &context, point)
    }

    /// What comes of clicking the row of `note`, built with `context`, at
    /// `point`.
    fn clicked_in(note: &Note, context: &RowContext<'_>, point: Point) -> Vec<Message> {
        let mut renderer = crate::views::components::testing::renderer();
        let row = opening_thread(note_row(note, context), note.id, context);
        let mut interface = UserInterface::build(row, Size::new(WIDTH, 300.0), Cache::new(), &mut renderer);

        let mut messages = Vec::new();
        for event in [
            mouse::Event::CursorMoved { position: point },
            mouse::Event::ButtonPressed(mouse::Button::Left),
            mouse::Event::ButtonReleased(mouse::Button::Left),
        ] {
            let _ = interface.update(
                &[Event::Mouse(event)],
                mouse::Cursor::Available(point),
                &mut renderer,
                &mut clipboard::Null,
                &mut messages,
            );
        }
        messages
    }

    /// As [`clicked_in`], with room for a row several times as tall.
    fn clicked_in_tall(note: &Note, context: &RowContext<'_>, point: Point) -> Vec<Message> {
        let mut renderer = crate::views::components::testing::renderer();
        let row = opening_thread(note_row(note, context), note.id, context);
        let mut interface = UserInterface::build(row, Size::new(WIDTH, 600.0), Cache::new(), &mut renderer);
        let mut messages = Vec::new();
        for event in [
            mouse::Event::CursorMoved { position: point },
            mouse::Event::ButtonPressed(mouse::Button::Left),
            mouse::Event::ButtonReleased(mouse::Button::Left),
        ] {
            let _ = interface.update(
                &[Event::Mouse(event)],
                mouse::Cursor::Available(point),
                &mut renderer,
                &mut clipboard::Null,
                &mut messages,
            );
        }
        messages
    }

    /// What comes of a click at each of a column of points `x` across, top
    /// to bottom, told in brief; the same thing twice running is told once.
    fn clicked_down(x: f32, click: impl Fn(Point) -> Vec<Message>) -> Vec<String> {
        let mut told: Vec<String> = Vec::new();
        for y in (0..300).step_by(4) {
            let came: Vec<&str> = click(Point::new(x, y as f32)).iter().map(in_brief).collect();
            let came = came.join("+");
            if told.last() != Some(&came) {
                told.push(came);
            }
        }
        told
    }

    /// What a click on a row asked for, in a word or two.
    fn in_brief(message: &Message) -> &'static str {
        match message {
            Message::OpenProfile(_) => "profile",
            Message::OpenThread(..) => "thread",
            Message::OpenUrl(_) => "page",
            Message::Bookmark(_) => "bookmark",
            Message::ComposeReply(_) => "reply",
            Message::ExpandNote(_) => "show more",
            Message::CollapseNote(_) => "show less",
            Message::TogglePostCard(..) => "post",
            other => of_a_menu_in_brief(other)
                .or_else(|| of_a_video_in_brief(other))
                .unwrap_or_else(|| panic!("nothing a click here asks for: {other:?}")),
        }
    }

    /// What a click on one of a row's menus asked for, or on what opens
    /// one: reposting, reacting, sharing.
    fn of_a_menu_in_brief(message: &Message) -> Option<&'static str> {
        Some(match message {
            Message::ToggleRepostMenu(_) => "menu",
            Message::CloseRepostMenu => "close",
            Message::Repost(_) => "repost",
            Message::ComposeQuote(_) => "quote",
            Message::ToggleReactionMenu(_) => "reactions",
            Message::CloseReactionMenu => "close",
            Message::React(_, Reaction::Like) => "like",
            Message::React(_, Reaction::Emoji(_)) => "emoji",
            Message::OpenEmojiPicker => "more",
            Message::EmojiGroup(_) => "group",
            Message::ToggleShareMenu(_) => "share",
            Message::CloseShareMenu => "close",
            Message::Share(_, Sharing::CopyLink) => "copy link",
            Message::Share(_, Sharing::CopyAddress) => "copy address",
            Message::Share(_, Sharing::Open) => "open",
            _ => return None,
        })
    }

    /// What a click on a video, or on what is under it, asked for.
    fn of_a_video_in_brief(message: &Message) -> Option<&'static str> {
        Some(match message {
            Message::VideoPress(_) => "play",
            Message::VideoWhole(_) => "whole",
            Message::VideoMute => "mute",
            Message::VideoSpeedMenu => "speeds",
            Message::CloseVideoSpeedMenu => "close",
            Message::VideoSpeed(_) => "speed",
            Message::VideoVolume(_) => "volume",
            Message::VideoVolumeSet => "set",
            Message::VideoSound(true) => "over",
            Message::VideoSound(false) => "left",
            Message::VideoSeeking(_) => "seeking",
            Message::VideoSeek => "seek",
            Message::VideoSkip { on: false } => "back",
            Message::VideoSkip { on: true } => "on",
            _ => return None,
        })
    }

    /// What comes of clicks down the middle of the repost action of `note`.
    fn clicked_down_the_repost_action(note: &Note, menu_open: bool, reposted: bool) -> Vec<String> {
        // The action is the second of the line, and its button is at the
        // left of the room it has.
        clicked_down(NOTE_ACTION_WIDTH + 12.0, |point| clicked(note, &no_previews(), menu_open, reposted, point))
    }

    /// What a page says of itself, for a card: with a picture or not.
    fn page(description: Option<&str>, image: Option<&str>) -> LinkPreview {
        LinkPreview {
            title: "A page worth the click, with a title long enough to be cut where the card ends, and then some".into(),
            description: description.map(String::from),
            image: image.map(String::from),
            icon: None,
            site: "example.com".into(),
        }
    }

    #[test]
    fn a_note_that_links_to_two_pages_has_a_card_under_each_link_and_one_that_links_to_more_for_the_last_two() {
        let (first, second) = ("https://example.com/a/page", "https://example.org/another");
        let one = note(&format!("worth reading\n{second}"));
        let two = note(&format!("worth reading\n{first}\n{second}"));
        let three = note(&format!("worth reading\nhttps://example.net/before\n{first}\n{second}"));
        assert_eq!(three.content.previews, [first, second]);
        let card = link_preview_height(RowSizes::new(SIZE)) + f32::from(NOTE_SPACING);
        let line = super::line_height(SIZE);
        let taken = |note: &Note| estimated_note_height(note, RowSizes::new(SIZE), WIDTH, false);

        // Each stands under the line that links to its page: the text,
        // the first, the line of the second, the second.
        assert!(matches!(
            two.content.segments.as_slice(),
            [
                content::Segment::Text(_),
                content::Segment::Link { .. },
                content::Segment::Preview(0),
                content::Segment::Link { .. },
                content::Segment::Preview(1)
            ]
        ));

        // Room is kept for both while they are asked, each under its
        // line, with the room there is between the parts of a note; and
        // it is what the row was taken to be.
        let between = f32::from(NOTE_SPACING);
        let waiting = measured_height(&two);
        assert!((waiting - measured_height(&one) - card - line - between).abs() < 0.01, "{waiting}");
        assert!((measured_height(&three) - waiting - line).abs() < 0.01);
        assert!((taken(&two) - taken(&one) - card - line - between).abs() < 0.01);

        // Each is the card of its own page, and as tall when it is there:
        // the first over the line of the second, and the second under it.
        let mut found = previews_knowing(first, Some(page(Some("The first."), None)));
        assert!(found.begin(&second.to_string()));
        found.finish(second.to_string(), Ok(Linked::Video));
        assert_eq!(measured_height_in(&two, &no_images(), &found, SIZE, WIDTH), waiting);
        let clicked = clicked_down_with(&two, &found, &Videos::default(), WIDTH / 2.0);
        // As far down as is clicked: the actions are under the second.
        assert_eq!(clicked, ["thread", "page", "thread", "play", "thread"]);

        // One with nothing to say gives its room back, and leaves the
        // other where a card is.
        let silent = previews_knowing(first, None);
        assert!((measured_height_in(&two, &no_images(), &silent, SIZE, WIDTH) - waiting + card).abs() < 0.01);
    }

    #[test]
    fn a_row_keeps_its_height_when_the_preview_of_its_link_arrives() {
        let url = "https://example.com/a/page";
        let linking = note(&format!("worth reading\n{url}"));
        // The same, as far as its text goes, with nothing to preview.
        let plain = note("worth reading\nwhere the page says");
        let height = |images: &ImageStore, previews: &PreviewStore| measured_height_in(&linking, images, previews, SIZE, WIDTH);

        // While the page is asked, room is kept for its card.
        let waiting = height(&no_images(), &no_previews());
        let card = link_preview_height(RowSizes::new(SIZE)) + f32::from(NOTE_SPACING);
        assert!((waiting - measured_height(&plain) - card).abs() < 0.01, "{waiting}");

        // Whatever the page says, the card is that tall: a title alone, a
        // description of one line or of many, a picture or none.
        let picture = "https://example.com/card.png";
        for said in [
            page(None, None),
            page(Some("Short."), None),
            page(Some(&"A description that goes on and on. ".repeat(20)), None),
            page(Some("With a picture on its way."), Some(picture)),
        ] {
            assert_eq!(height(&no_images(), &previews_knowing(url, Some(said.clone()))), waiting, "{said:?}");
        }

        // And as tall when the picture is there, or can't be had.
        let previews = previews_knowing(url, Some(page(Some("With a picture."), Some(picture))));
        let request = ImageRequest { url: picture.to_string(), shape: ImageShape::Thumbnail };
        let (mut arrived, mut failed) = (no_images(), no_images());
        arrived.begin(&request);
        arrived.finish(request.clone(), Ok(LoadedImage::still(Handle::from_rgba(160, 90, vec![0; 160 * 90 * 4]), 160, 90)));
        failed.begin(&request);
        failed.finish(request, Err(Unfetched::for_good("404")));
        assert_eq!(height(&arrived, &previews), waiting);
        assert_eq!(height(&failed, &previews), waiting);

        // A page with no picture has the icon of its site there, small:
        // as tall while that is on its way, when it is there whatever
        // size it came, and when it can't be had; and so has one whose
        // picture can't be had.
        let icon = "https://example.com/favicon.ico";
        let with_icon = |image: Option<&str>| {
            previews_knowing(url, Some(LinkPreview { icon: Some(icon.to_string()), ..page(Some("With an icon."), image) }))
        };
        let asked = ImageRequest { url: icon.to_string(), shape: ImageShape::Icon };
        assert_eq!(height(&no_images(), &with_icon(None)), waiting);
        for side in [16_u32, 96, 512] {
            let mut images = no_images();
            images.begin(&asked);
            let pixels = vec![0; side as usize * side as usize * 4];
            images.finish(asked.clone(), Ok(LoadedImage::still(Handle::from_rgba(side, side, pixels), side, side)));
            assert_eq!(height(&images, &with_icon(None)), waiting, "an icon {side} a side");
        }
        let mut neither = no_images();
        for request in [asked, ImageRequest { url: picture.to_string(), shape: ImageShape::Thumbnail }] {
            neither.begin(&request);
            neither.finish(request, Err(Unfetched::for_good("404")));
        }
        assert_eq!(height(&neither, &with_icon(None)), waiting);
        assert_eq!(height(&neither, &with_icon(Some(picture))), waiting);
    }

    #[test]
    fn a_video_that_brings_no_picture_is_asked_for_one_of_itself() {
        let url = "https://cdn.example.com/a/video.mp4";
        let with_video = note(&format!("watch this\n{url}"));
        let still = ImageRequest { url: url.to_string(), shape: ImageShape::Still };
        // What the row of `note` asks the pictures for, and how tall it
        // is.
        let shown = |note: &Note| {
            let (images, mut asked) = ImageStore::new(1_000_000);
            let height = measured_height_playing(note, &images, &no_previews(), &Videos::default(), SIZE, WIDTH);
            let mut requests = Vec::new();
            while let Ok(request) = asked.try_recv() {
                requests.push(request);
            }
            (requests, height)
        };
        let (asked, height) = shown(&with_video);
        assert_eq!(asked, [still.clone()]);

        // A video that brings a picture is stood for by that; and the
        // page of one is no video to take a picture of.
        let poster = "https://cdn.example.com/a/poster.jpg";
        let mut with_poster = with_video.clone();
        with_poster.content.videos[0].posters = vec![poster.to_string()];
        assert_eq!(shown(&with_poster).0, [ImageRequest { url: poster.to_string(), shape: ImageShape::Original }]);
        let mut a_page = with_video.clone();
        a_page.content.videos[0].page = true;
        assert!(shown(&a_page).0.is_empty());

        // The picture, once it is here, is in the room there was:
        // whatever size it is, the row is no taller for it.
        for size in [(960, 540), (540, 960), (320, 240)] {
            let mut images = no_images();
            images.begin(&still);
            let pixels = vec![0; size.0 as usize * size.1 as usize * 4];
            images.finish(still.clone(), Ok(LoadedImage::still(Handle::from_rgba(size.0, size.1, pixels), size.0, size.1)));
            assert_eq!(
                measured_height_playing(&with_video, &images, &no_previews(), &Videos::default(), SIZE, WIDTH),
                height,
                "{size:?}"
            );
        }
    }

    #[test]
    fn a_spinner_turns_in_a_videos_room_while_the_picture_that_stands_for_it_is_on_its_way() {
        use cosmic::iced::core::window::{self, RedrawRequest};
        use cosmic::iced::runtime::user_interface::State;

        // Whether the row of `note` asks to be drawn again, as what turns
        // in it does and a play button does not.
        let turns = |note: &Note, images: &ImageStore| {
            let (profiles, previews) = (HashMap::new(), no_previews());
            let (engagement, seen_on) = (HashMap::new(), HashMap::new());
            let (videos, expanded) = (Videos::default(), Expanded::default());
            let context = RowContext {
                profiles: &profiles,
                images,
                previews: &previews,
                videos: &videos,
                engagement: &engagement,
                seen_on: &seen_on,
                now: 0,
                accent: Color::WHITE,
                can_publish: true,
                repost_menu: None,
                share_menu: None,
                who: None,
                via: None,
                seen: None,
                reacting: Reacting::NONE,
                expanded: &expanded,
                marked: None,
                share_copied: None,
                site_opening: None,
                picture_copied: None,
                bookmarking: Bookmarking::Unavailable,
                menu_open: false,
                sizes: RowSizes::new(SIZE),
            };
            let mut renderer = crate::views::components::testing::renderer();
            let mut interface =
                UserInterface::build(note_row(note, &context), Size::new(WIDTH, 600.0), Cache::new(), &mut renderer);
            let mut messages = Vec::new();
            let told = Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
            let (state, _) = interface.update(
                std::slice::from_ref(&told),
                mouse::Cursor::Unavailable,
                &mut renderer,
                &mut clipboard::Null,
                &mut messages,
            );
            assert!(messages.is_empty(), "nothing is said for it: {messages:?}");
            match state {
                State::Updated { redraw_request, .. } => redraw_request != RedrawRequest::Wait,
                State::Outdated => panic!("the view is as it was"),
            }
        };
        let (width, height) = (160, 90);
        let arrived = |request: &ImageRequest| {
            let mut images = no_images();
            images.begin(request);
            let pixels = vec![0; width as usize * height as usize * 4];
            images.finish(request.clone(), Ok(LoadedImage::still(Handle::from_rgba(width, height, pixels), width, height)));
            images
        };
        let failed = |request: &ImageRequest| {
            let mut images = no_images();
            images.begin(request);
            images.finish(request.clone(), Err(Unfetched::for_good("404")));
            images
        };

        // One that brings no picture, of which one is taken: until it is
        // here, or is known not to be had.
        let url = "https://cdn.example.com/a/video.mp4";
        let with_video = note(&format!("watch this\n{url}"));
        let still = ImageRequest { url: url.to_string(), shape: ImageShape::Still };
        assert!(turns(&with_video, &no_images()));
        assert!(!turns(&with_video, &arrived(&still)));
        assert!(!turns(&with_video, &failed(&still)));

        // One that brings a picture, as that is on its way.
        let poster = ImageRequest { url: "https://cdn.example.com/a/poster.jpg".to_string(), shape: ImageShape::Original };
        let mut with_poster = with_video.clone();
        with_poster.content.videos[0].posters = vec![poster.url.clone()];
        assert!(turns(&with_poster, &no_images()));
        assert!(!turns(&with_poster, &arrived(&poster)));
        assert!(!turns(&with_poster, &failed(&poster)));

        // And nothing turns in the room of the page of a video that
        // gives no picture: none is on its way.
        let mut a_page = with_video.clone();
        a_page.content.videos[0].page = true;
        assert!(!turns(&a_page, &no_images()));

        // The row is as tall with it as with the play button.
        let tall =
            |images: &ImageStore| measured_height_playing(&with_video, images, &no_previews(), &Videos::default(), SIZE, WIDTH);
        assert_eq!(tall(&no_images()), tall(&failed(&still)));
    }

    #[test]
    fn a_page_with_nothing_to_say_gets_no_card_and_leaves_no_gap() {
        let url = "https://example.com/a/page";
        let linking = note(&format!("worth reading\n{url}"));
        let plain = note("worth reading\nwhere the page says");
        let silent = measured_height_in(&linking, &no_images(), &previews_knowing(url, None), SIZE, WIDTH);
        assert_eq!(silent, measured_height(&plain));
    }

    #[test]
    fn a_site_a_note_names_is_previewed_as_one_it_links_to_and_is_no_link_if_no_host_goes_by_the_name() {
        let url = "https://example.com/a/page";
        let naming = note("worth reading\nExample.com/a/page");
        let linking = note(&format!("worth reading\n{url}"));
        let plain = note("worth reading\nwhere the page says");
        let height = |note: &Note, previews: &PreviewStore| measured_height_in(note, &no_images(), previews, SIZE, WIDTH);
        // What clicks down the row lead to, a little way in from its
        // left, where the name is: the page among them, or not.
        let leads = |previews: &PreviewStore| clicked_down(20.0, |point| clicked(&naming, previews, false, false, point));
        let nowhere = || {
            let (mut previews, _requests) = PreviewStore::new();
            previews.begin(&url.to_string());
            previews.finish(url.to_string(), Ok(Linked::Nowhere));
            previews
        };

        // Its page is asked, with room kept for its card, and has one
        // or none: all as the page a note links to.
        let said = previews_knowing(url, Some(page(Some("What it says."), None)));
        for previews in [no_previews(), previews_knowing(url, None), said] {
            assert_eq!(height(&naming, &previews), height(&linking, &previews));
            assert!(leads(&previews).iter().any(|led| led == "page"), "{:?}", leads(&previews));
        }

        // No host goes by the name: it is text again, as tall as text
        // is, and a click on it is one on the row. An address written
        // whole is the link it was.
        assert_eq!(height(&naming, &nowhere()), measured_height(&plain));
        assert!(!leads(&nowhere()).iter().any(|led| led == "page"), "{:?}", leads(&nowhere()));
        let whole = clicked_down(20.0, |point| clicked(&linking, &nowhere(), false, false, point));
        assert!(whole.iter().any(|led| led == "page"), "{whole:?}");
    }

    #[test]
    fn a_click_on_the_preview_opens_the_page_and_not_the_thread() {
        let url = "https://example.com/a/page";
        let linking = note(&format!("worth reading\n{url}"));
        let down_the_middle =
            |previews: &PreviewStore| clicked_down(WIDTH / 2.0, |point| clicked(&linking, previews, false, false, point));

        // Down the middle of the row: the note, the card, the line of
        // actions beside the actions, and nothing under the row.
        let shown = previews_knowing(url, Some(page(Some("About it."), None)));
        assert_eq!(down_the_middle(&shown), ["thread", "page", "thread", ""]);
        let opened = clicked(&linking, &shown, false, false, Point::new(WIDTH / 2.0, 120.0));
        assert!(matches!(&opened[..], [Message::OpenUrl(opened)] if opened == url), "{opened:?}");

        // While the page is asked there is nothing to click but the row.
        assert_eq!(down_the_middle(&no_previews()), ["thread", ""]);
    }

    /// The videos of a model in which `playing` plays, or did last, and
    /// the links `opened` were played as the videos they turned out to be.
    fn videos_having(playing: Option<Playback>, opened: &[&str]) -> Videos {
        let mut videos = Videos::default();
        videos.playing = playing;
        videos.opened = opened.iter().map(|url| (*url).to_string()).collect();
        videos
    }

    /// What the model has of the video at `url` once it was played: a
    /// picture of it, how long it is, and whether it plays just now.
    fn videos_with(url: &str, playing: bool) -> Videos {
        let mut playback = Playback::held(url);
        playback.frame = Some(Handle::from_rgba(64, 36, vec![0; 64 * 36 * 4]));
        playback.duration = Some(90.0);
        playback.playing = playing;
        videos_having(Some(playback), &[])
    }

    #[test]
    fn a_video_has_the_same_room_before_while_and_after_it_plays() {
        let url = "https://example.com/clip.mp4";
        let plain = measured_height(&note("watch this"));
        // Not said, wide, upright and small: the room kept is the room
        // taken, and the room the estimate counts.
        for size in [None, Some((1920, 1080)), Some((1080, 1920)), Some((320, 240))] {
            let mut with_video = note(&format!("watch this\n{url}"));
            with_video.content.videos[0].size = size;
            let height =
                |videos: &Videos| measured_height_playing(&with_video, &no_images(), &no_previews(), videos, SIZE, WIDTH);

            let unplayed = height(&Videos::default());
            let room = video_height(size, WIDTH) + f32::from(NOTE_SPACING);
            assert!((unplayed - plain - room).abs() < 0.01, "room is kept for a video of {size:?}: {unplayed}");
            let estimated = |note: &Note| estimated_note_height(note, RowSizes::new(SIZE), WIDTH, false);
            assert!((estimated(&with_video) - estimated(&note("watch this")) - room).abs() < 0.01);

            assert_eq!(height(&videos_with(url, true)), unplayed, "playing");
            assert_eq!(height(&videos_with(url, false)), unplayed, "held");
            let mut with_slider = videos_with(url, true);
            with_slider.sound_over(true);
            assert_eq!(height(&with_slider), unplayed, "with the slider of its sound showing");
            assert_eq!(height(&videos_with("https://example.com/another.mp4", true)), unplayed, "another one playing");
            // On its way, with nothing to show yet; and failed, with a
            // lot to say about why.
            let mut loading = Playback::held(url);
            loading.playing = true;
            assert_eq!(height(&videos_having(Some(loading), &[])), unplayed, "loading");
            let mut failed = Playback::held(url);
            failed.error = Some("no decoder for this, and a long account of which one. ".repeat(20));
            assert_eq!(height(&videos_having(Some(failed), &[])), unplayed, "failed");
            // On its way for too long, with the offer to fetch it whole.
            assert_eq!(height(&videos_having(Some(Playback::held_stalled(url)), &[])), unplayed, "stalled");
        }
    }

    #[test]
    fn a_video_that_will_not_start_offers_to_be_fetched_whole() {
        let url = "https://example.com/clip.mp4";
        // Low and wide: the whole row is within reach, and it is the
        // least room the offer has to fit in.
        let mut with_video = note(&format!("watch this\n{url}"));
        with_video.content.videos[0].size = Some((640, 100));
        let down = |videos: &Videos| clicked_down_with(&with_video, &no_previews(), videos, WIDTH / 2.0);

        // On its way: a click anywhere on it holds it, as on one that
        // plays.
        let mut loading = Playback::held(url);
        loading.playing = true;
        assert_eq!(down(&videos_having(Some(loading), &[])), ["thread", "play", "thread", ""]);
        // For too long: in the middle of it is the button, which asks for
        // all of it and does not hold it too. Around it, as before.
        let stalled = videos_having(Some(Playback::held_stalled(url)), &[]);
        assert_eq!(down(&stalled), ["thread", "play", "whole", "play", "thread", ""]);
        // The offer is all within the room the video has: the row is as
        // tall as it was.
        let height = |videos: &Videos| measured_height_playing(&with_video, &no_images(), &no_previews(), videos, SIZE, WIDTH);
        assert_eq!(height(&stalled), height(&Videos::default()));
    }

    #[test]
    fn sound_has_a_bar_and_no_more_before_while_and_after_it_plays() {
        let url = "https://example.com/song.mp3";
        let plain = measured_height(&note("listen"));
        let with_sound = note(&format!("listen\n{url}"));
        assert!(with_sound.content.videos[0].sound);
        let height = |videos: &Videos| measured_height_playing(&with_sound, &no_images(), &no_previews(), videos, SIZE, WIDTH);

        // The room kept is the room taken, and the room the estimate
        // counts: far less than a video's.
        let unplayed = height(&Videos::default());
        let room = sound_height() + f32::from(NOTE_SPACING);
        assert!((unplayed - plain - room).abs() < 0.01, "room is kept for sound: {unplayed}");
        let estimated = |note: &Note| estimated_note_height(note, RowSizes::new(SIZE), WIDTH, false);
        assert!((estimated(&with_sound) - estimated(&note("listen")) - room).abs() < 0.01);
        assert!(room < video_height(None, WIDTH) / 4.0);

        // What it has of it once it was played: how long it is, and no
        // picture.
        let played = |playing: bool| {
            let mut playback = Playback::held(url);
            playback.position = 12.0;
            playback.duration = Some(90.0);
            playback.playing = playing;
            videos_having(Some(playback), &[])
        };
        assert_eq!(height(&played(true)), unplayed, "playing");
        assert_eq!(height(&played(false)), unplayed, "held");
        let mut with_slider = played(true);
        with_slider.sound_over(true);
        assert_eq!(height(&with_slider), unplayed, "with the slider of its sound showing");
        // On its way; and failed, with a lot to say about why, which is
        // said on the bar and has one line there.
        let mut loading = Playback::held(url);
        loading.playing = true;
        assert_eq!(height(&videos_having(Some(loading), &[])), unplayed, "loading");
        let mut failed = Playback::held(url);
        failed.error = Some("no decoder for this, and a long account of which one. ".repeat(20));
        assert_eq!(height(&videos_having(Some(failed), &[])), unplayed, "failed");

        // A click on the bar, where nothing of it is, plays it.
        let pressed = clicked(&with_sound, &no_previews(), false, false, Point::new(WIDTH / 2.0, unplayed - 60.0));
        assert!(matches!(&pressed[..], [Message::SoundPress(pressed)] if pressed == url), "{pressed:?}");
    }

    /// What comes of clicks down the row of `note`, `x` across, with
    /// `videos` and `previews` as the model has them.
    fn clicked_down_with(note: &Note, previews: &PreviewStore, videos: &Videos, x: f32) -> Vec<String> {
        clicked_down_among(note, previews, videos, &Expanded::default(), x)
    }

    /// As [`clicked_down_with`], in a list that shows what `expanded`
    /// says in full.
    fn clicked_down_among(note: &Note, previews: &PreviewStore, videos: &Videos, expanded: &Expanded, x: f32) -> Vec<String> {
        let (profiles, images, engagement, seen_on) = (HashMap::new(), no_images(), HashMap::new(), HashMap::new());
        let context = RowContext {
            profiles: &profiles,
            images: &images,
            previews,
            videos,
            engagement: &engagement,
            seen_on: &seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: None,
            share_menu: None,
            who: None,
            via: None,
            seen: None,
            reacting: Reacting::NONE,
            expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking: Bookmarking::Unavailable,
            menu_open: false,
            sizes: RowSizes::new(SIZE),
        };
        clicked_down(x, |point| clicked_in(note, &context, point))
    }

    #[test]
    fn a_video_event_is_a_row_with_its_title_over_the_video_which_plays_there() {
        // As Shosho writes a clip: a title, nothing said, and where the
        // video is with the picture that stands for it (NIP-71).
        let url = "https://example.com/clip.mp4?time=13921s&duration=21s";
        let tags = [
            Tag::identifier("mxij0oc4leqm"),
            Tag::custom("title", ["Finished piece looks amazing"]),
            Tag::custom("imeta", [format!("url {url}"), "image https://example.com/thumbnail.jpg".to_string()]),
        ];
        let event = EventBuilder::new(Kind::Custom(34235), "").tags(tags).finalize(&Keys::generate()).unwrap();
        let clip = Note::from(event);
        assert_eq!(clip.content.videos.len(), 1);

        // As tall as it is said it will be, near enough, at every size.
        for (size, width) in [(10, 394.0), (13, 394.0), (24, 394.0), (13, 614.0), (24, 614.0)] {
            let estimated = estimated_note_height(&clip, RowSizes::new(size), width, false);
            let measured = measured_height_with(&clip, &no_images(), size, width);
            assert!(
                (estimated - measured).abs() <= measured * 0.3,
                "estimated {estimated}, measured {measured} at {size}, {width}"
            );
        }
        // Taller than what a note that says only the title is: the video
        // has its room.
        assert!(measured_height(&clip) > measured_height(&note("Finished piece looks amazing")) + 100.0);

        // A press on the video plays it, and anywhere else on the row
        // opens it, as with a note that links to one.
        let told = clicked_down_with(&clip, &no_previews(), &Videos::default(), WIDTH / 2.0);
        assert!(told.iter().any(|told| told == "play"), "{told:?}");
        assert_eq!(told.first().map(String::as_str), Some("thread"));
    }

    #[test]
    fn a_click_on_a_video_plays_it_and_its_bar_does_what_it_says() {
        let url = "https://example.com/clip.mp4";
        let mut with_video = note(&format!("watch this\n{url}"));
        // Low and wide, so that the whole row is within reach.
        with_video.content.videos[0].size = Some((640, 100));
        let down = |videos: &Videos, x: f32| clicked_down_with(&with_video, &no_previews(), videos, x);
        let (left, middle, right) = (16.0, WIDTH / 2.0, WIDTH - 16.0);

        // Not played yet: the picture and the bar play it, wherever they
        // are clicked, but for the end of the bar, which opens the link.
        // The rest of the row opens the thread, as ever.
        let unplayed = Videos::default();
        let beside_the_actions = ["thread", "profile", "thread", "play", "thread", "reply", "thread", ""];
        assert_eq!(down(&unplayed, middle), ["thread", "play", "thread", ""]);
        assert_eq!(down(&unplayed, left), beside_the_actions);
        assert_eq!(down(&unplayed, right), ["thread", "play", "page", "thread", ""]);

        // Playing: the picture and the button hold it, the middle of the
        // bar is where it is dragged, and beside the way out is its sound.
        let playing = videos_with(url, true);
        assert_eq!(down(&playing, left), beside_the_actions);
        assert_eq!(down(&playing, middle), ["thread", "play", "seeking+seek", "play", "thread", ""]);
        // Its sound: the pointer coming over the button is told, for the
        // slider to show, and a press turns the sound off.
        let (at_speed, at_sound) = (right - 48.0, right - 92.0);
        assert_eq!(down(&playing, at_sound), ["thread", "play", "over+over+mute", "thread", ""]);
        // With the slider showing, left of the button, that is where
        // it is dragged. A press over or under it, in the room the two
        // have, is neither the slider's nor the video's: nothing plays
        // or stops for it. The bar is as it was beside them.
        let mut open = videos_with(url, true);
        open.sound_over(true);
        let on_the_slider = down(&open, at_sound - 60.0);
        assert_eq!(on_the_slider, ["thread", "play", "over+over+volume+set", "over+over+over", "thread", ""]);
        assert_eq!(down(&open, at_sound), ["thread", "play", "over+over+mute", "thread", ""]);
        assert_eq!(down(&open, middle), down(&playing, middle));

        // After the button that holds it: a few seconds back, and a
        // few on. Neither is the video's to play or hold.
        let (at_back, at_on) = (left + 40.0, left + 80.0);
        for (x, does) in [(at_back, "back"), (at_on, "on")] {
            let came = down(&playing, x);
            assert_eq!(came.iter().filter(|came| *came == does).count(), 1, "{x}: {came:?}");
            // Over it is the picture, which holds the video; the button
            // itself does only what it says.
            assert_eq!(came.iter().filter(|came| *came == "play").count(), 1, "{x}: {came:?}");
            // One that was not played has neither: there the bar plays it.
            let came = down(&unplayed, x);
            assert!(came.iter().all(|came| came != does) && came.iter().any(|came| came == "play"), "{x}: {came:?}");
        }

        // How fast it plays, between its sound and the way out, opens the
        // menu of speeds.
        assert_eq!(down(&playing, at_speed), ["thread", "play", "speeds", "play", "thread", ""]);
        let mut choosing = videos_with(url, true);
        choosing.toggle_speed_menu();
        // With it open, a speed is there to choose; and a click beside
        // the menu puts it away, and neither plays nor holds the video,
        // nor opens the thread. What is the bar's own still does its own.
        let over_the_menu = down(&choosing, at_speed);
        assert!(over_the_menu.iter().any(|came| came == "speed"), "{over_the_menu:?}");
        assert_eq!(down(&choosing, middle), ["close", "seeking+close+seek", "close"]);
        for x in [left, middle, at_sound, at_speed, right] {
            let came = down(&choosing, x);
            assert!(came.iter().all(|came| came != "play" && !came.contains("thread")), "{x}: {came:?}");
        }
        assert_eq!(down(&playing, right), ["thread", "play", "page", "thread", ""]);

        // Another video playing leaves this one as it was.
        assert_eq!(down(&videos_with("https://example.com/another.mp4", true), middle), ["thread", "play", "thread", ""]);
    }

    #[test]
    fn a_youtube_video_has_a_videos_room_whatever_is_known_of_it() {
        let link = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";
        let linking = note(&format!("worth an evening\n{link}"));
        let height = |images: &ImageStore, previews: &PreviewStore, videos: &Videos| {
            measured_height_playing(&linking, images, previews, videos, SIZE, WIDTH)
        };
        let room = video_height(None, WIDTH) + f32::from(NOTE_SPACING);
        let unknown = height(&no_images(), &no_previews(), &Videos::default());
        assert!((unknown - measured_height(&note("worth an evening")) - room).abs() < 0.01, "{unknown}");

        // Its title come, or not to be had; its picture here, the large
        // one or, that one not to be had, the small.
        let titled = previews_knowing(link, Some(page(None, None)));
        assert_eq!(height(&no_images(), &titled, &Videos::default()), unknown);
        assert_eq!(height(&no_images(), &previews_knowing(link, None), &Videos::default()), unknown);
        let (large, small) = (&linking.content.videos[0].posters[0], &linking.content.videos[0].posters[1]);
        assert_eq!(height(&images_with(large, (1280, 720)), &titled, &Videos::default()), unknown);
        let mut only_small = images_with(small, (320, 180));
        let gone = ImageRequest { url: large.clone(), shape: ImageShape::Original };
        only_small.begin(&gone);
        only_small.finish(gone, Err(Unfetched::for_good("404")));
        assert_eq!(height(&only_small, &titled, &Videos::default()), unknown);

        // On its way, while what there is to play of it is looked for;
        // and not found.
        let mut videos = Videos::default();
        assert!(videos.press(link).is_some());
        assert_eq!(height(&no_images(), &titled, &videos), unknown, "on its way");
        videos.found(link, Err("yt-dlp says: sign in to confirm you are not a bot. ".repeat(10)), None);
        assert_eq!(height(&no_images(), &titled, &videos), unknown, "not found");

        // A click on it plays it, as any video. (The row is taller than
        // the clicks go down.)
        let clicked = clicked_down_with(&linking, &titled, &Videos::default(), WIDTH / 2.0);
        assert_eq!(clicked.get(..2), Some(&["thread".to_string(), "play".to_string()][..]), "{clicked:?}");
    }

    #[test]
    fn a_link_that_turned_out_to_be_a_video_offers_to_play_it_and_then_has_a_videos_room() {
        let url = "https://example.com/a/page";
        let linking = note(&format!("worth watching\n{url}"));
        let mut found = no_previews();
        assert!(found.begin(&url.to_string()));
        found.finish(url.to_string(), Ok(Linked::Video));
        let height = |previews: &PreviewStore, videos: &Videos| {
            measured_height_playing(&linking, &no_images(), previews, videos, SIZE, WIDTH)
        };

        // The offer is the card a page would have had, and a click on it
        // plays the video.
        let waiting = height(&no_previews(), &Videos::default());
        assert_eq!(height(&found, &Videos::default()), waiting);
        assert_eq!(clicked_down_with(&linking, &found, &Videos::default(), WIDTH / 2.0), ["thread", "play", "thread", ""]);

        // Played once, it has the room of a video in place of the card,
        // whether or not it is still the one that plays.
        let played = videos_having(None, &[url]);
        let grown = video_height(None, WIDTH) - link_preview_height(RowSizes::new(SIZE));
        assert!((height(&found, &played) - waiting - grown).abs() < 0.01);
        // Another link is no video for that.
        let other = videos_having(None, &["https://example.com/another"]);
        assert_eq!(height(&found, &other), waiting);
    }

    #[test]
    fn a_link_to_a_post_on_x_is_a_card_that_gives_way_to_all_of_the_post_when_it_is_pressed() {
        let url = "https://x.com/somebody/status/20";
        let linking = note(&format!("look at this\n{url}"));
        let post = crate::x_post::read(
            br#"{"__typename": "Tweet", "created_at": "2021-11-15T19:00:00.000Z",
                "text": "First line of the post.\n\nAnd another, further down, which says a little more than the card has room for.",
                "user": {"name": "Somebody", "screen_name": "somebody"},
                "quoted_tweet": {"text": "What it quotes", "user": {"name": "Other", "screen_name": "other"}}}"#,
        )
        .expect("a post");
        let mut found = no_previews();
        assert!(found.begin(&url.to_string()));
        found.finish(url.to_string(), Ok(Linked::Post(post)));
        let height = |previews: &PreviewStore, expanded: &Expanded| {
            measured_height_among(&linking, &no_images(), previews, &Videos::default(), expanded, SIZE, WIDTH)
        };

        // The card is the one a page would have had: the row is as tall
        // when X has answered as while it is asked. A click on it asks
        // for all of the post.
        let (nothing, mut all) = (Expanded::default(), Expanded::default());
        let waiting = height(&no_previews(), &nothing);
        assert_eq!(height(&found, &nothing), waiting);
        assert_eq!(clicked_down_with(&linking, &found, &Videos::default(), WIDTH / 2.0), ["thread", "post", "thread", ""]);

        // Asked for, all of the post is there, and the post it quotes:
        // taller than the card by more than the lines it says. Under it
        // are the way to it in the browser, and the way back.
        all.toggle_post(linking.id, 0);
        assert!(all.has_post(&linking.id, 0));
        let grown = height(&found, &all) - waiting;
        assert!(grown > 4.0 * super::line_height(SIZE), "{grown}");
        let pressed = |x: f32| clicked_down_among(&linking, &found, &Videos::default(), &all, x);
        assert!(pressed(40.0).contains(&"page".to_string()), "{:?}", pressed(40.0));
        assert!(pressed(WIDTH - 40.0).contains(&"post".to_string()), "{:?}", pressed(WIDTH - 40.0));
        assert!(!pressed(WIDTH / 2.0).contains(&"post".to_string()), "{:?}", pressed(WIDTH / 2.0));
        // In another list it is the card again.
        all.toggle_post(linking.id, 0);
        assert_eq!(height(&found, &all), waiting);
    }

    #[test]
    fn a_link_to_an_item_on_stacker_news_is_a_card_that_gives_way_to_all_of_the_item_when_it_is_pressed() {
        let url = "https://stacker.news/items/1632567";
        let linking = note(&format!("look at this\n{url}"));
        let item = crate::stacker_news::read(
            br#"{"data": {"item": {
                "createdAt": "2021-11-15T19:00:00.000Z", "title": "A plan for something",
                "url": "https://www.example.com/news/a-plan", "text": "What whoever posted it **adds** to it.",
                "subNames": ["news"], "sats": 703, "boost": 1000, "bounty": 5000, "ncomments": 8,
                "poll": {"options": [{"option": "For", "count": 3}, {"option": "Against", "count": 0}]},
                "user": {"name": "somebody", "photoId": 1},
                "comments": {"comments": [
                    {"text": "the first of them", "sats": 199, "ncomments": 4, "user": {"name": "first"}},
                    {"text": "and another", "sats": 0, "ncomments": 0, "user": {"name": "second"}}
                ]}
            }}}"#,
        )
        .expect("an item");
        let mut found = no_previews();
        assert!(found.begin(&url.to_string()));
        found.finish(url.to_string(), Ok(Linked::Item(Box::new(item))));
        let height = |previews: &PreviewStore, expanded: &Expanded| {
            measured_height_among(&linking, &no_images(), previews, &Videos::default(), expanded, SIZE, WIDTH)
        };

        // The card is as tall as the one a page has: the row is as
        // tall when Stacker News has answered as while it is asked. A
        // click on it asks for all of the item, wherever on it: on what
        // was put into it, at its left end, too.
        let (nothing, mut all) = (Expanded::default(), Expanded::default());
        let waiting = height(&no_previews(), &nothing);
        assert_eq!(height(&found, &nothing), waiting);
        assert_eq!(clicked_down_with(&linking, &found, &Videos::default(), WIDTH / 2.0), ["thread", "post", "thread", ""]);
        let at_its_left = clicked_down_with(&linking, &found, &Videos::default(), 30.0);
        assert!(at_its_left.contains(&"post".to_string()), "{at_its_left:?}");

        // Asked for, all of the item is there: taller than the card by
        // more than the lines it says. What it links to opens that,
        // and not Stacker News; under it all are the way to the item
        // in the browser, and the way back.
        all.toggle_post(linking.id, 0);
        let grown = height(&found, &all) - waiting;
        assert!(grown > 8.0 * super::line_height(SIZE), "{grown}");
        let led = |x: f32| -> Vec<String> {
            let (profiles, images, engagement, seen_on) = (HashMap::new(), no_images(), HashMap::new(), HashMap::new());
            let videos = Videos::default();
            let context = RowContext {
                profiles: &profiles,
                images: &images,
                previews: &found,
                videos: &videos,
                engagement: &engagement,
                seen_on: &seen_on,
                now: 0,
                accent: Color::WHITE,
                can_publish: true,
                repost_menu: None,
                share_menu: None,
                who: None,
                via: None,
                seen: None,
                reacting: Reacting::NONE,
                expanded: &all,
                marked: None,
                share_copied: None,
                site_opening: None,
                picture_copied: None,
                bookmarking: Bookmarking::Unavailable,
                menu_open: false,
                sizes: RowSizes::new(SIZE),
            };
            let pages = (0..600).step_by(4).flat_map(|y| clicked_in_tall(&linking, &context, Point::new(x, y as f32)));
            let mut led: Vec<String> = pages
                .filter_map(|message| match message {
                    Message::OpenUrl(url) => Some(url),
                    Message::TogglePostCard(..) => Some("fold".to_string()),
                    _ => None,
                })
                .collect();
            led.dedup();
            led
        };
        // (Down the row: the link in the note's own text, what the
        // item links to, and the way to the item at the foot.)
        assert_eq!(led(40.0), [url, "https://www.example.com/news/a-plan", url]);
        assert_eq!(led(WIDTH - 40.0), ["fold"]);
        assert!(led(WIDTH / 2.0).is_empty(), "{:?}", led(WIDTH / 2.0));
        // In another list it is the card again.
        all.toggle_post(linking.id, 0);
        assert_eq!(height(&found, &all), waiting);
    }

    /// What comes of pressing `button` at each of a column of points `x`
    /// across the row of `note`, top to bottom, with `who` on show.
    fn pressed_down(note: &Note, who: Option<&WhoMenu>, button: mouse::Button, x: f32) -> Vec<Message> {
        pressed_down_showing(note, who, None, button, x)
    }

    /// As [`pressed_down`], with what a client says of itself, `via`, on
    /// show.
    fn pressed_down_showing(
        note: &Note,
        who: Option<&WhoMenu>,
        via: Option<&ViaMenu>,
        button: mouse::Button,
        x: f32,
    ) -> Vec<Message> {
        pressed_down_seen(note, who, via, (&[], false), button, x)
    }

    /// As [`pressed_down_showing`], in a row whose note was seen on the
    /// relays `seen` has, which are on show under the count of them if
    /// it says so.
    fn pressed_down_seen(
        note: &Note,
        who: Option<&WhoMenu>,
        via: Option<&ViaMenu>,
        seen: (&[RelayUrl], bool),
        button: mouse::Button,
        x: f32,
    ) -> Vec<Message> {
        let (profiles, images, previews) = (HashMap::new(), no_images(), no_previews());
        let (engagement, seen_on) = (HashMap::new(), HashMap::from([(note.id, seen.0.to_vec())]));
        let (videos, expanded) = (Videos::default(), Expanded::default());
        let context = RowContext {
            profiles: &profiles,
            images: &images,
            previews: &previews,
            videos: &videos,
            engagement: &engagement,
            seen_on: &seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: None,
            share_menu: None,
            who,
            via,
            seen: seen.1.then_some(note.id),
            reacting: Reacting::NONE,
            expanded: &expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking: Bookmarking::Unavailable,
            menu_open: false,
            sizes: RowSizes::new(SIZE),
        };
        let mut renderer = crate::views::components::testing::renderer();
        let row = opening_thread(note_row(note, &context), note.id, &context);
        let mut interface = UserInterface::build(row, Size::new(WIDTH, 300.0), Cache::new(), &mut renderer);
        let mut messages = Vec::new();
        for y in (0..300).step_by(4) {
            let point = Point::new(x, y as f32);
            for event in [
                mouse::Event::CursorMoved { position: point },
                mouse::Event::ButtonPressed(button),
                mouse::Event::ButtonReleased(button),
            ] {
                let _ = interface.update(
                    &[Event::Mouse(event)],
                    mouse::Cursor::Available(point),
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
            }
        }
        messages
    }

    #[test]
    fn what_somebody_says_about_themselves_names_people_and_leads_to_them() {
        use nostr_sdk::prelude::ToBech32;
        let (person, sponsor) = (Keys::generate().public_key(), Keys::generate().public_key());
        let about = Note::about(&format!("nostr:{} pays for this", sponsor.to_bech32().unwrap()), &[], person);
        let (profiles, images, previews) = (HashMap::new(), no_images(), no_previews());
        let (engagement, seen_on) = (HashMap::new(), HashMap::new());
        let (videos, expanded) = (Videos::default(), Expanded::default());
        let context = RowContext {
            profiles: &profiles,
            images: &images,
            previews: &previews,
            videos: &videos,
            engagement: &engagement,
            seen_on: &seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: None,
            share_menu: None,
            who: None,
            via: None,
            seen: None,
            reacting: Reacting::NONE,
            expanded: &expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking: Bookmarking::Unavailable,
            menu_open: false,
            sizes: RowSizes::new(SIZE),
        };
        let mut renderer = crate::views::components::testing::renderer();
        let mut interface =
            UserInterface::build(note_said(&about, &context), Size::new(WIDTH, 300.0), Cache::new(), &mut renderer);
        // Pressed all over: what it names leads to them, and there is
        // nothing of a row around it to press, neither who says it nor
        // a line of actions.
        let mut messages = Vec::new();
        for (x, y) in (0..300).step_by(6).flat_map(|y| (0..WIDTH as usize).step_by(12).map(move |x| (x, y))) {
            let point = Point::new(x as f32, y as f32);
            for event in [
                mouse::Event::CursorMoved { position: point },
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                let _ = interface.update(
                    &[Event::Mouse(event)],
                    mouse::Cursor::Available(point),
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
            }
        }
        assert!(!messages.is_empty());
        assert!(
            messages.iter().all(|message| matches!(message, Message::OpenProfile(opened) if *opened == sponsor)),
            "{messages:?}"
        );
    }

    #[test]
    fn a_right_click_on_a_count_asks_who_they_were_and_they_are_listed_under_it() {
        let said = note("worth a look");
        // The actions stand in a line, each in as much room as the next:
        // answering, reposting, reacting, zapping.
        let across = |place: f32| place * NOTE_ACTION_WIDTH + 12.0;
        let asked = |place: f32| -> Vec<Left> {
            let mut asked: Vec<Left> = pressed_down(&said, None, mouse::Button::Right, across(place))
                .into_iter()
                .map(|message| match message {
                    Message::ShowWho(note, what) if note == said.id => what,
                    other => panic!("nothing a right click here asks for: {other:?}"),
                })
                .collect();
            asked.dedup();
            asked
        };
        assert_eq!(asked(0.0), [], "who answered is what the thread shows");
        assert_eq!(asked(1.0), [Left::Reposts]);
        assert_eq!(asked(2.0), [Left::Reactions]);
        assert_eq!(asked(3.0), [Left::Zaps]);

        // Listed under the count: a press on one of them opens who they
        // are, one on whoever does not say opens nothing, and one
        // anywhere else puts the list away.
        let someone = Keys::generate().public_key();
        let people = vec![Doer { who: Some(someone), did: Did::Zapped(21) }, Doer { who: None, did: Did::Zapped(5) }];
        let listed = WhoMenu { note: said.id, what: Left::Zaps, people: Some(people) };
        let came = pressed_down(&said, Some(&listed), mouse::Button::Left, across(3.0) + 40.0);
        let opened: Vec<_> = came
            .iter()
            .filter_map(|message| match message {
                Message::OpenProfile(who) => Some(who),
                _ => None,
            })
            .collect();
        assert!(!opened.is_empty() && opened.iter().all(|who| **who == someone), "{came:?}");
        assert!(came.iter().any(|message| matches!(message, Message::CloseWho)), "{came:?}");

        // Until they have been read, and when there are none, it says so
        // and has nobody to press.
        for people in [None, Some(Vec::new())] {
            let empty = WhoMenu { note: said.id, what: Left::Zaps, people };
            let came = pressed_down(&said, Some(&empty), mouse::Button::Left, across(3.0) + 40.0);
            assert!(!came.iter().any(|message| matches!(message, Message::OpenProfile(_))), "{came:?}");
        }
    }

    #[test]
    fn a_press_on_the_count_of_relays_lists_them_and_one_on_a_relay_opens_it() {
        let said = note("worth a look");
        let relay = |name: &str| RelayUrl::parse(&format!("wss://{name}.example.com")).unwrap();
        let relays = [relay("r1"), relay("r2"), relay("r3")];
        let pressed = |open: bool, x: f32| pressed_down_seen(&said, None, None, (&relays, open), mouse::Button::Left, x);
        // The count is at the right end of the line of actions, at the
        // left of the room kept for it.
        let count = WIDTH - seen_on_width(RowSizes::new(SIZE)) + 14.0;

        // Put away: a press on the count asks for the list, and nothing
        // else there does. Pointing at it lists nothing to press.
        let came = pressed(false, count);
        let asked = |message: &&Message| matches!(message, Message::ToggleSeenOn(note) if *note == said.id);
        assert!(came.iter().any(|message| asked(&message)), "{came:?}");
        assert!(!came.iter().any(|message| matches!(message, Message::OpenRelay(_))), "{came:?}");

        // On show, under the count and no further right than the row:
        // every relay is there to press, in the order they are in, and a
        // press on one asks for that relay. One anywhere else puts the
        // list away, and opens no thread.
        let came = pressed(true, WIDTH - SEEN_WIDTH / 2.0);
        let mut opened: Vec<&RelayUrl> = came
            .iter()
            .filter_map(|message| match message {
                Message::OpenRelay(relay) => Some(relay),
                _ => None,
            })
            .collect();
        opened.dedup();
        assert_eq!(opened, relays.iter().collect::<Vec<_>>(), "{came:?}");
        assert!(came.iter().any(|message| matches!(message, Message::CloseSeenOn)), "{came:?}");
        assert!(!came.iter().any(|message| matches!(message, Message::OpenThread(..))), "{came:?}");
        // And a press on the count again is what puts it away.
        let came = pressed(true, count);
        assert!(came.iter().any(|message| asked(&message)), "{came:?}");
    }

    #[test]
    fn the_repost_action_opens_a_menu_that_reposts_or_quotes() {
        let said = note("worth passing on");

        // With no menu open: the row leads to the thread, the author's name
        // to their profile, and the action opens the menu. Under the row
        // there is nothing.
        assert_eq!(clicked_down_the_repost_action(&said, false, false), ["thread", "profile", "thread", "menu", "thread", ""]);

        // With it open: under the action, reposting and then quoting. The
        // action puts the menu away, and so does a click anywhere off the
        // menu; one on the menu's own ground, around what it offers, does
        // nothing. On the row that is all a click does: the thread is not
        // opened. What leads somewhere of its own, as the author's name
        // does, still does.
        let open = clicked_down_the_repost_action(&said, true, false);
        let beside_closing: Vec<&str> =
            open.iter().map(String::as_str).filter(|came| !came.is_empty() && !came.ends_with("close")).collect();
        assert_eq!(beside_closing, ["menu", "repost", "quote"], "{open:?}");
        assert_eq!(open[..3], ["close", "profile+close", "close"], "{open:?}");
        assert_eq!(open.last().map(String::as_str), Some("close"), "under the menu, as beside it: {open:?}");

        // Reposted already: once is enough, and quoting is still there.
        let again = clicked_down_the_repost_action(&said, true, true);
        assert!(again.iter().all(|came| came != "repost"), "{again:?}");
        assert!(again.iter().any(|came| came == "quote"), "{again:?}");
    }

    #[test]
    fn the_bookmark_action_is_at_the_right_of_the_line_and_stays_there_when_the_relays_come() {
        let said = note("worth finding again");
        let (none, nowhere) = (Bookmarks::default(), HashMap::new());
        let known = Bookmarking::Known { bookmarks: &none, pending: None };
        // The action is in the cell before the room kept for the relays,
        // at the cell's left, as the actions at the other end are.
        let x = WIDTH - seen_on_width(RowSizes::new(SIZE)) - NOTE_ACTION_WIDTH + 14.0;
        let down = |bookmarking: Bookmarking<'_>, seen_on: &HashMap<EventId, Vec<RelayUrl>>| {
            clicked_down(x, |point| clicked_by(&said, &no_previews(), false, false, bookmarking, seen_on, point))
        };

        let relay = |name: &str| RelayUrl::parse(&format!("wss://{name}.example.com")).unwrap();
        let before = down(known, &nowhere);
        assert_eq!(before.iter().filter(|came| *came == "bookmark").count(), 1, "pressed, and nothing else: {before:?}");
        let everywhere = HashMap::from([(said.id, vec![relay("r1"), relay("r2")])]);
        assert_eq!(down(known, &everywhere), before, "it is where it was");

        // It can be pressed whatever is known: what a press does is not
        // the row's to say, and it is never the thread that opens.
        let changing = Bookmarking::Known { bookmarks: &none, pending: Some((said.id, true)) };
        for bookmarking in [Bookmarking::Unknown, Bookmarking::Unreadable("the signer said no"), changing] {
            assert_eq!(down(bookmarking, &nowhere), before);
        }
        // An account without its key keeps no bookmarks, and has no action.
        let without = down(Bookmarking::Unavailable, &nowhere);
        assert!(without.iter().all(|came| came != "bookmark"), "{without:?}");
    }

    #[test]
    fn the_share_action_is_beside_the_bookmark_and_offers_the_ways_to_share() {
        let said = note("worth passing around");
        let none = Bookmarks::default();
        let sizes = RowSizes::new(SIZE);
        // Left of the bookmark, which is left of the room kept for the
        // relays; and at the left of that room for an account that keeps
        // no bookmarks.
        let beside_bookmark = WIDTH - seen_on_width(sizes) - 2.0 * NOTE_ACTION_WIDTH + 14.0;
        let alone = WIDTH - seen_on_width(sizes) - NOTE_ACTION_WIDTH + 14.0;
        let down_offering = |bookmarking: Bookmarking<'_>, copied: Option<EventId>, offered: Option<ShareMenu>, x: f32| {
            let (profiles, images, previews, videos) = (HashMap::new(), no_images(), no_previews(), Videos::default());
            let (engagement, seen_on) = (HashMap::new(), HashMap::new());
            let expanded = Expanded::default();
            let context = RowContext {
                profiles: &profiles,
                images: &images,
                previews: &previews,
                videos: &videos,
                engagement: &engagement,
                seen_on: &seen_on,
                now: 0,
                accent: Color::WHITE,
                can_publish: true,
                repost_menu: None,
                share_menu: offered,
                who: None,
                via: None,
                seen: None,
                reacting: Reacting::NONE,
                expanded: &expanded,
                marked: None,
                share_copied: copied,
                site_opening: None,
                picture_copied: None,
                bookmarking,
                menu_open: false,
                sizes,
            };
            clicked_down(x, |point| clicked_in(&said, &context, point))
        };
        let down = |bookmarking: Bookmarking<'_>, copied: Option<EventId>, x: f32| down_offering(bookmarking, copied, None, x);

        let known = Bookmarking::Known { bookmarks: &none, pending: None };
        let pressed = down(known, None, beside_bookmark);
        assert_eq!(pressed.iter().filter(|came| *came == "share").count(), 1, "pressed, and nothing else: {pressed:?}");
        assert!(pressed.iter().all(|came| came != "bookmark"), "{pressed:?}");
        assert_eq!(down(Bookmarking::Unavailable, None, alone), pressed, "read-only accounts share too");

        // A press on it asks for the ways to share, and shares nothing
        // yet; a right click on it is nothing.
        let left = pressed_down(&said, None, mouse::Button::Left, alone);
        assert!(left.iter().any(|came| matches!(came, Message::ToggleShareMenu(id) if *id == said.id)));
        assert!(!left.iter().any(|came| matches!(came, Message::Share(..))));
        assert!(pressed_down(&said, None, mouse::Button::Right, alone).is_empty());

        // On offer, the ways are under it, each to be taken, in their
        // order, and a click beside them puts them away. With the
        // keyboard at one of them they are the same to the pointer.
        let ways = ["copy link", "copy address", "open"];
        for at in [None, Some(Sharing::CopyAddress)] {
            let offered = down_offering(known, None, Some(ShareMenu { note: said.id, at }), beside_bookmark + 10.0);
            let taken: Vec<&str> = offered.iter().map(String::as_str).filter(|came| ways.contains(came)).collect();
            assert_eq!(taken, ways, "{offered:?}");
            assert!(offered.iter().any(|came| came == "close"), "{offered:?}");
        }
        // Another note's are not this one's.
        let other = ShareMenu { note: EventId::from_byte_array([9; 32]), at: None };
        assert!(
            down_offering(known, None, Some(other), beside_bookmark + 10.0).iter().all(|came| !ways.contains(&came.as_str()))
        );

        // Having copied, it is where it was, and can be pressed again;
        // another note's having been copied changes nothing here.
        assert_eq!(down(known, Some(said.id), beside_bookmark), pressed);
        assert_eq!(down(known, Some(EventId::from_byte_array([9; 32])), beside_bookmark), pressed);
    }

    /// Where every part of the row of `note` is laid out, left to right:
    /// where it starts and how wide it is. Set in text of `size` in a list
    /// `width` wide, for an account that keeps bookmarks, the note having
    /// been made much of and seen on a dozen relays.
    fn parts_across(note: &Note, size: u16, width: f32) -> Vec<(f32, f32)> {
        fn gather(node: &layout::Node, origin: Vector, found: &mut Vec<(f32, f32)>) {
            let bounds = node.bounds() + origin;
            found.push((bounds.x, bounds.width));
            for child in node.children() {
                gather(child, Vector::new(bounds.x, bounds.y), found);
            }
        }
        let renderer = crate::views::components::testing::renderer();
        let (profiles, images, previews, videos) = (HashMap::new(), no_images(), no_previews(), Videos::default());
        let made = Engagement { replies: 1_200, reposts: 1_200, likes: 1_200, zap_sats: 1_200_000, ..Engagement::default() };
        let engagement = HashMap::from([(note.id, made)]);
        let relays = (0..12).map(|number| RelayUrl::parse(&format!("wss://r{number}.example.com")).unwrap()).collect();
        let seen_on = HashMap::from([(note.id, relays)]);
        let none = Bookmarks::default();
        let expanded = Expanded::default();
        let context = RowContext {
            profiles: &profiles,
            images: &images,
            previews: &previews,
            videos: &videos,
            engagement: &engagement,
            seen_on: &seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: None,
            share_menu: None,
            who: None,
            via: None,
            seen: None,
            reacting: Reacting::NONE,
            expanded: &expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking: Bookmarking::Known { bookmarks: &none, pending: None },
            menu_open: false,
            sizes: RowSizes::new(size),
        };
        let mut element = note_row(note, &context);
        let mut tree = Tree::new(element.as_widget());
        let limits = layout::Limits::new(Size::ZERO, Size::new(width, f32::INFINITY));
        let mut found = Vec::new();
        gather(&element.as_widget_mut().layout(&mut tree, &renderer, &limits), Vector::ZERO, &mut found);
        found
    }

    #[test]
    fn the_line_of_actions_has_room_for_all_of_them_at_every_size() {
        let said = note("worth a look");
        // At every size the settings offer, in a popup at its narrowest
        // and at its widest.
        for (size, width) in [(10, 394.0), (13, 394.0), (18, 394.0), (24, 394.0), (13, 614.0), (24, 614.0)] {
            let parts = parts_across(&said, size, width);
            let at = format!("at size {size}, {width} wide");
            // Nothing reaches past the row's right edge.
            assert!(parts.iter().all(|(x, across)| x + across <= width + 0.01), "{at}");
            // The room kept for the relays is at that edge, whole: nothing
            // before it has pushed it in.
            let room = seen_on_width(RowSizes::new(size));
            let kept = |(x, across): &(f32, f32)| (across - room).abs() < 0.01 && (x + across - width).abs() < 0.01;
            assert!(parts.iter().any(kept), "{at}, the relays' room of {room} is squeezed");
            // And the four actions at the left each have theirs.
            for place in 0..4 {
                let x = place as f32 * NOTE_ACTION_WIDTH;
                assert!(parts.iter().any(|part| *part == (x, NOTE_ACTION_WIDTH)), "{at}, action {place}");
            }
            // The two before the relays' room are in cells as wide as
            // those, one after the other up to that room, where the row
            // has room for that; and as wide as each other where not.
            let across = (NOTE_ACTION_WIDTH).min((width - 4.0 * NOTE_ACTION_WIDTH - room) / 2.0);
            for place in [2.0, 1.0] {
                let x = width - room - place * across;
                let cell = |(at, wide): &(f32, f32)| (at - x).abs() < 0.01 && (wide - across).abs() < 0.01;
                assert!(parts.iter().any(cell), "{at}, the cell {place} before the relays' room: {x}, {across}");
            }
            if width > 600.0 {
                assert_eq!(across, NOTE_ACTION_WIDTH, "{at}");
            }
        }
    }

    #[test]
    fn a_note_shows_as_bookmarked_as_the_change_on_its_way_will_leave_it() {
        let (kept, other) = (EventId::from_byte_array([1; 32]), EventId::from_byte_array([2; 32]));
        let bookmarks = Bookmarks::new(None, vec![vec!["e".to_string(), kept.to_hex()]]);
        let known = |pending| Bookmarking::Known { bookmarks: &bookmarks, pending };

        assert_eq!(known(None).shows(&kept), Some(true));
        assert_eq!(known(None).shows(&other), Some(false));
        // Being taken off, being put on, and a change to another note.
        assert_eq!(known(Some((kept, false))).shows(&kept), Some(false));
        assert_eq!(known(Some((other, true))).shows(&other), Some(true));
        assert_eq!(known(Some((other, true))).shows(&kept), Some(true));

        assert_eq!(Bookmarking::Unknown.shows(&kept), Some(false));
        assert_eq!(Bookmarking::Unreadable("why").shows(&kept), Some(false));
        assert_eq!(Bookmarking::Unavailable.shows(&kept), None);
    }

    /// A note saying `text` and quoting `quoted`, which is at hand or not.
    fn quoting(text: &str, quoted: &Note, at_hand: bool) -> Note {
        let mut note = note(&format!("{text}\nnostr:{}", quoted.id.to_bech32().unwrap()));
        if at_hand {
            note.quoted = vec![quoted.clone()];
        }
        note
    }

    /// A note to quote: not the one `note` makes, which quotes it.
    fn quotable(text: &str) -> Note {
        Note { id: EventId::from_byte_array([8; 32]), ..note(text) }
    }

    #[test]
    fn a_quoted_note_stands_where_it_was_named_between_what_is_said_before_it_and_after() {
        let quoted = quotable("what was said before");
        let address = quoted.id.to_bech32().unwrap();
        let with = |text: &str| Note { quoted: vec![quoted.clone()], ..note(text) };
        // Named at the end, and named between two lines.
        let last = with(&format!("before\nafter\nnostr:{address}"));
        let between = with(&format!("before\nnostr:{address}\nafter"));
        assert!(matches!(last.content.segments.as_slice(), [content::Segment::Text(_), content::Segment::Quote(0)]));
        assert!(matches!(
            between.content.segments.as_slice(),
            [content::Segment::Text(before), content::Segment::Quote(0), content::Segment::Text(after)]
                if before == "before" && after == "after"
        ));

        // The same lines and the same card, with the room there is
        // between the parts of a note once more: and that is what the
        // row was taken to be.
        let spacing = f32::from(NOTE_SPACING);
        assert!((measured_height(&between) - measured_height(&last) - spacing).abs() < 0.01);
        let taken = |note: &Note| estimated_note_height(note, RowSizes::new(SIZE), WIDTH, false);
        assert!((taken(&between) - taken(&last) - spacing).abs() < 0.01);

        // A click on the card opens the quoted note, and one on what is
        // said after it the note itself.
        let opened = |y: f32| match &clicked(&between, &no_previews(), false, false, Point::new(WIDTH / 2.0, y))[..] {
            [Message::OpenThread(id, _)] => Some(*id),
            _ => None,
        };
        let card = measured_height(&last) - measured_height(&with("before\nafter"));
        let top = measured_height(&with("before")) - super::action_height(RowSizes::new(SIZE));
        assert_eq!(opened(top + card / 2.0), Some(quoted.id));
    }

    #[test]
    fn a_quoted_note_shows_as_a_card_when_it_is_at_hand_and_as_a_link_when_not() {
        let said = "what was said before, at some length, so that it is worth quoting at all";
        let quoted = quotable(said);
        let plain = measured_height(&note("look at this"));
        let line = text_height("note1…", SIZE, WIDTH);

        // Not at hand: one more line, and what is under it.
        let linked = measured_height(&quoting("look at this", &quoted, false));
        assert!((linked - plain - line - f32::from(NOTE_SPACING)).abs() < 0.01, "{linked} against {plain}");

        // At hand: the card, with who wrote the note above what it says.
        let shown = measured_height(&quoting("look at this", &quoted, true));
        assert!(shown > linked + 40.0, "{shown} against {linked}");

        // What the quoted note quotes in turn is a link in the card, one
        // more line there, when it is not at hand; and a card in the card
        // when it is.
        let first = quotable("the first of them");
        let deeper = |at_hand: bool| Note { id: EventId::from_byte_array([6; 32]), ..quoting(said, &first, at_hand) };
        let nested_link = measured_height(&quoting("look at this", &deeper(false), true));
        assert!((nested_link - shown - line - f32::from(NOTE_SPACING)).abs() < 0.01, "{nested_link} against {shown}");
        let nested_card = measured_height(&quoting("look at this", &deeper(true), true));
        assert!(nested_card > nested_link + 40.0, "{nested_card} against {nested_link}");
    }

    #[test]
    fn a_click_on_a_quoted_note_opens_its_thread_and_not_the_one_of_the_note_quoting_it() {
        let quoted = quotable("what was said before");
        let down_the_middle = |note: &Note, menu_open: bool| -> Vec<Vec<EventId>> {
            let previews = no_previews();
            let mut opened: Vec<Vec<EventId>> = Vec::new();
            for y in (0..300).step_by(4) {
                let threads: Vec<EventId> = clicked(note, &previews, menu_open, false, Point::new(WIDTH / 2.0, y as f32))
                    .into_iter()
                    .filter_map(|message| match message {
                        Message::OpenThread(id, _) => Some(id),
                        _ => None,
                    })
                    .collect();
                if opened.last() != Some(&threads) {
                    opened.push(threads);
                }
            }
            opened
        };

        // Down the middle of the row: the note, the card, the note again
        // (its line of actions), and nothing under the row.
        let shown = quoting("look at this", &quoted, true);
        assert_eq!(down_the_middle(&shown, false), [vec![shown.id], vec![quoted.id], vec![shown.id], vec![]]);
        // With a menu open over the list the card leads nowhere, as the
        // row doesn't.
        assert_eq!(down_the_middle(&shown, true), [vec![]]);

        // A card in the card leads to its own note, and the card around it
        // to its own still, above it and under it.
        let inner = Note { id: EventId::from_byte_array([6; 32]), ..quotable("where it started") };
        let outer = Note { quoted: vec![inner.clone()], ..quoting("what was said before", &inner, false) };
        let outer = Note { id: quoted.id, ..outer };
        let nested = quoting("look at this", &outer, true);
        assert_eq!(
            down_the_middle(&nested, false),
            [vec![nested.id], vec![outer.id], vec![inner.id], vec![outer.id], vec![nested.id], vec![]]
        );

        // Not at hand: the link, at the left, leads to the quoted note, to
        // be looked for again; beside it the row is the row.
        let linked = quoting("look at this", &quoted, false);
        assert_eq!(down_the_middle(&linked, false), [vec![linked.id], vec![]]);
        let on_the_link: Vec<Vec<Message>> =
            (60..90).step_by(4).map(|y| clicked(&linked, &no_previews(), false, false, Point::new(20.0, y as f32))).collect();
        assert!(
            on_the_link.iter().any(|came| matches!(&came[..], [Message::OpenThread(id, _)] if *id == quoted.id)),
            "{on_the_link:?}"
        );

        // With where the address said the note is, to look for it there.
        let (author, relay) = (Keys::generate().public_key(), RelayUrl::parse("wss://relay.example.com").unwrap());
        let address = Nip19Event::new(quoted.id).author(author).relays([relay.clone()]).to_bech32().unwrap();
        let addressed = note(&format!("look at this\nnostr:{address}"));
        let there = Whereabouts { author: Some(author), relay: Some(relay) };
        let on_the_link: Vec<Vec<Message>> =
            (60..90).step_by(4).map(|y| clicked(&addressed, &no_previews(), false, false, Point::new(20.0, y as f32))).collect();
        assert!(
            on_the_link
                .iter()
                .any(|came| matches!(&came[..], [Message::OpenThread(id, said)] if *id == quoted.id && *said == there)),
            "{on_the_link:?}"
        );
    }

    #[test]
    fn a_relay_is_called_by_its_address_without_the_scheme() {
        let name = |address: &str| relay_name(&RelayUrl::parse(address).unwrap()).to_string();
        assert_eq!(name("wss://relay.damus.io"), "relay.damus.io");
        assert_eq!(name("wss://nos.lol/"), "nos.lol");
        assert_eq!(name("ws://127.0.0.1:10999"), "127.0.0.1:10999");
        assert_eq!(name("wss://relay.example.com/inbox"), "relay.example.com/inbox");
    }

    #[test]
    fn a_row_is_as_tall_with_counts_under_it_as_without() {
        // What was made of a note arrives after the note: a count beside
        // an action is taller than the action's icon alone, and the row
        // has to have been that tall already.
        let said = note("worth passing on");
        let height = |made: Engagement, size: u16| {
            let renderer = crate::views::components::testing::renderer();
            let (profiles, images, previews, seen_on) = (HashMap::new(), no_images(), no_previews(), HashMap::new());
            let engagement = HashMap::from([(said.id, made)]);
            let videos = Videos::default();
            let expanded = Expanded::default();
            let context = RowContext {
                profiles: &profiles,
                images: &images,
                previews: &previews,
                videos: &videos,
                engagement: &engagement,
                seen_on: &seen_on,
                now: 0,
                accent: Color::WHITE,
                can_publish: true,
                repost_menu: None,
                share_menu: None,
                who: None,
                via: None,
                seen: None,
                reacting: Reacting::NONE,
                expanded: &expanded,
                marked: None,
                share_copied: None,
                site_opening: None,
                picture_copied: None,
                bookmarking: Bookmarking::Unavailable,
                menu_open: false,
                sizes: RowSizes::new(size),
            };
            let mut element = note_row(&said, &context);
            let mut tree = Tree::new(element.as_widget());
            let limits = layout::Limits::new(Size::ZERO, Size::new(WIDTH, f32::INFINITY));
            element.as_widget_mut().layout(&mut tree, &renderer, &limits).size().height
        };
        let counted = Engagement {
            replies: 3,
            reposts: 12,
            reposted: true,
            likes: 1_500,
            reaction: Some(Reaction::Like),
            zap_sats: 21_000,
        };
        // The account's own reaction is an emoji in the heart's place,
        // which is a glyph of text where the heart is a picture.
        let with_emoji = Engagement { reaction: Some(Reaction::Emoji("🤌".into())), ..counted.clone() };
        let only_emoji = Engagement { likes: 1, reaction: Some(Reaction::Emoji("🧨".into())), ..Engagement::default() };
        for size in [10, 13, 18, 24] {
            let plain = height(Engagement::default(), size);
            for made in [&counted, &with_emoji, &only_emoji] {
                assert_eq!(height(made.clone(), size), plain, "at size {size}: {made:?}");
            }
        }
    }

    /// What comes of clicks down the row of `note`, `x` across, for an
    /// account that reacted to it with `reaction`, if it did, with what
    /// to react with on offer or not.
    fn clicked_down_reacting(note: &Note, reaction: Option<Reaction>, menu: Option<&ReactionMenu>, x: f32) -> Vec<String> {
        let (profiles, images, previews, videos) = (HashMap::new(), no_images(), no_previews(), Videos::default());
        let made = Engagement { likes: usize::from(reaction.is_some()), reaction, ..Engagement::default() };
        let (engagement, seen_on) = (HashMap::from([(note.id, made)]), HashMap::new());
        let suggested: Vec<String> = ["👍", "❤️", "😂"].map(String::from).into();
        let expanded = Expanded::default();
        let context = RowContext {
            profiles: &profiles,
            images: &images,
            previews: &previews,
            videos: &videos,
            engagement: &engagement,
            seen_on: &seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: None,
            share_menu: None,
            who: None,
            via: None,
            seen: None,
            reacting: Reacting { menu, suggested: &suggested },
            expanded: &expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking: Bookmarking::Unavailable,
            menu_open: false,
            sizes: RowSizes::new(SIZE),
        };
        clicked_down(x, |point| clicked_in(note, &context, point))
    }

    #[test]
    fn the_heart_offers_what_to_react_with_and_an_emoji_pressed_reacts() {
        let said = note("worth a reaction");
        // The action is the third of the line; what it offers opens under
        // it, from its left edge, each thing offered a cell wide.
        let heart = 2.0 * NOTE_ACTION_WIDTH + 12.0;
        let cell = |place: f32| 2.0 * NOTE_ACTION_WIDTH + 4.0 + 34.0 * place + 17.0;

        // With nothing on offer: the heart offers, and under the row
        // there is nothing.
        assert_eq!(clicked_down_reacting(&said, None, None, heart), ["thread", "profile", "thread", "reactions", "thread", ""]);

        // On offer: the like first, then the emoji used most, then the
        // way to the others. The heart puts the offer away, and so does a
        // click anywhere off what is offered, which does nothing more; one
        // on its own ground, around what it offers, does nothing at all.
        let menu = ReactionMenu::new(said.id);
        let offered = |x: f32| clicked_down_reacting(&said, None, Some(&menu), x);
        let pressed =
            |x: f32| offered(x).into_iter().filter(|came| !came.is_empty() && !came.ends_with("close")).collect::<Vec<_>>();
        assert_eq!(pressed(cell(0.0)), ["reactions", "like"]);
        assert_eq!(pressed(cell(1.0)), ["emoji"]);
        assert_eq!(pressed(cell(3.0)), ["emoji"]);
        assert_eq!(pressed(cell(4.0)), ["more"]);
        assert!(pressed(cell(6.0)).is_empty(), "past the end of what is offered");
        assert!(offered(WIDTH / 2.0 + 150.0).iter().all(|came| came == "close"), "beside it, the row does nothing");

        // For another note it is not this row's to show.
        let another = ReactionMenu::new(EventId::from_byte_array([9; 32]));
        assert!(clicked_down_reacting(&said, None, Some(&another), cell(1.0)).iter().all(|came| came != "emoji"));

        // Every emoji there is, once asked for: the groups, and under
        // them the emoji, each of which reacts.
        let picking = ReactionMenu {
            picker: Some(EmojiPicker { typed: String::new(), group: Group::Flags }),
            ..ReactionMenu::new(said.id)
        };
        let picked = clicked_down_reacting(&said, None, Some(&picking), cell(1.0));
        assert!(picked.iter().any(|came| came == "group") && picked.iter().any(|came| came == "emoji"), "{picked:?}");

        // Having reacted, with a like or an emoji: once is enough.
        for reaction in [Reaction::Like, Reaction::Emoji("🤌".into())] {
            let reacted = clicked_down_reacting(&said, Some(reaction), None, heart);
            assert!(reacted.iter().all(|came| came != "reactions"), "{reacted:?}");
        }
    }

    #[test]
    fn an_open_menu_and_the_relays_a_note_was_seen_on_take_no_room_in_its_row() {
        let said = note("worth passing on");
        let relay = |name: &str| RelayUrl::parse(&format!("wss://{name}.example.com")).unwrap();
        let height_showing = |menu_open: bool, seen: usize, listed: bool| {
            let renderer = crate::views::components::testing::renderer();
            let (profiles, images, previews, engagement) = (HashMap::new(), no_images(), no_previews(), HashMap::new());
            let seen_on = HashMap::from([(said.id, (0..seen).map(|number| relay(&format!("r{number}"))).collect())]);
            let videos = Videos::default();
            let expanded = Expanded::default();
            let context = RowContext {
                profiles: &profiles,
                images: &images,
                previews: &previews,
                videos: &videos,
                engagement: &engagement,
                seen_on: &seen_on,
                now: 0,
                accent: Color::WHITE,
                can_publish: true,
                repost_menu: menu_open.then_some(RepostMenu::of(said.id)),
                share_menu: None,
                who: None,
                via: None,
                seen: listed.then_some(said.id),
                reacting: Reacting::NONE,
                expanded: &expanded,
                marked: None,
                share_copied: None,
                site_opening: None,
                picture_copied: None,
                bookmarking: Bookmarking::Unavailable,
                menu_open: false,
                sizes: RowSizes::new(SIZE),
            };
            let mut element = note_row(&said, &context);
            let mut tree = Tree::new(element.as_widget());
            let limits = layout::Limits::new(Size::ZERO, Size::new(WIDTH, f32::INFINITY));
            element.as_widget_mut().layout(&mut tree, &renderer, &limits).size().height
        };
        let height = |menu_open: bool, seen: usize| height_showing(menu_open, seen, false);
        let plain = height(false, 0);
        assert_eq!(height(true, 0), plain, "nothing in the list moves when the menu opens");
        // Nor when it is found out where a note is.
        assert_eq!(height(false, 3), plain);
        assert_eq!(height(false, 12), plain);
        // Nor when which relays those are is listed under the count.
        assert_eq!(height_showing(false, 3, true), plain);
        assert_eq!(height_showing(false, 12, true), plain);
    }

    #[test]
    fn a_picture_that_moves_in_a_row_of_a_list_shows_the_frame_whose_turn_it_is() {
        use crate::views::components::{RowHeights, VirtualList, list_scroller, marking};
        use cosmic::iced::core::renderer::{Headless, Style as Drawn};
        use cosmic::iced::core::window::{self, RedrawRequest};
        use cosmic::iced::runtime::user_interface::State;
        use std::time::{Duration, Instant};

        // A picture of two frames, red for 400 ms and green for 600, in a
        // note that is nothing else; and the same note with a picture
        // that does not move.
        const RED: [u8; 4] = [255, 0, 0, 255];
        const GREEN: [u8; 4] = [0, 255, 0, 255];
        let url = "https://example.com/moving.gif";
        let frame = |colour: [u8; 4]| Handle::from_rgba(64, 64, colour.repeat(64 * 64));
        let request = ImageRequest { url: url.to_string(), shape: ImageShape::Original };
        let mut moving = no_images();
        moving.begin(&request);
        moving.finish(request, Ok(LoadedImage::moving(vec![(frame(RED), 400), (frame(GREEN), 600)], 64, 64).unwrap()));
        let still = images_with(url, (64, 64));
        let notes = [note(url)];

        // What the list asks to be drawn again by, told the time `at`,
        // and which of the two colours it then draws.
        let shown = |images: &ImageStore, position: f32, at: Instant| -> (RedrawRequest, Option<[u8; 4]>) {
            let (profiles, previews) = (HashMap::new(), no_previews());
            let (engagement, seen_on) = (HashMap::new(), HashMap::new());
            let (videos, expanded) = (Videos::default(), Expanded::default());
            let context = RowContext {
                profiles: &profiles,
                images,
                previews: &previews,
                videos: &videos,
                engagement: &engagement,
                seen_on: &seen_on,
                now: 0,
                accent: Color::WHITE,
                can_publish: true,
                repost_menu: None,
                share_menu: None,
                who: None,
                via: None,
                seen: None,
                reacting: Reacting::NONE,
                expanded: &expanded,
                marked: None,
                share_copied: None,
                site_opening: None,
                picture_copied: None,
                bookmarking: Bookmarking::Unavailable,
                menu_open: false,
                sizes: RowSizes::new(SIZE),
            };
            // The list as a view has it: its rows in the scroller the
            // views share, under room enough to scroll the row away.
            let heights = RowHeights::default();
            let sizes = context.sizes;
            let list: VirtualList<'_, Note, _, Message, cosmic::Theme, cosmic::Renderer> = VirtualList::new(
                &notes,
                &heights,
                |note: &Note| note.id,
                move |note, width| estimated_note_height(note, sizes, width, false),
                |_, note| marking(opening_thread(note_row(note, &context), note.id, &context), note.id, &context),
            );
            let under = cosmic::widget::Space::new().width(Length::Fill).height(Length::Fixed(2_000.0));
            let place = std::cell::Cell::new(position);
            let view = list_scroller(&place, cosmic::widget::Column::new().push(list).push(under));
            let mut renderer = crate::views::components::testing::renderer();
            let mut interface = UserInterface::build(view, Size::new(WIDTH, 300.0), Cache::new(), &mut renderer);
            let mut messages = Vec::new();
            let told = Event::Window(window::Event::RedrawRequested(at));
            // A list that is new has itself drawn again at once, while it
            // finds its place and how tall its rows are: told twice, as
            // it then is.
            let mut tell = || {
                interface
                    .update(
                        std::slice::from_ref(&told),
                        mouse::Cursor::Unavailable,
                        &mut renderer,
                        &mut clipboard::Null,
                        &mut messages,
                    )
                    .0
            };
            let _ = tell();
            let state = tell();
            assert!(messages.is_empty(), "nothing is said for it: {messages:?}");
            let State::Updated { redraw_request, .. } = state else {
                panic!("the view is as it was");
            };
            let theme = cosmic::Theme::dark();
            let drawn = Drawn { icon_color: Color::WHITE, text_color: Color::WHITE, scale_factor: 1.0 };
            interface.draw(&mut renderer, &theme, &drawn, mouse::Cursor::Unavailable);
            let pixels = renderer.screenshot(Size::new(WIDTH as u32, 300), 1.0, Color::BLACK);
            let colour = pixels.chunks_exact(4).find_map(|pixel| [RED, GREEN].into_iter().find(|colour| pixel == colour));
            (redraw_request, colour)
        };

        // Whichever frame's turn it is now, that one is drawn, and the
        // list is to be drawn again when the other's comes.
        // (Counted from when a picture that moves was first told the
        // time, which is now.)
        let _ = shown(&moving, 0.0, Instant::now());
        let now = Instant::now();
        let (again, first) = shown(&moving, 0.0, now);
        let RedrawRequest::At(next) = again else {
            panic!("it asks to be drawn again: {again:?}");
        };
        assert!(next > now && next <= now + Duration::from_millis(600), "{:?}", next - now);
        let (after, second) = shown(&moving, 0.0, next);
        assert!(first.is_some() && second.is_some());
        assert_ne!(first, second, "the other frame, when its turn has come");
        let RedrawRequest::At(then) = after else {
            panic!("and again: {after:?}");
        };
        // For as long as that frame shows; and once round is a second,
        // whichever frame it started at.
        let shows = if second == Some(RED) { 400 } else { 600 };
        assert_eq!(then - next, Duration::from_millis(shows));
        assert_eq!(shown(&moving, 0.0, now + Duration::from_millis(1_000)).1, first);

        // Scrolled out of view, it asks for nothing; and neither does a
        // picture that does not move.
        assert_eq!(shown(&moving, 1_500.0, now).0, RedrawRequest::Wait);
        assert_eq!(shown(&still, 0.0, now).0, RedrawRequest::Wait);
    }

    /// A store in which the picture at `url`, of `size` pixels, has arrived.
    fn images_with(url: &str, (width, height): (u32, u32)) -> ImageStore {
        let mut images = no_images();
        let request = ImageRequest { url: url.to_string(), shape: ImageShape::Original };
        images.begin(&request);
        let pixels = vec![0; width as usize * height as usize * 4];
        images.finish(request, Ok(LoadedImage::still(Handle::from_rgba(width, height, pixels), width, height)));
        images
    }

    /// Where every part of the row of `note` that is `height` tall is laid
    /// out, in a list as wide as the popup's: a picture and what holds it.
    fn parts_as_tall_as(note: &Note, images: &ImageStore, height: f32) -> Vec<Rectangle> {
        fn gather(node: &layout::Node, origin: Vector, height: f32, found: &mut Vec<Rectangle>) {
            let bounds = node.bounds() + origin;
            if (bounds.height - height).abs() < 0.01 {
                found.push(bounds);
            }
            for child in node.children() {
                gather(child, Vector::new(bounds.x, bounds.y), height, found);
            }
        }
        let renderer = crate::views::components::testing::renderer();
        let (profiles, previews, engagement, seen_on) = (HashMap::new(), no_previews(), HashMap::new(), HashMap::new());
        let videos = Videos::default();
        let expanded = Expanded::default();
        let context = RowContext {
            profiles: &profiles,
            images,
            previews: &previews,
            videos: &videos,
            engagement: &engagement,
            seen_on: &seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: None,
            share_menu: None,
            who: None,
            via: None,
            seen: None,
            reacting: Reacting::NONE,
            expanded: &expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking: Bookmarking::Unavailable,
            menu_open: false,
            sizes: RowSizes::new(SIZE),
        };
        let mut element = note_row(note, &context);
        let mut tree = Tree::new(element.as_widget());
        let limits = layout::Limits::new(Size::ZERO, Size::new(WIDTH, f32::INFINITY));
        let node = element.as_widget_mut().layout(&mut tree, &renderer, &limits);
        let mut found = Vec::new();
        gather(&node, Vector::ZERO, height, &mut found);
        found
    }

    #[test]
    fn a_picture_reaches_from_one_edge_of_its_row_to_the_other_unless_it_is_narrower_itself() {
        let url = "https://example.com/cat.png";
        let with_picture = note(&format!("a cat\n{url}"));
        // Wide, tall, a little wider than the row, and exactly as wide: all
        // fill the row, and are as tall as that makes them, however tall.
        for (size, tall) in [((1200, 800), 614.0 * 800.0 / 1200.0), ((1000, 3000), 1842.0), ((615, 100), 614.0 * 100.0 / 615.0)] {
            let parts = parts_as_tall_as(&with_picture, &images_with(url, size), tall);
            assert!(!parts.is_empty(), "a picture of {size:?} is {tall} tall");
            for part in parts {
                assert_eq!((part.x, part.width), (0.0, WIDTH), "a picture of {size:?} touches both edges");
            }
        }
        // Narrower than the row: as large as it is, at the left, and not
        // made any larger.
        for size in [(200, 100), (613, 900), (40, 300)] {
            let parts = parts_as_tall_as(&with_picture, &images_with(url, size), size.1 as f32);
            assert!(!parts.is_empty(), "a picture of {size:?} keeps its height");
            for part in parts {
                assert_eq!((part.x, part.width), (0.0, size.0 as f32), "a picture of {size:?} keeps its width");
            }
        }
    }

    #[test]
    fn a_row_keeps_its_height_when_a_picture_of_known_size_arrives() {
        let url = "https://example.com/cat.png";
        let plain = measured_height(&note("a cat"));
        // Wide, tall and small: the room kept is the room taken.
        for size in [(1200, 800), (1000, 3000), (200, 100), (614, 614)] {
            let mut with_picture = note(&format!("a cat\n{url}"));
            with_picture.content.images[0].size = Some(size);

            let loading = measured_height_with(&with_picture, &no_images(), SIZE, WIDTH);
            let room = shown_size(size, WIDTH).height + f32::from(NOTE_SPACING);
            assert!((loading - plain - room).abs() < 0.01, "room is kept for a picture of {size:?}: {loading}");

            let arrived = measured_height_with(&with_picture, &images_with(url, size), SIZE, WIDTH);
            assert!((arrived - loading).abs() < 0.01, "nothing moves when a picture of {size:?} arrives: {arrived}");
        }
    }

    #[test]
    fn what_a_note_says_a_picture_looks_like_stands_in_the_room_kept_for_it() {
        let url = "https://example.com/cat.png";
        let blur = crate::blurhash::Blurhash::parse("LEHV6nWB2yk8pyo0adR*.7kCMdnj");
        assert!(blur.is_some());
        // Wide, tall and small: with it there, the room is the room
        // there is without it, and the room the picture then takes.
        for size in [(1200, 800), (1000, 3000), (200, 100)] {
            let mut bare = note(&format!("a cat\n{url}"));
            bare.content.images[0].size = Some(size);
            let mut said = bare.clone();
            said.content.images[0].blur = blur.clone();

            let tall = shown_size(size, WIDTH).height;
            let room = |note: &Note, images: &ImageStore| -> Vec<(f32, f32)> {
                parts_as_tall_as(note, images, tall).iter().map(|part| (part.x, part.width)).collect()
            };
            let arrived = room(&bare, &images_with(url, size));
            assert!(!arrived.is_empty(), "a picture of {size:?} is {tall} tall");
            assert!(room(&said, &no_images()).iter().any(|part| arrived.contains(part)), "of {size:?}, on its way");
            let (with, without) = (measured_height(&said), measured_height(&bare));
            assert!((with - without).abs() < 0.01, "a row is as tall with it as without, of {size:?}: {with} {without}");
        }
        // A note that does not say how large the picture is has the room
        // kept as ever, and nothing in it: what it would look like is
        // not known to fit.
        let mut unsized_one = note(&format!("a cat\n{url}"));
        let without = measured_height(&unsized_one);
        unsized_one.content.images[0].blur = blur;
        assert!((measured_height(&unsized_one) - without).abs() < 0.01);
    }

    #[test]
    fn what_a_note_says_a_picture_looks_like_is_drawn_until_the_picture_is_there() {
        use cosmic::iced::core::renderer::{Headless, Style as Drawn};

        // One colour all over, which nothing else in a row is; of a
        // picture two hundred by a hundred.
        const SAID: [u8; 3] = [0xd5, 0x1e, 0x78];
        let url = "https://example.com/cat.png";
        let mut said = note(url);
        said.content.images[0].size = Some((200, 100));
        let bare = said.clone();
        said.content.images[0].blur = crate::blurhash::Blurhash::parse("00OZZy");
        assert!(said.content.images[0].blur.is_some());

        // How many pixels of the row of `note` are that colour, near
        // enough, with `images` what there is of pictures.
        let of_that_colour = |note: &Note, images: &ImageStore| -> usize {
            let (profiles, previews) = (HashMap::new(), no_previews());
            let (engagement, seen_on) = (HashMap::new(), HashMap::new());
            let (videos, expanded) = (Videos::default(), Expanded::default());
            let context = RowContext {
                profiles: &profiles,
                images,
                previews: &previews,
                videos: &videos,
                engagement: &engagement,
                seen_on: &seen_on,
                now: 0,
                accent: Color::WHITE,
                can_publish: true,
                repost_menu: None,
                share_menu: None,
                who: None,
                via: None,
                seen: None,
                reacting: Reacting::NONE,
                expanded: &expanded,
                marked: None,
                share_copied: None,
                site_opening: None,
                picture_copied: None,
                bookmarking: Bookmarking::Unavailable,
                menu_open: false,
                sizes: RowSizes::new(SIZE),
            };
            let mut renderer = crate::views::components::testing::renderer();
            let mut interface =
                UserInterface::build(note_row(note, &context), Size::new(WIDTH, 300.0), Cache::new(), &mut renderer);
            let style = Drawn { icon_color: Color::WHITE, text_color: Color::WHITE, scale_factor: 1.0 };
            interface.draw(&mut renderer, &cosmic::Theme::dark(), &style, mouse::Cursor::Unavailable);
            let pixels = renderer.screenshot(Size::new(WIDTH as u32, 300), 1.0, Color::BLACK);
            let near = |pixel: &[u8]| pixel.iter().zip(SAID).all(|(shade, said)| shade.abs_diff(said) <= 2);
            pixels.chunks_exact(4).filter(|pixel| near(pixel)).count()
        };

        // On its way, it fills the room kept for the picture, but for
        // the corners, which are round, and what turns in the middle.
        let filled = of_that_colour(&said, &no_images());
        assert!(filled > 200 * 100 * 9 / 10 && filled <= 200 * 100, "{filled} of {} pixels", 200 * 100);
        // Not where the note does not say; and not once the picture is
        // there.
        assert_eq!(of_that_colour(&bare, &no_images()), 0);
        assert_eq!(of_that_colour(&said, &images_with(url, (200, 100))), 0);
    }

    #[test]
    fn a_click_on_a_picture_opens_the_note_as_one_on_its_text_does() {
        let url = "https://example.com/cat.png";
        let with_picture = note(&format!("a cat\n{url}"));
        let (profiles, previews, videos) = (HashMap::new(), no_previews(), Videos::default());
        let (engagement, seen_on, expanded) = (HashMap::new(), HashMap::new(), Expanded::default());
        let down_the_middle = |images: &ImageStore| {
            let context = RowContext {
                profiles: &profiles,
                images,
                previews: &previews,
                videos: &videos,
                engagement: &engagement,
                seen_on: &seen_on,
                now: 0,
                accent: Color::WHITE,
                can_publish: true,
                repost_menu: None,
                share_menu: None,
                who: None,
                via: None,
                seen: None,
                reacting: Reacting::NONE,
                expanded: &expanded,
                marked: None,
                share_copied: None,
                site_opening: None,
                picture_copied: None,
                bookmarking: Bookmarking::Unavailable,
                menu_open: false,
                sizes: RowSizes::new(SIZE),
            };
            clicked_down(WIDTH / 2.0, |point| clicked_in(&with_picture, &context, point))
        };
        // Down the middle of the row, text and picture alike: the note,
        // and nothing else, least of all the picture in the browser.
        assert_eq!(down_the_middle(&images_with(url, (1200, 300))), ["thread", ""]);
        // The same until the picture is here.
        assert_eq!(down_the_middle(&no_images()), ["thread", ""]);
    }

    #[test]
    fn a_picture_that_failed_leaves_a_link_and_no_gap() {
        let url = "https://example.com/gone.png";
        let with_picture = note(&format!("a cat\n{url}"));
        let mut images = no_images();
        let request = ImageRequest { url: url.to_string(), shape: ImageShape::Original };
        images.begin(&request);
        images.finish(request, Err(Unfetched::for_good("404")));

        let failed = measured_height_with(&with_picture, &images, SIZE, WIDTH);
        assert!(failed < measured_height(&note("a cat")) + 40.0, "one line of link, not a picture's room: {failed}");
    }

    #[test]
    fn the_estimate_is_close_to_the_measured_row() {
        // The estimate only has to be near: the list corrects it when the row
        // comes into view, and what is on screen moves by the difference when
        // scrolling back up after a jump.
        for text in [
            "gm".to_string(),
            "the quick brown fox jumps over the lazy dog ".repeat(3),
            "the quick brown fox jumps over the lazy dog ".repeat(12),
            "one\ntwo\nthree\nfour\nfive".to_string(),
            "a paragraph of ordinary words follows.\n\nand another one, a little longer than the first, to wrap.".to_string(),
            "links count as shown: https://example.com/some/long/path/that/is/cut/to/fifty/characters/at/most and #tags too"
                .to_string(),
            "a picture of unknown size\nhttps://example.com/cat.png".to_string(),
            "https://example.com/only-a-picture.png".to_string(),
            "a video, of no size it says\nhttps://example.com/clip.mp4".to_string(),
            "and one of YouTube's\nhttps://youtu.be/aqz-KE-bpKQ".to_string(),
            // A video and a picture between what is said before them and
            // after.
            "said before it\nhttps://youtu.be/aqz-KE-bpKQ comes to mind.".to_string(),
            "one\nhttps://example.com/cat.png\ntwo\nhttps://example.com/clip.mp4\nthree".to_string(),
            // Marked: a heading, what is stressed, code in a line and in
            // lines of its own, something quoted, items, a rule.
            "## What is new\nIt is **fully** keyboard-navigable, *at last*, and has a `--toggle` flag.\n\n\
             > notes and other stuff\n* a feed\n* threads\n---\n```\nfn main() {\n    println!(\"gm\");\n}\n```"
                .to_string(),
            "**bold words all the way along the line and round to the next one, twice over** ".repeat(3),
            // Something quoted that wraps, of several lines, between
            // what is said before it and after.
            format!(
                "as they said:\n> {}\n>\n> and a second paragraph of it, shorter, with a [link](https://example.com/a).\nwhich is so.",
                "what is quoted goes on for a good while, further than a line has room for. ".repeat(4)
            ),
            // A table, alone and among text, and one with a cell that wraps.
            "|Category|Approximate count|\n|---|---|\n|Large dams in the U.S.|92,000+|\n|Large dams worldwide|~200,000|"
                .to_string(),
            "# Keys\nThese are they:\n\n| Key | What it does |\n|:--|:--|\n| `j` | The next note |\n| `k` | The one before |\n\n\
             - [x] and a list\n- [ ] after it"
                .to_string(),
            // Long enough to be cut, several times over, in lines and in
            // paragraphs.
            "the quick brown fox jumps over the lazy dog ".repeat(60),
            "a paragraph of ordinary words, as long as they come in a note that has a lot to say, and then says it.\n\n\
             and a shorter one after it.\n\n"
                .repeat(20),
        ] {
            let quoted = quotable(&text);
            let plain = note(&text);
            let nested = Note { id: EventId::from_byte_array([6; 32]), ..quoting(&text, &quoted, true) };
            for note in [
                plain.clone(),
                // Here because somebody reposted it: who did is over it.
                plain.clone().reposted(plain.author, 0),
                quoting("see", &quoted, false),
                quoting("see", &quoted, true),
                quoting(&text, &plain, true),
                quoting("see", &nested, true),
            ] {
                // At every size the settings offer, in a popup at its narrowest
                // and at its widest.
                for (size, width) in [(10, 394.0), (13, 394.0), (24, 394.0), (10, 614.0), (13, 614.0), (18, 614.0), (24, 614.0)] {
                    // As a row first shows it, and in full, which is
                    // another thing only of a long note.
                    for in_full in [false, true] {
                        let estimated = estimated_note_height(&note, RowSizes::new(size), width, in_full);
                        let measured = match in_full {
                            true => measured_height_in_full(&note, size, width),
                            false => measured_height_with(&note, &no_images(), size, width),
                        };
                        assert!(
                            (estimated - measured).abs() <= measured * 0.3,
                            "estimated {estimated}, measured {measured} at size {size}, width {width}, in full: {in_full}, \
                             for {text:?}, quoting {}",
                            note.quoted.len()
                        );
                    }
                }
            }
        }
    }

    /// An article of somebody's, titled and summed up or not, that says
    /// `body`.
    fn article_event(summary: Option<&str>, picture: bool, body: &str) -> Signed {
        let mut tags = vec![Tag::identifier("on-birds"), Tag::custom("title", ["On birds that gave up flying, and why"])];
        tags.extend(summary.map(|summary| Tag::custom("summary", [summary])));
        tags.extend(picture.then(|| Tag::custom("image", ["https://example.com/bird.jpg"])));
        tags.extend(["birds", "running"].map(Tag::hashtag));
        EventBuilder::new(Kind::LongFormTextNote, body).tags(tags).finalize(&Keys::generate()).unwrap()
    }

    /// What an article may say: paragraphs of lines that are joined, a
    /// heading, a picture among them, a list and a table.
    const ARTICLE_BODY: &str = "# Why they run\n\nA first paragraph, written on\nseveral lines that are one \
        paragraph when it is read, and long enough to be wrapped where the row ends.\n\n\
        ![a bird](https://example.com/running.png)\n\n## What follows\n\n- one thing\n- another\n\n\
        | Bird | Runs |\n|---|---|\n| Ostrich | Yes |\n\nAnd a last paragraph, which ends it.";

    #[test]
    fn an_article_is_a_card_in_its_row_whatever_it_says_of_itself() {
        let full = Note::from(article_event(Some(&"What sums it up, at length. ".repeat(20)), true, ARTICLE_BODY));
        let bare = Note::from(article_event(None, false, ""));
        assert!(full.content.segments.is_empty(), "none of what it says is in its row");
        // As tall with a picture and a long summary as without either.
        for (size, width) in [(10, 394.0), (13, 614.0), (24, 614.0)] {
            let measured = measured_height_with(&full, &no_images(), size, width);
            assert_eq!(measured, measured_height_with(&bare, &no_images(), size, width));
            let estimated = estimated_note_height(&full, RowSizes::new(size), width, false);
            assert!((estimated - measured).abs() <= measured * 0.1, "estimated {estimated}, measured {measured} at {size}");
        }
        // A click on it is one on the row, which opens the article.
        let came = pressed_down(&full, None, mouse::Button::Left, 300.0);
        assert!(came.iter().all(|message| matches!(message, Message::OpenThread(id, _) if *id == full.id)), "{came:?}");
        assert!(!came.is_empty());
    }

    /// A classified listing that says all a listing may.
    fn listing_event() -> Signed {
        EventBuilder::new(Kind::Custom(30402), "Three gears, one owner.\n\nCollected from the workshop, or sent.")
            .tags([
                Tag::identifier("bicycle"),
                Tag::custom("title", ["A bicycle, little used"]),
                Tag::custom("summary", ["Three gears, one owner."]),
                Tag::custom("price", ["150", "EUR"]),
                Tag::custom("location", ["Lisbon"]),
                Tag::custom("image", ["https://example.com/one.jpg"]),
                Tag::custom("image", ["https://example.com/two.jpg"]),
                Tag::custom("image", ["https://example.com/three.jpg"]),
                Tag::hashtag("bikes"),
            ])
            .finalize(&Keys::generate())
            .unwrap()
    }

    #[test]
    fn a_classified_listing_is_a_card_as_an_article_is_and_opened_all_it_says() {
        let event = listing_event();
        let (card, whole) = (Note::from(event.clone()), Note::in_full(&event));
        assert!(card.article.as_ref().is_some_and(|article| article.classified.is_some()));
        assert!(card.content.segments.is_empty(), "none of what it says is in its row");
        // In its row it is as tall as an article is.
        let article = Note::from(article_event(None, false, ""));
        for (size, width) in [(10, 394.0), (13, 614.0), (24, 614.0)] {
            assert_eq!(
                measured_height_with(&card, &no_images(), size, width),
                measured_height_with(&article, &no_images(), size, width)
            );
        }
        // A click on it is one on the row, which opens it.
        let came = pressed_down(&card, None, mouse::Button::Left, 300.0);
        assert!(!came.is_empty() && came.iter().all(|message| matches!(message, Message::OpenThread(id, _) if *id == card.id)));

        // Opened, the pictures it gives beside its first are under what
        // it says, and the row is about as tall as it was taken to be.
        let pictures = whole.content.segments.iter().filter(|segment| matches!(segment, content::Segment::Picture(_))).count();
        assert_eq!(pictures, 2);
        for (size, width) in [(10, 394.0), (13, 614.0), (24, 614.0)] {
            let measured = measured_height_with(&whole, &no_images(), size, width);
            let estimated = estimated_note_height(&whole, RowSizes::new(size), width, false);
            assert!(
                (estimated - measured).abs() <= measured * 0.3,
                "estimated {estimated}, measured {measured} at size {size}, width {width}"
            );
        }
    }

    /// An issue of a magazine of its author's, with `tags` beside what
    /// every issue says: what it is called, which it is, where its file
    /// is and which magazine it is of.
    fn issue_event(tags: &[&[&str]]) -> Signed {
        let keys = Keys::generate();
        let magazine = format!("34609:{}:the-weekly", keys.public_key().to_hex());
        let said = [
            &["d", "issue-9"][..],
            &["title", "Issue 9"],
            &["issue", "9"],
            &["url", "https://example.com/issue-9.pdf"],
            &["m", "application/pdf"],
            &["size", "41298211"],
            &["a", &magazine],
            &["summary", "Freedom Is Not a Given"],
        ];
        let tags = said.iter().chain(tags).map(|tag| Tag::parse(tag.iter().copied()).unwrap());
        EventBuilder::new(Kind::Custom(39731), "What is in it:\n\n- one thing\n- another").tags(tags).finalize(&keys).unwrap()
    }

    #[test]
    fn an_issue_of_a_magazine_is_a_card_as_an_article_is_and_opened_leads_to_its_file_and_its_magazine() {
        use crate::nostr::publication::{MAGAZINE_KIND, Published};

        let cover = "https://example.com/cover.jpg";
        let event = issue_event(&[&["image", cover]]);
        let (card, whole) = (Note::from(event.clone()), Note::in_full(&event));
        let said = card.article.as_ref().and_then(|article| article.publication.as_ref()).unwrap();
        assert_eq!((said.what, said.magazine.as_deref()), (Published::Issue, Some("the-weekly")));
        assert!(card.content.segments.is_empty(), "none of what it says is in its row");
        // In its row it is as tall as an article is, and a click on it
        // is one on the row, which opens it.
        let article = Note::from(article_event(None, false, ""));
        for (size, width) in [(10, 394.0), (13, 614.0), (24, 614.0)] {
            assert_eq!(
                measured_height_with(&card, &no_images(), size, width),
                measured_height_with(&article, &no_images(), size, width)
            );
        }
        let came = pressed_down(&card, None, mouse::Button::Left, 300.0);
        assert!(!came.is_empty() && came.iter().all(|message| matches!(message, Message::OpenThread(id, _) if *id == card.id)));

        // Opened, what it says is under its cover, which has the room
        // it has before the picture is there and after, whatever the
        // picture's proportions; and the row is about as tall as it was
        // taken to be.
        assert!(whole.article.as_ref().is_some_and(|article| article.whole));
        assert!(!whole.content.segments.is_empty());
        for (size, width) in [(10, 394.0), (13, 614.0), (24, 614.0)] {
            let waiting = measured_height_with(&whole, &no_images(), size, width);
            for proportions in [(400, 600), (900, 300), (50, 50)] {
                assert_eq!(measured_height_with(&whole, &images_with(cover, proportions), size, width), waiting);
            }
            let estimated = estimated_note_height(&whole, RowSizes::new(size), width, false);
            assert!(
                (estimated - waiting).abs() <= waiting * 0.3,
                "estimated {estimated}, measured {waiting} at size {size}, width {width}"
            );
        }

        // One with no cover is as much shorter as the cover's room and
        // the gap over it; and under what is said of it, one line opens
        // its file in the browser and another the magazine it is of.
        let coverless = Note::in_full(&issue_event(&[]));
        let cover_room = 220.0 * 1.5 + f32::from(NOTE_SPACING);
        assert!((measured_height(&coverless) + cover_room - measured_height(&whole)).abs() < 0.01);
        let came = pressed_down(&coverless, None, mouse::Button::Left, 40.0);
        assert!(
            came.iter().any(|message| matches!(message, Message::OpenUrl(url) if url == "https://example.com/issue-9.pdf")),
            "{came:?}"
        );
        let opens_magazine = |message: &Message| {
            matches!(message, Message::OpenArticle(link)
                if link.kind == MAGAZINE_KIND && link.author == coverless.author && link.identifier == "the-weekly")
        };
        assert!(came.iter().any(opens_magazine), "{came:?}");

        // An issue that names no file and no magazine of its author's
        // has neither line, and is as much shorter.
        let other = format!("34609:{}:the-weekly", Keys::generate().public_key().to_hex());
        let bare = EventBuilder::new(Kind::Custom(39731), "What is in it:\n\n- one thing\n- another")
            .tags([
                Tag::identifier("issue-9"),
                Tag::custom("title", ["Issue 9"]),
                Tag::custom("issue", ["9"]),
                Tag::custom("summary", ["Freedom Is Not a Given"]),
                Tag::custom("url", ["http://example.com/issue-9.pdf"]),
                Tag::custom("a", [other]),
            ])
            .finalize(&Keys::generate())
            .unwrap();
        let bare = Note::in_full(&bare);
        let came = pressed_down(&bare, None, mouse::Button::Left, 40.0);
        assert!(!came.iter().any(|message| matches!(message, Message::OpenUrl(_) | Message::OpenArticle(_))), "{came:?}");
        let lines = 2.0 * (f32::from(NOTE_SPACING) + super::line_height(SIZE));
        assert!((measured_height(&bare) + lines - measured_height(&coverless)).abs() < 0.01);
    }

    #[test]
    fn an_opened_article_is_all_it_says_under_what_it_says_of_itself() {
        let event = article_event(Some("What sums it up."), true, ARTICLE_BODY);
        let (card, whole) = (Note::from(event.clone()), Note::in_full(&event));
        assert!(whole.article.as_ref().is_some_and(|article| article.whole));
        for (size, width) in [(10, 394.0), (13, 394.0), (13, 614.0), (18, 614.0), (24, 614.0)] {
            let measured = measured_height_with(&whole, &no_images(), size, width);
            assert!(measured > 2.0 * measured_height_with(&card, &no_images(), size, width), "{measured}");
            let estimated = estimated_note_height(&whole, RowSizes::new(size), width, false);
            assert!(
                (estimated - measured).abs() <= measured * 0.3,
                "estimated {estimated}, measured {measured} at size {size}, width {width}"
            );
        }
    }

    #[test]
    fn an_article_a_note_names_is_its_card_when_it_is_at_hand_and_a_link_when_not() {
        let event = article_event(Some("What sums it up."), false, ARTICLE_BODY);
        let named = Nip19Coordinate::new(event.coordinate().unwrap(), []).to_bech32().unwrap();
        let naming = note(&format!("worth reading\nnostr:{named}"));
        assert_eq!(naming.content.articles.len(), 1);
        let at_hand = naming.clone().with_articles(&[Note::from(event.clone())]);
        assert_eq!(at_hand.quoted.len(), 1);

        let plain = measured_height(&note("worth reading"));
        let line = text_height("naddr1…", SIZE, WIDTH);
        let spacing = f32::from(NOTE_SPACING);
        assert_eq!(measured_height(&naming), plain + spacing + line);
        assert_eq!(measured_height(&at_hand), plain + spacing + article_card_height(RowSizes::new(SIZE)));
        for note in [&naming, &at_hand] {
            let (estimated, measured) = (estimated_note_height(note, RowSizes::new(SIZE), WIDTH, false), measured_height(note));
            assert!((estimated - measured).abs() <= measured * 0.3, "estimated {estimated}, measured {measured}");
        }

        // The card opens the article; the link looks for it first.
        let came = pressed_down(&at_hand, None, mouse::Button::Left, 300.0);
        assert!(came.iter().any(|message| matches!(message, Message::OpenThread(id, _) if *id == event.id)), "{came:?}");
        let came = pressed_down(&naming, None, mouse::Button::Left, 20.0);
        let link = &naming.content.articles[0];
        assert!(came.iter().any(|message| matches!(message, Message::OpenArticle(sought) if sought == link)), "{came:?}");
    }

    #[test]
    fn a_live_stream_a_note_names_is_a_card_as_tall_with_its_event_as_without_that_plays_it() {
        use crate::nostr::stream::Stream;
        use crate::views::components::stream_card_height;

        let keys = Keys::generate();
        let event = |status: &str, streaming: &str| {
            EventBuilder::new(Kind::LiveEvent, "")
                .tags([
                    Tag::identifier("music"),
                    Tag::custom("title", ["Friday music"]),
                    Tag::custom("summary", ["What is played on a Friday, said at more length than fits in two lines of a card, so that it is cut where the card ends and not a line further down."]),
                    Tag::custom("image", ["https://example.com/poster.jpg"]),
                    Tag::custom("status", [status]),
                    Tag::custom("streaming", [streaming]),
                    Tag::custom("current_participants", ["7"]),
                ])
                .finalize(&keys)
                .unwrap()
        };
        let (playlist, page) = ("https://example.com/live/index.m3u8", "https://example.com/watch");
        let live = event("live", playlist);
        let address = Nip19Coordinate::new(live.coordinate().unwrap(), []).to_bech32().unwrap();
        let naming = note(&format!("on now nostr:{address}"));
        assert_eq!(naming.content.streams.len(), 1);
        let at_hand = |event: &nostr_sdk::prelude::Event| naming.clone().with_streams(&[Stream::of(event).unwrap()]);

        // The row is as tall either way, and whatever the stream is
        // said to be: nothing moves when its event is found.
        let plain = measured_height(&note("on now"));
        let card = f32::from(NOTE_SPACING) + stream_card_height(RowSizes::new(SIZE));
        for note in [&naming, &at_hand(&live), &at_hand(&event("ended", playlist)), &at_hand(&event("planned", playlist))] {
            assert_eq!(measured_height(note), plain + card);
            let estimated = estimated_note_height(note, RowSizes::new(SIZE), WIDTH, false);
            assert!((estimated - (plain + card)).abs() <= (plain + card) * 0.3, "estimated {estimated}");
        }

        // One that is on is played where its card is, at a press; one
        // that is had as a page is opened in the browser.
        let came = pressed_down(&at_hand(&live), None, mouse::Button::Left, 300.0);
        assert!(came.iter().any(|message| matches!(message, Message::VideoPress(url) if url == playlist)), "{came:?}");
        let came = pressed_down(&at_hand(&event("live", page)), None, mouse::Button::Left, 300.0);
        assert!(came.iter().any(|message| matches!(message, Message::OpenUrl(url) if url == page)), "{came:?}");
        // One that is over with nothing kept of it, one that is to
        // come, and one whose event was not found take no press.
        for note in [&naming, &at_hand(&event("ended", playlist)), &at_hand(&event("planned", playlist))] {
            let came = pressed_down(note, None, mouse::Button::Left, 300.0);
            assert!(!came.iter().any(|message| matches!(message, Message::VideoPress(_) | Message::OpenUrl(_))), "{came:?}");
        }
    }

    #[test]
    fn a_website_a_note_names_is_a_card_as_tall_with_its_manifest_as_without() {
        use crate::nostr::site::Site;
        use crate::views::components::site_card_height;

        let keys = Keys::generate();
        let event = EventBuilder::new(Kind::Custom(35128), "")
            .tags([
                Tag::identifier("observer"),
                Tag::custom("path", ["/index.html".to_string(), "ab".repeat(32)]),
                Tag::custom("title", ["The Nostr Observer"]),
                Tag::custom("description", ["A daily front page from a web of trust, which says more than fits in two lines of a card, so that it is cut where the card ends and not a line further down."]),
            ])
            .finalize(&keys)
            .unwrap();
        let address = Nip19Coordinate::new(event.coordinate().unwrap(), []).to_bech32().unwrap();
        let naming = note(&format!("my paper nostr:{address}"));
        assert_eq!(naming.content.sites.len(), 1);
        let at_hand = naming.clone().with_sites(&[Site::of(&event).unwrap()]);
        assert_eq!(at_hand.sites.len(), 1);

        // The row is as tall either way: nothing moves when the manifest
        // is found.
        let plain = measured_height(&note("my paper"));
        let card = f32::from(NOTE_SPACING) + site_card_height(RowSizes::new(SIZE));
        for note in [&naming, &at_hand] {
            assert_eq!(measured_height(note), plain + card);
            let estimated = estimated_note_height(note, RowSizes::new(SIZE), WIDTH, false);
            assert!((estimated - (plain + card)).abs() <= (plain + card) * 0.3, "estimated {estimated}");
        }

        // The card opens the site, known or not, by the name hosts on
        // the web know it by.
        let label = naming.content.sites[0].host_label().unwrap();
        assert!(label.ends_with("observer") && label.len() == 58);
        for note in [&naming, &at_hand] {
            let came = pressed_down(note, None, mouse::Button::Left, 300.0);
            assert!(came.iter().any(|message| matches!(message, Message::OpenSite(sought) if *sought == label)), "{came:?}");
        }

        // The event that is the site is a row of its card alone, which
        // opens it; and so is a snapshot of one, under its own name.
        let own = Note::from(event.clone());
        assert!(own.site.is_some() && own.content.segments.is_empty());
        let (estimated, measured) = (estimated_note_height(&own, RowSizes::new(SIZE), WIDTH, false), measured_height(&own));
        assert_eq!(measured, measured_height(&note("")) + card);
        assert!((estimated - measured).abs() <= measured * 0.3, "estimated {estimated}, measured {measured}");
        let came = pressed_down(&own, None, mouse::Button::Left, 300.0);
        assert!(came.iter().any(|message| matches!(message, Message::OpenSite(sought) if *sought == label)), "{came:?}");

        let snapshot = EventBuilder::new(Kind::Custom(5128), "")
            .tags([Tag::custom("path", ["/index.html".to_string(), "ab".repeat(32)])])
            .finalize(&keys)
            .unwrap();
        let came = pressed_down(&Note::from(snapshot), None, mouse::Button::Left, 300.0);
        assert!(
            came.iter()
                .any(|message| matches!(message, Message::OpenSite(sought) if sought.starts_with('v') && sought.len() == 51)),
            "{came:?}"
        );

        // A site whose name no host can be asked under opens nothing.
        let unnamed = EventBuilder::new(Kind::Custom(35128), "")
            .tags([Tag::identifier("Not A Host Name"), Tag::custom("path", ["/index.html".to_string(), "ab".repeat(32)])])
            .finalize(&keys)
            .unwrap();
        let came = pressed_down(&Note::from(unnamed), None, mouse::Button::Left, 300.0);
        assert!(!came.iter().any(|message| matches!(message, Message::OpenSite(_))), "{came:?}");
    }

    #[test]
    fn an_app_a_note_names_is_a_card_as_tall_with_what_it_says_as_without() {
        use crate::nostr::app::App;
        use crate::views::components::app_card::app_card_height;

        let keys = Keys::generate();
        let event = EventBuilder::new(
            Kind::Custom(31990),
            r#"{"name":"Avestruz","about":"A Nostr client in the COSMIC panel, which says more of itself than fits in the two lines a card has for it, so that it is cut.","picture":"https://example.com/icon.png","website":"https://example.com/app"}"#,
        )
        // It says more of itself than the card has lines for: more
        // sorts of thing, more kinds, more NIPs and more platforms.
        .tags(
            [Tag::identifier("avestruz")]
                .into_iter()
                .chain((0..8).map(|n| Tag::custom("t", [format!("a sort of thing number {n}")])))
                .chain((0..40).map(|n| Tag::custom("k", [format!("{}", 20_000 + n)])))
                .chain((10..70).map(|n| Tag::custom("i", [format!("https://github.com/nostr-protocol/nips/blob/master/{n}.md")])))
                .chain(["linux", "web", "android", "ios", "macos", "windows"].map(|on| Tag::custom(on, ["nostr:<bech32>"]))),
        )
        .finalize(&keys)
        .unwrap();
        let address = Nip19Coordinate::new(event.coordinate().unwrap(), []).to_bech32().unwrap();
        let naming = note(&format!("Enough of nostr:{address} for today."));
        assert_eq!(naming.content.apps.len(), 1);
        let said = App::of(&event).unwrap();
        assert_eq!((said.topics.len(), said.kinds.len(), said.nips.len(), said.platforms.len()), (8, 40, 60, 6));
        let at_hand = naming.clone().with_apps(std::slice::from_ref(&said));
        assert_eq!(at_hand.apps.len(), 1);
        // Found again, it is there once.
        assert_eq!(at_hand.clone().with_apps(&[said]).apps.len(), 1);
        // And one that says nothing of itself at all.
        let silent = EventBuilder::new(Kind::Custom(31990), "").tag(Tag::identifier("avestruz")).finalize(&keys).unwrap();
        let silent = naming.clone().with_apps(&[App::of(&silent).unwrap()]);

        // The card stands between the text before it and the text
        // after, and the row is as tall whatever the app says and
        // whether that is at hand: nothing moves when it is found.
        let line = super::line_height(RowSizes::new(SIZE).text());
        let card = f32::from(NOTE_SPACING) + app_card_height(RowSizes::new(SIZE), WIDTH);
        let row = measured_height(&note("Enough of")) + card + f32::from(NOTE_SPACING) + line;
        for note in [&naming, &at_hand, &silent] {
            assert!((measured_height(note) - row).abs() < 0.01, "{} is not {row}", measured_height(note));
            let estimated = estimated_note_height(note, RowSizes::new(SIZE), WIDTH, false);
            assert!((estimated - row).abs() <= row * 0.3, "estimated {estimated}");
        }
        // One named in a table has no room there, and is under the text.
        let in_a_table = note(&format!("| App |\n|---|\n| nostr:{address} |"));
        assert_eq!(in_a_table.content.apps_under(false).count(), 1);
        let table = measured_height(&note("| App |\n|---|\n| |"));
        assert!((measured_height(&in_a_table) - (table + card)).abs() < 0.01);

        // The card opens the app's website once the app has said where
        // that is, and nothing before.
        let opened = |note: &Note| {
            pressed_down(note, None, mouse::Button::Left, 300.0)
                .iter()
                .any(|message| matches!(message, Message::OpenUrl(url) if url == "https://example.com/app"))
        };
        assert!(opened(&at_hand));
        assert!(!opened(&naming));
        // Whoever speaks for it is named on its card.
        assert!(naming.people().any(|person| person == keys.public_key()));

        // A press on the label of a NIP opens where that NIP is written
        // down: of those that fit their row, and not of one that does
        // not. And a press on the label that says how many more there
        // are asks for all of them.
        let nip = |number: u8| format!("https://github.com/nostr-protocol/nips/blob/master/{number}.md");
        let opens =
            |pressed: &[Message], url: &str| pressed.iter().any(|message| matches!(message, Message::OpenUrl(to) if to == url));
        let asks = |pressed: &[Message]| {
            pressed.iter().any(|message| matches!(message, Message::ToggleAppCard(of, 0) if *of == at_hand.id))
        };
        let first = pressed_all_over(&at_hand, &Expanded::default());
        assert!(opens(&first, &nip(10)) && !opens(&first, &nip(69)), "{first:?}");
        assert!(asks(&first));
        assert!(opens(&first, "https://example.com/app"), "anywhere else it is the card that is pressed");

        // Asked for all of them, the card grows down, and has every one,
        // and at its foot what puts them away again.
        let mut all = Expanded::default();
        all.toggle_app(at_hand.id, 0);
        let in_full =
            |note: &Note| measured_height_among(note, &no_images(), &no_previews(), &Videos::default(), &all, SIZE, WIDTH);
        assert!(in_full(&at_hand) > row + 40.0, "{} is no taller than {row}", in_full(&at_hand));
        let pressed = pressed_all_over(&at_hand, &all);
        assert!(opens(&pressed, &nip(10)) && opens(&pressed, &nip(69)), "{pressed:?}");
        assert!(asks(&pressed), "what puts them away again is there");
        // It is that card alone: another note's is as it was.
        assert!((in_full(&silent) - row).abs() < 0.01 || silent.id == at_hand.id);
        all.toggle_app(at_hand.id, 0);
        assert!(!all.has_app(&at_hand.id, 0));
    }

    /// What comes of pressing the left button at points all over the row
    /// of `note`, a few points apart, with the cards among `expanded`
    /// showing all they have.
    fn pressed_all_over(note: &Note, expanded: &Expanded) -> Vec<Message> {
        let (profiles, images, previews) = (HashMap::new(), no_images(), no_previews());
        let (engagement, seen_on) = (HashMap::new(), HashMap::new());
        let videos = Videos::default();
        let context = RowContext {
            profiles: &profiles,
            images: &images,
            previews: &previews,
            videos: &videos,
            engagement: &engagement,
            seen_on: &seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: None,
            share_menu: None,
            who: None,
            via: None,
            seen: None,
            reacting: Reacting::NONE,
            expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking: Bookmarking::Unavailable,
            menu_open: false,
            sizes: RowSizes::new(SIZE),
        };
        let mut renderer = crate::views::components::testing::renderer();
        let row = opening_thread(note_row(note, &context), note.id, &context);
        let tall = 1_200;
        let mut interface = UserInterface::build(row, Size::new(WIDTH, tall as f32), Cache::new(), &mut renderer);
        let mut messages = Vec::new();
        for y in (0..tall).step_by(5) {
            for x in (0..WIDTH as usize).step_by(7) {
                let point = Point::new(x as f32, y as f32);
                for event in [
                    mouse::Event::CursorMoved { position: point },
                    mouse::Event::ButtonPressed(mouse::Button::Left),
                    mouse::Event::ButtonReleased(mouse::Button::Left),
                ] {
                    let _ = interface.update(
                        &[Event::Mouse(event)],
                        mouse::Cursor::Available(point),
                        &mut renderer,
                        &mut clipboard::Null,
                        &mut messages,
                    );
                }
            }
        }
        messages
    }

    #[test]
    fn a_video_between_two_lines_of_text_takes_the_room_one_under_them_would() {
        // Where it stands changes the order things are in, and not how
        // tall the row is: the same lines, the same video, the same room
        // between them.
        let between = note("said before it\nhttps://example.com/clip.mp4\ncomes to mind.");
        let after = note("said before it\n\ncomes to mind.\nhttps://example.com/clip.mp4");
        assert!(matches!(
            between.content.segments.as_slice(),
            [content::Segment::Text(_), content::Segment::Video(0), content::Segment::Text(_)]
        ));
        assert!(matches!(after.content.segments.as_slice(), [content::Segment::Text(_), content::Segment::Video(0)]));
        let blank_line = super::line_height(RowSizes::new(SIZE).text());
        assert_eq!(measured_height(&between) + blank_line, measured_height(&after) + f32::from(NOTE_SPACING));
        // And it is there once: not under the text as well.
        assert_eq!(between.content.videos_under(false).count(), 0);
    }

    #[test]
    fn a_link_in_a_cell_of_a_table_can_be_clicked() {
        let table = note("| Where |\n|---|\n| https://example.com/a |");
        let came = pressed_down(&table, None, mouse::Button::Left, 40.0);
        assert!(
            came.iter().any(|message| matches!(message, Message::OpenUrl(url) if url == "https://example.com/a")),
            "{came:?}"
        );
    }

    #[test]
    fn what_stands_behind_code_takes_no_room() {
        // Code is set in letters of another width, so a line of it may
        // break elsewhere; what is drawn behind it adds nothing to that.
        let row = |text: &str| measured_height_with(&note(text), &no_images(), SIZE, WIDTH);
        assert_eq!(row("run `this` now"), row("run this now"));
        assert_eq!(row("*slanted*, **bold**, ~~struck~~"), row("slanted, bold, struck"));
    }

    /// A note a little longer than a row shows: cut, and not much taller
    /// in full.
    fn long_note() -> Note {
        let long = note(&"the quick brown fox jumps over the lazy dog ".repeat(20));
        assert!(long.content.whole.is_some(), "it is cut");
        long
    }

    /// What comes of clicks down the middle of the row of `note`, shown
    /// in full or not.
    fn clicked_down_the_middle(note: &Note, in_full: bool) -> Vec<String> {
        let (profiles, images, previews, videos) = (HashMap::new(), no_images(), no_previews(), Videos::default());
        let (engagement, seen_on) = (HashMap::new(), HashMap::new());
        let mut expanded = Expanded::default();
        if in_full {
            expanded.expand(note.id);
        }
        let context = RowContext {
            profiles: &profiles,
            images: &images,
            previews: &previews,
            videos: &videos,
            engagement: &engagement,
            seen_on: &seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: None,
            share_menu: None,
            who: None,
            via: None,
            seen: None,
            reacting: Reacting::NONE,
            expanded: &expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking: Bookmarking::Unavailable,
            menu_open: false,
            sizes: RowSizes::new(SIZE),
        };
        // Under the row a click comes to nothing, and is not told.
        let mut told = clicked_down(WIDTH / 2.0, |point| clicked_in(note, &context, point));
        told.retain(|came| !came.is_empty());
        told
    }

    #[test]
    fn a_long_note_has_a_button_under_its_text_that_shows_the_rest_and_one_that_shows_less() {
        let long = long_note();
        // Down the middle of the row: the note, then the button, then the
        // note again down to the room between the actions.
        assert_eq!(clicked_down_the_middle(&long, false), ["thread", "show more", "thread"]);
        assert_eq!(clicked_down_the_middle(&long, true), ["thread", "show less", "thread"]);

        // A note that is all there has neither, whatever is asked of it.
        let short = note("gm");
        assert_eq!(clicked_down_the_middle(&short, false), ["thread"]);
        assert_eq!(clicked_down_the_middle(&short, true), ["thread"]);

        // A long note quoted in another is cut, and that is that: its
        // own view has the rest.
        let quoted = Note { id: EventId::from_byte_array([8; 32]), ..long_note() };
        assert_eq!(clicked_down_the_middle(&quoting("see", &quoted, true), false), ["thread"]);
    }

    #[test]
    fn the_button_under_a_long_note_takes_its_room_and_no_more_in_full() {
        for size in [10, 13, 18, 24] {
            let long = long_note();
            let room = fold_height(RowSizes::new(size)) + f32::from(NOTE_SPACING);

            // Cut: as tall as a note that says what is shown of it, and
            // the button under that.
            let as_shown = Note { content: content::Content { whole: None, ..long.content.clone() }, ..long.clone() };
            let cut = measured_height_with(&long, &no_images(), size, WIDTH);
            let plain = measured_height_with(&as_shown, &no_images(), size, WIDTH);
            assert!((cut - plain - room).abs() < 0.01, "at size {size}: {cut} against {plain}");

            // In full: as tall as a note that says all of it, and the
            // button under that. What keeps the row's place takes none.
            let whole = long.content.whole.clone().unwrap();
            let all =
                content::Content { segments: whole.segments, line_chars: whole.line_chars, whole: None, ..long.content.clone() };
            let in_full = measured_height_in_full(&long, size, WIDTH);
            let plain = measured_height_with(&Note { content: all, ..long.clone() }, &no_images(), size, WIDTH);
            assert!((in_full - plain - room).abs() < 0.01, "at size {size}: {in_full} against {plain}");
            assert!(in_full > cut, "there is more to read");
        }
    }

    #[test]
    fn the_row_of_a_note_in_full_keeps_how_far_its_top_is_above_what_is_in_view() {
        let long = long_note();
        let (profiles, images, previews, videos) = (HashMap::new(), no_images(), no_previews(), Videos::default());
        let (engagement, seen_on) = (HashMap::new(), HashMap::new());
        let mut expanded = Expanded::default();
        expanded.expand(long.id);
        let context = RowContext {
            profiles: &profiles,
            images: &images,
            previews: &previews,
            videos: &videos,
            engagement: &engagement,
            seen_on: &seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: None,
            share_menu: None,
            who: None,
            via: None,
            seen: None,
            reacting: Reacting::NONE,
            expanded: &expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking: Bookmarking::Unavailable,
            menu_open: false,
            sizes: RowSizes::new(SIZE),
        };
        let renderer = crate::views::components::testing::renderer();
        // The row as a list shows it: in what opens its thread.
        let mut row = opening_thread(note_row(&long, &context), long.id, &context);
        let mut tree = Tree::new(row.as_widget());
        let limits = layout::Limits::new(Size::ZERO, Size::new(WIDTH, f32::INFINITY));
        // The row starts 1000 down the list.
        let node = row.as_widget_mut().layout(&mut tree, &renderer, &limits).move_to(Point::new(0.0, 1000.0));
        let mut seen_from = |view_top: f32| {
            let mut messages = Vec::new();
            row.as_widget_mut().update(
                &mut tree,
                &Event::Mouse(mouse::Event::CursorMoved { position: Point::ORIGIN }),
                layout::Layout::new(&node),
                mouse::Cursor::Unavailable,
                &renderer,
                &mut clipboard::Null,
                &mut cosmic::iced::core::Shell::new(&mut messages),
                &Rectangle::new(Point::new(0.0, view_top), Size::new(WIDTH, 500.0)),
            );
            expanded.above(&long.id).map(std::cell::Cell::get)
        };
        // Its top in view, at the top of the view, and scrolled out.
        assert_eq!(seen_from(800.0), Some(0.0));
        assert_eq!(seen_from(1000.0), Some(0.0));
        assert_eq!(seen_from(1130.0), Some(130.0));
    }

    /// A note that says `text` and brings the emoji `cat`, whose picture
    /// is at [`CAT`].
    fn note_with_emoji(text: &str) -> Note {
        let own = content::Tagged::of([["emoji", "cat", CAT].map(String::from).as_slice()]);
        Note { content: content::parse_tagged(text, FEED_NOTE_MAX_CHARS, &own), ..note("") }
    }

    const CAT: &str = "https://i.example.com/cat.gif";

    /// A store that has the emoji at [`CAT`], or was told it can't be had.
    fn emoji_store(came: bool) -> ImageStore {
        let mut images = no_images();
        let request = ImageRequest { url: CAT.to_string(), shape: ImageShape::Emoji };
        images.begin(&request);
        let picture = LoadedImage::still(Handle::from_rgba(32, 32, vec![0; 32 * 32 * 4]), 128, 128);
        images.finish(request, if came { Ok(picture) } else { Err(Unfetched::for_good("404")) });
        images
    }

    #[test]
    fn an_emoji_of_the_notes_own_makes_its_row_no_taller_before_or_after_it_comes() {
        for (with, without) in [
            ("Ideas? :cat:", "Ideas? xx"),
            (":cat:", "xx"),
            (":cat::cat::cat: so many", "xxxxxx so many"),
            ("# A heading :cat:\nand a line :cat: under it", "# A heading xx\nand a line xx under it"),
            ("| a | b |\n|---|---|\n| :cat: | two |", "| a | b |\n|---|---|\n| xx | two |"),
        ] {
            let (with, without) = (note_with_emoji(with), note(without));
            let has_one = content::inline(&with.content.segments).any(|piece| matches!(piece, content::Segment::Emoji(_)));
            assert!(has_one, "{with:?}");
            for (size, width) in [(10, 394.0), (13, 614.0), (24, 614.0)] {
                let plain = measured_height_with(&without, &no_images(), size, width);
                // On its way, and here: the same row, as tall as one that
                // says two letters in its place.
                assert_eq!(measured_height_with(&with, &no_images(), size, width), plain, "{with:?} at {size}");
                assert_eq!(measured_height_with(&with, &emoji_store(true), size, width), plain, "{with:?} at {size}");
                let estimated = estimated_note_height(&with, RowSizes::new(size), width, false);
                assert!((estimated - plain).abs() <= plain * 0.3, "{with:?} at {size}: {estimated} for {plain}");
            }
        }
    }

    #[test]
    fn an_emoji_whose_picture_cant_be_had_is_written_as_it_was() {
        // A line that the emoji fit on and their short codes do not: the
        // row is a line taller once the picture is known not to come.
        let said = note_with_emoji(&":cat:".repeat(30));
        let waiting = measured_height_with(&said, &no_images(), SIZE, WIDTH);
        let failed = measured_height_with(&said, &emoji_store(false), SIZE, WIDTH);
        assert!(failed > waiting, "{failed} against {waiting}");
        // And an emoji leads nowhere.
        assert!(said.content.segments.iter().filter_map(NoteLink::of).next().is_none());
    }
}
