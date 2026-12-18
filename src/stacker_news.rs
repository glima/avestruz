// SPDX-License-Identifier: MIT

//! Items on Stacker News: telling a link to one from any other, and
//! reading what Stacker News says of it.
//!
//! The page of an item is sent to a browser and to nothing else: whatever
//! asks for it is first sent a puzzle, which is a program to run, and
//! this client runs none. So a link to one had no preview at all. What
//! that page shows is sent, as JSON, by the site's own GraphQL interface
//! to whoever asks it, which is what the page itself does; so that is
//! asked here, for the item and the first of what was answered to it,
//! and the item is drawn on a card of its own (see
//! [`link_preview`](mod@crate::views::components::link_preview)): what it
//! is called and what it links to, who posted it and where, what was
//! put into it, what it says, and what was said under it.
//!
//! Stacker News documents none of this for others to use: it may answer
//! otherwise, or not at all, from one day to the next. An item that
//! can't be read this way is asked for as any linked page is.
//!
//! It is asked when the row that links to an item comes into view, as
//! the page of any link is (see [`crate::previews`]): Stacker News then
//! sees that the item was looked at from this address.

use jiff::Timestamp;
use reqwest::Url;
use serde::Deserialize;

use crate::nostr::content::{self, Attachment, Content, Segment, Tagged};

/// Where Stacker News is asked what an item is.
pub const ASKED_AT: &str = "https://stacker.news/api/graphql";

/// Where what was uploaded to Stacker News is: the pictures of those
/// who post there, and those in what they say, each by its number.
const MEDIA: &str = "https://m.stacker.news/";

/// What is asked of an item: what its card shows, and no more.
const QUERY: &str = "query($id: ID!) { item(id: $id) { \
    createdAt deletedAt title url text subNames sats boost bounty ncomments \
    poll { count options { option count } } \
    user { name photoId } \
    root { title } \
    comments(sort: \"top\") { comments { createdAt deletedAt text sats ncomments user { name photoId } } } \
    } }";

/// How many characters of what an item says are kept, as it was
/// written, and of what each of the answers to it says: the rest is
/// where the item is.
const TEXT_MAX_CHARS: usize = 2_500;
const REPLY_MAX_CHARS: usize = 400;

/// How many characters of what an item is called are kept, of a name,
/// and of each thing a poll offers.
const TITLE_MAX_CHARS: usize = 300;
const NAME_MAX_CHARS: usize = 100;
const OPTION_MAX_CHARS: usize = 200;

/// How many characters of what an item says its card shows before it is
/// asked for all of it: more than it has room for.
const GIST_MAX_CHARS: usize = 300;

/// How many of the answers to an item are shown under it: the first
/// ones, as Stacker News puts them first.
const MAX_REPLIES: usize = 3;

/// How many of the things a poll offers are shown, and of the
/// territories an item is in.
const MAX_OPTIONS: usize = 12;
const MAX_TERRITORIES: usize = 3;

/// Which item a link is to: the number Stacker News knows it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemId(String);

impl ItemId {
    /// `id` as the number of an item, if it is shaped like one: nothing
    /// but figures, and no more of them than such a number has.
    fn parse(id: &str) -> Option<Self> {
        (!id.is_empty() && id.len() <= 12 && id.bytes().all(|byte| byte.is_ascii_digit())).then(|| Self(id.to_string()))
    }

    /// What is sent to [`ASKED_AT`] to be told what the item is.
    pub fn asked(&self) -> String {
        serde_json::json!({ "query": QUERY, "variables": { "id": self.0 } }).to_string()
    }
}

/// The item on Stacker News `url` links to, if it links to one:
/// `/items/` and its number, whatever comes after (who is to be thanked
/// for the link, which answer to go to). Only an `https` link is one,
/// as with everything fetched. A territory, a profile or a search is
/// not an item.
pub fn item(url: &Url) -> Option<ItemId> {
    if url.scheme() != "https" {
        return None;
    }
    let host = url.host_str()?;
    if host.strip_prefix("www.").unwrap_or(host) != "stacker.news" {
        return None;
    }
    let mut path = url.path_segments()?;
    if path.next()? != "items" {
        return None;
    }
    ItemId::parse(path.next()?)
}

