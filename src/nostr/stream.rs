// SPDX-License-Identifier: MIT

//! Live streams (NIP-53): what the event of one says, for the card a
//! note that names one shows.
//!
//! Something that is streamed live says so in an event (kind 30311)
//! known by an address: who published it and what they called it. The
//! event is replaced as the stream goes on. Its tags say what the stream
//! is called (`title`) and about (`summary`), a picture that stands for
//! it (`image`), where it is to be had (`streaming`, most often an HLS
//! playlist), where what was streamed is kept once it is over
//! (`recording`), whether it is to come, on or over (`status`), when it
//! started (`starts`), how many are there (`current_participants`), and
//! who is its host (a `p` tag that says so): the event is often
//! published by the service the stream goes through, and not by whoever
//! streams.
//!
//! A note names a stream by that address (`nostr:naddr1…`), as it names
//! an article or a website, and the stream shows as a card where it was
//! named. Pressed, a stream that is on is played where the card is, by
//! what plays any video (see [`crate::video`]); so is the recording of
//! one that is over. One that is had some other way than as a playlist
//! or a video, as a page that shows it is, is opened in the browser
//! (see [`Had`]). Nothing here publishes one, or says anything in one:
//! the chat of a stream (kind 1311) is not read.
//!
//! An event that says a stream is on and was not replaced for an hour
//! is of one that is over (NIP-53): whatever published it stopped
//! without saying so.

use nostr_sdk::prelude::{Event, Kind, Nip19Coordinate, PublicKey, RelayUrl};
use reqwest::Url;

use crate::helpers::truncate_chars;
use crate::nostr::content::is_played;

/// The kind of the event a live stream says what it is in.
pub(crate) const STREAM_KIND: Kind = Kind::LiveEvent;

/// How much of what a stream is called and of what it says it is about
/// is kept: both are its host's to write, at any length.
const TITLE_MAX_CHARS: usize = 120;
const SUMMARY_MAX_CHARS: usize = 400;

/// How long the event of a stream that says it is on is taken at its
/// word, in seconds, since it was last published.
const LIVE_FOR_SECONDS: u64 = 60 * 60;

/// A stream a note names by its address (`nostr:naddr1…`). Shown as a
/// card where it was named.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StreamLink {
    /// Who published its event.
    pub author: PublicKey,
    /// What they called it.
    pub identifier: String,
    /// A relay that has its event, when the address says.
    pub relay: Option<RelayUrl>,
    /// The short form of its address.
    pub label: String,
}

impl StreamLink {
    /// The stream `address` is the address of, with `label` to stand
    /// for it. `None` for the address of what is no stream.
    pub fn at(address: Nip19Coordinate, label: String) -> Option<Self> {
        (address.kind == STREAM_KIND).then(|| Self {
            author: address.public_key,
            identifier: address.identifier.clone(),
            relay: address.relays.into_iter().next(),
            label,
        })
    }

    /// Whether `stream` is the one this is the address of.
    pub fn names(&self, stream: &Stream) -> bool {
        self.author == stream.author && self.identifier == stream.identifier
    }
}

/// Whether a stream is to come, on, or over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Planned,
    Live,
    Ended,
}

/// How what there is of a stream is had, at its address: played here,
/// where its card is, or opened in the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Had<'a> {
    Played(&'a str),
    Opened(&'a str),
}

/// What the event of a live stream says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
    /// Who published the event, and what they called the stream.
    pub author: PublicKey,
    pub identifier: String,
    /// Whose stream it is: who the event says is its host, or else
    /// whoever published it.
    pub host: PublicKey,
    /// What it says it is called and about, if it says.
    pub title: Option<String>,
    pub summary: Option<String>,
    /// The picture that stands for it.
    pub image: Option<String>,
    /// Where it is to be had while it is on, and where what was
    /// streamed is kept once it is over.
    streaming: Option<String>,
    recording: Option<String>,
    /// What the event says of whether it is on.
    said: Status,
    /// When the event was published, and when the stream started, in
    /// seconds since the Unix epoch.
    published_at: u64,
    pub starts: Option<u64>,
    /// How many are there, if it says.
    pub watching: Option<u64>,
}

/// `address` if it is one that is fetched.
fn fetched(address: &str) -> Option<String> {
    let address = address.trim();
    Url::parse(address).is_ok_and(|url| url.scheme() == "https").then(|| address.to_string())
}

/// The one of `addresses` a stream is had at: the first that is played
/// here, or else the first that is fetched at all. An event may give
/// several, for the several ways its stream is sent out.
fn had_at<'a>(addresses: impl Iterator<Item = &'a String>) -> Option<String> {
    let fetched: Vec<String> = addresses.filter_map(|address| fetched(address)).collect();
    let played = fetched.iter().position(|address| is_played(address)).unwrap_or(0);
    fetched.into_iter().nth(played)
}

