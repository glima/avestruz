// SPDX-License-Identifier: MIT

//! What a web page says of itself, for showing under a note that links to
//! it: its title, a few words about it, and a picture.
//!
//! Pages say this in the `meta` tags of their head, most of them as Open
//! Graph (`og:title`, `og:description`, `og:image`), which is what other
//! clients and every chat program read. Only the head is fetched and read,
//! with a tokenizer: nothing of the page is run, laid out or kept.
//!
//! A link that answers as a video, where a page was asked for, is one the
//! address did not give away: the answer is [`Linked::Video`], and the
//! row offers to play it (see [`crate::video`]).
//!
//! A YouTube video is asked what it is called the short way (see
//! [`Video::about`](crate::youtube::Video::about)): its page says so too,
//! most of a megabyte in.
//!
//! A post on X is asked for whole, where X says what its own embed is to
//! draw (see [`crate::x_post`]): the answer is [`Linked::Post`], and its
//! card shows all of it when it is asked to. If X does not answer that
//! way, the post is a page like any other.
//!
//! An item on Stacker News is asked for whole as well, of the site's
//! own interface (see [`crate::stacker_news`]): the answer is
//! [`Linked::Item`], and its card says what was put into it and shows
//! all of it when it is asked to. Its page is sent to nothing but a
//! browser.
//!
//! A view asks the [`PreviewStore`] for the preview of an address, as it
//! asks for pictures (see [`Requests`]): the app hears of it as a
//! [`Message::LoadPreview`](crate::messages::Message::LoadPreview). A page
//! is asked once in a run, whatever it answers: one that is gone, or says
//! nothing of itself, is ordinary. One that nobody answered for (no
//! network, a server that failed: see [`Unfetched`]) is asked again when
//! its reader takes a new look, as a picture is (see
//! [`PreviewStore::try_again`] and [`crate::images`]). There is no disk
//! cache.
//!
//! A page that was not reached because no host goes by the name in its
//! address, as the system says, is [`Linked::Nowhere`]: what a note
//! wrote as the name of a site, without `https://` before it (see
//! [`crate::nostr::domains`]), was then none, and is shown as it was
//! written ([`PreviewStore::is_nowhere`]). It is asked again at a new
//! look too, for the system may have had nobody to ask.
//!
//! Addresses come from whoever wrote a note. They are fetched as everything
//! is (see [`crate::http`]): the page's server sees the request, as the
//! server of a note's picture does.

use std::collections::{HashMap, HashSet};

use html5gum::{DefaultEmitter, Token, Tokenizer};
use reqwest::Url;
use tokio::sync::mpsc;

use crate::http::{self, Unfetched};
use crate::requests::Requests;
use crate::stacker_news::{self, Item};
use crate::x_post::{self, Post};
use crate::youtube;

/// How much of a page is read looking for the end of its head. Most heads
/// end within a few thousand bytes; some sites put a megabyte of script
/// before what they say of themselves.
const MAX_HEAD_BYTES: usize = 2 * 1024 * 1024;

/// How much of what YouTube answers about a video is read: it is a few
/// hundred bytes.
const MAX_ABOUT_BYTES: usize = 64 * 1024;

/// How much of what X answers about a post is read: a few thousand bytes
/// for most, and several times that for one that quotes another and
/// carries a card.
const MAX_POST_BYTES: usize = 256 * 1024;

/// How much of what Stacker News answers about an item is read: what it
/// says and the first answers to it, which were some twenty thousand
/// bytes of one with two hundred answers.
const MAX_ITEM_BYTES: usize = 256 * 1024;

/// How many pages may be on their way at once, and how many requests may
/// wait between a view asking and the app answering.
const MAX_IN_FLIGHT: usize = 4;
const REQUEST_QUEUE: usize = 32;

/// How many characters of a title and of a description are kept: more than
/// a preview has room to show.
const TITLE_MAX_CHARS: usize = 200;
const DESCRIPTION_MAX_CHARS: usize = 300;