/// As [`item`], of an address as a note gives it.
pub fn item_at(url: &str) -> Option<ItemId> {
    item(&Url::parse(url).ok()?)
}

/// One of the things a poll offers, and how many chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub offered: String,
    pub chosen: u64,
}

/// An answer to an item, as far as it is shown under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// Who wrote it, by the name they go by, and the address of their
    /// picture.
    pub by: String,
    pub face: Option<String>,
    /// When it was written, in seconds since the Unix epoch.
    pub created_at: Option<u64>,
    /// What was put into it, in sats, and how many answered it in turn.
    pub sats: u64,
    pub replies: u64,
    /// What it says, as far as it is kept.
    pub said: Content,
}

/// An item on Stacker News, as far as Stacker News says what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// What it is called. An answer to another is called nothing: it
    /// goes by what the item it is under is called.
    pub title: Option<String>,
    /// What the item it is under is called, of an answer.
    pub under: Option<String>,
    /// Who posted it, by the name they go by, and the address of their
    /// picture.
    pub by: String,
    pub face: Option<String>,
    /// When it was posted, in seconds since the Unix epoch.
    pub created_at: Option<u64>,
    /// The territories it is in, without their `~`.
    pub territories: Vec<String>,
    /// The page it is about, of one that is a link to a page.
    pub link: Option<String>,
    /// What it says, as far as it is kept: Markdown, and read as that.
    pub said: Content,
    /// The start of what it says, on one line.
    pub gist: String,
    /// What was put into it, in sats; what was paid to have it higher
    /// up; and what is offered for an answer to it.
    pub sats: u64,
    pub boost: u64,
    pub bounty: Option<u64>,
    /// How many answers there are under it, all told.
    pub comments: u64,
    /// What it offers to choose from, of a poll.
    pub poll: Vec<Choice>,
    /// The first answers to it.
    pub replies: Vec<Reply>,
}

/// What Stacker News answers when it is [asked](ItemId::asked) what an
/// item is, as far as it is read.
#[derive(Deserialize)]
struct Answer {
    data: Option<Data>,
}

