// SPDX-License-Identifier: MIT

//! What a note says, taken apart for showing: plain text, links, mentions of
//! people, hashtags, the images and the videos it carries, the notes it
//! quotes, and the web page it is shown a preview of.
//!
//! What stands in the text for an image, a video or a quoted note is an
//! address, and each is shown for what it is, where it was linked or
//! named, between the text before it and the text after
//! ([`Segment::Picture`], [`Segment::Video`], [`Segment::Quote`]): what
//! a note says is shown in the order it was written. So is the preview
//! of a page it links to, under the line that links to it
//! ([`Segment::Preview`]).
//!
//! What a link is is told by how its address ends, and by what the note
//! says of it in a NIP-92 `imeta` tag (see [`Attachment`]): a link the note
//! calls a video is one, whatever its address looks like. A link to a
//! YouTube video is a video too (see [`crate::youtube`]), though what is
//! at its address is a page.
//!
//! The text is split by `nostr`'s own parser, so what counts as a URL, a
//! `nostr:` URI or a hashtag is what the rest of the ecosystem agrees on.
//!
//! A note may bring emoji of its own (NIP-30): a tag names a short code
//! and where its picture is, and `:shortcode:` in the text stands for
//! that picture (see [`CustomEmoji`]). Only a code the note itself has a
//! tag for is one: any other is the text it is.
//!
//! Before that, what the note marks as Markdown is taken for what it is
//! (see [`markdown`]): the text comes here as runs, each in one style,
//! and each run is read for its links, mentions and hashtags. A note that
//! marks nothing is one run, and is read as it always was.

use std::borrow::Cow;
use std::collections::HashMap;

use nostr_sdk::prelude::{EventId, Nip21, NostrParser, PublicKey, RelayUrl, ToBech32, Token, Url};

use crate::blurhash::Blurhash;
use crate::http;
use crate::nostr::app::AppLink;
use crate::nostr::article::ArticleLink;
use crate::nostr::domains;
use crate::nostr::markdown::{self, Block, Run, Style};
use crate::nostr::outbox::Whereabouts;
use crate::nostr::site::SiteLink;
use crate::nostr::stream::StreamLink;
use crate::youtube;

/// How much of a note a feed row shows, in characters, until it is asked
/// for the rest. A long note is cut here, and what it says in full is
/// kept beside what is shown of it (see [`Content::whole`]).
pub const FEED_NOTE_MAX_CHARS: usize = 600;

/// How long a link's label may be before it is cut, as in Vega.
const LINK_LABEL_MAX_CHARS: usize = 50;

/// How many characters of a `note1…`/`naddr1…` stand for the whole of it.
const REFERENCE_CHARS: usize = 12;

/// How many of a note's images a feed row shows.
const MAX_NOTE_IMAGES: usize = 4;

/// How many of a note's videos a feed row gives room to.
const MAX_NOTE_VIDEOS: usize = 4;

/// How many of the notes a note quotes are shown under it.
pub const MAX_NOTE_QUOTES: usize = 3;

/// How many of the web pages a note links to are shown a preview of under
/// it: the last ones it links to.
pub const MAX_NOTE_PREVIEWS: usize = 2;

/// How many of an article's pictures are shown where they are linked:
/// each is fetched when the article is opened.
const MAX_ARTICLE_IMAGES: usize = 40;

/// How many notes deep quoting is shown: a note in a note in the note of a
/// row, and no further. A note quoted deeper than that shows as a link:
/// quoting has no end of its own.
pub const QUOTE_DEPTH: usize = 2;

/// The file extensions of the pictures that can be decoded and shown.
const IMAGE_EXTENSIONS: [&str; 7] = ["jpg", "jpeg", "png", "gif", "webp", "bmp", "svg"];

/// The file extensions of the videos that are played in their row: files
/// of pictures and sound, whatever is in them. Whether this machine can
/// decode one is found out when it is played.
const VIDEO_EXTENSIONS: [&str; 7] = ["mp4", "webm", "mov", "mkv", "m4v", "ogv", "avi"];

/// The file extensions of what is plainly not a web page: nothing with a
/// title to preview it by, and not worth asking.
const FILE_EXTENSIONS: [&str; 10] = ["svg", "avif", "heic", "tiff", "m3u8", "pdf", "zip", "gz", "json", "txt"];

/// The file extensions of sound alone, which is played where it is
/// linked to, as a video is, in less room: it has nothing to show.
const AUDIO_EXTENSIONS: [&str; 8] = ["mp3", "m4a", "ogg", "oga", "opus", "wav", "flac", "aac"];

/// How wide a mention is counted as, when counting what a note shows: about
/// what a name takes, whoever it turns out to be.
const MENTION_CHARS: usize = 16;

/// How wide an emoji of the note's own is counted as: its picture is
/// about as wide as two letters, whatever its short code is.
const EMOJI_CHARS: usize = 2;

/// How many emoji of its own a note is taken at its word for: more tags
/// than that are not read.
const MAX_NOTE_EMOJI: usize = 200;

/// How many characters of text four of code take the room of: its
/// letters are all as wide as the widest.
const CODE_CHARS_PER_FOUR: usize = 5;

/// What a note says where it names a site without the `https://`
/// before it, and how the text it says it in is set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsWritten {
    pub text: String,
    pub style: Style,
}

/// One piece of a note, in reading order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    /// Plain text, line breaks included.
    Text(String),
    /// Text the note marks as something else than plain: bold, slanted,
    /// struck out, code, or quoted (see [`markdown`]). Without its marks.
    Styled { text: String, style: Style },
    /// A web link: where it goes, and the shorter text that stands for it.
    /// `written` is what the note says there, of a site it names without
    /// the `https://` before it (see [`domains`]): what the name is
    /// shown as again if no host goes by it.
    Link { url: String, label: String, written: Option<AsWritten> },
    /// Someone mentioned by key (`nostr:npub1…`, `nostr:nprofile1…`). Shown
    /// by name once their profile is known.
    Mention(PublicKey),
    /// A hashtag, without its `#`.
    Hashtag(String),
    /// An emoji of the note's own, where its short code stood (NIP-30).
    Emoji(CustomEmoji),
    /// An addressable event that is nothing shown here (`naddr1…`), as
    /// the short form of its address. Not something this client opens.
    Reference(String),
    /// A picture, where it was linked, between what is before it and
    /// what is after: which of [`Content::images`] it is.
    Picture(usize),
    /// A video, or what is sound alone, likewise: which of
    /// [`Content::videos`] it is.
    Video(usize),
    /// An app (NIP-89), where it was named, likewise: which of
    /// [`Content::apps`] it is. It shows there as its card.
    App(usize),
    /// A note that is quoted, where it was named, likewise: which of
    /// [`Content::quotes`] it is. It shows there as its card, or as the
    /// link it is if it is not at hand.
    Quote(usize),
    /// An article (NIP-23), where it was named, likewise: which of
    /// [`Content::articles`] it is.
    Article(usize),
    /// A website kept on Nostr (NIP-5A), where it was named, likewise:
    /// which of [`Content::sites`] it is.
    Site(usize),
    /// A live stream (NIP-53), where it was named, likewise: which of
    /// [`Content::streams`] it is.
    Stream(usize),
    /// The preview of a web page, under the line that links to the page:
    /// which of [`Content::previews`] it is. The link itself stays in
    /// that line.
    Preview(usize),
    /// What stands apart from the text, between what is before it and
    /// what is after: lines of code, a rule, a table, whose cells are
    /// pieces like these (see [`markdown`]).
    Block(Block<Vec<Segment>>),
}

impl Segment {
    /// Whether this stands apart from the text, between what is before
    /// it and what is after, rather than in a line of it.
    pub fn stands_apart(&self) -> bool {
        matches!(
            self,
            Self::Block(_)
                | Self::Picture(_)
                | Self::Video(_)
                | Self::App(_)
                | Self::Quote(_)
                | Self::Article(_)
                | Self::Site(_)
                | Self::Stream(_)
                | Self::Preview(_)
        )
    }

    /// What this piece says as plain words, `named` saying who a mention
    /// is of. What stands apart has a space on either side.
    pub fn words(&self, named: &dyn Fn(&PublicKey) -> String) -> String {
        match self {
            Self::Text(text) | Self::Styled { text, .. } => text.clone(),
            Self::Link { label, .. } | Self::Reference(label) => label.clone(),
            Self::Mention(person) => named(person),
            Self::Hashtag(tag) => format!("#{tag}"),
            Self::Emoji(emoji) => emoji.written(),
            Self::Block(Block::Code(code)) => format!(" {code} "),
            Self::Block(Block::Rule)
            | Self::Picture(_)
            | Self::Video(_)
            | Self::App(_)
            | Self::Quote(_)
            | Self::Article(_)
            | Self::Site(_)
            | Self::Stream(_)
            | Self::Preview(_) => " ".to_string(),
            Self::Block(block @ (Block::Table(_) | Block::Quote(_))) => {
                let cells = block.cells().map(|cell| cell.iter().map(|piece| piece.words(named)).collect::<String>());
                format!(" {} ", cells.collect::<Vec<_>>().join(" "))
            }
        }
    }
}

/// Every piece of `segments` that stands in a line of text: those in the
/// cells of its tables and in what it quotes too, each where it stands.
pub fn inline(segments: &[Segment]) -> impl Iterator<Item = &Segment> {
    segments.iter().flat_map(|segment| -> Box<dyn Iterator<Item = &Segment>> {
        match segment {
            Segment::Block(block @ (Block::Table(_) | Block::Quote(_))) => Box::new(block.cells().flatten()),
            other => Box::new(std::iter::once(other)),
        }
    })
}

/// Another note a note quotes: one it names by its address in the text
/// (`nostr:note1…`, `nevent1…`). Shown where it was named, as the note it
/// is when that is at hand, and as a link to it when it isn't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    /// Which note.
    pub id: EventId,
    /// Who wrote it and a relay that has it, when the address says: what
    /// finds a note that is not at hand.
    pub author: Option<PublicKey>,
    pub relay: Option<RelayUrl>,
    /// The short form of its address, which stands for it where the note
    /// itself can't.
    pub label: String,
}

impl Quote {
    /// Where the note is, as far as its address says, for looking where
    /// the account's own relays don't have it.
    pub fn whereabouts(&self) -> Whereabouts {
        Whereabouts { author: self.author, relay: self.relay.clone() }
    }
}

/// An image a note carries: a link to a picture, shown under the text
/// rather than in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteImage {
    pub url: String,
    /// The short text that stands for the address, if the picture can't be
    /// shown.
    pub label: String,
    /// Its size in pixels, when the note says (NIP-92 `imeta`). Lets the row
    /// keep room for it before it has loaded.
    pub size: Option<(u32, u32)>,
    /// What stands for it in that room until it has, when the note says
    /// (its `blurhash` there).
    pub blur: Option<Blurhash>,
}

/// A video a note carries: a link to one, played under the text rather
/// than followed from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteVideo {
    pub url: String,
    /// The short text that stands for the address, beside its play button.
    pub label: String,
    /// Its size in pixels, when the note says: the proportions of the room
    /// it is given.
    pub size: Option<(u32, u32)>,
    /// The pictures that may stand for it until it plays, the likeliest
    /// first: the one the note names, or those YouTube keeps. The first
    /// that can be had does.
    pub posters: Vec<String>,
    /// It is a page that shows a video (YouTube's), not a file: what it
    /// is called is the page's to say, and what there is to play of it
    /// has to be found.
    pub page: bool,
    /// It is sound alone: played as a video is, and by the same bar, with
    /// no room over it for pictures it does not have.
    pub sound: bool,
}

/// What a note says of something it links to, in a NIP-92 `imeta` tag:
/// `["imeta", "url https://…", "m video/mp4", "dim 1920x1080", …]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attachment {
    /// The address it is said of, as it stands in the note.
    pub url: String,
    /// What kind of thing is there, as a media type (`m`).
    pub kind: Option<String>,
    /// Its size in pixels (`dim`).
    pub size: Option<(u32, u32)>,
    /// A picture that stands for it (`image`, or else `thumb`), if it is
    /// one that would be fetched.
    pub picture: Option<String>,
    /// What stands for it until it is fetched (`blurhash`), if it is
    /// one that can be drawn.
    pub blur: Option<Blurhash>,
}

/// An emoji a note, a reaction or a profile brings with it (NIP-30): a
/// picture, and the short code that stands for it where it is written,
/// between colons. `["emoji", "soapbox", "https://…/soapbox.png"]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CustomEmoji {
    /// Its short code, without the colons.
    pub shortcode: String,
    /// Where its picture is.
    pub url: String,
}

impl CustomEmoji {
    /// What one `emoji` tag names. `None` if it is not such a tag, if its
    /// short code is not one (letters, digits, `_` and `-`), or if its
    /// picture is not on the web.
    pub fn named(tag: &[String]) -> Option<Self> {
        let [name, shortcode, url, ..] = tag else {
            return None;
        };
        let is_code = !shortcode.is_empty() && shortcode.chars().all(is_shortcode_char);
        if name != "emoji" || !is_code {
            return None;
        }
        let url = Url::parse(url.trim()).ok().filter(|url| matches!(url.scheme(), "http" | "https"))?;
        Some(Self { shortcode: shortcode.clone(), url: url.to_string() })
    }

    /// The one of `known` that `written` is, if it is the short code of
    /// one between colons and nothing else, as a reaction is.
    pub fn alone<'a>(written: &str, known: &'a [Self]) -> Option<&'a Self> {
        let code = written.trim().strip_prefix(':')?.strip_suffix(':')?;
        known.iter().find(|emoji| emoji.shortcode == code)
    }

    /// As it is written: its short code between colons.
    pub fn written(&self) -> String {
        format!(":{}:", self.shortcode)
    }

    /// `text`, taken apart at the emoji of `known` written in it: the
    /// text between them, and each of them, in the order they stand.
    /// Text with none in it is one piece, and nothing is none.
    pub fn pieces<'a, 'b>(text: &'b str, known: &'a [Self]) -> Vec<Written<'a, 'b>> {
        let mut pieces = Vec::new();
        let mut rest = text;
        while let Some((before, emoji, after)) = first_emoji(rest, known) {
            if !before.is_empty() {
                pieces.push(Written::Text(before));
            }
            pieces.push(Written::Emoji(emoji));
            rest = after;
        }
        if !rest.is_empty() {
            pieces.push(Written::Text(rest));
        }
        pieces
    }

    /// `text` without the emoji of `known` written in it, and without
    /// the blank space they leave at its ends or doubled inside it: what
    /// stands for it where there is no room for a picture. As it is, if
    /// it has none, or is nothing but them.
    pub fn left_out<'b>(text: &'b str, known: &[Self]) -> Cow<'b, str> {
        let pieces = Self::pieces(text, known);
        if !pieces.iter().any(|piece| matches!(piece, Written::Emoji(_))) {
            return Cow::Borrowed(text);
        }
        let words: String = pieces
            .iter()
            .map(|piece| match piece {
                Written::Text(text) => *text,
                Written::Emoji(_) => " ",
            })
            .collect();
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        if words.is_empty() { Cow::Borrowed(text) } else { Cow::Owned(words) }
    }
}

/// A piece of text that may have emoji of its writer's own in it (see
/// [`CustomEmoji::pieces`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written<'a, 'b> {
    Text(&'b str),
    Emoji(&'a CustomEmoji),
}

/// Whether a short code may have `c` in it. NIP-30 says letters, digits
/// and `_`; `-` is in many that are in use.
fn is_shortcode_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// The first emoji of `known` written in `text`, with the text before it
/// and the text after.
fn first_emoji<'a, 'b>(text: &'b str, known: &'a [CustomEmoji]) -> Option<(&'b str, &'a CustomEmoji, &'b str)> {
    let mut from = 0;
    while let Some(opens) = text[from..].find(':').map(|at| from + at) {
        let after = &text[opens + 1..];
        let length = after.find(|c: char| !is_shortcode_char(c)).unwrap_or(after.len());
        let closed = after[length..].starts_with(':');
        match known.iter().find(|emoji| closed && emoji.shortcode == after[..length]) {
            Some(emoji) => return Some((&text[..opens], emoji, &after[length + 1..])),
            // The colon that did not close a code may open the next.
            None => from = opens + 1 + length,
        }
    }
    None
}

/// What a note's tags say of what is in its text: of what it links to,
/// and which emoji are its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tagged {
    /// What it says of what it links to (NIP-92).
    pub attached: Vec<Attachment>,
    /// The emoji it brings (NIP-30), each short code once.
    pub emoji: Vec<CustomEmoji>,
}

impl Tagged {
    /// What `tags` say.
    pub fn of<'a>(tags: impl IntoIterator<Item = &'a [String]>) -> Self {
        let mut tagged = Self::default();
        for tag in tags {
            if let Some(attached) = imeta(tag) {
                tagged.attached.push(attached);
            } else if let Some(emoji) = CustomEmoji::named(tag)
                && tagged.emoji.len() < MAX_NOTE_EMOJI
                && !tagged.emoji.iter().any(|known| known.shortcode == emoji.shortcode)
            {
                tagged.emoji.push(emoji);
            }
        }
        tagged
    }
}

