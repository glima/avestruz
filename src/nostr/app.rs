// SPDX-License-Identifier: MIT

//! Apps that say what they are on Nostr (NIP-89): what a note that names
//! one shows of it.
//!
//! An app says what it is in an event (kind 31990) known by an address:
//! who speaks for it and what they called it. What it says reads as a
//! profile does: a name, a picture, a picture to go across the top, a
//! line about it and a website. Its tags say more: what sorts of thing
//! it is (`t`), what else on Nostr is of it, as its source (`a`), which
//! kinds of event it shows (`k`), which NIPs it implements (`i`, the
//! address of each), and where it runs (a tag for each platform, with
//! what opens something in it there).
//!
//! A note names an app by that address (`nostr:naddr1…`), as it names an
//! article or a website. The app shows as a card where it was named,
//! between the text before it and the text after, as a picture does: an
//! app is as often named in the middle of a sentence as after it. The
//! card says all of the above, and opens the app's website in the
//! browser.
//!
//! The same event is what the "via" of a note leads to (see
//! [`crate::handlers::via`]).

use nostr_sdk::prelude::{Event, Nip19Coordinate, PublicKey};

use crate::helpers::truncate_chars;
use crate::nostr::models::{HANDLER_KIND, HandlerAddress, Profile};

/// How many of the sorts of thing an app says it is are kept, and how
/// much of each: they are its author's to write, at any length. And how
/// many of the kinds it shows, of the NIPs it implements and of the
/// platforms it runs on: more than a card has room for.
const TOPICS_MAX: usize = 8;
const TOPIC_MAX_CHARS: usize = 24;
const KINDS_MAX: usize = 40;
const NIPS_MAX: usize = 60;
const PLATFORMS_MAX: usize = 6;
const RELATED_MAX: usize = 4;

/// What stands in what a platform tag says for what is opened: what
/// tells such a tag from any other (NIP-89).
const OPENED: &str = "<bech32>";

/// How much of what an app is called is kept, where that is what its
/// address calls it.
const NAME_MAX_CHARS: usize = 64;

/// An app a note names by its address (`nostr:naddr1…`). Shown under the
/// note's text as a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppLink {
    /// Where the app says what it is.
    pub address: HandlerAddress,
    /// The short form of its address, which stands for it in the text.
    pub label: String,
}

impl AppLink {
    /// The app `address` is the address of, with `label` to stand for
    /// it. `None` for the address of what is no app, or of one that is
    /// called nothing.
    pub fn at(address: &Nip19Coordinate, label: String) -> Option<Self> {
        let called = &address.identifier;
        if address.kind != HANDLER_KIND || called.is_empty() || called.chars().any(char::is_control) {
            return None;
        }
        let address =
            HandlerAddress { author: address.public_key, identifier: called.clone(), relay: address.relays.first().cloned() };
        Some(Self { address, label })
    }

    /// Whether `app` is the one this is the address of.
    pub fn names(&self, app: &App) -> bool {
        self.address.author == app.author && self.address.identifier == app.identifier
    }

    /// What the address calls the app, cut if it runs long: what it is
    /// known by until it says what it is called.
    pub fn called(&self) -> String {
        truncate_chars(&self.address.identifier, NAME_MAX_CHARS).into_owned()
    }
}

/// What an app says it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Who speaks for it.
    pub author: PublicKey,
    /// What they called it.
    pub identifier: String,
    /// What it says of itself, written as a profile is.
    pub said: Profile,
    /// The sorts of thing it says it is: the first few, each once.
    pub topics: Vec<String>,
    /// What else on Nostr it says is of it, likewise, each as the kind
    /// of event it is: `30617` is where its source is announced
    /// (NIP-34).
    pub related: Vec<u16>,
    /// The kinds of event it says it shows, likewise.
    pub kinds: Vec<u16>,
    /// The NIPs it says it implements, likewise, each as it is numbered:
    /// `01`, `5A`.
    pub nips: Vec<String>,
    /// The platforms it says it runs on, likewise, each as it is known:
    /// `Linux`, `iOS`.
    pub platforms: Vec<String>,
}

