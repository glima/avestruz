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
//!
//! Somebody recommends apps in events of another kind (31989): one for
//! each kind of event, naming the apps they would have others show that
//! kind with, each by its address. All the apps somebody recommends, for
//! whatever, are listed on their profile ([`recommended`]).

use std::collections::HashMap;

use nostr_sdk::prelude::{Event, Kind, Nip19Coordinate, PublicKey};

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

/// The kind of the event in which somebody recommends apps for a kind
/// of event (NIP-89).
pub(crate) const RECOMMENDATION_KIND: Kind = Kind::Custom(31989);

/// How many of the apps somebody recommends are kept: more than anybody
/// uses, and no more than a profile has room to list.
const RECOMMENDED_MAX: usize = 24;

/// Where the apps that `events` recommend say what they are, each once:
/// `events` are somebody's recommendations (NIP-89, kind 31989), of which
/// the newest for each kind of event counts. In the order they are
/// recommended in, the newest recommendation first; with the relay each
/// is said to be on, where one is said. No more than
/// [`RECOMMENDED_MAX`] of them.
pub fn recommended(events: &[Event]) -> Vec<HandlerAddress> {
    // The newest for what each is of: an older one was replaced by it.
    let mut newest: HashMap<String, &Event> = HashMap::new();
    for event in events.iter().filter(|event| event.kind == RECOMMENDATION_KIND) {
        let of = event.tags.identifier().unwrap_or_default();
        match newest.get(&of) {
            Some(known) if (known.created_at, known.id) >= (event.created_at, event.id) => {}
            _ => {
                newest.insert(of, event);
            }
        }
    }
    let mut newest: Vec<&Event> = newest.into_values().collect();
    newest.sort_by_key(|event| (std::cmp::Reverse(event.created_at), event.id));

    let mut apps: Vec<HandlerAddress> = Vec::new();
    for tag in newest.iter().flat_map(|event| event.tags.iter()).map(|tag| tag.as_slice()) {
        let [name, address, after @ ..] = tag else {
            continue;
        };
        let app = (name == "a").then(|| HandlerAddress::parse(address, after.first().map(String::as_str))).flatten();
        if let Some(app) = app
            && apps.len() < RECOMMENDED_MAX
            && !apps.iter().any(|known| known.author == app.author && known.identifier == app.identifier)
        {
            apps.push(app);
        }
    }
    apps
}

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
        app.is_at(&self.address)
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
    /// Whether this is the app that says what it is at `address`.
    pub fn is_at(&self, address: &HandlerAddress) -> bool {
        address.author == self.author && address.identifier == self.identifier
    }

    /// What the app is called: what it says it is called, or else what
    /// its address calls it, cut if it runs long.
    pub fn called(&self) -> String {
        self.said.name.clone().unwrap_or_else(|| truncate_chars(&self.identifier, NAME_MAX_CHARS).into_owned())
    }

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
    use super::{App, AppLink, recommended};
    use nostr_sdk::prelude::{Coordinate, EventBuilder, FinalizeEvent, Keys, Kind, Nip19Coordinate, RelayUrl, Tag, Timestamp};

    #[test]
    fn the_apps_somebody_recommends_are_those_their_newest_recommendations_name_each_once() {
        let (me, maker, other) = (Keys::generate(), Keys::generate(), Keys::generate());
        let app = |keys: &Keys, called: &str| format!("31990:{}:{called}", keys.public_key().to_hex());
        let recommending = |of: &str, at: u64, apps: &[&[&str]]| {
            let named = apps.iter().map(|fields| Tag::parse(std::iter::once("a").chain(fields.iter().copied())).unwrap());
            EventBuilder::new(Kind::Custom(31989), "")
                .tags(std::iter::once(Tag::identifier(of)).chain(named))
                .custom_created_at(Timestamp::from_secs(at))
                .finalize(&me)
                .unwrap()
        };
        let (reader, player, editor, gone) =
            (app(&maker, "reader"), app(&other, "player"), app(&maker, "editor"), app(&other, "gone"));
        let events = [
            // For notes: two apps, one said to be on a relay, and what
            // is no app at all.
            recommending("1", 300, &[&[&reader, "wss://relay.example.com", "web"], &[&player], &["30023:abc:an-article"]]),
            // For articles, later: one of those again, and another.
            recommending("30023", 400, &[&[&editor, "not a relay"], &[&reader]]),
            // For notes, before: replaced by the one above.
            recommending("1", 100, &[&[&gone]]),
            // And what recommends nothing.
            EventBuilder::new(Kind::TextNote, "").tags([Tag::parse(["a", gone.as_str()]).unwrap()]).finalize(&me).unwrap(),
        ];
        let apps = recommended(&events);
        let named: Vec<(&str, bool)> = apps.iter().map(|app| (app.identifier.as_str(), app.relay.is_some())).collect();
        // The newest recommendation first, each app once, as it was
        // first named.
        assert_eq!(named, [("editor", false), ("reader", false), ("player", false)]);
        assert_eq!(apps[0].author, maker.public_key());
        // The same events in another order name the same apps.
        let mut turned = events.to_vec();
        turned.reverse();
        assert_eq!(recommended(&turned), apps);
        // The relay an app is said to be on is kept where it is one.
        let hinted = recommended(&events[..1]);
        assert_eq!(hinted[0].relay, Some(RelayUrl::parse("wss://relay.example.com").unwrap()));
        // No more than a profile lists.
        let many: Vec<String> = (0..40).map(|n| app(&maker, &format!("app-{n}"))).collect();
        let many: Vec<[&str; 1]> = many.iter().map(|app| [app.as_str()]).collect();
        let many: Vec<&[&str]> = many.iter().map(|one| one.as_slice()).collect();
        assert_eq!(recommended(&[recommending("1", 1, &many)]).len(), 24);
        assert!(recommended(&[]).is_empty());
    }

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
        assert_eq!((link.address.relay.as_ref(), link.address.identifier.as_str()), (Some(&relay), "avestruz"));
        assert_eq!(app.called(), "Avestruz");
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
