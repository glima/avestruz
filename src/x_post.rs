// SPDX-License-Identifier: MIT

//! Posts on X (Twitter): telling a link to one from any other, and reading
//! what X says of it.
//!
//! In a browser a linked post is drawn by X itself: the page of a client
//! puts a page of X's own in a frame, which is a program that runs in a
//! web engine, and this client has none. What that program draws it is
//! sent as JSON, from an address that takes the post's id; so that is
//! asked for here, and the post is drawn as a note is (see
//! [`link_preview`](mod@crate::views::components::link_preview)): who
//! wrote it and when, what it says, its pictures and its video, and the
//! post it quotes.
//!
//! The address is the one X's embed asks, and X documents none of it: it
//! may answer otherwise, or not at all, from one day to the next. A post
//! that can't be read this way is shown as any linked page is, by what
//! its page says of itself.
//!
//! Not all of a post is there: of a long one X sends the first 280
//! characters or so, and of a conversation only who is answered.
//!
//! X is asked when the row that links to a post comes into view, as the
//! page of any link is (see [`crate::previews`]): X then sees that the
//! post was looked at from this address.

use jiff::Timestamp;
use reqwest::Url;
use serde::Deserialize;

use crate::nostr::content::NoteImage;

/// How many characters of what a post says are kept: more than X sends of
/// one.
const TEXT_MAX_CHARS: usize = 4_000;

/// How many characters of a name are kept.
const NAME_MAX_CHARS: usize = 100;

/// How many characters of what a post says its card shows before it is
/// asked for all of it: more than it has room for.
const GIST_MAX_CHARS: usize = 300;

/// How many pictures of a post are shown: as many as a post has.
const MAX_PICTURES: usize = 4;

/// How much a second of the video that is played may weigh, in bits, if
/// there is a choice: enough for the width of a row.
const VIDEO_BITRATE: u64 = 1_000_000;

/// Which post a link is to: the number X knows it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostId(String);

impl PostId {
    /// `id` as the number of a post, if it is shaped like one: nothing but
    /// figures, and no more of them than such a number has.
    fn parse(id: &str) -> Option<Self> {
        (!id.is_empty() && id.len() <= 20 && id.bytes().all(|byte| byte.is_ascii_digit())).then(|| Self(id.to_string()))
    }

    /// Where X says what the post is, as its own embed asks.
    pub fn about(&self) -> String {
        format!("https://cdn.syndication.twimg.com/tweet-result?id={}&token={}", self.0, token(&self.0))
    }
}

/// What X's embed sends along with the number of the post it asks about:
/// that number over 10^15, times pi, written in base 36 as JavaScript
/// writes a number, without its zeros and its point.
fn token(id: &str) -> String {
    const RADIX: f64 = 36.0;
    let value = id.parse::<f64>().unwrap_or_default() / 1e15 * std::f64::consts::PI;
    if !value.is_finite() || value <= 0.0 {
        return "0".to_string();
    }
    let mut whole = value.floor();
    let mut fraction = value - whole;
    // As many figures after the point as tell the number from the next.
    let mut delta = (0.5 * (f64::from_bits(value.to_bits() + 1) - value)).max(f64::from_bits(1));
    let mut after: Vec<u8> = Vec::new();
    if fraction >= delta {
        loop {
            fraction *= RADIX;
            delta *= RADIX;
            let figure = fraction as u8;
            after.push(figure);
            fraction -= f64::from(figure);
            if (fraction > 0.5 || (fraction == 0.5 && figure & 1 == 1)) && fraction + delta > 1.0 {
                // Rounded up, into the figures before as far as it carries.
                loop {
                    match after.pop() {
                        None => {
                            whole += 1.0;
                            break;
                        }
                        Some(last) if last + 1 < 36 => {
                            after.push(last + 1);
                            break;
                        }
                        Some(_) => {}
                    }
                }
                break;
            }
            if fraction < delta {
                break;
            }
        }
    }
    let mut before: Vec<u8> = Vec::new();
    let mut whole = whole as u64;
    loop {
        before.push((whole % 36) as u8);
        whole /= 36;
        if whole == 0 {
            break;
        }
    }
    // Each is less than 36: a figure of the number in that base.
    before
        .iter()
        .rev()
        .chain(&after)
        .filter(|&&figure| figure != 0)
        .filter_map(|&figure| char::from_digit(u32::from(figure), 36))
        .collect()
}