/// The number of the NIP at `address`, if that is where a NIP is: the
/// name of a file of two figures or capital letters, `.md`.
fn nip_at(address: &str) -> Option<String> {
    let number = address.trim().rsplit('/').next()?.strip_suffix(".md")?;
    let numbered = number.len() == 2 && number.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase());
    numbered.then(|| number.to_string())
}

/// What the platform a tag calls `name` is known as: the few that are
/// written their own way, and any other with a capital first.
fn platform_known_as(name: &str) -> String {
    match name {
        "ios" => "iOS".to_string(),
        "macos" => "macOS".to_string(),
        other => {
            let mut letters = other.chars();
            letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        }
    }
}

/// `said`, each once, in the order it was said, and no more than `most`.
fn once<Said: PartialEq>(said: impl Iterator<Item = Said>, most: usize) -> Vec<Said> {
    let mut kept: Vec<Said> = Vec::new();
    for said in said {
        if !kept.contains(&said) && kept.len() < most {
            kept.push(said);
        }
    }
    kept
}

impl App {
    /// What `event` says, if it is one in which an app says what it is.
    pub fn of(event: &Event) -> Option<Self> {
        if event.kind != HANDLER_KIND {
            return None;
        }
        let identifier = event.tags.identifier().filter(|called| !called.is_empty())?.to_string();
        // What the tags called `name` say, each after its name.
        let said = |name: &'static str| {
            event.tags.iter().map(|tag| tag.as_slice()).filter_map(move |tag| match tag {
                [first, said, ..] if first == name => Some(said.as_str()),
                _ => None,
            })
        };
        let topics = said("t").filter_map(|topic| {
            let topic: String = topic.chars().filter(|c| !c.is_control()).collect();
            Some(truncate_chars(topic.trim(), TOPIC_MAX_CHARS).into_owned()).filter(|topic| !topic.is_empty())
        });
        // A platform is a tag named for it, which says what opens
        // something there: one letter is no platform's name.
        let platforms = event.tags.iter().map(|tag| tag.as_slice()).filter_map(|tag| match tag {
            [name, opens, ..]
                if name.len() > 1
                    && name.len() <= TOPIC_MAX_CHARS
                    && name.chars().all(char::is_alphanumeric)
                    && opens.contains(OPENED) =>
            {
                Some(platform_known_as(name))
            }
            _ => None,
        });
        Some(Self {
            author: event.pubkey,
            identifier,
            said: Profile::from_content(&event.content),
            topics: once(topics, TOPICS_MAX),
            related: once(said("a").filter_map(|address| address.split(':').next()?.parse().ok()), RELATED_MAX),
            kinds: once(said("k").filter_map(|kind| kind.trim().parse().ok()), KINDS_MAX),
            nips: once(said("i").filter_map(nip_at), NIPS_MAX),
            platforms: once(platforms, PLATFORMS_MAX),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{App, AppLink};
    use nostr_sdk::prelude::{Coordinate, EventBuilder, FinalizeEvent, Keys, Kind, Nip19Coordinate, RelayUrl, Tag};

    #[test]
    fn an_app_is_what_its_event_says_and_its_address_names_it() {
        let keys = Keys::generate();
        let tag = |tag: &[&str]| Tag::parse(tag.iter().copied()).unwrap();
        let event = EventBuilder::new(
            Kind::Custom(31990),
            r#"{"name":"Avestruz","about":"A Nostr client in the COSMIC panel","picture":"https://example.com/icon.png","website":"https://example.com"}"#,
        )
        .tags([
            Tag::identifier("avestruz"),
            tag(&["k", "1"]),
            tag(&["k", "30023"]),
            tag(&["k", "1"]),
            tag(&["k", "not a kind"]),
            tag(&["i", "https://github.com/nostr-protocol/nips/blob/master/01.md"]),
            tag(&["i", "https://github.com/nostr-protocol/nips/blob/master/5A.md"]),
            tag(&["i", "https://github.com/nostr-protocol/nips/blob/master/01.md"]),
            tag(&["i", "https://example.com/README.md"]),
            tag(&["i", "github:someone"]),
            tag(&["linux", "nostr:<bech32>"]),
            tag(&["web", "https://example.com/a/<bech32>", "nevent"]),
            tag(&["ios", "example://<bech32>"]),
            tag(&["alt", "something else"]),
            tag(&["a", "30617:abc:<bech32>"]),
            tag(&["a", "30617:abc:another"]),
            tag(&["a", "not an address"]),
            tag(&["t", "social"]),
            tag(&["t", " media "]),
            tag(&["t", "social"]),
            tag(&["t", "zaps"]),
            tag(&["t", "linux"]),
            tag(&["t", "cosmic"]),
            tag(&["t", ""]),
        ])
        .finalize(&keys)
        .unwrap();
        let app = App::of(&event).unwrap();
        assert_eq!(app.said.name.as_deref(), Some("Avestruz"));
        assert_eq!(app.said.about.as_deref(), Some("A Nostr client in the COSMIC panel"));
        assert_eq!(app.said.website.as_ref().map(|site| site.url.as_str()), Some("https://example.com/"));
        assert_eq!(app.topics, ["social", "media", "zaps", "linux", "cosmic"]);
        assert_eq!(app.related, [30617]);
        assert_eq!(app.kinds, [1, 30023]);
        assert_eq!(app.nips, ["01", "5A"]);
        assert_eq!(app.platforms, ["Linux", "Web", "iOS"]);

        let relay = RelayUrl::parse("wss://relay.example.com").unwrap();
        let address = |kind: u16, called: &str| {
            Nip19Coordinate::new(Coordinate::new(Kind::Custom(kind), keys.public_key()).identifier(called), [relay.clone()])
        };
        let link = AppLink::at(&address(31990, "avestruz"), "naddr1…".into()).unwrap();
        assert!(link.names(&app));
        assert_eq!((link.address.relay.as_ref(), link.called().as_str()), (Some(&relay), "avestruz"));
        assert!(link.address.is_of(&event));
        // Another app of theirs, and somebody else's of that name.
        assert!(!AppLink::at(&address(31990, "other"), String::new()).unwrap().names(&app));
        let theirs =
            Nip19Coordinate::new(Coordinate::new(Kind::Custom(31990), Keys::generate().public_key()).identifier("avestruz"), []);
        assert!(!AppLink::at(&theirs, String::new()).unwrap().names(&app));
        // What is no app, or is called nothing, or what can't be shown.
        assert!(AppLink::at(&address(30023, "avestruz"), String::new()).is_none());
        assert!(AppLink::at(&address(31990, ""), String::new()).is_none());
        assert!(AppLink::at(&address(31990, "a\nb"), String::new()).is_none());

        // An event of another kind is no app, nor is one called nothing;
        // one that says nothing of itself is one all the same.
        let other = EventBuilder::new(Kind::TextNote, "{}").tag(Tag::identifier("avestruz")).finalize(&keys).unwrap();
        assert!(App::of(&other).is_none());
        assert!(App::of(&EventBuilder::new(Kind::Custom(31990), "{}").finalize(&keys).unwrap()).is_none());
        let silent = EventBuilder::new(Kind::Custom(31990), "").tag(Tag::identifier("quiet")).finalize(&keys).unwrap();
        let silent = App::of(&silent).unwrap();
        assert_eq!((silent.said.name, silent.topics.len(), silent.kinds.len()), (None, 0, 0));
        assert!(silent.nips.is_empty() && silent.platforms.is_empty() && silent.related.is_empty());
    }
}