/// The text of a note that was cut, all of it: what its row shows once
/// it is asked for the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Whole {
    pub segments: Vec<Segment>,
    /// As [`Content::line_chars`], of all the text.
    pub line_chars: Vec<usize>,
}

/// A note's content, parsed, and cut to what a feed row shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Content {
    /// The text, cut if it is long.
    pub segments: Vec<Segment>,
    /// All of the text, if `segments` is cut. What is set aside from the
    /// text is the same either way: none of it is cut.
    pub whole: Option<Whole>,
    /// The images, in the order they were linked. Their addresses are not
    /// in `segments`: each stands there as a [`Segment::Picture`], where
    /// it was linked, but for those past where the text is cut and those
    /// in a table, which show under the text
    /// ([`images_under`](Self::images_under)).
    pub images: Vec<NoteImage>,
    /// The videos, likewise ([`Segment::Video`],
    /// [`videos_under`](Self::videos_under)).
    pub videos: Vec<NoteVideo>,
    /// The notes it quotes, in the order they were named, each once. Their
    /// addresses are not in `segments` either: each of those a row shows
    /// stands there as a [`Segment::Quote`], where it was first named,
    /// but for those named past where the text is cut and those in a
    /// table, which show under the text
    /// ([`quote_is_under`](Self::quote_is_under)).
    pub quotes: Vec<Quote>,
    /// The articles it names by their addresses (`nostr:naddr1…`),
    /// likewise ([`Segment::Article`]).
    pub articles: Vec<ArticleLink>,
    /// The websites kept on Nostr (NIP-5A) it names by their addresses,
    /// likewise ([`Segment::Site`]).
    pub sites: Vec<SiteLink>,
    /// The live streams it names by their addresses, each once, in the
    /// order they are named: shown as cards where they were named,
    /// likewise ([`Segment::Stream`]).
    pub streams: Vec<StreamLink>,
    /// The apps (NIP-89) it names by their addresses, each once, and no
    /// more than [`MAX_NOTE_QUOTES`] of them: those its row shows. Each
    /// stands in `segments` as a [`Segment::App`], where it was named, as
    /// a picture does ([`apps_under`](Self::apps_under)). One named again,
    /// and one more than are shown, stand there as the short form of
    /// their address.
    pub apps: Vec<AppLink>,
    /// How many characters each line of the shown text has, links and
    /// mentions counted as shown. What a row's height is estimated from
    /// before it has been laid out.
    pub line_chars: Vec<usize>,
    /// The web pages shown a preview of, in the order the note links to
    /// them: the last it links to, each once, and no more than
    /// [`MAX_NOTE_PREVIEWS`] of them. Their links stay where they are in
    /// the text, and each preview stands in `segments` as a
    /// [`Segment::Preview`], under the line that links to its page (the
    /// last that does), as in Jumble; but for those linked to past where
    /// the text is cut and those in a table, which show under the text
    /// ([`previews_under`](Self::previews_under)).
    pub previews: Vec<String>,
    /// The first address it links to that is not a picture's: a video's,
    /// or anything else on the web. What the key that plays a note's
    /// video is for (see [`crate::handlers::keys`]): a picture is shown
    /// where it is, and has no use for a key.
    pub first_link: Option<String>,
    /// The passage it marks in something its author read, if it is a
    /// highlight (NIP-84): what it says is then what they said of it.
    pub highlight: Option<Highlight>,
}

/// How much of the passage a highlight marks is shown: a highlight is a
/// passage, and a chapter marked whole is cut.
pub const HIGHLIGHT_MAX_CHARS: usize = 1_000;

/// How much is shown of what a highlight is from, where that is said in
/// words and not by an address.
const SOURCE_MAX_CHARS: usize = 60;

/// A passage somebody marked in something they read, and where that is
/// (NIP-84).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Highlight {
    /// The passage, as it was marked, as far as it is shown. Empty where
    /// what was marked is no text.
    pub text: String,
    /// Where it is from, as far as the highlight says, unless that is a
    /// note: a note is among those it [quotes](Content::quotes), and
    /// shows as one.
    pub source: Option<Source>,
}

/// Where a highlighted passage is from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A page on the web: its address, and what stands for it.
    Web { url: String, label: String },
    /// An article (NIP-23): who wrote it.
    Article { author: PublicKey },
    /// Something said in words: a book, a talk.
    Named(String),
}

/// The text that stands for a link: its host and path, without the scheme,
/// the query or a leading `www.`, cut if it is still long.
pub(crate) fn link_label(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    let host = host.strip_prefix("www.").unwrap_or(host);
    let path = if url.path() == "/" { "" } else { url.path() };
    let label = format!("{host}{path}");
    match label.char_indices().nth(LINK_LABEL_MAX_CHARS) {
        Some(_) => {
            let head: String = label.chars().take(LINK_LABEL_MAX_CHARS - 1).collect();
            format!("{head}\u{2026}")
        }
        None => label,
    }
}

/// What stands for a link the note gives a `label` of its own: the
/// label, and after it where the link goes, unless the label says so
/// itself. A label can say anything, and a click on it opens the address:
/// which site that is on is not left to the label. With no label, the
/// address made short, as for any link.
fn labelled(url: &Url, label: Option<&str>) -> String {
    let Some(label) = label.map(str::trim).filter(|label| !label.is_empty()) else {
        return link_label(url);
    };
    let host = url.host_str().unwrap_or_default();
    let host = host.strip_prefix("www.").unwrap_or(host);
    if label.to_lowercase().contains(&host.to_lowercase()) { label.to_string() } else { format!("{label} ({host})") }
}

/// Whether the path of `url` ends in one of `extensions`.
fn has_extension(url: &Url, extensions: &[&str]) -> bool {
    url.path().rsplit_once('.').is_some_and(|(_, extension)| extensions.iter().any(|known| extension.eq_ignore_ascii_case(known)))
}

/// Whether `url` is a picture this client can fetch and show: an `https`
/// address (nothing else is fetched) whose path ends like a picture's,
/// or that the note calls one (`said`).
fn is_image(url: &Url, said: Option<&Attachment>) -> bool {
    let called_one = said.and_then(|said| said.kind.as_deref()).is_some_and(http::is_image);
    url.scheme() == "https" && (has_extension(url, &IMAGE_EXTENSIONS) || called_one)
}

/// Whether `address` is that of something played here, going by the
/// address alone: a video (see [`is_video`]), or a playlist, which is
/// what a live stream is had as (see [`crate::video::is_playlist`]).
pub fn is_played(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| url.scheme() == "https" && (is_video(&url, None) || crate::video::is_playlist(address)))
}

/// Whether `url` is a video this client can fetch and play: an `https`
/// address (nothing else is fetched) whose path ends like a video's, that
/// the note calls one (`said`), or that is a YouTube video's.
fn is_video(url: &Url, said: Option<&Attachment>) -> bool {
    let called_one = said.and_then(|said| said.kind.as_deref()).is_some_and(http::is_video);
    url.scheme() == "https" && (has_extension(url, &VIDEO_EXTENSIONS) || called_one || youtube::video(url).is_some())
}

/// Whether `url` is sound this client can fetch and play: an `https`
/// address (nothing else is fetched) that the note calls sound (`said`),
/// or, the note not calling it a video, whose path ends like a sound
/// file's. What the note calls it comes first: `.ogg` and `.webm` end
/// either.
fn is_audio(url: &Url, said: Option<&Attachment>) -> bool {
    let kind = said.and_then(|said| said.kind.as_deref());
    let called_sound = kind.is_some_and(http::is_audio);
    let called_video = kind.is_some_and(http::is_video);
    url.scheme() == "https" && (called_sound || (!called_video && has_extension(url, &AUDIO_EXTENSIONS)))
}

/// Whether `url` may be a web page that can be asked what it says of
/// itself: an `https` address (nothing else is fetched) whose path doesn't
/// end like a file's.
fn may_be_page(url: &Url) -> bool {
    url.scheme() == "https"
        && ![&IMAGE_EXTENSIONS[..], &VIDEO_EXTENSIONS, &AUDIO_EXTENSIONS, &FILE_EXTENSIONS]
            .iter()
            .any(|extensions| has_extension(url, extensions))
}

/// The first characters of a bech32 address, standing for all of it.
pub(crate) fn short_reference(bech32: &str) -> String {
    let head: String = bech32.chars().take(REFERENCE_CHARS).collect();
    format!("{head}\u{2026}")
}

/// The note `id` as one quoted, written by `author` and to be found at
/// `relay`, as far as its address says.
fn quote(id: EventId, author: Option<PublicKey>, relay: Option<RelayUrl>) -> Quote {
    // The note's address, as everywhere else: not the start of the longer
    // `nevent1…`, which is the same note with hints.
    let Ok(note) = id.to_bech32();
    Quote { id, author, relay, label: short_reference(&note) }
}

/// What a `nostr:` URI stands for in a note.
enum Named {
    /// Something that shows in the text, where it was written.
    Inline(Segment),
    /// Another note, which shows as its card where it was named.
    Quote(Quote),
    /// An article, likewise.
    Article(ArticleLink),
    /// A website kept on Nostr, likewise.
    Site(SiteLink),
    /// A live stream, likewise.
    Stream(StreamLink),
    /// An app, likewise.
    App(AppLink),
}

/// What the `nostr:` URI `uri` stands for.
fn named(uri: Nip21) -> Named {
    match uri {
        Nip21::Pubkey(public_key) => Named::Inline(Segment::Mention(public_key)),
        Nip21::Profile(profile) => Named::Inline(Segment::Mention(profile.public_key)),
        Nip21::EventId(id) => Named::Quote(quote(id, None, None)),
        Nip21::Event(event) => Named::Quote(quote(event.event_id, event.author, event.relays.into_iter().next())),
        Nip21::Coordinate(coordinate) => {
            let label = coordinate.to_bech32().map_or_else(|_| "naddr1\u{2026}".to_string(), |naddr| short_reference(&naddr));
            if let Some(site) = SiteLink::at(coordinate.clone(), label.clone()) {
                return Named::Site(site);
            }
            if let Some(app) = AppLink::at(&coordinate, label.clone()) {
                return Named::App(app);
            }
            if let Some(stream) = StreamLink::at(coordinate.clone(), label.clone()) {
                return Named::Stream(stream);
            }
            match ArticleLink::at(coordinate, label.clone()) {
                Some(article) => Named::Article(article),
                None => Named::Inline(Segment::Reference(label)),
            }
        }
    }
}

/// Builds a [`Content`], counting what it shows and stopping at a limit.
struct Builder<'a> {
    content: Content,
    /// What the note says of what it links to.
    attached: &'a [Attachment],
    /// The emoji the note brings.
    emoji: &'a [CustomEmoji],
    /// Characters still allowed.
    room: usize,
    /// The limit was reached: nothing more is added.
    full: bool,
    /// Something was just set aside. The blank space after it closes the
    /// gap it left, rather than adding to the blank space before it.
    gap: bool,
    /// It is an article that is read (see [`parse_article`]): its
    /// pictures stand where they are, and no page it links to is
    /// previewed.
    prose: bool,
    /// A cell of a table is being read: nothing stands apart in one.
    in_cell: bool,
    /// How many times each page that may be previewed was linked to so
    /// far.
    linked: HashMap<String, usize>,
    /// The pages that are previewed, as an earlier reading found them,
    /// each with how many times the note links to it: the preview of one
    /// stands under the line that links to it the last time.
    cards: &'a [(String, usize)],
    /// The previews that stand under the line being read, once it ends:
    /// which of `cards` each is of.
    waiting: Vec<usize>,
}

impl<'a> Builder<'a> {
    fn new(max_chars: usize, tagged: &'a Tagged) -> Self {
        Self {
            content: Content { line_chars: vec![0], ..Content::default() },
            attached: &tagged.attached,
            emoji: &tagged.emoji,
            room: max_chars,
            full: false,
            gap: false,
            prose: false,
            in_cell: false,
            linked: HashMap::new(),
            cards: &[],
            waiting: Vec::new(),
        }
    }

    /// Whether `space`, the blank space or the line break that follows
    /// something set aside, would only repeat what stands before it: the
    /// text so far ends the same way, or there is none.
    fn repeats(&self, space: char) -> bool {
        match self.content.segments.last() {
            Some(Segment::Text(before) | Segment::Styled { text: before, .. }) => before.ends_with(space),
            Some(apart) if apart.stands_apart() => true,
            None => true,
            Some(_) => false,
        }
    }

