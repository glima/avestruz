// SPDX-License-Identifier: MIT

//! Apps that say what they are on Nostr (NIP-89): what a note that names
//! one shows of it.
//!
//! An app says what it is in an event (kind 31990) known by an address:
//! who speaks for it and what they called it. What it says reads as a
//! profile does: a name, a picture, a line about it and a website. Its
//! tags say more, of which what sorts of thing it is (`t`) is shown.
//!
//! A note names an app by that address (`nostr:naddr1…`), as it names an
//! article or a website. The address stays in the text where it was
//! written, as the short form of itself, since an app is as often named
//! in the middle of a sentence as after it; and the app shows under the
//! text as a card, which opens its website in the browser.
//!
//! The same event is what the "via" of a note leads to (see
//! [`crate::handlers::via`]).

use nostr_sdk::prelude::{Event, Nip19Coordinate, PublicKey};

use crate::helpers::truncate_chars;
use crate::nostr::models::{HANDLER_KIND, HandlerAddress, Profile};

/// How many of the sorts of thing an app says it is are kept, and how
/// much of each: they are its author's to write, at any length.
const TOPICS_MAX: usize = 4;
const TOPIC_MAX_CHARS: usize = 24;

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
}

impl App {
    /// What `event` says, if it is one in which an app says what it is.
    pub fn of(event: &Event) -> Option<Self> {
        if event.kind != HANDLER_KIND {
            return None;
        }
        let identifier = event.tags.identifier().filter(|called| !called.is_empty())?.to_string();
        let said = event.tags.iter().map(|tag| tag.as_slice()).filter_map(|tag| match tag {
            [first, topic, ..] if first == "t" => Some(topic.as_str()),
            _ => None,
        });
        let mut topics: Vec<String> = Vec::new();
        for topic in said {
            let topic: String = topic.chars().filter(|c| !c.is_control()).collect();
            let topic = truncate_chars(topic.trim(), TOPIC_MAX_CHARS).into_owned();
            if !topic.is_empty() && !topics.contains(&topic) && topics.len() < TOPICS_MAX {
                topics.push(topic);
            }
        }
        Some(Self { author: event.pubkey, identifier, said: Profile::from_content(&event.content), topics })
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
        assert_eq!(app.topics, ["social", "media", "zaps", "linux"]);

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
        assert_eq!((silent.said.name, silent.topics.len()), (None, 0));
    }
}