/// What a link a note took for a page turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Linked {
    /// A page, and what it says of itself.
    Page(LinkPreview),
    /// A video: that is what its server calls it.
    Video,
    /// A post on X, as X says what it is.
    Post(Post),
    /// An item on Stacker News, as Stacker News says what it is.
    Item(Box<Item>),
    /// Nothing at all: it was not reached, and the system says that no
    /// host goes by the name it gives (see [`http::names_no_host`]).
    Nowhere,
}

/// What a web page says of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkPreview {
    /// What it is called.
    pub title: String,
    /// A few words about it, if it has any.
    pub description: Option<String>,
    /// The address of the picture it is shared with, if it has one that can
    /// be fetched.
    pub image: Option<String>,
    /// The address of its site's icon, which stands for a page that has
    /// no picture: the one the page names, a drawing or the largest
    /// before any other, or else where a site's icon is by custom
    /// (`/favicon.ico`). `None` if that can't be fetched.
    pub icon: Option<String>,
    /// The site it is on: its host, without a leading `www.`.
    pub site: String,
}

/// `text` as one line: runs of blank space and line breaks made one space,
/// none at either end, and `max_chars` characters at most. `None` if that
/// leaves nothing, or if the text was not read as it was written: a page
/// that is not in UTF-8 says nothing rather than something garbled.
fn one_line(text: &str, max_chars: usize) -> Option<String> {
    if text.contains(char::REPLACEMENT_CHARACTER) {
        return None;
    }
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = if line.chars().count() > max_chars {
        let head: String = line.chars().take(max_chars).collect();
        format!("{}\u{2026}", head.trim_end())
    } else {
        line
    };
    (!line.is_empty()).then_some(line)
}

/// What the head of a page says of the page, as it was found: each thing
/// said the way most trusted to be meant for sharing. A lower `rank` is
/// more trusted, and among equals the first one said stands.
#[derive(Default)]
struct Said {
    title: Option<(u8, String)>,
    description: Option<(u8, String)>,
    image: Option<(u8, String)>,
    icon: Option<(u8, String)>,
}

/// How many pixels a side an icon is from, to be taken before one that
/// does not say how large it is: more than the small ones made for the
/// corner of a tab.
const ICON_LARGE: u32 = 48;

/// Where the icon of a site is if its pages name none, from the root of
/// the site: what every browser asks for.
const ICON_BY_CUSTOM: &str = "/favicon.ico";

impl Said {
    /// Keep `value` in `slot` if nothing as trusted is there.
    fn keep(slot: &mut Option<(u8, String)>, rank: u8, value: String) {
        if slot.as_ref().is_none_or(|(kept, _)| rank < *kept) {
            *slot = Some((rank, value));
        }
    }

    /// Take in a `meta` tag that names `key` and says `content`.
    fn meta(&mut self, key: &str, content: String) {
        match key {
            "og:title" => Self::keep(&mut self.title, 0, content),
            "twitter:title" => Self::keep(&mut self.title, 1, content),
            "og:description" => Self::keep(&mut self.description, 0, content),
            "twitter:description" => Self::keep(&mut self.description, 1, content),
            "description" => Self::keep(&mut self.description, 2, content),
            "og:image:secure_url" => Self::keep(&mut self.image, 0, content),
            "og:image" | "og:image:url" => Self::keep(&mut self.image, 1, content),
            "twitter:image" | "twitter:image:src" => Self::keep(&mut self.image, 2, content),
            _ => {}
        }
    }