    /// What the note says of `url`, if it says anything.
    fn said_of(&self, url: &Url) -> Option<&'a Attachment> {
        self.attached.iter().find(|said| said.url == url.as_str())
    }

    /// Stand `media`, a picture, a video or an app that was just kept,
    /// where it was linked: between the text before it and the text
    /// after, in the order they were written. Not past where the text is cut, nor in a
    /// cell of a table, which has no room for it: there it is kept all
    /// the same, and shows under the text.
    fn place(&mut self, media: Segment) {
        if !self.full && !self.in_cell {
            self.stand_apart(media);
        }
    }

    /// Keep an image, and stand it where it was linked (see
    /// [`Self::place`]). Images take none of the room text does, so a
    /// picture at the end of a long note is still shown.
    fn image(&mut self, url: &Url) {
        let most = if self.prose { MAX_ARTICLE_IMAGES } else { MAX_NOTE_IMAGES };
        if self.content.images.len() >= most {
            return;
        }
        let said = self.said_of(url);
        let (size, blur) = (said.and_then(|said| said.size), said.and_then(|said| said.blur.clone()));
        self.content.images.push(NoteImage { url: url.to_string(), label: link_label(url), size, blur });
        self.place(Segment::Picture(self.content.images.len() - 1));
    }

    /// Keep a video, as an image is, and stand it where it was linked;
    /// or what is `sound` alone, which is played as one is.
    fn video(&mut self, url: &Url, sound: bool) {
        if self.content.videos.len() >= MAX_NOTE_VIDEOS {
            return;
        }
        let which = self.content.videos.len();
        self.keep_video(url, sound);
        self.place(Segment::Video(which));
    }

    /// The video at `url`, kept as what the note says of it and what is
    /// known of where it is.
    fn keep_video(&mut self, url: &Url, sound: bool) {
        let (said, hosted) = (self.said_of(url), youtube::video(url));
        let (url, label) = (url.to_string(), link_label(url));
        self.content.videos.push(match hosted {
            // What YouTube shows is YouTube's to describe.
            Some(hosted) => NoteVideo { url, label, size: hosted.size, posters: hosted.posters(), page: true, sound: false },
            // Sound has no size, and no picture to stand for it.
            None if sound => NoteVideo { url, label, size: None, posters: Vec::new(), page: false, sound: true },
            None => NoteVideo {
                url,
                label,
                size: said.and_then(|said| said.size),
                posters: said.and_then(|said| said.picture.clone()).into_iter().collect(),
                page: false,
                sound: false,
            },
        });
    }

    /// Keep a quoted note, unless it is kept already, and stand it where
    /// it was named (see [`Self::place`]). Like images, quotes take none
    /// of the room text does.
    fn quote(&mut self, quote: Quote) {
        if !self.content.quotes.iter().any(|known| known.id == quote.id) {
            self.content.quotes.push(quote);
            self.place_shown(self.content.quotes.len() - 1, Segment::Quote);
        }
    }

    /// Stand the `which`th of the notes, the articles or the websites
    /// the note names where it was named (see [`Self::place`]), if it is
    /// one of those a row shows.
    fn place_shown(&mut self, which: usize, named: fn(usize) -> Segment) {
        if which < MAX_NOTE_QUOTES {
            self.place(named(which));
        }
    }

    /// Set an article aside, as a quoted note is.
    fn article(&mut self, article: ArticleLink) {
        let same = |known: &ArticleLink| known.author == article.author && known.identifier == article.identifier;
        if !self.content.articles.iter().any(same) {
            self.content.articles.push(article);
            self.place_shown(self.content.articles.len() - 1, Segment::Article);
        }
    }

    /// Set a website aside, as an article is.
    fn site(&mut self, site: SiteLink) {
        let same = |known: &SiteLink| known.author == site.author && known.identifier == site.identifier;
        if !self.content.sites.iter().any(same) {
            self.content.sites.push(site);
            self.place_shown(self.content.sites.len() - 1, Segment::Site);
        }
    }

    /// Set a live stream aside, as a website is.
    fn stream(&mut self, stream: StreamLink) {
        let same = |known: &StreamLink| known.author == stream.author && known.identifier == stream.identifier;
        if !self.content.streams.iter().any(same) {
            self.content.streams.push(stream);
            self.place_shown(self.content.streams.len() - 1, Segment::Stream);
        }
    }

    /// Keep an app, and stand it where it was named, as a picture is
    /// (see [`Self::place`]). One that was named before, and one more
    /// than a row shows, stay in the text as the short form of their
    /// address, as far as the text is shown.
    fn app(&mut self, app: AppLink) {
        let known = self.content.apps.iter().any(|known| known.address == app.address);
        if known || self.content.apps.len() >= MAX_NOTE_QUOTES {
            if !self.full {
                self.whole(Segment::Reference(app.label.clone()), app.label.chars().count());
            }
            return;
        }
        self.content.apps.push(app);
        self.place(Segment::App(self.content.apps.len() - 1));
        self.gap = true;
    }

    /// The content, without the blank space the address of an image or of
    /// a quoted note left at either end of the text.
    fn finish(mut self) -> Content {
        // A line that ends with the text ends all the same; one the text
        // was cut in has its previews under the text, with the rest.
        if !self.full {
            self.stand_previews();
        }
        if let Some(Segment::Text(first)) = self.content.segments.first_mut() {
            *first = first.trim_start().to_string();
        }
        if let Some(Segment::Text(last)) = self.content.segments.last_mut() {
            last.truncate(last.trim_end().len());
        }
        self.content.segments.retain(|segment| !matches!(segment, Segment::Text(text) if text.is_empty()));
        while self.content.line_chars.len() > 1 && self.content.line_chars.last() == Some(&0) {
            self.content.line_chars.pop();
        }
        while self.content.line_chars.len() > 1 && self.content.line_chars.first() == Some(&0) {
            self.content.line_chars.remove(0);
        }
        self.content
    }

    /// Count `chars` more characters on the current line.
    fn count(&mut self, chars: usize) {
        if let Some(line) = self.content.line_chars.last_mut() {
            *line += chars;
        }
        self.room = self.room.saturating_sub(chars);
    }

    /// Add text in `style` to the last segment if that is text in the
    /// same, or start one.
    fn append(&mut self, text: &str, style: Style) {
        match self.content.segments.last_mut() {
            Some(Segment::Text(last)) if style.is_plain() => last.push_str(text),
            Some(Segment::Styled { text: last, style: same }) if *same == style => last.push_str(text),
            _ if style.is_plain() => self.content.segments.push(Segment::Text(text.to_string())),
            _ => self.content.segments.push(Segment::Styled { text: text.to_string(), style }),
        }
    }

    /// Mark the note as cut: an ellipsis, and nothing after it.
    fn cut(&mut self) {
        if let Some(Segment::Text(last)) = self.content.segments.last_mut() {
            last.truncate(last.trim_end().len());
        }
        // Under a block, it is a line of its own.
        if self.content.segments.last().is_some_and(Segment::stands_apart) {
            self.count(1);
        }
        self.append("\u{2026}", Style::default());
        self.full = true;
    }

    /// What one run of the note comes to.
    fn run(&mut self, run: Run) {
        match run {
            Run::Text { text, style } => self.read(&text, style),
            Run::Code { .. } if self.full => {}
            Run::Code { text, style } => {
                self.gap = false;
                self.text(&text, style);
            }
            Run::Link { url, label } => self.link(url, Some(&label), Style::default()),
            Run::Block(block) => self.block(block),
        }
    }

    /// What stands apart from the text: a rule; lines of code, as many as
    /// there is room for; a table, whole or not at all; what is quoted,
    /// as much of it as there is room for, as text is.
    fn block(&mut self, block: Block<Vec<Run>>) {
        self.gap = false;
        let chars = |runs: &[Run]| -> usize {
            runs.iter()
                .map(|run| match run {
                    Run::Text { text, .. } | Run::Code { text, .. } => text.chars().count(),
                    Run::Link { label, .. } => label.chars().count(),
                    Run::Block(_) => 0,
                })
                .sum()
        };
        match block {
            Block::Rule if !self.full => self.stand_apart(Segment::Block(Block::Rule)),
            Block::Code(code) if !self.full => {
                let wanted = code.chars().count();
                let fits: String = code.chars().take(self.room).collect();
                let fits = fits.trim_end();
                if !fits.is_empty() {
                    self.stand_apart(Segment::Block(Block::Code(fits.to_string())));
                }
                if wanted > self.room {
                    self.cut();
                }
                self.room = self.room.saturating_sub(wanted);
            }
            Block::Rule | Block::Code(_) => {}
            Block::Table(table) => {
                let wanted: usize = table.rows.iter().flatten().map(|cell| chars(cell)).sum();
                let fits = !self.full && wanted <= self.room;
                if !fits && !self.full {
                    self.cut();
                }
                // Its cells are read as the text is, for what is in them
                // and what they set aside, with all the room they want:
                // whether it fits was settled above.
                let room = std::mem::replace(&mut self.room, usize::MAX);
                let block = Block::Table(table).map(|cell| self.cell(cell));
                self.room = room.saturating_sub(usize::MAX - self.room);
                if fits {
                    self.stand_apart(Segment::Block(block));
                }
            }
            Block::Quote(quoted) => {
                // Read as the text is, in the room there is: it is cut
                // where the text would be. Past the cut, only for what
                // it sets aside.
                let shown = !self.full;
                let quoted = self.cell(quoted);
                if shown && !quoted.is_empty() {
                    self.stand_apart(Segment::Block(Block::Quote(quoted)));
                }
            }
        }
    }

    /// The pieces the runs of one cell of a table come to, or of what is
    /// quoted. Past the cut, none, and only what they set aside.
    fn cell(&mut self, runs: Vec<Run>) -> Vec<Segment> {
        let text = std::mem::take(&mut self.content.segments);
        let lines = std::mem::replace(&mut self.content.line_chars, vec![0]);
        self.gap = false;
        let was_in_cell = std::mem::replace(&mut self.in_cell, true);
        for run in runs {
            self.run(run);
        }
        self.in_cell = was_in_cell;
        self.gap = false;
        self.content.line_chars = lines;
        let mut cell = std::mem::replace(&mut self.content.segments, text);
        if let Some(Segment::Text(first)) = cell.first_mut() {
            *first = first.trim_start().to_string();
        }
        if let Some(Segment::Text(last)) = cell.last_mut() {
            last.truncate(last.trim_end().len());
        }
        cell.retain(|piece| !matches!(piece, Segment::Text(text) if text.is_empty()));
        cell
    }

    /// Set `apart`, which stands apart from the text, down after the text
    /// so far, which ends where it starts: the blank space before it is
    /// left out, and what follows it starts a line of its own.
    fn stand_apart(&mut self, apart: Segment) {
        // The line ends here: the previews of what it links to come
        // first.
        self.stand_previews();
        self.set_down(apart);
    }

    /// Set down the previews that wait for the line being read to end,
    /// which it does here: each stands apart, under the line. Not in a
    /// cell of a table, whose lines are not the text's.
    fn stand_previews(&mut self) {
        if self.in_cell {
            return;
        }
        for which in std::mem::take(&mut self.waiting) {
            self.set_down(Segment::Preview(which));
        }
    }

    /// What [`Self::stand_apart`] does with `apart`, once the line has
    /// ended.
    fn set_down(&mut self, apart: Segment) {
        while let Some(Segment::Text(last) | Segment::Styled { text: last, .. }) = self.content.segments.last_mut() {
            last.truncate(last.trim_end().len());
            if !last.is_empty() {
                break;
            }
            self.content.segments.pop();
        }
        while self.content.line_chars.len() > 1 && self.content.line_chars.last() == Some(&0) {
            self.content.line_chars.pop();
        }
        self.content.segments.push(apart);
        if self.content.line_chars.last().is_some_and(|chars| *chars > 0) {
            self.content.line_chars.push(0);
        }
    }

    /// Add text in `style`, as much of it as there is room for.
    fn text(&mut self, text: &str, style: Style) {
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 && !self.waiting.is_empty() && !self.in_cell {
                // The line ends, and the previews of what it links to
                // stand under it: they end it, and what follows starts
                // a line of its own, as after a picture.
                self.stand_previews();
                self.gap = true;
            } else if index > 0 {
                self.append("\n", style);
                self.content.line_chars.push(0);
            }
            let chars = line.chars().count();
            if chars > self.room {
                let fits: String = line.chars().take(self.room).collect();
                self.append(&fits, style);
                self.count(self.room);
                self.cut();
                return;
            }
            // Nothing is no text: a piece of it would stand after what
            // stands apart, and hide that from what follows.
            if !line.is_empty() {
                self.append(line, style);
            }
            // Code is wider than it is long.
            self.count(if style.code { (chars * CODE_CHARS_PER_FOUR).div_ceil(4) } else { chars });
        }
    }

    /// Add `text` in `style`, with the emoji of the note's own that are
    /// written in it each as the emoji it is.
    fn words(&mut self, text: &str, style: Style) {
        let mut rest = text;
        while !self.full
            && let Some((before, emoji, after)) = first_emoji(rest, self.emoji)
        {
            if !before.is_empty() {
                self.text(before, style);
            }
            if !self.full {
                self.whole(Segment::Emoji(emoji.clone()), EMOJI_CHARS);
            }
            rest = after;
        }
        if !self.full && !rest.is_empty() {
            self.text(rest, style);
        }
    }

    /// Read a run of the note's text, set in `style`, for what is in it:
    /// links, the people and the notes it names, hashtags, and the text
    /// between them.
    fn read(&mut self, text: &str, style: Style) {
        for token in NostrParser::new().parse(text) {
            let token = match token {
                Token::Url(url) => {
                    self.link(url, None, style);
                    continue;
                }
                token => token,
            };
            // What is set aside leaves its place in the text empty: the
            // space or the line breaks on either side of it are left once,
            // not twice.
            let was_gap = std::mem::take(&mut self.gap);
            match token {
                Token::Nostr(uri) => self.names(named(uri)),
                _ if self.full => {}
                Token::Whitespace if was_gap && self.repeats(' ') => self.gap = true,
                Token::LineBreak if was_gap && self.repeats('\n') => self.gap = true,
                Token::Text(text) => self.plain(text, style),
                Token::Whitespace => self.text(" ", style),
                Token::LineBreak => self.text("\n", style),
                Token::Hashtag(tag) => self.hashtag(tag, style),
                // Links were seen to above.
                Token::Url(_) => {}
            }
        }
    }

    /// Take in what a `nostr:` address in the note's text names. A note,
    /// an article, a website or a live stream is set aside, and leaves
    /// its place in the text empty; an app is set aside where it is; and
    /// anything else stays in the text, as a word of it.
    fn names(&mut self, named: Named) {
        match named {
            Named::Quote(quote) => {
                self.quote(quote);
                self.gap = true;
            }
            Named::Article(article) => {
                self.article(article);
                self.gap = true;
            }
            Named::Site(site) => {
                self.site(site);
                self.gap = true;
            }
            Named::Stream(stream) => {
                self.stream(stream);
                self.gap = true;
            }
            Named::App(app) => self.app(app),
            // Past the cut, only what is set aside is still looked
            // for: images, videos, quoted notes, and the page to
            // preview.
            Named::Inline(_) if self.full => {}
            Named::Inline(segment) => {
                let chars = match &segment {
                    Segment::Reference(label) => label.chars().count(),
                    _ => MENTION_CHARS,
                };
                self.whole(segment, chars);
            }
        }
    }

    /// Add the hashtag `tag`, as it was written in `style`.
    fn hashtag(&mut self, tag: &str, style: Style) {
        let tag = tag.trim_start_matches('#');
        // A number is a number: the second of something (`#2`), and no
        // subject anybody writes under.
        if tag.bytes().all(|byte| byte.is_ascii_digit()) {
            self.text(&format!("#{tag}"), style);
        } else {
            self.whole(Segment::Hashtag(tag.to_string()), tag.chars().count() + 1);
        }
    }

    /// Add `text`, in which nothing was found that a note's text is
    /// taken apart at, in `style`: with each site it names without the
    /// `https://` before it as the link that is (see [`domains`]).
    fn plain(&mut self, text: &str, style: Style) {
        let mut rest = text;
        while !self.full
            && let Some((before, name, after)) = domains::first(rest)
        {
            match Url::parse(&format!("https://{name}")) {
                Ok(url) => {
                    if !before.is_empty() {
                        self.words(before, style);
                    }
                    self.named_site(&url, AsWritten { text: name.to_string(), style });
                }
                // Not an address after all: as it is written.
                Err(_) => self.words(&rest[..before.len() + name.len()], style),
            }
            rest = after;
        }
        if !self.full && !rest.is_empty() {
            self.words(rest, style);
        }
    }

    /// A site the note names without `https://` before it, as `written`,
    /// which `url` is the address of: a link to it, standing in the text
    /// as its address made short, as any link does, and previewed under
    /// its line as any page linked to is. No picture or video is fetched
    /// for what its path ends in: a name is that of a site, and a file
    /// called so is far more often just called so.
    fn named_site(&mut self, url: &Url, written: AsWritten) {
        let card = if self.prose { None } else { self.card_of(url) };
        if self.content.first_link.is_none() {
            self.content.first_link = Some(url.to_string());
        }
        self.gap = false;
        if !self.full {
            let label = link_label(url);
            let chars = label.chars().count();
            self.whole(Segment::Link { url: url.to_string(), label, written: Some(written) }, chars);
            self.card_under(card);
        }
    }

    /// Have the page at `url` among those the note shows a preview of,
    /// if it may be one: the last pages linked to are the ones previewed,
    /// wherever in the note they are; one linked to again, where it last
    /// is. Which of the previews stands under the line this link is in,
    /// if one does: this is then the last time its page is linked to.
    fn card_of(&mut self, url: &Url) -> Option<usize> {
        if !may_be_page(url) {
            return None;
        }
        let page = url.to_string();
        let times = self.linked.entry(page.clone()).or_default();
        *times += 1;
        let card = self.cards.iter().position(|(card, last)| *card == page && last == times);
        let previews = &mut self.content.previews;
        previews.retain(|known| *known != page);
        previews.push(page);
        if previews.len() > MAX_NOTE_PREVIEWS {
            previews.remove(0);
        }
        card
    }

    /// Have the preview `card` stand under the line the link that was
    /// just added is in, if the link does stand there: not one that was
    /// cut, nor one in a table.
    fn card_under(&mut self, card: Option<usize>) {
        if let Some(which) = card.filter(|_| !self.full && !self.in_cell) {
            self.waiting.push(which);
        }
    }

    /// A link: to a video, to sound or to a picture, which is set aside,
    /// or to anywhere else, which stands in the text as its address made short,
    /// or as the `label` the note gives it. Where it stands among text in
    /// `style`, an address that is not followed is set so too.
    fn link(&mut self, url: Url, label: Option<&str>, style: Style) {
        let sound = is_audio(&url, self.said_of(&url));
        let video = sound || is_video(&url, self.said_of(&url));
        let picture = !video && is_image(&url, self.said_of(&url));
        let card = if video || picture || self.prose { None } else { self.card_of(&url) };
        // The first link is the first of all of the note, past where its
        // text is cut too: a video, or what a link in the text may be.
        if self.content.first_link.is_none() && (video || (!picture && matches!(url.scheme(), "http" | "https"))) {
            self.content.first_link = Some(url.to_string());
        }
        self.gap = false;
        if video {
            self.video(&url, sound);
            self.gap = true;
        } else if picture {
            self.image(&url);
            self.gap = true;
        } else if self.full {
        } else if matches!(url.scheme(), "http" | "https") {
            let label = labelled(&url, label);
            let chars = label.chars().count();
            self.whole(Segment::Link { url: url.to_string(), label, written: None }, chars);
            self.card_under(card);
        } else {
            // Other schemes are not followed, so they are not dressed as links.
            self.text(url.as_str(), style);
        }
    }

    /// Add a segment that is shown whole or not at all: a link cut in half
    /// would go somewhere else.
    fn whole(&mut self, segment: Segment, chars: usize) {
        if chars > self.room {
            self.cut();
        } else {
            self.content.segments.push(segment);
            self.count(chars);
        }
    }
}

/// Parse a note's `content`, cutting its text at `max_chars` characters of
/// what it shows. Of a note that is cut, all of the text is kept as well.
pub fn parse(content: &str, max_chars: usize) -> Content {
    parse_tagged(content, max_chars, &Tagged::default())
}

/// As [`parse`], of a note whose tags say `tagged` of what is in it.
pub fn parse_tagged(content: &str, max_chars: usize, tagged: &Tagged) -> Content {
    let (mut cut, was_cut, linked) = parse_up_to(content, max_chars, tagged, &[]);
    // Which pages are previewed is known once all of the note is read,
    // and where a preview stands is under the line that links to its
    // page the last time: so a note that has any is read again, knowing
    // them.
    let times = |page: &String| linked.get(page).copied().unwrap_or_default();
    let cards: Vec<(String, usize)> = cut.previews.iter().map(|page| (page.clone(), times(page))).collect();
    if !cards.is_empty() {
        (cut, _, _) = parse_up_to(content, max_chars, tagged, &cards);
    }
    if was_cut {
        // Read once more without a limit, for the text alone: what is
        // set aside is found past the cut the first time already.
        let (whole, _, _) = parse_up_to(content, usize::MAX, tagged, &cards);
        cut.whole = Some(Whole { segments: whole.segments, line_chars: whole.line_chars });
    }
    cut
}