impl Stream {
    /// What `event` says, if it is the event of a stream.
    pub fn of(event: &Event) -> Option<Self> {
        if event.kind != STREAM_KIND {
            return None;
        }
        let tags = || event.tags.iter().map(|tag| tag.as_slice());
        let values = |name: &'static str| {
            tags().filter(move |tag| tag.first().is_some_and(|first| first == name)).filter_map(|tag| tag.get(1))
        };
        let value = |name: &'static str| values(name).next();
        let said = |name: &'static str, max: usize| {
            let said: String = value(name)?.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
            Some(truncate_chars(said.trim(), max).into_owned()).filter(|said| !said.is_empty())
        };
        let number = |name: &'static str| value(name).and_then(|number| number.trim().parse::<u64>().ok());
        // Who it says is its host: `["p", <key>, <relay>, "Host"]`.
        let host = tags()
            .filter(|tag| tag.first().is_some_and(|first| first == "p"))
            .filter(|tag| tag.get(3).is_some_and(|role| role.eq_ignore_ascii_case("host")))
            .find_map(|tag| PublicKey::from_hex(tag.get(1)?).ok());
        Some(Self {
            author: event.pubkey,
            identifier: event.tags.identifier().unwrap_or_default().to_string(),
            host: host.unwrap_or(event.pubkey),
            title: said("title", TITLE_MAX_CHARS),
            summary: said("summary", SUMMARY_MAX_CHARS),
            image: value("image").and_then(|image| fetched(image)),
            streaming: had_at(values("streaming")),
            recording: had_at(values("recording")),
            said: match value("status").map(String::as_str) {
                Some("live") => Status::Live,
                Some("planned") => Status::Planned,
                // Over, or what says nothing of it: it is not on.
                _ => Status::Ended,
            },
            published_at: event.created_at.as_secs(),
            starts: number("starts"),
            watching: number("current_participants"),
        })
    }

    /// Whether it is to come, on or over at `now`, in seconds since the
    /// Unix epoch: what its event says, unless that is that it is on
    /// and was last said too long ago (see the [module](self)).
    pub fn status(&self, now: u64) -> Status {
        match self.said {
            Status::Live if now.saturating_sub(self.published_at) > LIVE_FOR_SECONDS => Status::Ended,
            said => said,
        }
    }

    /// What there is of it at `now`, and how that is had: the stream,
    /// while it is on; what was kept of it, once it is over. `None` of
    /// one that is to come, and where its event names nothing that is
    /// fetched.
    pub fn had(&self, now: u64) -> Option<Had<'_>> {
        let address = match self.status(now) {
            Status::Live => self.streaming.as_deref(),
            Status::Ended => self.recording.as_deref(),
            Status::Planned => None,
        }?;
        Some(if is_played(address) { Had::Played(address) } else { Had::Opened(address) })
    }

    /// What there is to play of it here at `now` (see [`Self::had`]).
    pub fn plays(&self, now: u64) -> Option<&str> {
        match self.had(now)? {
            Had::Played(address) => Some(address),
            Had::Opened(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Had, LIVE_FOR_SECONDS, STREAM_KIND, Status, Stream, StreamLink};
    use nostr_sdk::prelude::{Coordinate, Event, EventBuilder, FinalizeEvent, Keys, Kind, Nip19Coordinate, Tag, Timestamp};

    /// The event of a stream called `music`, published at `at` with `tags`.
    fn event(keys: &Keys, at: u64, tags: &[&[&str]]) -> Event {
        let tags = tags.iter().map(|tag| Tag::parse(tag.iter().copied()).unwrap());
        EventBuilder::new(STREAM_KIND, "")
            .tag(Tag::identifier("music"))
            .tags(tags)
            .custom_created_at(Timestamp::from_secs(at))
            .finalize(keys)
            .unwrap()
    }

    #[test]
    fn the_event_of_a_stream_says_what_it_is_and_where_it_is_to_be_had() {
        let (service, host) = (Keys::generate(), Keys::generate().public_key());
        let stream = Stream::of(&event(
            &service,
            1_000,
            &[
                &["title", "  Friday\tmusic  "],
                &["summary", "What is played on a Friday."],
                &["image", "https://example.com/poster.jpg"],
                &["streaming", "https://example.com/live/index.m3u8"],
                &["recording", "https://example.com/kept.mp4"],
                &["status", "live"],
                &["starts", "900"],
                &["current_participants", "7"],
                &["p", &Keys::generate().public_key().to_hex(), "", "Speaker"],
                &["p", &host.to_hex(), "wss://relay.example.com", "Host"],
            ],
        ))
        .expect("a stream");
        assert_eq!((stream.author, stream.identifier.as_str(), stream.host), (service.public_key(), "music", host));
        assert_eq!(stream.title.as_deref(), Some("Friday music"));
        assert_eq!(stream.summary.as_deref(), Some("What is played on a Friday."));
        assert_eq!(stream.image.as_deref(), Some("https://example.com/poster.jpg"));
        assert_eq!((stream.starts, stream.watching), (Some(900), Some(7)));
        // On: the stream is what plays. Over: what was kept of it.
        assert_eq!((stream.status(1_100), stream.plays(1_100)), (Status::Live, Some("https://example.com/live/index.m3u8")));
        let over = 1_000 + LIVE_FOR_SECONDS + 1;
        assert_eq!((stream.status(over), stream.plays(over)), (Status::Ended, Some("https://example.com/kept.mp4")));
        assert_eq!(stream.status(over - 1), Status::Live, "taken at its word for an hour");

        // What is no stream is none.
        let note = EventBuilder::new(Kind::TextNote, "gm").finalize(&service).unwrap();
        assert_eq!(Stream::of(&note), None);
    }

    #[test]
    fn a_stream_says_whether_it_is_on_and_plays_only_what_is_fetched() {
        let keys = Keys::generate();
        let of = |tags: &[&[&str]]| Stream::of(&event(&keys, 1_000, tags)).expect("a stream");
        // Its host is whoever published it, where it names none; and it
        // is called and about nothing it does not say.
        let bare = of(&[&["status", "ended"]]);
        assert_eq!((bare.host, bare.title.as_deref(), bare.image.as_deref()), (keys.public_key(), None, None));
        assert_eq!((bare.status(1_000), bare.plays(1_000)), (Status::Ended, None));
        // One that is to come plays nothing, whatever it names; and one
        // that says nothing of whether it is on is not.
        let planned = of(&[&["status", "planned"], &["streaming", "https://example.com/live.m3u8"]]);
        assert_eq!((planned.status(1_000), planned.plays(1_000)), (Status::Planned, None));
        assert_eq!(of(&[&["streaming", "https://example.com/live.m3u8"]]).status(1_000), Status::Ended);
        // Only what is fetched is played, or shown.
        for refused in ["http://example.com/live.m3u8", "rtmp://example.com/live", "file:///etc/passwd", "live.m3u8", ""] {
            let stream = of(&[&["status", "live"], &["streaming", refused], &["image", refused]]);
            assert_eq!((stream.plays(1_000), stream.image.as_deref()), (None, None), "{refused}");
        }
        // Of the several ways one is sent out, the one played here is
        // taken; and one that is only had as a page is opened.
        let several = of(&[
            &["status", "live"],
            &["streaming", "moq://example.com:1443/"],
            &["streaming", "https://example.com/watch"],
            &["streaming", "https://example.com/hls/live.m3u8?token=1"],
        ]);
        assert_eq!(several.had(1_000), Some(Had::Played("https://example.com/hls/live.m3u8?token=1")));
        let page =
            of(&[&["status", "live"], &["streaming", "moq://example.com:1443/"], &["streaming", "https://example.com/watch"]]);
        assert_eq!((page.had(1_000), page.plays(1_000)), (Some(Had::Opened("https://example.com/watch")), None));
        // What is no number is none.
        let odd = of(&[&["status", "live"], &["starts", "soon"], &["current_participants", "-3"]]);
        assert_eq!((odd.starts, odd.watching), (None, None));
    }

    #[test]
    fn an_address_names_a_stream_if_it_is_one_of_that_kind() {
        let keys = Keys::generate();
        let address = |kind: Kind| Nip19Coordinate::new(Coordinate::new(kind, keys.public_key()).identifier("music"), []);
        let link = StreamLink::at(address(STREAM_KIND), "naddr1…".to_string()).expect("a stream");
        assert_eq!((link.author, link.identifier.as_str(), link.relay.as_ref()), (keys.public_key(), "music", None));
        assert_eq!(StreamLink::at(address(Kind::LongFormTextNote), String::new()), None);
        // It names the stream its author called so, and no other.
        let named = Stream::of(&event(&keys, 1_000, &[])).unwrap();
        assert!(link.names(&named));
        assert!(!link.names(&Stream { identifier: "talk".to_string(), ..named.clone() }));
        assert!(!link.names(&Stream { author: Keys::generate().public_key(), ..named }));
    }
}