    /// Take in a `link` tag that says what it links to is (`rel`), where
    /// that is (`href`), and maybe how large (`sizes`) and of what kind
    /// (`kind`), if it is an icon of the site: a drawing before any
    /// other, which is sharp at any size; then one made large, for a
    /// phone's home screen or by what it says of its size; then any.
    /// Not one made to be a mask, which is a shape and no picture.
    fn link(&mut self, rel: &str, href: String, sizes: Option<&str>, kind: Option<&str>) {
        let is = |what: &str| rel.split_ascii_whitespace().any(|said| said.eq_ignore_ascii_case(what));
        let touch = is("apple-touch-icon") || is("apple-touch-icon-precomposed");
        if !(is("icon") || touch) || href.trim().is_empty() {
            return;
        }
        let path = href.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
        let drawing = kind.is_some_and(|kind| kind.trim().eq_ignore_ascii_case("image/svg+xml")) || path.ends_with(".svg");
        // The largest side it says it has: `sizes="16x16 64x64"`.
        let side = sizes
            .into_iter()
            .flat_map(str::split_ascii_whitespace)
            .filter_map(|size| size.split_once(['x', 'X'])?.0.parse::<u32>().ok())
            .max();
        let rank = match (drawing, touch, side) {
            (true, _, _) => 0,
            (_, true, _) => 1,
            (_, _, Some(side)) if side >= ICON_LARGE => 1,
            _ => 2,
        };
        Self::keep(&mut self.icon, rank, href);
    }
}

/// What the page at `url` says of itself in `html`, which is its head, or
/// starts with it. `None` if it gives itself no title: there is nothing to
/// call it by.
pub fn parse(html: &str, url: &Url) -> Option<LinkPreview> {
    let mut said = Said::default();
    // The text between `<title>` and `</title>`, while between them.
    let mut title: Option<String> = None;

    // Told to treat what is in a `title` or a `script` as text, which is
    // what a browser does: a tag written inside one is not a tag.
    let mut emitter = DefaultEmitter::default();
    emitter.naively_switch_states(true);
    for Ok(token) in Tokenizer::new_with_emitter(html, emitter) {
        match token {
            Token::StartTag(tag) => match tag.name.as_slice() {
                b"meta" => {
                    let value =
                        |name: &str| tag.attributes.get(name.as_bytes()).map(|value| String::from_utf8_lossy(value).into_owned());
                    // Open Graph says `property`, the rest say `name`, and
                    // pages mix the two up.
                    if let (Some(key), Some(content)) = (value("property").or_else(|| value("name")), value("content")) {
                        said.meta(key.trim().to_ascii_lowercase().as_str(), content);
                    }
                }
                b"link" => {
                    let value =
                        |name: &str| tag.attributes.get(name.as_bytes()).map(|value| String::from_utf8_lossy(value).into_owned());
                    if let (Some(rel), Some(href)) = (value("rel"), value("href")) {
                        said.link(&rel, href, value("sizes").as_deref(), value("type").as_deref());
                    }
                }
                b"title" => title = Some(String::new()),
                b"body" => break,
                _ => {}
            },
            Token::String(text) => {
                if let Some(title) = &mut title {
                    title.push_str(&String::from_utf8_lossy(&text));
                }
            }
            Token::EndTag(tag) => match tag.name.as_slice() {
                b"title" => {
                    if let Some(title) = title.take() {
                        Said::keep(&mut said.title, 2, title);
                    }
                }
                b"head" => break,
                _ => {}
            },
            _ => {}
        }
    }

    let host = url.host_str().unwrap_or_default();
    Some(LinkPreview {
        title: said.title.and_then(|(_, title)| one_line(&title, TITLE_MAX_CHARS))?,
        description: said.description.and_then(|(_, description)| one_line(&description, DESCRIPTION_MAX_CHARS)),
        // Relative to the page, as pages write it; and fetched only if it
        // is where anything is fetched from.
        image: said
            .image
            .and_then(|(_, image)| url.join(image.trim()).ok())
            .filter(|image| image.scheme() == "https")
            .map(String::from),
        // The one it names, or where one is by custom: relative to the
        // page as well.
        icon: url
            .join(said.icon.as_ref().map_or(ICON_BY_CUSTOM, |(_, icon)| icon.trim()))
            .ok()
            .filter(|icon| icon.scheme() == "https")
            .map(String::from),
        site: host.strip_prefix("www.").unwrap_or(host).to_string(),
    })
}