#[derive(Deserialize)]
struct Data {
    item: Option<Told>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Told {
    created_at: Option<String>,
    deleted_at: Option<String>,
    title: Option<String>,
    url: Option<String>,
    text: Option<String>,
    sub_names: Option<Vec<String>>,
    sats: Option<i64>,
    boost: Option<i64>,
    bounty: Option<i64>,
    ncomments: Option<i64>,
    poll: Option<Poll>,
    user: Option<User>,
    root: Option<Box<Told>>,
    comments: Option<Answers>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct User {
    name: Option<String>,
    photo_id: Option<u64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Poll {
    options: Vec<Offered>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Offered {
    option: Option<String>,
    count: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Answers {
    comments: Vec<Told>,
}

/// `text` cut to `max_chars` characters, without the room around it.
fn cut(text: &str, max_chars: usize) -> String {
    text.trim().chars().take(max_chars).collect()
}

/// A count Stacker News gives: none, where it gives none or less.
fn count(told: Option<i64>) -> u64 {
    told.and_then(|count| u64::try_from(count).ok()).unwrap_or_default()
}

/// When `told` was, in seconds since the Unix epoch, if it says.
fn at(told: Option<&str>) -> Option<u64> {
    told?.parse::<Timestamp>().ok().and_then(|at| u64::try_from(at.as_second()).ok())
}

/// The pictures `text`, which is Markdown, shows from what was uploaded
/// to Stacker News: their addresses end in no name that says what they
/// are, so that is said of them here, as a note's tags say it of what
/// the note links to.
fn uploaded(text: &str) -> Tagged {
    let attached = text
        .split("](")
        .skip(1)
        .filter_map(|after| after.split([')', ' ']).next())
        .filter(|address| address.strip_prefix(MEDIA).is_some_and(|number| ItemId::parse(number).is_some()))
        .map(|address| Attachment { url: address.to_string(), kind: Some("image/*".to_string()), ..Attachment::default() })
        .collect();
    Tagged { attached, ..Tagged::default() }
}

/// What ends what was cut short: on a line of its own, apart from the
/// last of what was kept.
const CUT: &str = "\n\n\u{2026}";

/// The start of `text`, as much as `max_chars` characters of it, ending
/// where something of it ends: a paragraph, if one ends in the second
/// half of that, or else a line, or else a word. With [`CUT`] after it
/// if that is not all of `text`.
fn start(text: &str, max_chars: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(max_chars) else {
        return text.to_string();
    };
    let kept = text.get(..end).unwrap_or_default();
    let half = kept.len() / 2;
    let ends = |with: &str| kept.rfind(with).filter(|at| *at >= half);
    // A word that ends where what is kept does is whole.
    let word = || match text.get(end..).is_some_and(|rest| rest.starts_with(char::is_whitespace)) {
        true => None,
        false => kept.rfind(char::is_whitespace),
    };
    let at = ends("\n\n").or_else(|| ends("\n")).or_else(word).unwrap_or(kept.len());
    format!("{}{CUT}", kept.get(..at).unwrap_or(kept).trim_end())
}

/// What `text` says, which is Markdown, as far as `max_chars`
/// characters of it (see [`start`]): read as what is known to be
/// Markdown is.
fn said(text: &str, max_chars: usize) -> Content {
    let text = start(text.trim(), max_chars);
    content::parse_markdown(&text, usize::MAX, &uploaded(&text))
}

/// The start of what `said` says, on one line: its words, without what
/// stands apart from them.
fn gist(said: &Content) -> String {
    let mut words = String::new();
    for segment in &said.segments {
        match segment {
            Segment::Text(text) | Segment::Styled { text, .. } => words.push_str(text),
            Segment::Link { label, .. } => words.push_str(label),
            Segment::Hashtag(tag) => {
                words.push('#');
                words.push_str(tag);
            }
            _ => words.push(' '),
        }
    }
    words.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(GIST_MAX_CHARS).collect()
}

impl User {
    /// The name they go by, and the address of their picture.
    fn shown(self) -> (String, Option<String>) {
        let name = cut(self.name.as_deref().unwrap_or_default(), NAME_MAX_CHARS);
        (name, self.photo_id.map(|number| format!("{MEDIA}{number}")))
    }
}

impl Told {
    /// It as an answer to an item: `None` if it was taken away.
    fn reply(self) -> Option<Reply> {
        if self.deleted_at.is_some() {
            return None;
        }
        let (by, face) = self.user.unwrap_or_default().shown();
        Some(Reply {
            by,
            face,
            created_at: at(self.created_at.as_deref()),
            sats: count(self.sats),
            replies: count(self.ncomments),
            said: said(self.text.as_deref().unwrap_or_default(), REPLY_MAX_CHARS),
        })
    }

    /// It as the item that was asked for: `None` if it was taken away,
    /// or says neither what it is called nor anything else.
    fn item(self) -> Option<Item> {
        if self.deleted_at.is_some() {
            return None;
        }
        let title = self.title.as_deref().map(|title| cut(title, TITLE_MAX_CHARS)).filter(|title| !title.is_empty());
        let under =
            self.root.and_then(|root| root.title).map(|title| cut(&title, TITLE_MAX_CHARS)).filter(|title| !title.is_empty());
        let text = self.text.unwrap_or_default();
        if title.is_none() && text.trim().is_empty() {
            return None;
        }
        let (by, face) = self.user.unwrap_or_default().shown();
        let said = said(&text, TEXT_MAX_CHARS);
        let poll = self.poll.map(|poll| poll.options).unwrap_or_default();
        let poll = poll
            .into_iter()
            .take(MAX_OPTIONS)
            .map(|offered| Choice {
                offered: cut(offered.option.as_deref().unwrap_or_default(), OPTION_MAX_CHARS),
                chosen: count(offered.count),
            })
            .filter(|choice| !choice.offered.is_empty())
            .collect();
        let replies = self.comments.map(|answers| answers.comments).unwrap_or_default();
        Some(Item {
            title,
            under,
            by,
            face,
            created_at: at(self.created_at.as_deref()),
            territories: self
                .sub_names
                .unwrap_or_default()
                .iter()
                .take(MAX_TERRITORIES)
                .map(|name| cut(name, NAME_MAX_CHARS))
                .collect(),
            // One that is opened: an address of the web, and no other.
            link: self.url.filter(|link| Url::parse(link).is_ok_and(|link| matches!(link.scheme(), "http" | "https"))),
            gist: gist(&said),
            said,
            sats: count(self.sats),
            boost: count(self.boost),
            bounty: self.bounty.map(|bounty| count(Some(bounty))).filter(|bounty| *bounty > 0),
            comments: count(self.ncomments),
            poll,
            replies: replies.into_iter().filter_map(Told::reply).take(MAX_REPLIES).collect(),
        })
    }
}

/// The item Stacker News answered with, when [asked](ItemId::asked)
/// what one is: `None` if what it sent is not that, or says there is no
/// such item, or none any more.
pub fn read(answer: &[u8]) -> Option<Item> {
    serde_json::from_slice::<Answer>(answer).ok()?.data?.item?.item()
}

#[cfg(test)]
mod tests {
    use super::{ASKED_AT, CUT, Choice, MAX_REPLIES, item_at, read, start};
    use crate::nostr::content::Segment;
    use crate::nostr::markdown::Block;

    #[test]
    fn a_link_to_an_item_is_told_from_any_other() {
        for (link, id) in [
            ("https://stacker.news/items/1632567", "1632567"),
            ("https://www.stacker.news/items/1632567/", "1632567"),
            ("https://stacker.news/items/1536238/r/someone", "1536238"),
            ("https://stacker.news/items/1632567?commentId=1632569#top", "1632567"),
        ] {
            assert_eq!(item_at(link).map(|item| item.0).as_deref(), Some(id), "{link}");
        }
        for other in [
            "http://stacker.news/items/1632567",
            "https://stacker.news/",
            "https://stacker.news/items",
            "https://stacker.news/items/latest",
            "https://stacker.news/~bitcoin",
            "https://stacker.news/someone/items/1632567",
            "https://stacker.news/items/1234567890123",
            "https://notstacker.news/items/1632567",
            "https://stacker.news.example.com/items/1632567",
            "https://example.com/stacker.news/items/1632567",
            "not an address",
        ] {
            assert_eq!(item_at(other), None, "{other}");
        }
    }

    #[test]
    fn what_is_asked_is_the_item_by_its_number_of_where_stacker_news_answers() {
        assert!(ASKED_AT.starts_with("https://stacker.news/"));
        let asked: serde_json::Value = serde_json::from_str(&item_at("https://stacker.news/items/42").unwrap().asked()).unwrap();
        assert_eq!(asked["variables"]["id"], "42");
        let query = asked["query"].as_str().unwrap();
        assert!(query.contains("item(id: $id)") && query.contains("comments(sort: \"top\")"), "{query}");
    }

    #[test]
    fn an_item_that_links_to_a_page_says_where_and_what_was_put_into_it_and_who_answered() {
        let item = read(
            br#"{"data": {"item": {
                "createdAt": "2021-11-15T19:00:00.000Z", "deletedAt": null,
                "title": "  A plan for something  ", "url": "https://www.example.com/news/a-plan?x=1", "text": "",
                "subNames": ["Politics_And_Law", "news"], "sats": 703, "boost": 0, "bounty": null, "ncomments": 8,
                "poll": null, "user": {"name": "somebody", "photoId": 116666}, "root": null,
                "comments": {"comments": [
                    {"createdAt": "2021-11-15T20:00:00.000Z", "deletedAt": null, "text": "the **first** of them",
                     "sats": 199, "ncomments": 4, "user": {"name": "first", "photoId": null}},
                    {"createdAt": "bad", "deletedAt": "2021-11-16T00:00:00.000Z", "text": "taken away",
                     "sats": 5, "ncomments": 0, "user": {"name": "gone", "photoId": null}},
                    {"text": "second", "sats": -3, "user": {"name": "second"}},
                    {"text": "third", "user": null},
                    {"text": "fourth", "user": {"name": "fourth"}}
                ]}
            }}}"#,
        )
        .expect("an item");
        assert_eq!(item.title.as_deref(), Some("A plan for something"));
        assert_eq!((item.by.as_str(), item.face.as_deref()), ("somebody", Some("https://m.stacker.news/116666")));
        assert_eq!(item.created_at, Some(1_637_002_800));
        assert_eq!(item.territories, ["Politics_And_Law", "news"]);
        assert_eq!(item.link.as_deref(), Some("https://www.example.com/news/a-plan?x=1"));
        assert_eq!((item.sats, item.boost, item.bounty, item.comments), (703, 0, None, 8));
        assert!(item.said.segments.is_empty() && item.gist.is_empty() && item.poll.is_empty() && item.under.is_none());

        // The first answers that are still there, as they came: what
        // each says is read as a note's text is, and what is no count
        // is none.
        assert_eq!(item.replies.len(), MAX_REPLIES);
        let by: Vec<&str> = item.replies.iter().map(|reply| reply.by.as_str()).collect();
        assert_eq!(by, ["first", "second", ""]);
        let first = &item.replies[0];
        assert_eq!((first.sats, first.replies, first.created_at), (199, 4, Some(1_637_006_400)));
        assert!(
            matches!(&first.said.segments[..], [Segment::Text(_), Segment::Styled { text, .. }, Segment::Text(_)] if text == "first")
        );
        assert_eq!((item.replies[1].sats, item.replies[1].replies, item.replies[1].created_at), (0, 0, None));
    }

    #[test]
    fn an_item_that_says_something_is_read_as_a_notes_text_is_with_its_pictures() {
        let item = read(
            br#"{"data": {"item": {
                "title": "What it says", "url": "ftp://example.com/not-opened",
                "text": "It **starts** so.\n\n![](https://m.stacker.news/171314)\n\nAnd [goes on](https://example.com/more), with ![](https://example.com/elsewhere).",
                "sats": 1021778, "boost": 5000, "bounty": 100000, "ncomments": 0,
                "poll": {"count": 32, "options": [{"option": "One", "count": 3}, {"option": "  ", "count": 9}, {"option": "Other", "count": 29}]},
                "user": {"name": "somebody"}
            }}}"#,
        )
        .expect("an item");
        // Its start, in words: without the marks, and without what
        // stands apart from them.
        assert!(item.gist.starts_with("It starts so. And goes on"), "{}", item.gist);
        // What was uploaded to Stacker News is a picture, whose address
        // does not say so; what is elsewhere is what its address says.
        let pictures: Vec<&str> = item.said.images.iter().map(|picture| picture.url.as_str()).collect();
        assert_eq!(pictures, ["https://m.stacker.news/171314"]);
        assert!(item.said.segments.iter().any(|segment| matches!(segment, Segment::Picture(0))));
        assert!(item.said.whole.is_none());
        // Only an address of the web is one the item leads to.
        assert_eq!(item.link, None);
        assert_eq!((item.sats, item.boost, item.bounty), (1_021_778, 5_000, Some(100_000)));
        let poll = [Choice { offered: "One".to_string(), chosen: 3 }, Choice { offered: "Other".to_string(), chosen: 29 }];
        assert_eq!(item.poll, poll);
        assert!(item.replies.is_empty() && item.face.is_none());
    }

    #[test]
    fn what_an_item_says_is_read_as_the_markdown_it_is() {
        let item = read(
            br#"{"data": {"item": {"title": "In depth",
                "text": "*previous issues*:\n\n* [In-Depth #1]: [\"Growth\"](https://stacker.news/items/1)\n\n---\n\n> Frequent readers know.\n> **I think so.**\n\n1. Supply\\&Demand",
                "user": {"name": "somebody"}}}}"#,
        )
        .expect("an item");
        // An item of a list is one though it is the only one; a number
        // after a hash is a number; what is quoted is one quote, apart;
        // and what was escaped is itself.
        let said = &item.said.segments;
        assert!(matches!(&said[1], Segment::Text(text) if text == ":\n\n\u{2022} [In-Depth #1]: "), "{said:?}");
        assert!(matches!(&said[3], Segment::Block(Block::Rule)), "{said:?}");
        let Segment::Block(Block::Quote(quoted)) = &said[4] else {
            panic!("a quote: {said:?}");
        };
        let quoted: String = quoted.iter().map(|piece| piece.words(&|_| String::new())).collect();
        assert_eq!(quoted, "Frequent readers know.\nI think so.");
        assert!(matches!(said.last(), Some(Segment::Text(text)) if text == "1. Supply&Demand"), "{said:?}");
        // No page it links to is previewed under it.
        assert!(item.said.previews.is_empty());
    }

    #[test]
    fn what_is_kept_of_a_long_text_ends_where_something_of_it_does() {
        // All of it, if it is no longer than may be kept.
        assert_eq!(start("short", 10), "short");
        assert_eq!(start("just as long", 12), "just as long");
        // Where a paragraph ends, if one does in the second half of
        // what may be kept; else a line; else a word.
        let paragraphs = "The first paragraph.\n\nThe second, which goes on.\n\n## A heading that is cut";
        assert_eq!(start(paragraphs, 60), format!("The first paragraph.\n\nThe second, which goes on.{CUT}"));
        assert_eq!(start("One line of it\nand another that is cut", 26), format!("One line of it{CUT}"));
        assert_eq!(start("words and more words and more", 20), format!("words and more words{CUT}"));
        assert_eq!(start("unbrokenunbrokenunbroken", 10), format!("unbrokenun{CUT}"));
        // Not back to a paragraph that ended in its first half: most of
        // what may be kept is.
        let early = "Short.\n\nA long paragraph that goes on and on and on, well past the half of it";
        assert_eq!(start(early, 60), format!("Short.\n\nA long paragraph that goes on and on and on, well{CUT}"));
        // Counted in characters, whatever they are.
        assert_eq!(start("ação ação ação", 8), format!("ação{CUT}"));
    }

    #[test]
    fn an_answer_goes_by_what_it_is_under() {
        let item = read(
            br#"{"data": {"item": {"title": null, "text": "the nanniest of the nanny states", "sats": 199, "ncomments": 4,
                "user": {"name": "somebody"}, "root": {"title": "A plan for something"}}}}"#,
        )
        .expect("an answer");
        assert_eq!((item.title.as_deref(), item.under.as_deref()), (None, Some("A plan for something")));
        assert_eq!(item.gist, "the nanniest of the nanny states");
    }

    #[test]
    fn what_is_no_item_or_none_any_more_is_none() {
        for answer in [
            &br#"{"data": {"item": null}}"#[..],
            br#"{"data": null, "errors": [{"message": "no"}]}"#,
            br#"{"data": {"item": {"title": "Gone", "deletedAt": "2021-11-16T00:00:00.000Z", "user": {"name": "somebody"}}}}"#,
            br#"{"data": {"item": {"title": "  ", "text": "", "user": {"name": "somebody"}}}}"#,
            br#"{"data": {"item": {"title": 7}}}"#,
            br#"[1, 2, 3]"#,
            b"<html>a puzzle</html>",
            b"",
        ] {
            assert_eq!(read(answer), None, "{}", String::from_utf8_lossy(answer));
        }
    }
}