/// What an article (NIP-23) says, all of it: `body` read as Markdown
/// proper, in which a line break in a paragraph is a space (see
/// [`markdown::runs_of_prose`]). Its pictures stand where they are
/// linked, between the paragraphs, and not under the text as a note's
/// do; and no page it links to is previewed under it: an article links
/// to many, and none of them is what it is about.
pub fn parse_article(body: &str, tagged: &Tagged) -> Content {
    let mut builder = Builder::new(usize::MAX, tagged);
    builder.prose = true;
    for run in markdown::runs_of_prose(body.trim()) {
        builder.run(run);
    }
    builder.finish()
}

/// What `text` says, which was written as Markdown somewhere else and
/// is known to be that (an item on Stacker News): read as Markdown for
/// sure, with its lines kept (see [`markdown::runs_of_markdown`]), and
/// cut at `max_chars` characters of what it shows, with nothing kept of
/// what is past the cut. As with an article, its pictures are all
/// shown, and no page it links to is previewed under it.
pub fn parse_markdown(text: &str, max_chars: usize, tagged: &Tagged) -> Content {
    let mut builder = Builder::new(max_chars, tagged);
    builder.prose = true;
    for run in markdown::runs_of_markdown(text.trim()) {
        builder.run(run);
    }
    builder.finish()
}

/// How wide a copy of a video is wanted, in pixels, of one that has
/// copies in several sizes: as wide as a row is at its widest, and no
/// more than is drawn.
const VIDEO_WIDTH_WANTED: u32 = 640;

/// Of the copies of one video that `attached` says there are, the one to
/// play: a file this client plays, the smallest that is as wide as a
/// row, or the largest there is if none is that wide; the first, if none
/// says how large it is. `None` if none of them is played here.
fn copy_to_play(attached: &[Attachment]) -> Option<&Attachment> {
    let played: Vec<&Attachment> =
        attached.iter().filter(|copy| Url::parse(&copy.url).is_ok_and(|url| is_video(&url, Some(copy)))).collect();
    let width = |copy: &&Attachment| copy.size.map(|(width, _)| width);
    let wide_enough = played.iter().filter(|copy| width(copy).is_some_and(|width| width >= VIDEO_WIDTH_WANTED));
    wide_enough
        .min_by_key(|copy| width(copy))
        .or_else(|| played.iter().filter(|copy| width(copy).is_some()).max_by_key(|copy| width(copy)))
        .or_else(|| played.first())
        .copied()
}

/// What a video event (NIP-71) shows: what it is called, `title`, in
/// bold and on a line of its own; under it what it says of itself,
/// `summary`, read as a note is and cut at `max_chars`; and under that
/// the video, which is the copy to play of those `tagged` says there
/// are (see [`copy_to_play`]). With no copy that is played here, the
/// first of them is a link, as it would be in a note.
///
/// No page is previewed under it: what it links to is the video.
pub fn parse_video(title: &str, summary: &str, max_chars: usize, tagged: &Tagged) -> Content {
    let summary = summary.trim();
    let copy = copy_to_play(&tagged.attached).or_else(|| tagged.attached.first()).map(|copy| copy.url.as_str());
    let said = match copy {
        Some(url) if !summary.contains(url) => format!("{summary}\n\n{url}"),
        _ => summary.to_string(),
    };
    let mut content = parse_tagged(said.trim(), max_chars, tagged);
    content.without_previews();

    let title = title.trim();
    if title.is_empty() {
        return content;
    }
    // Over what is said: on its own line where words follow it, and
    // with nothing between where what follows stands apart, as a video
    // does.
    let head = |segments: &mut Vec<Segment>, line_chars: &mut Vec<usize>| {
        let alone = segments.first().is_none_or(Segment::stands_apart);
        match segments.first_mut() {
            Some(Segment::Text(first)) => first.insert(0, '\n'),
            _ if !alone => segments.insert(0, Segment::Text("\n".to_string())),
            _ => {}
        }
        segments.insert(0, Segment::Styled { text: title.to_string(), style: Style { bold: true, ..Style::default() } });
        // A line that had nothing on it is the title's.
        if line_chars.first() == Some(&0) {
            line_chars.remove(0);
        }
        line_chars.insert(0, title.chars().count());
    };
    head(&mut content.segments, &mut content.line_chars);
    if let Some(whole) = &mut content.whole {
        head(&mut whole.segments, &mut whole.line_chars);
    }
    content
}

/// What a highlight (NIP-84) shows: `passage` is what it marks, and
/// `tags` say the rest. What its author said of the passage (its
/// `comment`) is read as a note is, cut at `max_chars`; the passage is
/// kept as it was marked, and not read for anything: it is somebody
/// else's words.
///
/// Where it is from is what is marked `source`, or else the note it
/// names, the article, or the address, in that order. A note is set
/// aside as a quoted one is, and shows under it. A page on the web is the
/// page previewed, and the link that Space opens.
pub fn parse_highlight(passage: &str, tags: &[&[String]], max_chars: usize, tagged: &Tagged) -> Content {
    let named = |name: &'static str| tags.iter().copied().filter(move |tag| tag.first().is_some_and(|first| first == name));
    // What a tag says of itself, after what it names: `source`, `mention`.
    let marked = |tag: &[String], mark: &str| tag.len() > 2 && tag.last().is_some_and(|last| last == mark);
    let comment = named("comment").find_map(|tag| tag.get(1)).map_or("", String::as_str);
    let mut content = parse_tagged(comment, max_chars, tagged);

    let from = tags
        .iter()
        .copied()
        .find(|tag| matches!(tag.first().map(String::as_str), Some("e" | "a" | "r")) && marked(tag, "source"))
        .or_else(|| named("e").find(|tag| !marked(tag, "mention")))
        .or_else(|| named("a").next())
        .or_else(|| named("r").find(|tag| !marked(tag, "mention")));
    let said = from.and_then(|tag| Some((tag.first()?.as_str(), tag.get(1)?.trim())));
    let source = match said {
        Some(("r", said)) => match Url::parse(said).ok().filter(|url| matches!(url.scheme(), "http" | "https")) {
            Some(url) => {
                // The page read, and not one its reader names in passing:
                // under what is said of it, with where it is from.
                if may_be_page(&url) {
                    content.without_previews();
                    content.previews = vec![url.to_string()];
                }
                content.first_link = Some(url.to_string());
                Some(Source::Web { label: link_label(&url), url: url.to_string() })
            }
            None if said.is_empty() => None,
            None => Some(Source::Named(crate::helpers::truncate_chars(said, SOURCE_MAX_CHARS).into_owned())),
        },
        Some(("e", said)) => {
            if let Ok(id) = EventId::from_hex(said) {
                // Whoever is credited with it wrote it, as far as is said.
                let author = named("p").find(|tag| !marked(tag, "mention")).and_then(|tag| PublicKey::from_hex(tag.get(1)?).ok());
                let relay = from.and_then(|tag| RelayUrl::parse(tag.get(2)?).ok());
                if !content.quotes.iter().any(|known| known.id == id) {
                    content.quotes.insert(0, quote(id, author, relay));
                }
            }
            None
        }
        Some(("a", said)) => {
            let mut fields = said.split(':');
            let article = fields.next() == Some("30023");
            fields
                .next()
                .filter(|_| article)
                .and_then(|author| PublicKey::from_hex(author).ok())
                .map(|author| Source::Article { author })
        }
        _ => None,
    };
    let text = crate::helpers::truncate_chars(passage.trim(), HIGHLIGHT_MAX_CHARS).into_owned();
    if !text.is_empty() || source.is_some() {
        content.highlight = Some(Highlight { text, source });
    }
    content
}

/// `content`, with at most `max_chars` characters of its text, and
/// whether there was more.
fn parse_up_to(
    content: &str,
    max_chars: usize,
    tagged: &Tagged,
    cards: &[(String, usize)],
) -> (Content, bool, HashMap<String, usize>) {
    let mut builder = Builder::new(max_chars, tagged);
    builder.cards = cards;
    for run in markdown::runs(content.trim()) {
        builder.run(run);
    }
    let was_cut = builder.full;
    let linked = std::mem::take(&mut builder.linked);
    (builder.finish(), was_cut, linked)
}

/// How many pixels a side is, as an `imeta` tag's `dim` field gives it:
/// a whole number, or, as some clients write it, one with a fraction
/// (`"1078.0"`), which is rounded. Nothing else that a number may be
/// written as: no sign, no exponent.
fn parse_side(side: &str) -> Option<u32> {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let (whole, fraction) = side.split_once('.').unwrap_or((side, "0"));
    if !digits(whole) || !digits(fraction) {
        return None;
    }
    let up = u32::from(fraction.as_bytes().first().is_some_and(|tenths| *tenths >= b'5'));
    whole.parse::<u32>().ok()?.checked_add(up)
}

/// What an `imeta` tag's `dim` field says: `"1920x1080"`.
fn parse_dimensions(dim: &str) -> Option<(u32, u32)> {
    let (width, height) = dim.split_once('x')?;
    Some((parse_side(width)?, parse_side(height)?)).filter(|(width, height)| *width > 0 && *height > 0)
}

/// What one NIP-92 `imeta` tag says, and of which address. `None` if it is
/// not such a tag, or names no address.
pub fn imeta(tag: &[String]) -> Option<Attachment> {
    let mut fields = tag.iter();
    if fields.next().map(String::as_str) != Some("imeta") {
        return None;
    }
    let https = |value: &str| Url::parse(value.trim()).ok().filter(|url| url.scheme() == "https").map(String::from);
    let (mut url, mut said, mut thumb) = (None, Attachment::default(), None);
    for field in fields {
        match field.split_once(' ') {
            Some(("url", value)) => url = Url::parse(value.trim()).ok(),
            Some(("m", value)) => said.kind = Some(value.trim().to_string()),
            Some(("dim", value)) => said.size = parse_dimensions(value.trim()),
            Some(("image", value)) => said.picture = https(value),
            Some(("thumb", value)) => thumb = https(value),
            Some(("blurhash", value)) => said.blur = Blurhash::parse(value.trim()),
            _ => {}
        }
    }
    Some(Attachment { url: url?.to_string(), picture: said.picture.or(thumb), ..said })
}

impl Content {
    /// The text and how long its lines are: all of it if `in_full`, and
    /// as a row first shows it otherwise.
    pub fn text(&self, in_full: bool) -> (&[Segment], &[usize]) {
        match &self.whole {
            Some(whole) if in_full => (&whole.segments, &whole.line_chars),
            _ => (&self.segments, &self.line_chars),
        }
    }