/// The post on X `url` links to, if it links to one: on `x.com` or under
/// the name it had, whoever's the address says it is. Only an `https`
/// link is one, as with everything fetched. A profile, a search or a
/// list is not a post.
pub fn post(url: &Url) -> Option<PostId> {
    if url.scheme() != "https" {
        return None;
    }
    let host = url.host_str()?;
    let host = ["www.", "mobile.", "m."].iter().find_map(|prefix| host.strip_prefix(prefix)).unwrap_or(host);
    if host != "x.com" && host != "twitter.com" {
        return None;
    }
    // `/whose/status/number`, and `/i/web/status/number` where it is not
    // said whose.
    let mut path = url.path_segments()?.skip_while(|part| *part != "status" && *part != "statuses");
    path.next()?;
    PostId::parse(path.next()?)
}

/// As [`post`], of an address as a note gives it.
pub fn post_at(url: &str) -> Option<PostId> {
    post(&Url::parse(url).ok()?)
}

/// A video of a post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostVideo {
    /// The address of the file that is played.
    pub url: String,
    /// Its size in pixels, if X says.
    pub size: Option<(u32, u32)>,
    /// The picture that stands for it until it plays.
    pub posters: Vec<String>,
}

/// A post on X, as far as X says what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Post {
    /// What whoever wrote it is called, and the name they go by.
    pub name: String,
    pub handle: String,
    /// The address of their picture.
    pub face: Option<String>,
    /// When it was written, in seconds since the Unix epoch.
    pub created_at: Option<u64>,
    /// Who it answers, by the name they go by.
    pub answers: Option<String>,
    /// What it says: with the addresses in it as X shows them, and
    /// without those of its own pictures.
    pub text: String,
    /// The start of what it says, on one line.
    pub gist: String,
    pub pictures: Vec<NoteImage>,
    pub video: Option<PostVideo>,
    /// The post it quotes.
    pub quoted: Option<Box<Post>>,
}

impl Post {
    /// The picture that stands for it on a card: its first, or what
    /// stands for its video, or else whoever wrote it.
    pub fn picture(&self) -> Option<&str> {
        let first = self.pictures.first().map(|picture| picture.url.as_str());
        let poster = || self.video.as_ref().and_then(|video| video.posters.first()).map(String::as_str);
        first.or_else(poster).or(self.face.as_deref())
    }
}

/// What X answers when asked [about](PostId::about) a post, as far as it
/// is read.
#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "__typename")]
    kind: Option<String>,
    text: Option<String>,
    display_text_range: Option<(usize, usize)>,
    created_at: Option<String>,
    in_reply_to_screen_name: Option<String>,
    user: Option<User>,
    #[serde(default)]
    entities: Entities,
    #[serde(default, rename = "mediaDetails")]
    media: Vec<Media>,
    /// There if the post is longer than what is sent of it.
    note_tweet: Option<serde::de::IgnoredAny>,
    quoted_tweet: Option<Box<Answer>>,
}

#[derive(Deserialize)]
struct User {
    name: Option<String>,
    screen_name: Option<String>,
    profile_image_url_https: Option<String>,
}

#[derive(Default, Deserialize)]
struct Entities {
    #[serde(default)]
    urls: Vec<Address>,
    #[serde(default)]
    media: Vec<Address>,
}

/// An address in what a post says: as it stands there, shortened by X,
/// as X shows it, and from which character to which it stands there.
#[derive(Deserialize)]
struct Address {
    url: Option<String>,
    display_url: Option<String>,
    indices: Option<(usize, usize)>,
}

#[derive(Deserialize)]
struct Media {
    #[serde(rename = "type")]
    kind: Option<String>,
    media_url_https: Option<String>,
    original_info: Option<Dimensions>,
    video_info: Option<VideoInfo>,
}