/// Fetch the head of the page at `url` and read what the page says of
/// itself; or hear that it is a video, and fetch none of it.
///
/// A page that could not be fetched may be there later; one that was and
/// says nothing of itself will say nothing then either.
pub async fn fetch(http: reqwest::Client, url: String) -> Result<Linked, Unfetched> {
    if let Some(video) = youtube::video_at(&url) {
        let answer = http::get_or_why(&http, &video.about(), MAX_ABOUT_BYTES).await?;
        let title = youtube::title(&answer).and_then(|title| one_line(&title, TITLE_MAX_CHARS));
        let title = title.ok_or_else(|| Unfetched::for_good("YouTube does not say what it is called"))?;
        return Ok(Linked::Page(LinkPreview {
            title,
            description: None,
            image: None,
            icon: None,
            site: "youtube.com".to_string(),
        }));
    }
    if let Some(post) = x_post::post_at(&url) {
        // What can't be had this way may yet be had as a page.
        let answer = http::get_from_or_why(&http, &post.about(), x_post::ASKED_FROM, MAX_POST_BYTES).await;
        if let Some(post) = answer.ok().and_then(|answer| x_post::read(&answer)) {
            return Ok(Linked::Post(post));
        }
    }
    if let Some(item) = stacker_news::item_at(&url) {
        match http::post_json_or_why(&http, stacker_news::ASKED_AT, item.asked(), MAX_ITEM_BYTES).await {
            Ok(answer) => {
                if let Some(item) = stacker_news::read(&answer) {
                    return Ok(Linked::Item(Box::new(item)));
                }
            }
            // Nobody answered: its page would say no more, which is
            // sent to nothing but a browser.
            Err(why) if why.passing => return Err(why),
            // What can't be had this way may yet be had as a page.
            Err(_) => {}
        }
    }
    match http::get_page_head(&http, &url, MAX_HEAD_BYTES).await {
        Ok(http::Linked::Video) => Ok(Linked::Video),
        Ok(http::Linked::Page(head)) => parse(&String::from_utf8_lossy(&head.bytes), &head.url)
            .map(Linked::Page)
            .ok_or_else(|| Unfetched::for_good("it gives itself no title")),
        // Nobody answered: because there is nobody by that name, if the
        // system says so.
        Err(why) if why.passing && http::names_no_host(&url).await => Ok(Linked::Nowhere),
        Err(why) => Err(why),
    }
}