    /// Those of `kept` that do not stand in the text, all of it if
    /// `in_full` and as a row first shows it otherwise: `placed` says
    /// which of them a piece of the text is, if it is one.
    fn under<'a, Kept>(
        &'a self,
        kept: &'a [Kept],
        in_full: bool,
        placed: impl Fn(&Segment) -> Option<usize>,
    ) -> impl Iterator<Item = &'a Kept> {
        let placed: Vec<usize> = self.text(in_full).0.iter().filter_map(placed).collect();
        kept.iter().enumerate().filter(move |(which, _)| !placed.contains(which)).map(|(_, kept)| kept)
    }

    /// The pictures that show under the text, all of it if `in_full` and
    /// as a row first shows it otherwise: those that do not stand in it,
    /// for being linked past where it is cut, or in a table.
    pub fn images_under(&self, in_full: bool) -> impl Iterator<Item = &NoteImage> {
        self.under(&self.images, in_full, |segment| match segment {
            Segment::Picture(which) => Some(*which),
            _ => None,
        })
    }

    /// The videos that show under the text, as
    /// [the pictures that do](Self::images_under).
    pub fn videos_under(&self, in_full: bool) -> impl Iterator<Item = &NoteVideo> {
        self.under(&self.videos, in_full, |segment| match segment {
            Segment::Video(which) => Some(*which),
            _ => None,
        })
    }

    /// The apps that show under the text, as
    /// [the pictures that do](Self::images_under), each with which of
    /// the [apps it names](Self::apps) it is.
    pub fn apps_under(&self, in_full: bool) -> impl Iterator<Item = (usize, &AppLink)> {
        let placed: Vec<usize> = self
            .text(in_full)
            .0
            .iter()
            .filter_map(|segment| match segment {
                Segment::App(which) => Some(*which),
                _ => None,
            })
            .collect();
        self.apps.iter().enumerate().filter(move |(which, _)| !placed.contains(which))
    }

    /// Whether the `which`th of the [notes it quotes](Self::quotes)
    /// shows under the text, as [a picture may](Self::images_under), and
    /// not where it was named.
    pub fn quote_is_under(&self, which: usize, in_full: bool) -> bool {
        !self.text(in_full).0.iter().any(|segment| matches!(segment, Segment::Quote(placed) if *placed == which))
    }

    /// Whether the `which`th of the [articles it names](Self::articles)
    /// shows under the text, likewise.
    pub fn article_is_under(&self, which: usize, in_full: bool) -> bool {
        !self.text(in_full).0.iter().any(|segment| matches!(segment, Segment::Article(placed) if *placed == which))
    }

    /// Whether the `which`th of the [websites it names](Self::sites)
    /// shows under the text, likewise.
    pub fn site_is_under(&self, which: usize, in_full: bool) -> bool {
        !self.text(in_full).0.iter().any(|segment| matches!(segment, Segment::Site(placed) if *placed == which))
    }

    /// Whether the `which`th of the [live streams it names](Self::streams)
    /// shows under the text, likewise.
    pub fn stream_is_under(&self, which: usize, in_full: bool) -> bool {
        !self.text(in_full).0.iter().any(|segment| matches!(segment, Segment::Stream(placed) if *placed == which))
    }

    /// The previews that show under the text, as
    /// [the pictures that do](Self::images_under), each with which of
    /// the [pages previewed](Self::previews) it is of.
    pub fn previews_under(&self, in_full: bool) -> impl Iterator<Item = (usize, &String)> {
        let placed: Vec<usize> = self
            .text(in_full)
            .0
            .iter()
            .filter_map(|segment| match segment {
                Segment::Preview(which) => Some(*which),
                _ => None,
            })
            .collect();
        self.previews.iter().enumerate().filter(move |(which, _)| !placed.contains(which))
    }

    /// Preview none of the pages it links to: its text is then as it
    /// was written, a line under the other where a preview stood
    /// between two.
    pub fn without_previews(&mut self) {
        fn unbroken(segments: &mut Vec<Segment>) {
            let mut at = 0;
            while at < segments.len() {
                if !matches!(segments.get(at), Some(Segment::Preview(_))) {
                    at += 1;
                    continue;
                }
                segments.remove(at);
                // What a preview stood between was two lines of the
                // text, if it was text on both sides.
                let before =
                    at.checked_sub(1).and_then(|before| segments.get(before)).is_some_and(|before| !before.stands_apart());
                let after = segments.get(at).is_some_and(|after| !after.stands_apart());
                if !(before && after) {
                    continue;
                }
                if let Some(Segment::Text(before)) = at.checked_sub(1).and_then(|before| segments.get_mut(before)) {
                    before.push('\n');
                } else if let Some(Segment::Text(after)) = segments.get_mut(at) {
                    after.insert(0, '\n');
                } else {
                    segments.insert(at, Segment::Text("\n".to_string()));
                }
            }
        }
        self.previews.clear();
        unbroken(&mut self.segments);
        if let Some(whole) = &mut self.whole {
            unbroken(&mut whole.segments);
        }
    }

    /// The emoji of its own that its text names, each once, in the order
    /// they first stand: in all of the text.
    pub fn emoji(&self) -> Vec<CustomEmoji> {
        let mut named: Vec<CustomEmoji> = Vec::new();
        for segment in inline(self.text(true).0) {
            if let Segment::Emoji(emoji) = segment
                && !named.contains(emoji)
            {
                named.push(emoji.clone());
            }
        }
        named
    }

    /// The people mentioned, in order, possibly more than once: in all of
    /// the text, so that the rest of a note that was cut names them too
    /// once it is shown.
    pub fn mentions(&self) -> impl Iterator<Item = PublicKey> + '_ {
        inline(self.text(true).0).filter_map(|segment| match segment {
            Segment::Mention(public_key) => Some(*public_key),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::AsWritten;
    use super::{
        Attachment, Content, CustomEmoji, FEED_NOTE_MAX_CHARS, Highlight, NoteImage, NoteVideo, Quote, Segment, Source, Tagged,
        imeta, inline, link_label, parse, parse_article, parse_highlight, parse_markdown, parse_tagged,
    };

    /// As [`parse_tagged`], of a note that says only `attached` of what
    /// it links to.
    fn parse_attached(content: &str, max_chars: usize, attached: &[Attachment]) -> Content {
        parse_tagged(content, max_chars, &Tagged { attached: attached.to_vec(), ..Tagged::default() })
    }
    use crate::nostr::markdown::{Block, Style};
    use nostr_sdk::prelude::{
        Coordinate, EventId, Keys, Kind, Nip19Coordinate, Nip19Event, Nip19Profile, RelayUrl, ToBech32, Url,
    };

    fn text(text: &str) -> Segment {
        Segment::Text(text.to_string())
    }

    fn link(url: &str, label: &str) -> Segment {
        Segment::Link { url: url.to_string(), label: label.to_string(), written: None }
    }

    /// The link a site is that a note names without `https://`, as
    /// `written` among text set in `style`.
    fn named(url: &str, label: &str, written: &str, style: Style) -> Segment {
        let written = AsWritten { text: written.to_string(), style };
        Segment::Link { url: url.to_string(), label: label.to_string(), written: Some(written) }
    }

    /// What a note says, as the pieces of its text: without where the
    /// previews of the pages it links to stand in it, which is told of
    /// by itself.
    fn segments(content: &str) -> Vec<Segment> {
        let mut segments = parse(content, 10_000).segments;
        segments.retain(|segment| !matches!(segment, Segment::Preview(_)));
        segments
    }

    #[test]
    fn plain_text_stays_one_piece_with_its_line_breaks() {
        let content = parse("  gm nostr\n\nhow is everyone?  ", 10_000);
        assert_eq!(content.segments, [text("gm nostr\n\nhow is everyone?")]);
        assert_eq!(content.line_chars, [8, 0, 16]);
    }

    #[test]
    fn a_link_is_labelled_by_host_and_path_and_keeps_its_address() {
        assert_eq!(
            segments("read https://www.example.com/a/page?utm=1, then reply"),
            [text("read "), link("https://www.example.com/a/page?utm=1", "example.com/a/page"), text(", then reply")]
        );
        assert_eq!(segments("https://example.com"), [link("https://example.com/", "example.com")]);
    }

    /// `text` as the note marks it: bold, slanted, or code.
    fn styled(text: &str, style: Style) -> Segment {
        Segment::Styled { text: text.to_string(), style }
    }

    const BOLD: Style = Style { bold: true, italic: false, strike: false, code: false, quiet: false, heading: 0 };
    const ITALIC: Style = Style { italic: true, bold: false, ..BOLD };
    const CODE: Style = Style { code: true, bold: false, ..BOLD };
    const PLAIN: Style = Style { bold: false, ..BOLD };

    #[test]
    fn what_a_note_marks_is_set_so_and_read_for_links_and_hashtags_like_the_rest() {
        assert_eq!(
            segments("**gm** #nostr, *see https://example.com/a now* and **#bitcoin**"),
            [
                styled("gm", BOLD),
                text(" "),
                Segment::Hashtag("nostr".into()),
                text(", "),
                styled("see ", ITALIC),
                link("https://example.com/a", "example.com/a"),
                styled(" now", ITALIC),
                text(" and "),
                Segment::Hashtag("bitcoin".into()),
            ]
        );
    }

    #[test]
    fn a_site_named_without_its_scheme_is_a_link_to_it_and_previewed_as_a_page_linked_to_is() {
        // What tells one is the list the system has (see `domains`).
        assert!(
            crate::nostr::domains::list_is_there(),
            "install the Public Suffix List: publicsuffix-list on Fedora, publicsuffix on Debian"
        );
        assert_eq!(
            segments("subscribe to my onlytrains.com"),
            [text("subscribe to my "), named("https://onlytrains.com/", "onlytrains.com", "onlytrains.com", PLAIN)]
        );
        assert_eq!(
            segments("**see** GitHub.com/rust-lang, damus.io. Or www.example.org?"),
            [
                styled("see", BOLD),
                text(" "),
                named("https://github.com/rust-lang", "github.com/rust-lang", "GitHub.com/rust-lang", PLAIN),
                text(", "),
                named("https://damus.io/", "damus.io", "damus.io", PLAIN),
                text(". Or "),
                named("https://www.example.org/", "example.org", "www.example.org", PLAIN),
                text("?"),
            ]
        );
        // It is kept as it was written, and as the text it was written
        // in is set: what it is shown as again if it names no site.
        assert_eq!(
            segments("**try Example.com**"),
            [styled("try ", BOLD), named("https://example.com/", "example.com", "Example.com", BOLD)]
        );
        // What is no site's name is as it is written; and so is what is
        // part of something else, or in code.
        for said in ["main.rs and README.md, v1.2.3", "write to bob@example.com", "It.Now", "the archive.zip"] {
            assert_eq!(segments(said), [text(said)], "{said}");
        }
        assert_eq!(segments("run `ping example.com` first"), [text("run "), styled("ping example.com", CODE), text(" first")]);
        // With its scheme it is the link it always was, once.
        assert_eq!(segments("https://example.com/a"), [link("https://example.com/a", "example.com/a")]);

        // It is the first link there is to open. Its page is previewed
        // under the line that names it, as one linked to is; and no
        // picture is fetched for a name that ends as a picture's does.
        let content = parse("look at example.com/cat.png and example.com/page\nor not", 10_000);
        assert_eq!(content.first_link.as_deref(), Some("https://example.com/cat.png"));
        assert_eq!(content.previews, ["https://example.com/page"]);
        assert!(content.images.is_empty() && content.videos.is_empty());
        assert_eq!(
            content.segments,
            [
                text("look at "),
                named("https://example.com/cat.png", "example.com/cat.png", "example.com/cat.png", PLAIN),
                text(" and "),
                named("https://example.com/page", "example.com/page", "example.com/page", PLAIN),
                Segment::Preview(0),
                text("or not"),
            ]
        );
        // Of the last two pages, however each is written; one that is
        // named and linked to is one page.
        let content =
            parse("one.example.com, https://two.example.com/ and three.example.com, or https://three.example.com", 10_000);
        assert_eq!(content.previews, ["https://two.example.com/", "https://three.example.com/"]);
        // Cut with the text, whole or not at all.
        assert_eq!(parse("see onlytrains.com now", 10).segments, [text("see\u{2026}")]);
    }

    #[test]
    fn what_a_note_quotes_stands_apart_and_is_read_as_its_text_is() {
        let quiet = Style { quiet: true, ..PLAIN };
        let content = parse("he said\n> to be, or **not**\n> see https://example.com/a/page\nand left", 10_000);
        assert_eq!(
            content.segments,
            [
                text("he said"),
                Segment::Block(Block::Quote(vec![
                    styled("to be, or ", quiet),
                    styled("not", Style { bold: true, ..quiet }),
                    styled("\nsee ", quiet),
                    link("https://example.com/a/page", "example.com/a/page"),
                ])),
                text("and left"),
            ]
        );
        // What it links to is what the note links to: the first link
        // there is to open, and a page that is previewed, under the
        // text, since a quote has no lines to stand it under.
        assert_eq!(content.first_link.as_deref(), Some("https://example.com/a/page"));
        assert_eq!(content.previews, ["https://example.com/a/page"]);
        assert!(!content.segments.iter().any(|segment| matches!(segment, Segment::Preview(_))));
        // Its words are among the note's, and what is in it is in a line
        // of text, as what is in a cell of a table is.
        let words: String = content.segments.iter().map(|piece| piece.words(&|_| String::new())).collect();
        assert_eq!(words, "he said to be, or not\nsee example.com/a/page and left");
        assert!(inline(&content.segments).any(|piece| matches!(piece, Segment::Link { .. })));

        // It is cut where text would be, and what is after it is gone.
        let long = format!("> {}\nafter", "a word and another ".repeat(20));
        let cut = parse(&long, 60);
        let [Segment::Block(Block::Quote(quoted))] = cut.segments.as_slice() else {
            panic!("a quote and nothing else: {:?}", cut.segments);
        };
        let shown: String = quoted.iter().map(|piece| piece.words(&|_| String::new())).collect();
        assert!(shown.ends_with('\u{2026}') && shown.chars().count() <= 61, "{shown:?}");
        assert!(cut.whole.is_some());
        // Past the cut it is not shown at all.
        let past = parse(&format!("{}\n> quoted", "a word and another ".repeat(20)), 60);
        assert!(!past.segments.iter().any(|segment| matches!(segment, Segment::Block(_))), "{:?}", past.segments);
    }

    #[test]
    fn what_is_known_to_be_markdown_is_read_as_that_and_previews_nothing() {
        let content = parse_markdown(
            "*previous*:\n\n* [the first](https://example.com/a/page)\n\nSupply\\&Demand",
            10_000,
            &Tagged::default(),
        );
        assert_eq!(
            content.segments,
            [
                styled("previous", Style { italic: true, ..PLAIN }),
                text(":\n\n\u{2022} "),
                link("https://example.com/a/page", "the first (example.com)"),
                text("\n\nSupply&Demand"),
            ]
        );
        assert!(content.previews.is_empty() && content.whole.is_none());
        // Cut where it is told to, with nothing kept of the rest.
        let cut = parse_markdown(&"a word and another ".repeat(20), 60, &Tagged::default());
        assert!(matches!(cut.segments.as_slice(), [Segment::Text(shown)] if shown.ends_with('\u{2026}')));
        assert!(cut.whole.is_none());
    }

    #[test]
    fn code_is_shown_as_written_and_read_for_nothing() {
        let content = parse("run `curl https://example.com/x #now` first", 10_000);
        assert_eq!(content.segments, [text("run "), styled("curl https://example.com/x #now", CODE), text(" first")]);
        assert_eq!((content.previews.last(), content.first_link.as_ref()), (None, None), "what is in code is no link");
        // Code is counted wider than it is long: its letters are.
        assert_eq!(parse("`abcdefgh`", 10_000).line_chars, [10]);
    }

    #[test]
    fn a_link_the_note_labels_says_its_label_and_where_it_goes() {
        let labelled = |written: &str| match segments(written).as_slice() {
            [Segment::Link { label, .. }] => label.clone(),
            other => panic!("not one link: {other:?}"),
        };
        // Where it goes is said beside what the note calls it,
        assert_eq!(labelled("[the docs](https://docs.rs/nostr)"), "the docs (docs.rs)");
        // whatever the note calls it,
        assert_eq!(labelled("[paypal.com](https://evil.example/paypal.com)"), "paypal.com (evil.example)");
        // unless the label says so itself.
        assert_eq!(labelled("[docs.rs/nostr](https://www.docs.rs/nostr)"), "docs.rs/nostr");
        // One with no label is as any other link.
        assert_eq!(labelled("[](https://example.com/a/page)"), "example.com/a/page");

        // It is a link like any other: the page to preview, the first link.
        let content = parse("see [this](https://example.com/page)", 10_000);
        assert_eq!(content.previews.last().map(String::as_str), Some("https://example.com/page"));
        assert_eq!(content.first_link.as_deref(), Some("https://example.com/page"));
        // And a picture written as one stands where it is, as any other.
        let content = parse("look ![a cat](https://example.com/cat.png) there", 10_000);
        assert_eq!(content.segments, [text("look"), Segment::Picture(0), text("there")]);
        assert_eq!(content.images.iter().map(|image| image.url.as_str()).collect::<Vec<_>>(), ["https://example.com/cat.png"]);
    }

    #[test]
    fn a_note_cut_inside_what_it_marks_is_cut_as_any_other() {
        let content = parse(&format!("**{}**", "bold ".repeat(40).trim_end()), 12);
        assert_eq!(content.segments, [styled("bold bold bo", BOLD), text("\u{2026}")]);
        assert!(content.whole.is_some());
    }

    #[test]
    fn a_table_stands_apart_and_its_cells_are_read_as_the_text_is() {
        let friend = Keys::generate().public_key();
        let written = format!(
            "Who:\n\n| Who | Where |\n|---|---|\n| nostr:{} | #nostr at https://example.com/page |\n| a cat | https://example.com/cat.png |\n\nso",
            friend.to_bech32().unwrap()
        );
        let content = parse(&written, 10_000);
        let [Segment::Text(before), Segment::Block(Block::Table(table)), Segment::Text(after)] = content.segments.as_slice()
        else {
            panic!("text, a table, text: {:?}", content.segments);
        };
        assert_eq!((before.as_str(), after.as_str()), ("Who:", "so"), "no line break is left on either side");
        assert_eq!(
            table.rows,
            [
                vec![vec![text("Who")], vec![text("Where")]],
                vec![
                    vec![Segment::Mention(friend)],
                    vec![Segment::Hashtag("nostr".into()), text(" at "), link("https://example.com/page", "example.com/page")]
                ],
                // A picture in a cell is set aside, as anywhere.
                vec![vec![text("a cat")], vec![]],
            ]
        );
        assert_eq!(content.images.iter().map(|image| image.url.as_str()).collect::<Vec<_>>(), ["https://example.com/cat.png"]);
        assert_eq!(content.previews.last().map(String::as_str), Some("https://example.com/page"));
        assert_eq!(content.mentions().collect::<Vec<_>>(), [friend], "who is named in a cell is named");
        // The lines of text are the two around it: its own height is its own.
        assert_eq!(content.line_chars, [4, 2]);
    }

    #[test]
    fn a_table_is_shown_whole_or_not_at_all_and_code_as_far_as_there_is_room() {
        let table = "| a | b |\n|---|---|\n| one | two |\n| three | https://example.com/cat.png |";
        let content = parse(&format!("see\n{table}"), 12);
        assert_eq!(content.segments, [text("see\u{2026}")]);
        assert_eq!(content.images.len(), 1, "what a cell sets aside is found past the cut");
        let whole = content.whole.expect("it was cut");
        assert!(matches!(whole.segments.as_slice(), [Segment::Text(_), Segment::Block(Block::Table(_))]), "{:?}", whole.segments);

        let content = parse("```\nlet a = 1;\nlet b = 2;\n```", 12);
        assert_eq!(content.segments, [Segment::Block(Block::Code("let a = 1;\nl".into())), text("\u{2026}")]);
        assert!(content.whole.is_some());
    }

    #[test]
    fn what_stands_apart_reads_as_words_where_there_is_one_line_for_a_note() {
        let content = parse("Dams\n|Where|Count|\n|-|-|\n|U.S.|92,000+|\n---\n```\ncode\n```", 10_000);
        let said: String = content.segments.iter().map(|piece| piece.words(&|_| String::new())).collect();
        assert_eq!(said.split_whitespace().collect::<Vec<_>>().join(" "), "Dams Where Count U.S. 92,000+ code");
    }

    #[test]
    fn a_long_link_gets_a_short_label() {
        let url = format!("https://example.com/{}", "x".repeat(100));
        let parsed = segments(&url);
        let [Segment::Link { url: target, label, .. }] = &parsed[..] else {
            panic!("one link");
        };
        assert_eq!(target, &url, "the address is whole");
        assert_eq!(label.chars().count(), 50);
        assert!(label.ends_with('…'));
    }

    #[test]
    fn only_web_links_are_links() {
        // Nothing but http(s) is ever handed to the system to open.
        for content in ["file:///etc/passwd", "javascript://alert(1)", "ftp://example.com/file"] {
            assert!(
                segments(content).iter().all(|segment| matches!(segment, Segment::Text(_))),
                "{content} must stay text: {:?}",
                segments(content)
            );
        }
    }

    #[test]
    fn people_are_mentioned_by_key_whichever_way_the_key_is_written() {
        let key = Keys::generate().public_key();
        let npub = key.to_bech32().unwrap();
        assert_eq!(segments(&format!("hey nostr:{npub}!")), [text("hey "), Segment::Mention(key), text("!")]);

        let relay = RelayUrl::parse("wss://relay.example.com").unwrap();
        let nprofile = Nip19Profile::new(key, [relay]).to_bech32().unwrap();
        let content = parse(&format!("nostr:{nprofile}"), 10_000);
        assert_eq!(content.segments, [Segment::Mention(key)]);
        assert_eq!(content.mentions().collect::<Vec<_>>(), [key]);
    }

    #[test]
    fn another_note_is_referred_to_by_the_start_of_its_address() {
        let id = EventId::from_byte_array([7; 32]);
        let note = id.to_bech32().unwrap();
        let label = format!("{}…", &note[..12]);
        let content = parse(&format!("look at this\n\nnostr:{note}"), 10_000);
        assert_eq!(content.quotes, [Quote { id, author: None, relay: None, label: label.clone() }]);
        // Its address is not in the text, and leaves no gap: the note
        // stands where it was named, as its card.
        assert!(!content.quote_is_under(0, false));
        assert_eq!((content.segments, content.line_chars), (vec![text("look at this"), Segment::Quote(0)], vec![12]));

        // The longer address is the same note, with who wrote it and where
        // it is.
        let author = Keys::generate().public_key();
        let relay = RelayUrl::parse("wss://relay.example.com").unwrap();
        let nevent = Nip19Event::new(id).author(author).relays([relay.clone()]).to_bech32().unwrap();
        let quoted = Quote { id, author: Some(author), relay: Some(relay), label };
        assert_eq!(parse(&format!("nostr:{nevent}"), 10_000).quotes, [quoted.clone()]);

        // Named twice, it is quoted once, as it was first named; and one
        // named past where the note is cut is quoted all the same.
        let other = EventId::from_byte_array([8; 32]);
        let long = format!("{} nostr:{nevent} nostr:{note} nostr:{}", "word ".repeat(50), other.to_bech32().unwrap());
        let content = parse(&long, 20);
        assert_eq!(content.segments, [text("word word word word…")]);
        assert_eq!(content.quotes.iter().map(|quote| quote.id).collect::<Vec<_>>(), [id, other]);
        assert_eq!(content.quotes[0], quoted);
        // Those show under the text, until all of it is shown: then
        // where they were named.
        assert!(content.quote_is_under(0, false) && content.quote_is_under(1, false));
        assert!(matches!(content.text(true).0, [Segment::Text(_), Segment::Quote(0), Segment::Quote(1)]));
    }

    #[test]
    fn hashtags_lose_their_hash() {
        assert_eq!(segments("#nostr is #fun"), [Segment::Hashtag("nostr".into()), text(" is "), Segment::Hashtag("fun".into())]);
    }

    #[test]
    fn a_long_note_is_cut_at_the_limit_and_marked() {
        let content = parse("one two three four five", 9);
        assert_eq!(content.segments, [text("one two t…")]);

        // Cut on a word boundary, the space before the mark goes too.
        assert_eq!(parse("one two three", 8).segments, [text("one two…")]);

        // Under the limit, nothing is marked.
        assert_eq!(parse("one two", 7).segments, [text("one two")]);
    }

    #[test]
    fn a_note_that_is_cut_keeps_all_of_its_text_beside_what_is_shown() {
        let someone = Keys::generate().public_key();
        let said = format!("one two three\nfour https://example.com/page nostr:{} five", someone.to_bech32().unwrap());
        let content = parse(&said, 9);
        assert_eq!(content.segments, [text("one two t…")]);
        let whole = content.whole.clone().expect("it was cut");
        let all = parse(&said, 10_000);
        assert_eq!((&whole.segments, &whole.line_chars), (&all.segments, &all.line_chars));
        assert_eq!(whole.line_chars.len(), 2);

        // Either is there to show, and the one who is named past the cut
        // is among those mentioned.
        assert_eq!(content.text(false), (&content.segments[..], &content.line_chars[..]));
        assert_eq!(content.text(true), (&whole.segments[..], &whole.line_chars[..]));
        assert_eq!(content.mentions().collect::<Vec<_>>(), [someone]);

        // A note that is all there has nothing beside it, and shows the
        // same either way.
        assert_eq!(all.whole, None);
        assert_eq!(all.text(true), all.text(false));
        // To the last character, and no further.
        assert_eq!(parse("one two", 7).whole, None);
        assert!(parse("one two", 6).whole.is_some());

        // What is set aside is the same, cut or not.
        let with_picture = format!("{} https://example.com/end.png", "word ".repeat(50));
        let cut = parse(&with_picture, 20);
        assert_eq!(image_urls(&cut), ["https://example.com/end.png"]);
        assert_eq!(cut.whole.map(|whole| whole.segments), Some(parse(&with_picture, 10_000).segments));
    }

    #[test]
    fn a_link_is_shown_whole_or_not_at_all() {
        // "see " is 4 characters; the label "example.com/page" is 16.
        let content = parse("see https://example.com/page now", 10);
        assert_eq!(content.segments, [text("see…")]);

        // With room for it, the link is there, and the cut comes after it.
        let content = parse("see https://example.com/page now", 20);
        assert_eq!(content.segments, [text("see "), link("https://example.com/page", "example.com/page"), text("…")]);
        assert_eq!(parse("see https://example.com/page now", 22).segments.last(), Some(&text(" n…")));
    }

    #[test]
    fn an_empty_note_has_one_empty_line() {
        assert_eq!(parse("   ", 100), Content { line_chars: vec![0], ..Content::default() });
    }

    fn image_urls(content: &Content) -> Vec<&str> {
        content.images.iter().map(|image| image.url.as_str()).collect()
    }

    #[test]
    fn a_picture_stands_where_it_was_linked_and_leaves_no_gap_in_the_text() {
        let content = parse("look at this\n\nhttps://example.com/cat.JPG?size=large\n", 10_000);
        assert_eq!(content.segments, [text("look at this"), Segment::Picture(0)]);
        assert_eq!(content.line_chars, [12]);
        assert_eq!(content.images_under(false).count(), 0, "it stands in the text, and not under it too");
        assert_eq!(
            content.images,
            [NoteImage {
                url: "https://example.com/cat.JPG?size=large".into(),
                label: "example.com/cat.JPG".into(),
                size: None,
                blur: None
            }]
        );

        // In the middle of the text, it stands between what is before it
        // and what is after, whatever blank space or line breaks were
        // around it: none of them is left.
        let between = |content: &str| parse(content, 10_000).segments;
        let apart = [text("before"), Segment::Picture(0), text("after")];
        for written in [
            "before https://example.com/cat.png after",
            "before\nhttps://example.com/cat.png\nafter",
            "before\n\nhttps://example.com/cat.png\n\nafter",
            "before https://example.com/cat.png\nafter",
        ] {
            assert_eq!(between(written), apart, "{written:?}");
        }
        // A quoted note stands where it was named, likewise.
        let note = EventId::from_byte_array([7; 32]).to_bech32().unwrap();
        assert_eq!(
            between(&format!("see nostr:{note} and https://example.com/a.png then")),
            [text("see"), Segment::Quote(0), text("and"), Segment::Picture(0), text("then")]
        );

        // A picture first stands over the text, with no blank line
        // between them.
        let content = parse("https://example.com/cat.png\ncaption", 10_000);
        assert_eq!((content.segments, content.line_chars), (vec![Segment::Picture(0), text("caption")], vec![7]));

        // And pictures and videos stand in the order they were linked.
        let mixed = parse("one https://example.com/a.png two https://example.com/b.mp4 three https://example.com/c.png", 10_000);
        assert_eq!(
            mixed.segments,
            [text("one"), Segment::Picture(0), text("two"), Segment::Video(0), text("three"), Segment::Picture(1)]
        );

        // A note that is only a picture has no text at all.
        let content = parse("https://example.com/cat.png", 10_000);
        assert_eq!(content.segments, [Segment::Picture(0)]);
        assert_eq!(image_urls(&content), ["https://example.com/cat.png"]);

        // One linked past where the text is cut is kept all the same,
        // and shows under what is shown of the text; in all of the text
        // it stands where it was linked.
        let long = format!("{} https://example.com/late.png and after", "word ".repeat(40));
        let cut = parse(&long, 50);
        assert!(!cut.segments.iter().any(|segment| matches!(segment, Segment::Picture(_))));
        assert_eq!(cut.images_under(false).map(|image| image.url.as_str()).collect::<Vec<_>>(), ["https://example.com/late.png"]);
        assert_eq!(cut.images_under(true).count(), 0);
        let whole = cut.text(true).0;
        assert!(
            matches!(whole, [Segment::Text(_), Segment::Picture(0), Segment::Text(after)] if after == "and after"),
            "{whole:?}"
        );
    }

    #[test]
    fn only_what_can_be_fetched_and_decoded_is_a_picture() {
        // Not https: never fetched, so it stays a link.
        assert!(matches!(&segments("http://example.com/cat.png")[..], [Segment::Link { .. }]));
        // Not a format that is decoded.
        for url in ["https://example.com/scan.tiff", "https://example.com/page"] {
            let content = parse(url, 10_000);
            assert!(content.images.is_empty(), "{url}");
            assert!(matches!(&content.segments[..], [Segment::Link { .. }, ..]), "{url}");
        }
    }

    #[test]
    fn a_drawing_is_a_picture_as_any_other() {
        let content = parse("look https://example.com/drawing.SVG?v=2 at it", 10_000);
        assert_eq!(
            content.images.iter().map(|image| image.url.as_str()).collect::<Vec<_>>(),
            ["https://example.com/drawing.SVG?v=2"]
        );
        assert_eq!(content.segments, [text("look"), Segment::Picture(0), text("at it")]);
        assert!(content.previews.is_empty());
    }

    #[test]
    fn a_picture_after_the_cut_is_still_shown_and_only_so_many_are() {
        let note = format!("{} https://example.com/end.png", "word ".repeat(50));
        let content = parse(&note, 20);
        assert_eq!(content.segments, [text("word word word word…")]);
        assert_eq!(image_urls(&content), ["https://example.com/end.png"]);

        let many: String = (0..6).map(|n| format!("https://example.com/{n}.png ")).collect();
        assert_eq!(parse(&many, 10_000).images.len(), 4);
    }

    #[test]
    fn the_last_pages_a_note_links_to_are_the_ones_previewed() {
        let preview = |content: &str| parse(content, 10_000).previews.pop();
        assert_eq!(preview("no links here"), None);
        assert_eq!(
            preview("first https://example.com/one then https://example.org/two?x=1 and a word").as_deref(),
            Some("https://example.org/two?x=1")
        );
        // And the one before it, over it: the last two there are, each
        // once, in the order the note links to them.
        let previews = |content: &str| parse(content, 10_000).previews;
        assert_eq!(
            previews("https://example.com/one https://example.com/two and https://example.com/three"),
            ["https://example.com/two", "https://example.com/three"]
        );
        assert_eq!(
            previews("https://example.com/one https://example.com/two https://example.com/one"),
            ["https://example.com/two", "https://example.com/one"]
        );
        assert_eq!(previews("https://example.com/one twice https://example.com/one"), ["https://example.com/one"]);
        // Its link stays in the text.
        assert!(matches!(&segments("see https://example.com/one")[..], [Segment::Text(_), Segment::Link { .. }]));

        // What is not fetched, and what is plainly a file, is not a page.
        assert_eq!(preview("http://example.com/plain"), None);
        assert_eq!(preview("https://example.com/cat.png https://example.com/clip.MP4 https://example.com/paper.pdf"), None);
        assert_eq!(preview("https://example.com/page https://example.com/cat.png").as_deref(), Some("https://example.com/page"));

        // A page linked to past where the note is cut is still previewed.
        let long = format!("{} https://example.com/at-the-end", "word ".repeat(50));
        let content = parse(&long, 20);
        assert_eq!(content.segments, [text("word word word word…")]);
        assert_eq!(content.previews.last().map(String::as_str), Some("https://example.com/at-the-end"));
    }

    #[test]
    fn the_preview_of_a_page_stands_under_the_line_that_links_to_it() {
        let (one, two) = ("https://example.com/one", "https://example.org/two");
        let (link_one, link_two) = (link(one, "example.com/one"), link(two, "example.org/two"));
        let read = |content: &str| parse(content, 10_000);

        // As a note that gives a link and where it is discussed: text,
        // preview, text, preview.
        let content = read(&format!("A title\n\nLink: {one}\nDiscussion: {two}"));
        assert_eq!(content.previews, [one, two]);
        assert_eq!(
            content.segments,
            [
                text("A title\n\nLink: "),
                link_one.clone(),
                Segment::Preview(0),
                text("Discussion: "),
                link_two.clone(),
                Segment::Preview(1)
            ]
        );
        // A line more or less: the preview ends the line, and what
        // follows starts one, with no blank lines between.
        assert_eq!(content.line_chars, [7, 0, 21, 27]);
        assert_eq!(content.previews_under(false).count(), 0);

        // Under the line, not the link: what the line goes on to say
        // stays on it, and the blank lines after it are the preview's.
        let content = read(&format!("see {one} for more\n\n\nand then this"));
        assert_eq!(
            content.segments,
            [text("see "), link_one.clone(), text(" for more"), Segment::Preview(0), text("and then this")]
        );
        assert_eq!(content.line_chars, [28, 13]);

        // Two on a line stand under it in their order; and a page linked
        // to twice, under the line that links to it last.
        let content = read(&format!("{one} and {two}\nafter"));
        assert_eq!(
            content.segments,
            [link_one.clone(), text(" and "), link_two.clone(), Segment::Preview(0), Segment::Preview(1), text("after")]
        );
        let content = read(&format!("{one}\nthen {two}\nand again {one}"));
        assert_eq!(content.previews, [two, one]);
        assert_eq!(
            content.segments,
            [
                link_one.clone(),
                text("\nthen "),
                link_two.clone(),
                Segment::Preview(0),
                text("and again "),
                link_one.clone(),
                Segment::Preview(1)
            ]
        );
        // One that is not among the last two has none, and its line
        // goes on to the next.
        let content = read(&format!("https://example.net/zero\n{one}\n{two}"));
        assert!(matches!(
            &content.segments[..],
            [
                Segment::Link { .. },
                Segment::Text(_),
                Segment::Link { .. },
                Segment::Preview(0),
                Segment::Link { .. },
                Segment::Preview(1)
            ]
        ));

        // Before what else stands apart at the end of the line.
        let content = read(&format!("see {one} https://example.com/cat.png after"));
        assert_eq!(content.segments, [text("see "), link_one.clone(), Segment::Preview(0), Segment::Picture(0), text("after")]);

        // A page linked to past where the text is cut is previewed under
        // the text, until all of the text is shown.
        let long = format!("{} {one}\nand the end", "word ".repeat(50));
        let content = parse(&long, 20);
        assert_eq!(content.segments, [text("word word word word…")]);
        assert_eq!(content.previews_under(false).collect::<Vec<_>>(), [(0, &one.to_string())]);
        assert_eq!(content.previews_under(true).count(), 0);
        assert!(
            matches!(content.text(true).0, [Segment::Text(_), Segment::Link { .. }, Segment::Preview(0), Segment::Text(end)] if end == "and the end")
        );

        // And one a table links to, under the text: a cell has no room.
        let content = read(&format!("| a | b |\n|---|---|\n| {one} | c |\n\nafter"));
        assert!(!content.segments.iter().any(|segment| matches!(segment, Segment::Preview(_))), "{:?}", content.segments);
        assert_eq!(content.previews_under(false).count(), 1);

        // Without its previews, the text is as it was written.
        let mut content = read(&format!("Link: {one}\nDiscussion: {two}"));
        content.without_previews();
        assert!(content.previews.is_empty());
        assert_eq!(content.segments, [text("Link: "), link_one, text("\nDiscussion: "), link_two]);
    }

    fn tag(fields: &[&str]) -> Vec<String> {
        fields.iter().map(|field| (*field).to_string()).collect()
    }

    #[test]
    fn the_first_link_of_a_note_is_its_first_that_is_no_picture() {
        let first = |said: &str| parse(said, FEED_NOTE_MAX_CHARS).first_link;
        let (picture, video, page) = ("https://example.com/a.jpg", "https://example.com/b.mp4", "https://example.com/read");
        assert_eq!(first(&format!("{picture} {video} {page}")).as_deref(), Some(video));
        assert_eq!(first(&format!("{picture} {page} {video}")).as_deref(), Some(page));
        assert_eq!(first(&format!("only {picture}")), None);
        assert_eq!(first("only words, and ftp://example.com/not-followed"), None);
        // What is not a page to preview is a link all the same.
        assert_eq!(first("https://example.com/paper.pdf").as_deref(), Some("https://example.com/paper.pdf"));
        // Past where the text is cut, it is still the note's first.
        let long = format!("{} {page}", "word ".repeat(FEED_NOTE_MAX_CHARS));
        assert_eq!(first(&long).as_deref(), Some(page));
    }

    #[test]
    fn a_number_after_a_hash_is_a_number_and_no_hashtag() {
        assert_eq!(
            segments("[In-Depth Econ #2]: the second, #2024 and #1"),
            [text("[In-Depth Econ #2]: the second, #2024 and #1")]
        );
        // With a letter in it, it is one.
        assert_eq!(segments("#2nd of #nostr"), [Segment::Hashtag("2nd".into()), text(" of "), Segment::Hashtag("nostr".into())]);
    }

    #[test]
    fn imeta_tags_say_what_a_link_is() {
        let said = imeta(&tag(&[
            "imeta",
            "url https://example.com/clip",
            "m video/mp4",
            "dim 1920x1080",
            "thumb https://example.com/small.jpg",
            "image https://example.com/poster.jpg",
            "blurhash eVF$^OI:${M{o#*0-nNFxakD",
        ]))
        .unwrap();
        assert_eq!(
            said,
            Attachment {
                url: "https://example.com/clip".into(),
                kind: Some("video/mp4".into()),
                size: Some((1920, 1080)),
                picture: Some("https://example.com/poster.jpg".into()),
                // Cut short, it is none that can be drawn.
                blur: None,
            }
        );

        let of = |fields: &[&str]| imeta(&tag(fields));
        let bare = Attachment { url: "https://example.com/cat.png".into(), ..Attachment::default() };
        assert_eq!(of(&["imeta", "url https://example.com/cat.png"]), Some(bare.clone()), "only what it says");
        assert_eq!(of(&["imeta", "url https://example.com/cat.png", "dim 0x800"]), Some(bare.clone()));
        assert_eq!(of(&["imeta", "url https://example.com/cat.png", "dim wide"]), Some(bare.clone()));
        // A size with a fraction, as some clients write it, is the
        // number of pixels nearest to it.
        let sized =
            |dim: &str| of(&["imeta", "url https://example.com/cat.png", &format!("dim {dim}")]).and_then(|said| said.size);
        assert_eq!(sized("1078.0x1014.0"), Some((1078, 1014)));
        assert_eq!(sized("1078.4x1013.5"), Some((1078, 1014)));
        assert_eq!(sized("640x359.99"), Some((640, 360)));
        // Not what is no size written out in digits, or is none at all.
        for not in [
            "1e3x1e3",
            "-640x480",
            "+640x480",
            "640.x480",
            ".5x480",
            "640x",
            "640",
            "640 x 480",
            "infxNaN",
            "0.4x480",
            "640x0.0",
            "4294967295.5x1",
            "1.2.3x4",
        ] {
            assert_eq!(sized(not), None, "{not}");
        }
        // The smaller picture stands in where there is no other, and one
        // that would not be fetched is not kept.
        let pictured = |fields: &[&str]| of(fields).unwrap().picture;
        assert_eq!(
            pictured(&["imeta", "url https://example.com/a", "thumb https://example.com/small.jpg"]).as_deref(),
            Some("https://example.com/small.jpg")
        );
        assert_eq!(pictured(&["imeta", "url https://example.com/a", "image http://example.com/poster.jpg"]), None);
        assert_eq!(of(&["imeta", "m video/mp4", "dim 1x1"]), None, "of no address");
        assert_eq!(of(&["e", "url https://example.com/cat.png", "dim 1x1"]), None, "not an imeta tag");
    }

    #[test]
    fn imeta_tags_give_pictures_their_size() {
        let known = imeta(&tag(&["imeta", "url https://example.com/cat.png", "m image/png", "dim 1200x800"])).unwrap();
        let content = parse_attached("https://example.com/cat.png https://example.com/dog.png", 100, &[known]);
        assert_eq!(content.images[0].size, Some((1200, 800)));
        assert_eq!(content.images[1].size, None);
    }

    #[test]
    fn imeta_tags_give_pictures_what_stands_for_them_until_they_are_there() {
        let blurhash = "LEHV6nWB2yk8pyo0adR*.7kCMdnj";
        let said = |blurhash: &str| {
            let fields = ["imeta", "url https://example.com/cat.png", "dim 1200x800", &format!("blurhash {blurhash}")];
            imeta(&tag(&fields)).unwrap()
        };
        let content = parse_attached("https://example.com/cat.png https://example.com/dog.png", 100, &[said(blurhash)]);
        assert_eq!(content.images[0].blur.as_ref().map(|blur| blur.as_str()), Some(blurhash));
        assert_eq!(content.images[1].blur, None, "of the one it is said of");
        // One that can't be drawn is not kept, and the rest of what the
        // tag says is: a figure short, and a character that is none.
        for broken in [&blurhash[1..], "LEHV6nWB2yk8pyo0adR*.7kCMd j", ""] {
            let said = said(broken);
            assert_eq!((said.blur, said.size), (None, Some((1200, 800))), "{broken:?}");
        }
    }

    #[test]
    fn what_the_note_calls_a_picture_is_one_whatever_its_address_ends_in() {
        // As a server that names files by what is in them does (BUD-01
        // allows the address without an extension).
        let address = "https://cdn.example.com/b1674191a88ec5cdd733e4240a81803105dc412d6c6708d53ab94fc248f4f553";
        let said = |kind: &str| imeta(&tag(&["imeta", &format!("url {address}"), &format!("m {kind}"), "dim 640x480"])).unwrap();
        let content = parse_attached(&format!("look\n{address}"), 10_000, &[said("image/jpeg")]);
        assert_eq!(content.segments, [text("look"), Segment::Picture(0)]);
        assert_eq!(content.images[0].size, Some((640, 480)));
        // It is nothing else as well: no page to preview, and not what
        // Space opens.
        assert!(content.previews.is_empty() && content.first_link.is_none());

        // Called nothing, or something else, it is the link it was.
        for content in [parse(&format!("look\n{address}"), 10_000), parse_attached(address, 10_000, &[said("application/pdf")])] {
            assert!(content.images.is_empty());
            assert_eq!(content.previews, [address]);
        }
        // And only where it is fetched.
        let insecure = address.replace("https", "http");
        let known = imeta(&tag(&["imeta", &format!("url {insecure}"), "m image/jpeg"])).unwrap();
        assert!(parse_attached(&insecure, 10_000, &[known]).images.is_empty());
    }

    #[test]
    fn sound_stands_where_it_was_linked_as_a_video_does_and_is_what_the_note_calls_it() {
        let content = parse("listen\n\nhttps://example.com/song.MP3?download=1\n\nto the end", 10_000);
        assert_eq!(content.segments, [text("listen"), Segment::Video(0), text("to the end")]);
        assert_eq!(
            content.videos,
            [NoteVideo {
                url: "https://example.com/song.MP3?download=1".into(),
                label: "example.com/song.MP3".into(),
                size: None,
                posters: Vec::new(),
                page: false,
                sound: true,
            }]
        );
        // It is nothing else as well: no picture, and no page to preview.
        // It is the note's first link, which Space plays.
        assert!(content.images.is_empty());
        assert_eq!(
            (content.previews.last().map(String::as_str), content.first_link.as_deref()),
            (None, Some("https://example.com/song.MP3?download=1"))
        );

        for played in ["mp3", "m4a", "ogg", "oga", "opus", "wav", "flac", "aac"] {
            let content = parse(&format!("https://example.com/voice.{played}"), 100);
            assert_eq!(content.videos.iter().map(|video| video.sound).collect::<Vec<_>>(), [true], "{played}");
        }
        // Not https: never fetched, so it stays a link.
        let insecure = parse("http://example.com/song.mp3", 100);
        assert!(insecure.videos.is_empty());
        assert!(matches!(&insecure.segments[..], [Segment::Link { .. }]));

        // What the note calls it comes before what its address ends in:
        // sound that ends as a video does, a video that ends as sound
        // does, and sound whose address says nothing.
        let said = |tag: &[&str]| imeta(&self::tag(tag)).unwrap();
        let sound = |link: &str, kind: &str| {
            let said = [said(&[
                "imeta",
                &format!("url {link}"),
                &format!("m {kind}"),
                "dim 640x480",
                "image https://example.com/cover.jpg",
            ])];
            let content = parse_attached(link, 100, &said);
            assert_eq!(content.videos.len(), 1, "{link} as {kind}");
            content.videos[0].clone()
        };
        let voice = sound("https://example.com/voice.webm", "audio/webm");
        // Sound has no size and no picture, whatever the note says.
        assert_eq!((voice.sound, voice.size, voice.posters.len()), (true, None, 0));
        assert!(sound("https://example.com/7f3a", "Audio/MPEG").sound);
        let film = sound("https://example.com/film.ogg", "video/ogg");
        assert_eq!((film.sound, film.size), (false, Some((640, 480))));
    }

    #[test]
    fn a_video_stands_where_it_was_linked_between_what_is_said_before_it_and_after() {
        let content = parse("watch this\n\nhttps://example.com/clip.MP4?download=1\n\nand say what you think", 10_000);
        assert_eq!(content.segments, [text("watch this"), Segment::Video(0), text("and say what you think")]);
        assert_eq!(content.line_chars, [10, 22]);
        assert_eq!(content.videos_under(false).count(), 0, "it stands in the text, and not under it too");
        assert_eq!(
            content.videos,
            [NoteVideo {
                url: "https://example.com/clip.MP4?download=1".into(),
                label: "example.com/clip.MP4".into(),
                size: None,
                posters: Vec::new(),
                page: false,
                sound: false,
            }]
        );
        // It is nothing else as well: no picture, and no page to preview.
        assert!(content.images.is_empty());
        assert!(content.previews.is_empty());

        for played in ["mp4", "webm", "mov", "mkv", "m4v", "ogv", "avi"] {
            assert_eq!(parse(&format!("https://example.com/clip.{played}"), 100).videos.len(), 1, "{played}");
        }
        // Not https: never fetched, so it stays a link. A list of parts
        // is not played either.
        for link in ["http://example.com/clip.mp4", "https://example.com/live.m3u8"] {
            let content = parse(link, 100);
            assert!(content.videos.is_empty(), "{link}");
            assert!(matches!(&content.segments[..], [Segment::Link { .. }]), "{link}");
        }

        // One past the cut is still given its room, and only so many are.
        let long = format!("{} https://example.com/end.webm", "word ".repeat(50));
        let content = parse(&long, 20);
        assert_eq!(content.segments, [text("word word word word…")]);
        assert_eq!(content.videos.len(), 1);
        let many: String = (0..6).map(|n| format!("https://example.com/{n}.mp4 ")).collect();
        assert_eq!(parse(&many, 10_000).videos.len(), 4);
    }

    #[test]
    fn a_youtube_link_is_a_video_and_no_page_to_preview() {
        let content = parse("worth an evening\nhttps://youtu.be/aqz-KE-bpKQ?si=Wh0Sh4redIt\nall of it", 10_000);
        assert_eq!(content.segments, [text("worth an evening"), Segment::Video(0), text("all of it")]);
        assert_eq!(
            content.videos,
            [NoteVideo {
                // As it was written: that is what opens in the browser.
                url: "https://youtu.be/aqz-KE-bpKQ?si=Wh0Sh4redIt".into(),
                label: "youtu.be/aqz-KE-bpKQ".into(),
                size: None,
                posters: vec![
                    "https://i.ytimg.com/vi/aqz-KE-bpKQ/maxresdefault.jpg".into(),
                    "https://i.ytimg.com/vi/aqz-KE-bpKQ/mqdefault.jpg".into()
                ],
                page: true,
                sound: false,
            }]
        );
        assert!(content.previews.is_empty());

        // A short is given the room of something upright.
        let short = parse("https://www.youtube.com/shorts/aqz-KE-bpKQ", 100);
        assert_eq!(short.videos[0].size, Some((1080, 1920)));
        // What on YouTube is not a video stays a link, and a page.
        let channel = parse("https://www.youtube.com/@BlenderOfficial", 100);
        assert!(channel.videos.is_empty());
        assert_eq!(channel.previews.last().map(String::as_str), Some("https://www.youtube.com/@BlenderOfficial"));
    }

    #[test]
    fn a_link_the_note_calls_a_video_is_one_whatever_its_address() {
        let said = |fields: &[&str]| imeta(&tag(fields)).unwrap();
        let address = "https://blossom.example.com/b1674191a88ec5cdd733e4240a81803105dc412d6c6708d53ab94fc248f4f553";
        let note = format!("look {address} at this https://example.com/page");

        // Left to its address, it is a link like any other, and the page
        // after it is the one previewed.
        let plain = parse(&note, 10_000);
        assert!(plain.videos.is_empty());
        assert!(matches!(
            &plain.segments[..],
            [
                Segment::Text(_),
                Segment::Link { .. },
                Segment::Text(_),
                Segment::Link { .. },
                Segment::Preview(_),
                Segment::Preview(_)
            ]
        ));

        let attached = [said(&[
            "imeta",
            &format!("url {address}"),
            "m Video/Quicktime",
            "dim 1080x1920",
            "image https://blossom.example.com/poster.jpg",
        ])];
        let content = parse_attached(&note, 10_000, &attached);
        assert_eq!(
            content.videos,
            [NoteVideo {
                url: address.into(),
                label: "blossom.example.com/b1674191a88ec5cdd733e4240a818…".into(),
                size: Some((1080, 1920)),
                posters: vec!["https://blossom.example.com/poster.jpg".into()],
                page: false,
                sound: false,
            }]
        );
        assert_eq!(
            content.segments,
            [
                text("look"),
                Segment::Video(0),
                text("at this "),
                link("https://example.com/page", "example.com/page"),
                Segment::Preview(0)
            ]
        );
        assert_eq!(content.previews.last().map(String::as_str), Some("https://example.com/page"));
        // As the last link of a note, it is not taken for a page.
        assert!(parse_attached(address, 100, &attached).previews.is_empty());

        // A video by its address has what the note says of it too.
        let sized = [said(&["imeta", "url https://example.com/clip.mp4", "dim 640x360"])];
        assert_eq!(parse_attached("https://example.com/clip.mp4", 100, &sized).videos[0].size, Some((640, 360)));
        // What the note calls something else stays what its address makes
        // it; and http is not fetched, whatever it is called.
        let other = [said(&["imeta", &format!("url {address}"), "m application/pdf"])];
        assert!(parse_attached(address, 100, &other).videos.is_empty());
        let insecure = [said(&["imeta", "url http://example.com/clip", "m video/mp4"])];
        assert!(parse_attached("http://example.com/clip", 100, &insecure).videos.is_empty());
    }

    /// The tags `tags`, as an event has them.
    fn tagged(tags: &[&[&str]]) -> Vec<Vec<String>> {
        tags.iter().map(|tag| tag.iter().map(|field| (*field).to_string()).collect()).collect()
    }

    /// What the highlight of `passage` with `tags` shows.
    fn highlight(passage: &str, tags: &[&[&str]]) -> Content {
        let tags = tagged(tags);
        let tags: Vec<&[String]> = tags.iter().map(Vec::as_slice).collect();
        parse_highlight(passage, &tags, 10_000, &Tagged::default())
    }

    #[test]
    fn a_highlight_is_the_passage_it_marks_and_where_that_is_from() {
        // Of a page on the web: the passage as it was marked, the page as
        // where it is from, previewed, and what Space opens.
        let page = "https://example.com/essays/on-reading";
        let marked =
            highlight("  Information *wants* to be free. #not-a-tag\nhttps://example.com/x  ", &[&["r", page, "source"]]);
        let passage = marked.highlight.as_ref().unwrap();
        assert_eq!(
            passage.text, "Information *wants* to be free. #not-a-tag\nhttps://example.com/x",
            "somebody else's words, as they are"
        );
        assert_eq!(
            passage.source,
            Some(Source::Web { url: page.to_string(), label: "example.com/essays/on-reading".to_string() })
        );
        assert!(marked.segments.is_empty() && marked.images.is_empty(), "nothing in the passage is read as a note's is");
        assert_eq!((marked.previews.last().map(String::as_str), marked.first_link.as_deref()), (Some(page), Some(page)));

        // With what its author said of it, which is read as a note is;
        // an address the comment names is no source.
        let friend = Keys::generate().public_key();
        let said = format!("worth a read, nostr:{} https://other.example.com/", friend.to_bech32().unwrap());
        let quoting = highlight(
            "the passage",
            &[&["r", "https://other.example.com/", "mention"], &["comment", &said], &["r", page, "source"]],
        );
        assert_eq!(quoting.mentions().collect::<Vec<_>>(), [friend]);
        assert_eq!(quoting.previews.last().map(String::as_str), Some(page), "the page read, not the one named in passing");
        assert!(matches!(&quoting.highlight.unwrap().source, Some(Source::Web { url, .. }) if url == page));
    }

    #[test]
    fn a_highlight_of_a_note_quotes_it_and_one_of_an_article_names_who_wrote_it() {
        let (author, id) = (Keys::generate().public_key(), EventId::from_byte_array([4; 32]));
        // A note: set aside as a quoted one is, with where it may be.
        let of_note =
            highlight("said well", &[&["e", &id.to_hex(), "wss://relay.example.com"], &["p", &author.to_hex(), "", "author"]]);
        assert_eq!(
            of_note.highlight.as_ref().map(|marked| (marked.text.as_str(), marked.source.clone())),
            Some(("said well", None))
        );
        let quoted = &of_note.quotes[0];
        assert_eq!((quoted.id, quoted.author), (id, Some(author)));
        assert_eq!(quoted.relay, RelayUrl::parse("wss://relay.example.com").ok());

        // An article, by its address: who wrote it is who it is from.
        let address = format!("30023:{}:on-reading", author.to_hex());
        let of_article = highlight("a line of it", &[&["a", &address]]);
        assert_eq!(of_article.highlight.unwrap().source, Some(Source::Article { author }));
        // What is marked as the source is it, whatever else is named.
        let both = highlight("a line", &[&["e", &id.to_hex()], &["a", &address, "", "source"]]);
        assert!(both.quotes.is_empty());
        assert_eq!(both.highlight.unwrap().source, Some(Source::Article { author }));
        // Something else that is named by address is not known what to call.
        assert_eq!(highlight("a line", &[&["a", &format!("30311:{}:live", author.to_hex())]]).highlight.unwrap().source, None);
    }

    #[test]
    fn a_highlight_says_what_it_can_of_what_it_is_given() {
        // From something said in words, which is cut if it goes on.
        let book = highlight("a line", &[&["r", "The Sovereign Individual, p. 12"]]);
        assert_eq!(book.highlight.unwrap().source, Some(Source::Named("The Sovereign Individual, p. 12".to_string())));
        let long = "word ".repeat(40);
        let Some(Source::Named(shown)) = highlight("a line", &[&["r", &long]]).highlight.unwrap().source else {
            panic!("named in words");
        };
        assert!(shown.chars().count() <= 61 && shown.ends_with('\u{2026}'), "{shown}");
        // From nowhere it says: the passage alone.
        assert_eq!(highlight("a line", &[]).highlight, Some(Highlight { text: "a line".to_string(), source: None }));
        // An address that is no page is where it is from, and not opened
        // to be previewed; what is not one for the web is words.
        let file = highlight("a line", &[&["r", "https://example.com/paper.pdf"]]);
        assert_eq!(
            (file.previews.last().map(String::as_str), file.first_link.as_deref()),
            (None, Some("https://example.com/paper.pdf"))
        );
        assert!(matches!(
            highlight("a line", &[&["r", "javascript:alert(1)"]]).highlight.unwrap().source,
            Some(Source::Named(_))
        ));
        // A passage that goes on for pages is cut.
        let chapter = highlight(&"all of it ".repeat(500), &[]).highlight.unwrap().text;
        assert!(chapter.chars().count() <= super::HIGHLIGHT_MAX_CHARS + 1 && chapter.ends_with('\u{2026}'));
        // What marks nothing and comes from nowhere is no highlight; what
        // marks no text, as of a recording, still says where it is from.
        assert_eq!(highlight("  ", &[]).highlight, None);
        assert!(highlight("", &[&["r", "https://example.com/talk.mp3"]]).highlight.is_some());
        // Tags that say nothing break nothing.
        assert!(
            highlight("a line", &[&[], &["e"], &["e", "not an id"], &["a", "30023"], &["r"], &["comment"]]).highlight.is_some()
        );
    }

    #[test]
    fn an_app_a_note_names_stands_where_it_was_named_between_what_is_said_before_it_and_after() {
        let author = Keys::generate().public_key();
        let relay = RelayUrl::parse("wss://relay.example.com").unwrap();
        let app = Nip19Coordinate::new(Coordinate::new(Kind::Custom(31990), author).identifier("avestruz"), [relay.clone()])
            .to_bech32()
            .unwrap();
        let content = parse(&format!("Enough of nostr:{app} for today, and of nostr:{app} tomorrow."), 10_000);
        // Once, with where its address says it is.
        assert_eq!(content.apps.len(), 1);
        let named = &content.apps[0];
        assert_eq!(
            (named.address.author, named.address.identifier.as_str(), named.address.relay.as_ref()),
            (author, "avestruz", Some(&relay))
        );
        // It stands where it was first named, between what is said
        // before it and after; named again, its address stands there,
        // made short.
        let label = named.label.clone();
        assert!(label.starts_with("naddr1") && label.ends_with('\u{2026}'));
        assert_eq!(
            content.segments,
            [
                Segment::Text("Enough of".into()),
                Segment::App(0),
                Segment::Text("for today, and of ".into()),
                Segment::Reference(label),
                Segment::Text(" tomorrow.".into()),
            ]
        );
        assert_eq!(content.apps_under(false).count(), 0, "it stands in the text, and not under it too");
        // One named past where the text is cut is kept all the same,
        // and shows under what is shown of the text; in all of the text
        // it stands where it was named.
        let long = format!("{} nostr:{app} and after", "word ".repeat(40));
        let cut = parse(&long, 50);
        assert!(cut.whole.is_some() && cut.apps.len() == 1);
        assert!(!cut.segments.iter().any(|segment| matches!(segment, Segment::Reference(_) | Segment::App(_))));
        assert_eq!((cut.apps_under(false).count(), cut.apps_under(true).count()), (1, 0));
        assert!(matches!(cut.text(true).0, [Segment::Text(_), Segment::App(0), Segment::Text(after)] if after == "and after"));
        // No more apps are kept than a row shows: the rest stand in the
        // text as their addresses.
        let others: Vec<String> = (0..5)
            .map(|n| {
                Nip19Coordinate::new(Coordinate::new(Kind::Custom(31990), author).identifier(format!("app-{n}")), [])
                    .to_bech32()
                    .unwrap()
            })
            .collect();
        let many = parse(&others.iter().map(|app| format!("nostr:{app} ")).collect::<String>(), 10_000);
        assert_eq!(many.apps.len(), 3);
        assert_eq!(many.segments.iter().filter(|segment| matches!(segment, Segment::Reference(_))).count(), 2);
    }

    #[test]
    fn an_article_a_note_names_is_set_aside_and_another_address_is_not() {
        let author = Keys::generate().public_key();
        let relay = RelayUrl::parse("wss://relay.example.com").unwrap();
        let naddr = |kind: Kind, relays: Vec<RelayUrl>| {
            Nip19Coordinate::new(Coordinate::new(kind, author).identifier("on-birds"), relays).to_bech32().unwrap()
        };
        let article = naddr(Kind::LongFormTextNote, vec![relay.clone()]);
        let content = parse(&format!("read this nostr:{article} and again nostr:{article}"), 10_000);
        // Once, with where its address says it is, and where it was
        // first named: its card stands there, between what is said
        // before it and after.
        assert_eq!(content.articles.len(), 1);
        let named = &content.articles[0];
        assert_eq!((named.author, named.identifier.as_str(), named.relay.as_ref()), (author, "on-birds", Some(&relay)));
        assert!(named.label.starts_with("naddr1") && named.label.ends_with('\u{2026}'));
        assert_eq!(content.segments, [text("read this"), Segment::Article(0), text("and again")]);

        // A website kept on Nostr is set aside the same way, the one
        // that has a name and the one that has none.
        let site = naddr(Kind::Custom(35128), vec![relay.clone()]);
        let root = Nip19Coordinate::new(Coordinate::new(Kind::Custom(15128), author), Vec::new()).to_bech32().unwrap();
        let content = parse(&format!("my paper nostr:{site} and nostr:{site}, and my page nostr:{root}"), 10_000);
        let named: Vec<_> =
            content.sites.iter().map(|site| (site.author, site.identifier.as_deref(), site.relay.as_ref())).collect();
        assert_eq!(named, [(author, Some("on-birds"), Some(&relay)), (author, None, None)]);
        assert!(content.articles.is_empty());
        assert_eq!(content.segments, [text("my paper"), Segment::Site(0), text("and , and my page"), Segment::Site(1)]);

        // And so is a live stream.
        let stream = naddr(Kind::LiveEvent, vec![relay.clone()]);
        let content = parse(&format!("on now nostr:{stream} and nostr:{stream}"), 10_000);
        let named: Vec<_> =
            content.streams.iter().map(|stream| (stream.author, stream.identifier.as_str(), stream.relay.as_ref())).collect();
        assert_eq!(named, [(author, "on-birds", Some(&relay))]);
        assert!(content.articles.is_empty() && content.sites.is_empty());
        assert_eq!(content.segments, [text("on now"), Segment::Stream(0), text("and")]);

        // What is no article stands in the text, as the short form of
        // its address.
        let list = naddr(Kind::Custom(30_000), Vec::new());
        let content = parse(&format!("a list nostr:{list}"), 10_000);
        assert!(content.articles.is_empty());
        assert!(matches!(content.segments.last(), Some(Segment::Reference(label)) if label.starts_with("naddr1")));
    }

    #[test]
    fn an_article_is_read_as_prose_with_its_pictures_where_they_are() {
        let body = "A paragraph on\ntwo lines.\n\n![a bird](https://example.com/bird.png)\n\nAnd more, \
            see https://example.com/a/page for it.\n\n| Bird |\n|---|\n| ![one](https://example.com/in-a-table.png) |";
        let article = parse_article(body, &Tagged::default());
        let picture =
            |url: &str| NoteImage { url: url.to_string(), label: link_label(&Url::parse(url).unwrap()), size: None, blur: None };
        assert_eq!(article.segments.first(), Some(&Segment::Text("A paragraph on two lines.".to_string())));
        assert_eq!(article.segments.get(1), Some(&Segment::Picture(0)));
        assert!(
            matches!(article.segments.get(2), Some(Segment::Text(text)) if text == "And more, see "),
            "{:?}",
            article.segments
        );
        // One in a table is under the text: nothing stands apart in a cell.
        assert_eq!(article.images, [picture("https://example.com/bird.png"), picture("https://example.com/in-a-table.png")]);
        assert_eq!(article.images_under(true).collect::<Vec<_>>(), [&picture("https://example.com/in-a-table.png")]);
        // Nothing it links to is previewed under it, and none of it is cut.
        assert!(article.previews.is_empty());
        assert_eq!(article.whole, None);

        // A note with the same text is a note: its lines as written, its
        // picture where it is as well, the page it links to previewed.
        let note = parse(body, 10_000);
        assert_eq!(note.segments.first(), Some(&Segment::Text("A paragraph on\ntwo lines.".to_string())));
        assert_eq!(note.segments.get(1), Some(&Segment::Picture(0)));
        assert_eq!(note.images.len(), 2);
        assert_eq!(note.previews.last().map(String::as_str), Some("https://example.com/a/page"));
    }

    /// What the tags `tags` say, each given as its fields.
    fn tagged_by(tags: &[&[&str]]) -> Tagged {
        let tags = tagged(tags);
        Tagged::of(tags.iter().map(Vec::as_slice))
    }

    fn emoji(shortcode: &str, url: &str) -> Segment {
        Segment::Emoji(CustomEmoji { shortcode: shortcode.into(), url: url.into() })
    }

    #[test]
    fn an_emoji_of_the_notes_own_stands_where_its_short_code_was() {
        let (cat, look) = ("https://i.example.com/cat.gif", "https://cdn.example.com/look.png");
        let own = tagged_by(&[&["emoji", "funkycat_sm", cat], &["emoji", "look-left", look], &["t", "music"]]);
        let said = |text: &str| parse_tagged(text, 1_000, &own).segments;

        assert_eq!(said(":funkycat_sm:"), [emoji("funkycat_sm", cat)]);
        assert_eq!(said("Ideas? :look-left:"), [text("Ideas? "), emoji("look-left", look)]);
        // Against the text on either side, and one after the other.
        assert_eq!(
            said("so:funkycat_sm::look-left:it goes"),
            [text("so"), emoji("funkycat_sm", cat), emoji("look-left", look), text("it goes")]
        );
        // A colon that closes no code may open one.
        assert_eq!(said("at 12:30:funkycat_sm:"), [text("at 12:30"), emoji("funkycat_sm", cat)]);
        assert_eq!(said("::funkycat_sm::"), [text(":"), emoji("funkycat_sm", cat), text(":")]);
        // What is marked stays marked on either side of it.
        let bold = Style { bold: true, ..Style::default() };
        assert_eq!(said("**a :funkycat_sm: b**"), [styled("a ", bold), emoji("funkycat_sm", cat), styled(" b", bold)]);
        // In a link it is the link's, and in code it is as written.
        assert_eq!(said("`:funkycat_sm:`"), [styled(":funkycat_sm:", Style { code: true, ..Style::default() })]);
        assert!(matches!(said("https://example.com/:funkycat_sm:/x").as_slice(), [Segment::Link { .. }, Segment::Preview(0)]));
    }

    #[test]
    fn only_a_code_the_note_has_a_tag_for_is_an_emoji() {
        let own = tagged_by(&[&["emoji", "known", "https://example.com/known.png"]]);
        let said = |text: &str| parse_tagged(text, 1_000, &own).segments;
        for written in [":unknown:", ":known", "known:", ": known :", ":KNOWN:", ":kno wn:"] {
            assert_eq!(said(written), [text(written)], "{written}");
        }
        // And a note with no such tag is read as it always was.
        assert_eq!(parse(":known: and 12:30", 1_000), parse_tagged(":known: and 12:30", 1_000, &Tagged::default()));
        assert_eq!(parse(":known:", 1_000).segments, [text(":known:")]);
    }

    #[test]
    fn an_emoji_tag_names_a_short_code_and_a_picture_on_the_web() {
        let named = |fields: &[&str]| CustomEmoji::named(&tag(fields));
        let cat = CustomEmoji { shortcode: "cat".into(), url: "https://example.com/cat.png".into() };
        assert_eq!(named(&["emoji", "cat", "https://example.com/cat.png"]), Some(cat.clone()));
        // The set it is from, if the tag says, is not asked about.
        assert_eq!(named(&["emoji", "cat", "https://example.com/cat.png", "30030:abc:cats"]), Some(cat.clone()));
        for not_one in [
            &["emoji", "cat"][..],
            &["emoji", "", "https://example.com/cat.png"],
            &["emoji", "c at", "https://example.com/cat.png"],
            &["emoji", "c:at", "https://example.com/cat.png"],
            &["emoji", "cat", "data:image/png;base64,AAAA"],
            &["emoji", "cat", "file:///etc/passwd"],
            &["emoji", "cat", "not an address"],
            &["imeta", "cat", "https://example.com/cat.png"],
        ] {
            assert_eq!(named(not_one), None, "{not_one:?}");
        }
        // A short code is named once: the first tag for it is the one.
        let twice =
            tagged_by(&[&["emoji", "cat", "https://example.com/cat.png"], &["emoji", "cat", "https://example.com/dog.png"]]);
        assert_eq!(twice.emoji, [cat.clone()]);
        // Alone, as a reaction says it.
        assert_eq!(CustomEmoji::alone(" :cat:\n", &twice.emoji), Some(&cat));
        for not_alone in [":cat: yes", "cat", ":dog:", "::", ""] {
            assert_eq!(CustomEmoji::alone(not_alone, &twice.emoji), None, "{not_alone:?}");
        }
    }

    #[test]
    fn an_emoji_counts_as_two_letters_and_is_whole_or_not_there() {
        let own = tagged_by(&[&["emoji", "a_very_long_short_code", "https://example.com/a.png"]]);
        let content = parse_tagged("ab :a_very_long_short_code: cd", 1_000, &own);
        assert_eq!(content.line_chars, [3 + 2 + 3]);
        // As plain words, it is as it was written.
        let words: String = content.segments.iter().map(|piece| piece.words(&|_| String::new())).collect();
        assert_eq!(words, "ab :a_very_long_short_code: cd");
        // Where the note is cut before it, it is left out whole.
        let cut = parse_tagged("abcdefgh :a_very_long_short_code: cd", 9, &own);
        assert_eq!(cut.segments, [text("abcdefgh\u{2026}")]);
        assert!(cut.whole.is_some_and(|whole| whole.segments.len() == 3));
    }

    #[test]
    fn text_is_taken_apart_at_its_emoji_and_reads_without_them_where_there_is_no_room() {
        use super::Written;
        let cat = CustomEmoji { shortcode: "cat".into(), url: "https://example.com/cat.png".into() };
        let known = [cat.clone()];
        assert_eq!(
            CustomEmoji::pieces("liminal :cat: the :dog:", &known),
            [Written::Text("liminal "), Written::Emoji(&cat), Written::Text(" the :dog:")]
        );
        assert_eq!(CustomEmoji::pieces(":cat:", &known), [Written::Emoji(&cat)]);
        assert_eq!(CustomEmoji::pieces("no emoji: none", &known), [Written::Text("no emoji: none")]);
        assert!(CustomEmoji::pieces("", &known).is_empty());

        // Without them: the words, with one space where each stood among them.
        for (text, without) in [
            ("liminal :cat:", "liminal"),
            (":cat: liminal", "liminal"),
            ("li :cat: mi :cat::cat: nal", "li mi nal"),
            ("limi:cat:nal", "limi nal"),
            // None in it, and nothing but them: as it is.
            ("liminal :dog:", "liminal :dog:"),
            (":cat: :cat:", ":cat: :cat:"),
            ("", ""),
        ] {
            assert_eq!(CustomEmoji::left_out(text, &known), without, "{text:?}");
        }
        assert_eq!(CustomEmoji::left_out("liminal :cat:", &[]), "liminal :cat:");

        // And a note says which of its own it names, each once.
        let own =
            tagged_by(&[&["emoji", "cat", "https://example.com/cat.png"], &["emoji", "unused", "https://example.com/u.png"]]);
        let content = parse_tagged(":cat: and :cat:\n\n| a |\n|---|\n| :cat: |", 1_000, &own);
        assert_eq!(content.emoji(), [cat]);
        assert!(parse("plain", 100).emoji().is_empty());
    }
}