#[derive(Deserialize)]
struct Dimensions {
    width: Option<u32>,
    height: Option<u32>,
}

#[derive(Deserialize)]
struct VideoInfo {
    #[serde(default)]
    variants: Vec<Variant>,
}

#[derive(Deserialize)]
struct Variant {
    bitrate: Option<u64>,
    content_type: Option<String>,
    url: Option<String>,
}

/// `text` cut to `max_chars` characters.
fn cut(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

/// `address` if it is one that is fetched.
fn fetched(address: Option<String>) -> Option<String> {
    address.filter(|address| address.starts_with("https://"))
}

impl Answer {
    /// What the post says, as its reader is to see it.
    fn said(&self) -> String {
        let text = self.text.as_deref().unwrap_or_default();
        // The part X shows: what is before it names who is answered, and
        // what is after it the addresses of the post's own pictures.
        // Counted in characters, as X counts.
        let (start, end) = self.display_text_range.unwrap_or((0, usize::MAX));
        // And no further than where the first of those addresses starts:
        // X has been seen to end the part it shows a character into it.
        let pictures =
            self.entities.media.iter().filter_map(|address| address.indices).map(|(from, _)| from).filter(|from| *from >= start);
        let end = pictures.fold(end, usize::min);
        let mut said: String = text.chars().take(end).skip(start).take(TEXT_MAX_CHARS).collect();
        for Address { url, .. } in &self.entities.media {
            if let Some(url) = url.as_deref().filter(|url| !url.is_empty()) {
                said = said.replace(url, "");
            }
        }
        for Address { url, display_url, .. } in &self.entities.urls {
            if let (Some(url), Some(shown)) = (url.as_deref().filter(|url| !url.is_empty()), display_url) {
                said = said.replace(url, shown);
            }
        }
        // X sends what was written as a page would have it.
        let mut said = said.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&").trim().to_string();
        if self.note_tweet.is_some() {
            said.push('\u{2026}');
        }
        said
    }

    /// The video among `media`, if there is one that plays as a file: the
    /// largest that weighs no more than [`VIDEO_BITRATE`], or else the
    /// smallest there is.
    fn video(media: &[Media]) -> Option<PostVideo> {
        let media = media.iter().find(|media| matches!(media.kind.as_deref(), Some("video" | "animated_gif")))?;
        let files =
            media.video_info.as_ref()?.variants.iter().filter(|variant| variant.content_type.as_deref() == Some("video/mp4"));
        let mut files: Vec<(u64, &str)> = files
            .filter_map(|variant| {
                Some((variant.bitrate.unwrap_or(0), variant.url.as_deref().filter(|url| url.starts_with("https://"))?))
            })
            .collect();
        files.sort_by_key(|(bitrate, _)| *bitrate);
        let light = files.iter().rev().find(|(bitrate, _)| *bitrate <= VIDEO_BITRATE);
        let (_, url) = light.or(files.first())?;
        Some(PostVideo {
            url: (*url).to_string(),
            size: media.original_info.as_ref().and_then(Dimensions::size),
            posters: fetched(media.media_url_https.clone()).into_iter().collect(),
        })
    }

    /// The post this says there is: `None` if it says there is none, or
    /// not who wrote it.
    fn post(self) -> Option<Post> {
        if self.kind.as_deref().is_some_and(|kind| kind != "Tweet") {
            return None;
        }
        let text = self.said();
        let video = Self::video(&self.media);
        let pictures: Vec<NoteImage> = self
            .media
            .iter()
            .filter(|media| media.kind.as_deref() == Some("photo"))
            .filter_map(|media| {
                let url = fetched(media.media_url_https.clone())?;
                Some(NoteImage {
                    label: url.clone(),
                    url,
                    size: media.original_info.as_ref().and_then(Dimensions::size),
                    blur: None,
                })
            })
            .take(MAX_PICTURES)
            .collect();
        let user = self.user?;
        let handle = cut(user.screen_name.as_deref()?.trim(), NAME_MAX_CHARS);
        if handle.is_empty() {
            return None;
        }
        let name = cut(user.name.as_deref().unwrap_or_default().trim(), NAME_MAX_CHARS);
        let gist: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Some(Post {
            name: if name.is_empty() { handle.clone() } else { name },
            handle,
            face: fetched(user.profile_image_url_https),
            created_at: self
                .created_at
                .as_deref()
                .and_then(|at| at.parse::<Timestamp>().ok())
                .and_then(|at| u64::try_from(at.as_second()).ok()),
            answers: self.in_reply_to_screen_name.map(|name| cut(name.trim(), NAME_MAX_CHARS)).filter(|name| !name.is_empty()),
            gist: cut(&gist, GIST_MAX_CHARS),
            text,
            pictures,
            video,
            // One post deep: X sends no more.
            quoted: self.quoted_tweet.and_then(|quoted| Answer { quoted_tweet: None, ..*quoted }.post()).map(Box::new),
        })
    }
}

impl Dimensions {
    /// The size it gives, if it gives one that is a size.
    fn size(&self) -> Option<(u32, u32)> {
        Some((self.width.filter(|width| *width > 0)?, self.height.filter(|height| *height > 0)?))
    }
}

/// The post X answered with, when asked [about](PostId::about) one:
/// `None` if what it sent is not that, or says the post is gone.
pub fn read(answer: &[u8]) -> Option<Post> {
    serde_json::from_slice::<Answer>(answer).ok()?.post()
}

#[cfg(test)]
mod tests {
    use super::{PostVideo, post_at, read, token};

    #[test]
    fn a_link_to_a_post_is_told_from_any_other() {
        for (link, id) in [
            ("https://x.com/jack/status/20", "20"),
            ("https://twitter.com/jack/status/20?s=20&t=abc", "20"),
            ("https://www.twitter.com/jack/statuses/20", "20"),
            ("https://mobile.twitter.com/jack/status/20/photo/1", "20"),
            ("https://x.com/i/web/status/896523232098078720", "896523232098078720"),
            ("https://x.com/i/status/896523232098078720#m", "896523232098078720"),
        ] {
            assert_eq!(post_at(link).map(|post| post.0).as_deref(), Some(id), "{link}");
        }
        for other in [
            "http://x.com/jack/status/20",
            "https://x.com/jack",
            "https://x.com/jack/status",
            "https://x.com/jack/status/latest",
            "https://x.com/search?q=status/20",
            "https://x.com/jack/status/123456789012345678901",
            "https://notx.com/jack/status/20",
            "https://x.com.example.com/jack/status/20",
            "https://example.com/x.com/jack/status/20",
            "not an address",
        ] {
            assert_eq!(post_at(other), None, "{other}");
        }
    }

    /// As `((Number(id) / 1e15) * Math.PI).toString(36).replace(/(0+|\.)/g, '')`
    /// says in a JavaScript engine.
    #[test]
    fn the_token_is_the_one_the_embed_sends() {
        for (id, said) in [
            ("20", "6dq1a2xwd93"),
            ("896523232098078720", "268idzvehmw"),
            ("2131170238402044096", "55z9obh6cle"),
            ("1460323737035677698", "3jfqq1vhqna"),
            ("2002015232148000917", "4upil6mhfhr"),
        ] {
            assert_eq!(token(id), said, "{id}");
        }
        assert_eq!(
            post_at("https://x.com/jack/status/20").unwrap().about(),
            "https://cdn.syndication.twimg.com/tweet-result?id=20&token=6dq1a2xwd93"
        );
    }

    /// Shaped as X answered for posts of these kinds, cut to what is read
    /// and to a little of what is not.
    #[test]
    fn a_post_is_read_as_x_shows_it() {
        let answer = r#"{
            "__typename": "Tweet", "favorite_count": 12, "lang": "en",
            "created_at": "2021-11-15T19:00:00.000Z",
            "display_text_range": [7, 62],
            "in_reply_to_screen_name": "other",
            "text": "@other A &lt;b&gt; &amp; 📣 new era https://t.co/aaa\nline two https://t.co/bbb",
            "entities": {
                "urls": [{"display_url": "example.com/a…", "expanded_url": "https://example.com/a/long", "url": "https://t.co/aaa"}],
                "media": [{"display_url": "pic.x.com/bbb", "url": "https://t.co/bbb", "indices": [61, 77]}]
            },
            "user": {"name": " Somebody ", "screen_name": "some_body", "profile_image_url_https": "https://pbs.twimg.com/face_normal.jpg"},
            "mediaDetails": [
                {"type": "photo", "media_url_https": "https://pbs.twimg.com/media/one.jpg", "original_info": {"width": 1080, "height": 1350}},
                {"type": "photo", "media_url_https": "http://pbs.twimg.com/media/plain.jpg"},
                {"type": "video", "media_url_https": "https://pbs.twimg.com/thumb.jpg", "original_info": {"width": 1600, "height": 900},
                 "video_info": {"variants": [
                    {"content_type": "application/x-mpegURL", "url": "https://video.twimg.com/pl.m3u8"},
                    {"bitrate": 2176000, "content_type": "video/mp4", "url": "https://video.twimg.com/1280x720.mp4"},
                    {"bitrate": 256000, "content_type": "video/mp4", "url": "https://video.twimg.com/480x270.mp4"},
                    {"bitrate": 832000, "content_type": "video/mp4", "url": "https://video.twimg.com/640x360.mp4"}
                 ]}}
            ],
            "note_tweet": {"id": "abc"},
            "quoted_tweet": {
                "text": "The one quoted", "created_at": "bad",
                "user": {"name": "", "screen_name": "quoted"},
                "quoted_tweet": {"text": "deeper", "user": {"screen_name": "deeper"}}
            }
        }"#;
        let post = read(answer.as_bytes()).expect("a post");
        assert_eq!((post.name.as_str(), post.handle.as_str()), ("Somebody", "some_body"));
        assert_eq!(post.face.as_deref(), Some("https://pbs.twimg.com/face_normal.jpg"));
        assert_eq!(post.created_at, Some(1_637_002_800));
        assert_eq!(post.answers.as_deref(), Some("other"));
        // From where X shows it to where it does, which is a character
        // into the address of its own picture, as X has been seen to
        // say: the address as X shows it, its own picture's left out,
        // and a mark that there is more.
        assert_eq!(post.text, "A <b> & 📣 new era example.com/a…\nline two\u{2026}");
        assert_eq!(post.gist, "A <b> & 📣 new era example.com/a… line two\u{2026}");
        // Only what is fetched.
        assert_eq!(post.pictures.len(), 1);
        assert_eq!(post.pictures[0].url, "https://pbs.twimg.com/media/one.jpg");
        assert_eq!(post.pictures[0].size, Some((1080, 1350)));
        assert_eq!(post.picture(), Some("https://pbs.twimg.com/media/one.jpg"));
        assert_eq!(
            post.video,
            Some(PostVideo {
                url: "https://video.twimg.com/640x360.mp4".to_string(),
                size: Some((1600, 900)),
                posters: vec!["https://pbs.twimg.com/thumb.jpg".to_string()],
            })
        );
        let quoted = post.quoted.expect("the post it quotes");
        assert_eq!((quoted.name.as_str(), quoted.text.as_str(), quoted.created_at), ("quoted", "The one quoted", None));
        assert_eq!(quoted.quoted, None, "one post deep");
        assert_eq!(quoted.picture(), None);
    }

    #[test]
    fn what_is_no_post_is_none() {
        for answer in [
            "",
            "{}",
            "[]",
            "<!DOCTYPE html><html></html>",
            r#"{"__typename":"TweetTombstone","tombstone":{"text":{"text":"This post was deleted"}}}"#,
            r#"{"__typename":"Tweet","text":"nobody's"}"#,
            r#"{"__typename":"Tweet","text":"nobody's","user":{"name":"No handle","screen_name":" "}}"#,
        ] {
            assert_eq!(read(answer.as_bytes()), None, "{answer}");
        }
        // Said in as little as there may be of it.
        let bare = read(br#"{"user":{"screen_name":"bare"},"display_text_range":[5,2],"text":"abc"}"#).expect("a post");
        assert_eq!((bare.name.as_str(), bare.text.as_str(), bare.video.is_none()), ("bare", "", true));
    }
}