/// What the store has to say about the preview of a page.
#[derive(Debug, PartialEq, Eq)]
pub enum PreviewState<'a> {
    Ready(&'a LinkPreview),
    /// Not a page at all, but a video.
    Video,
    /// A post on X.
    Post(&'a Post),
    /// An item on Stacker News.
    Item(&'a Item),
    /// Asked for, or about to be.
    Loading,
    /// The page could not be fetched or says nothing of itself. It is
    /// not asked again by itself: where nobody answered for it, when its
    /// reader takes a new look (see [`PreviewStore::try_again`]).
    Nothing,
}

/// What the pages asked about so far say of themselves, by address. See the
/// [module docs](self).
pub struct PreviewStore {
    /// The links that answered, and (`None`) those that had nothing to say.
    known: HashMap<String, Option<Linked>>,
    /// The links nobody answered for, which may answer yet (see
    /// [`Unfetched::passing`]).
    unreached: HashSet<String>,
    /// Those of them that name no host, as far as the system said when
    /// they were last asked (see [`Linked::Nowhere`]).
    nowhere: HashSet<String>,
    /// The asking for those not known.
    requests: Requests<String>,
}

impl PreviewStore {
    /// An empty store, and the receiving end of its requests.
    pub fn new() -> (Self, mpsc::Receiver<String>) {
        let (requests, receiver) = Requests::new(REQUEST_QUEUE, MAX_IN_FLIGHT);
        (Self { known: HashMap::new(), unreached: HashSet::new(), nowhere: HashSet::new(), requests }, receiver)
    }

    /// What the page at `url` says of itself, if that is known; otherwise
    /// ask for it.
    pub fn get(&self, url: &str) -> PreviewState<'_> {
        match self.known.get(url) {
            Some(Some(Linked::Page(preview))) => PreviewState::Ready(preview),
            Some(Some(Linked::Video)) => PreviewState::Video,
            Some(Some(Linked::Post(post))) => PreviewState::Post(post),
            Some(Some(Linked::Item(item))) => PreviewState::Item(item),
            Some(Some(Linked::Nowhere) | None) => PreviewState::Nothing,
            None if self.unreached.contains(url) => PreviewState::Nothing,
            None => {
                self.requests.ask(&url.to_string());
                // One that named no host is asked again as any that was
                // not reached is, and is nothing until it answers: no
                // room is kept for what is not expected, so a name
                // that is none is as it was at every new look.
                if self.nowhere.contains(url) { PreviewState::Nothing } else { PreviewState::Loading }
            }
        }
    }

    /// Whether `url` names no host, as far as is known: it was asked
    /// for, and the system said that nothing goes by that name. What a
    /// note wrote as the name of a site, without `https://`, was then
    /// no such thing, and is shown as it was written.
    pub fn is_nowhere(&self, url: &str) -> bool {
        self.nowhere.contains(url)
    }

    /// A request reached the app. Returns whether to start fetching the
    /// page: not if it is known or on its way already, and not while as
    /// many as may be are.
    pub fn begin(&mut self, url: &String) -> bool {
        let wanted = !self.known.contains_key(url) && !self.unreached.contains(url);
        self.requests.begin(url, wanted)
    }

    /// The fetch of `url` ended: with what was found there, or with
    /// nothing to show for it, and whether that may pass.
    pub fn finish(&mut self, url: String, found: Result<Linked, Unfetched>) {
        self.requests.end(&url);
        match found {
            // It may be the system that was wrong, with no network to
            // ask: asked again as what was not reached is.
            Ok(Linked::Nowhere) => {
                self.nowhere.insert(url.clone());
                self.unreached.insert(url);
            }
            Ok(found) => {
                self.nowhere.remove(&url);
                self.known.insert(url, Some(found));
            }
            Err(why) if why.passing => {
                self.unreached.insert(url);
            }
            Err(_) => {
                self.nowhere.remove(&url);
                self.known.insert(url, None);
            }
        }
    }

    /// Whether the card of the page at `url` is one that shows more of
    /// what it is of when it is asked to: a post on X, or an item on
    /// Stacker News, that answered. Nothing is asked for it.
    pub fn unfolds(&self, url: &str) -> bool {
        matches!(self.known.get(url), Some(Some(Linked::Post(_) | Linked::Item(_))))
    }

    /// Have the pages nobody answered for asked again, by the next view
    /// that links to one. Returns how many there were. For when their
    /// reader takes a new look, and not otherwise: a preview that turns
    /// up makes its row taller.
    pub fn try_again(&mut self) -> usize {
        let unreached = self.unreached.len();
        self.unreached.clear();
        unreached
    }
}

#[cfg(test)]
mod tests {
    use super::{LinkPreview, Linked, PreviewState, PreviewStore, parse};
    use crate::http::Unfetched;
    use reqwest::Url;

    fn read(html: &str) -> Option<LinkPreview> {
        parse(html, &Url::parse("https://www.example.com/a/page?x=1").unwrap())
    }

    #[test]
    fn a_page_is_shown_as_it_says_it_wants_to_be_shared() {
        let preview = read(
            r#"<!doctype html><html><head>
            <meta charset="utf-8">
            <title>Lastbook</title>
            <meta name="description" content="For search engines.">
            <meta property="og:title" content="Lastbook &mdash; Everything you need to survive &amp; rebuild society.">
            <meta property="og:description" content="Free, open-source survival library.
                Works offline.">
            <meta property="og:image" content="https://cdn.example.com/card.png">
            </head><body><h1>Not this</h1></body></html>"#,
        )
        .unwrap();

        assert_eq!(
            preview,
            LinkPreview {
                title: "Lastbook — Everything you need to survive & rebuild society.".into(),
                description: Some("Free, open-source survival library. Works offline.".into()),
                image: Some("https://cdn.example.com/card.png".into()),
                icon: Some("https://www.example.com/favicon.ico".into()),
                site: "example.com".into(),
            }
        );
    }

    #[test]
    fn the_icon_of_a_site_is_the_drawing_or_the_largest_its_page_names_or_where_one_is_by_custom() {
        let icon = |head: &str| read(&format!("<head><title>A page</title>{head}</head>")).unwrap().icon;
        let at = |path: &str| Some(format!("https://www.example.com{path}"));
        // None named: where every browser looks.
        assert_eq!(icon(""), at("/favicon.ico"));
        // The one named, relative to the page as it is written.
        assert_eq!(icon(r#"<link rel="icon" href="assets/favicon.svg" type="image/svg+xml">"#), at("/a/assets/favicon.svg"));
        assert_eq!(icon(r#"<link rel="SHORTCUT ICON" href="/fav.ico">"#), at("/fav.ico"));
        // A drawing before any other, wherever it stands; then one made
        // large; then the first of the rest.
        let several = r#"
            <link rel="icon" href="/16.png" sizes="16x16">
            <link rel="icon" href="/192.png" sizes="32x32 192x192">
            <link rel="apple-touch-icon" href="/touch.png">
            <link rel="icon" type="image/svg+xml" href="/drawn">
            <link rel="mask-icon" href="/mask.svg" color="black">"#;
        assert_eq!(icon(several), at("/drawn"));
        assert_eq!(icon(&several.replace(r#"type="image/svg+xml""#, "")), at("/192.png"));
        assert_eq!(
            icon(r#"<link rel="icon" href="/16.png" sizes="16x16"><link rel="apple-touch-icon" href="/touch.png">"#),
            at("/touch.png")
        );
        assert_eq!(icon(r#"<link rel="icon" href="/a.png"><link rel="icon" href="/b.png" sizes="any">"#), at("/a.png"));
        // What is no icon of the site is none, and neither is one that
        // would not be fetched: then it is where one is by custom.
        assert_eq!(
            icon(r#"<link rel="stylesheet" href="/icon.css"><link rel="mask-icon" href="/mask.svg">"#),
            at("/favicon.ico")
        );
        assert_eq!(icon(r#"<link rel="icon" href="http://plain.example.com/i.png">"#), None);
        assert_eq!(icon(r#"<link rel="icon" href="data:image/png;base64,AAAA">"#), None);
    }

    #[test]
    fn what_is_meant_for_sharing_is_taken_before_what_is_not_wherever_it_stands() {
        let preview = read(
            r#"<head>
            <meta name="twitter:title" content="For Twitter">
            <meta name="twitter:image" content="/twitter.png">
            <meta property="og:title" content="For sharing">
            <meta property="og:title" content="For sharing, again">
            <title>For the tab</title>
            <meta name="twitter:description" content="About it, for Twitter">
            </head>"#,
        )
        .unwrap();

        assert_eq!(preview.title, "For sharing", "Open Graph first, and the first of it");
        assert_eq!(preview.description.as_deref(), Some("About it, for Twitter"));
        assert_eq!(preview.image.as_deref(), Some("https://www.example.com/twitter.png"), "relative to the page");
    }

    #[test]
    fn a_page_with_only_a_title_is_called_by_it() {
        let preview = read("<html><head><title>\n  Just a\n  title </title></head></html>").unwrap();
        assert_eq!(
            preview,
            LinkPreview {
                title: "Just a title".into(),
                description: None,
                image: None,
                icon: Some("https://www.example.com/favicon.ico".into()),
                site: "example.com".into(),
            }
        );

        // Pages name what they say with `name` where `property` belongs,
        // and in whatever case.
        assert_eq!(read(r#"<meta name="OG:Title" content="Mixed up">"#).unwrap().title, "Mixed up");
    }

    #[test]
    fn a_page_that_gives_itself_no_title_has_no_preview() {
        assert_eq!(read(""), None);
        assert_eq!(read("<html><head><title>  </title></head></html>"), None);
        assert_eq!(read(r#"<head><meta property="og:description" content="About nothing"></head>"#), None);
        assert_eq!(read("plain text, not a page at all"), None);
    }

    #[test]
    fn only_the_head_is_read_and_what_is_written_in_a_script_is_not_a_tag() {
        let preview = read(
            r#"<head>
            <script>var page = '<title>From a script</title><meta property="og:title" content="From a script">';</script>
            <title>The page</title>
            </head>
            <body><svg><title>A drawing</title></svg><meta property="og:title" content="From the body"></body>"#,
        )
        .unwrap();
        assert_eq!(preview.title, "The page");
    }

    #[test]
    fn a_picture_that_would_not_be_fetched_is_left_out() {
        let picture =
            |address: &str| read(&format!(r#"<title>t</title><meta property="og:image" content="{address}">"#)).unwrap().image;
        assert_eq!(picture("http://example.com/card.png"), None, "only https is fetched");
        assert_eq!(picture("data:image/png;base64,AAAA"), None);
        assert_eq!(picture("//cdn.example.com/card.png").as_deref(), Some("https://cdn.example.com/card.png"));
        assert_eq!(picture("card.png").as_deref(), Some("https://www.example.com/a/card.png"));
    }

    #[test]
    fn long_texts_are_cut_and_garbled_ones_dropped() {
        let long = "word ".repeat(200);
        let preview = read(&format!(r#"<title>{long}</title><meta name="description" content="{long}">"#)).unwrap();
        assert_eq!(preview.title.chars().count(), 200);
        assert!(preview.title.ends_with("word…"), "{}", preview.title);
        assert!(preview.description.unwrap().chars().count() <= 301);

        // Read as UTF-8 from a page written as something else.
        let garbled = String::from_utf8_lossy(b"<title>caf\xe9</title><meta name=description content='fine'>").into_owned();
        assert_eq!(read(&garbled), None, "no title that can be read");
    }

    #[test]
    fn a_page_is_asked_about_once_whatever_it_answers() {
        let (mut store, mut requests) = PreviewStore::new();
        let (answers, silent) = ("https://example.com/answers".to_string(), "https://example.com/silent".to_string());

        for _ in 0..3 {
            assert_eq!(store.get(&answers), PreviewState::Loading);
        }
        assert_eq!(requests.try_recv().ok().as_ref(), Some(&answers));
        assert!(requests.try_recv().is_err(), "asked once");
        assert!(store.begin(&answers));
        assert!(!store.begin(&answers), "on its way");

        let preview =
            LinkPreview { title: "Answers".into(), description: None, image: None, icon: None, site: "example.com".into() };
        store.finish(answers.clone(), Ok(Linked::Page(preview.clone())));
        assert_eq!(store.get(&answers), PreviewState::Ready(&preview));

        // A link that turned out to be a video is known as one.
        let video = "https://example.com/video".to_string();
        assert!(store.begin(&video));
        store.finish(video.clone(), Ok(Linked::Video));
        assert_eq!(store.get(&video), PreviewState::Video);

        assert_eq!(store.get(&silent), PreviewState::Loading);
        assert!(store.begin(&silent));
        store.finish(silent.clone(), Err(Unfetched::for_good("it gives itself no title")));
        assert_eq!(store.get(&silent), PreviewState::Nothing);
        assert!(!store.begin(&silent), "not asked again");
        let _ = requests.try_recv();
        assert!(requests.try_recv().is_err());
        // Not when its reader takes a new look either: it has answered.
        assert_eq!(store.try_again(), 0);
        assert_eq!(store.get(&silent), PreviewState::Nothing);
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn a_page_nobody_answered_for_is_asked_again_at_a_new_look() {
        let (mut store, mut requests) = PreviewStore::new();
        let slow = "https://example.com/slow".to_string();
        assert_eq!(store.get(&slow), PreviewState::Loading);
        assert_eq!(requests.try_recv().ok().as_ref(), Some(&slow));
        assert!(store.begin(&slow));
        store.finish(slow.clone(), Err(Unfetched { reason: "timed out".into(), passing: true }));

        // Until then there is nothing to show for it, and nothing is
        // asked: no row changes under whoever is reading.
        assert_eq!(store.get(&slow), PreviewState::Nothing);
        assert!(!store.begin(&slow));
        assert!(requests.try_recv().is_err());

        // A new look: the next row that links to it asks, and it answers.
        assert_eq!(store.try_again(), 1);
        assert_eq!(store.get(&slow), PreviewState::Loading);
        assert_eq!(requests.try_recv().ok().as_ref(), Some(&slow));
        assert!(store.begin(&slow));
        let preview =
            LinkPreview { title: "Slow".into(), description: None, image: None, icon: None, site: "example.com".into() };
        store.finish(slow.clone(), Ok(Linked::Page(preview.clone())));
        assert_eq!(store.get(&slow), PreviewState::Ready(&preview));
        assert_eq!(store.try_again(), 0);
    }

    #[test]
    fn a_page_no_host_goes_by_the_name_of_is_nowhere_until_it_answers() {
        let (mut store, mut requests) = PreviewStore::new();
        let named = "https://somthing.cmo/".to_string();
        let asked = |requests: &mut tokio::sync::mpsc::Receiver<String>| requests.try_recv().ok();
        assert_eq!(store.get(&named), PreviewState::Loading);
        assert!(!store.is_nowhere(&named), "not before it was asked for");
        assert_eq!(asked(&mut requests).as_ref(), Some(&named));
        assert!(store.begin(&named));
        store.finish(named.clone(), Ok(Linked::Nowhere));

        // Nothing is shown for it, and nothing asked.
        assert!(store.is_nowhere(&named));
        assert_eq!(store.get(&named), PreviewState::Nothing);
        assert_eq!(asked(&mut requests), None);

        // A new look: it is asked again, as what was not reached is,
        // for the system may have had nobody to ask. Nothing is
        // expected of it meanwhile: no room is kept, and it is nowhere
        // still, so a name that is none looks the same at every look.
        assert_eq!(store.try_again(), 1);
        assert_eq!(store.get(&named), PreviewState::Nothing);
        assert!(store.is_nowhere(&named));
        assert_eq!(asked(&mut requests).as_ref(), Some(&named));
        assert!(store.begin(&named));
        store.finish(named.clone(), Ok(Linked::Nowhere));
        assert!(store.is_nowhere(&named));

        // Not reached, for whatever reason: as it was. Answered, with a
        // page or with a no: somewhere after all.
        let page = LinkPreview { title: "Here".into(), description: None, image: None, icon: None, site: "somthing.cmo".into() };
        for (found, somewhere) in [
            (Err(Unfetched { reason: "timed out".into(), passing: true }), false),
            (Err(Unfetched::for_good("404")), true),
            (Ok(Linked::Page(page.clone())), true),
        ] {
            let (mut store, _requests) = PreviewStore::new();
            let _ = store.get(&named);
            assert!(store.begin(&named));
            store.finish(named.clone(), Ok(Linked::Nowhere));
            assert_eq!(store.try_again(), 1);
            let _ = store.get(&named);
            assert!(store.begin(&named));
            store.finish(named.clone(), found.clone());
            assert_eq!(store.is_nowhere(&named), !somewhere, "{found:?}");
        }
    }
}
