// SPDX-License-Identifier: MIT

//! Static websites kept on Nostr (NIP-5A, "nsites"): what a site's
//! manifest says, and where on the web the site is read.
//!
//! A site is an event that lists files: for each path, the hash of what
//! is served there, which is a blob on Blossom servers. There is one
//! site of an author's that has no name (kind 15128, replaced whenever
//! it is published again), and any number that have one (kind 35128,
//! known by an address: who and what they called it). A snapshot (kind
//! 5128) is a site as it was at one moment, kept under an id of its own.
//! A manifest may say what the site is called and what it is about.
//!
//! Avestruz shows no web pages. A site shows as a card: in the feed,
//! where somebody followed published one or a snapshot of one, and under
//! a note that names one by its address. Pressing the card opens the
//! site in the browser, on a host that serves such sites to the web.
//!
//! The event names no such host, and nothing on Nostr says which there
//! are: a host is told which site is meant by the name it is asked
//! under, which NIP-5A lays down ([`Site::host_label`]). So the hosts
//! are a list kept here ([`SITE_GATEWAYS`]), asked in turn until one
//! answers for the site (see [`crate::handlers::site`]).
//!
//! ```mermaid
//! flowchart LR
//!     feed["A followed person publishes a site, or a snapshot of one"] --> card["A card"]
//!     note["A note names nostr:naddr1… of a site"] --> card
//!     card -->|"pressed"| label["The name a host knows it by"]
//!     label --> ask["Each host of the list in turn: does it answer for that name?"]
//!     ask -->|"the first that does"| browser["Opened in the browser"]
//!     ask -->|"none"| said["Said: no host has it"]
//! ```

use nostr_sdk::prelude::{Event, EventId, Kind, Nip19Coordinate, PublicKey, RelayUrl, ToBech32};

use crate::helpers::truncate_chars;

/// The kind of the one site of an author's that has no name, the kind
/// of those that have one, and the kind of a site as it was at one
/// moment.
pub(crate) const ROOT_SITE_KIND: Kind = Kind::Custom(15128);
pub(crate) const NAMED_SITE_KIND: Kind = Kind::Custom(35128);
pub(crate) const SNAPSHOT_KIND: Kind = Kind::Custom(5128);

/// The hosts on the web that serve sites kept on Nostr under the names
/// NIP-5A gives them, in the order they are asked: those that were found
/// to, of the ones the list of such hosts names.
pub(crate) const SITE_GATEWAYS: [&str; 3] = ["nsite.lol", "nsite.run", "nosto.re"];

/// How much of what a site is called and of what it says it is about is
/// kept: both are its author's to write, at any length.
const TITLE_MAX_CHARS: usize = 120;
const DESCRIPTION_MAX_CHARS: usize = 400;

/// How long the name of a site may be for a host to know the site by
/// it: what is left of the name of a host on the web (63 characters)
/// after the 50 its author's key takes.
const NAME_MAX_CHARS: usize = 13;

/// A site a note names by its address (`nostr:naddr1…`). Shown under the
/// note's text as a card.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SiteLink {
    /// Whose it is.
    pub author: PublicKey,
    /// What they called it. `None` for the one site of theirs that has
    /// no name.
    pub identifier: Option<String>,
    /// A relay that has its manifest, when the address says.
    pub relay: Option<RelayUrl>,
    /// The short form of its address.
    pub label: String,
}

impl SiteLink {
    /// The site `address` is the address of, with `label` to stand for
    /// it. `None` for the address of what is no site.
    pub fn at(address: Nip19Coordinate, label: String) -> Option<Self> {
        let identifier = match address.kind {
            kind if kind == NAMED_SITE_KIND && !address.identifier.is_empty() => Some(address.identifier.clone()),
            kind if kind == ROOT_SITE_KIND => None,
            _ => return None,
        };
        Some(Self { author: address.public_key, identifier, relay: address.relays.into_iter().next(), label })
    }

    /// The kind of event its manifest is.
    pub fn kind(&self) -> Kind {
        if self.identifier.is_some() { NAMED_SITE_KIND } else { ROOT_SITE_KIND }
    }

    /// Which of its author's sites it is.
    fn which(&self) -> Which {
        self.identifier.clone().map_or(Which::Root, Which::Named)
    }

    /// Whether `site` is the one this is the address of.
    pub fn names(&self, site: &Site) -> bool {
        self.author == site.author && self.which() == site.which
    }

    /// The name a host on the web knows the site by (see
    /// [`host_label`]).
    pub fn host_label(&self) -> Option<String> {
        host_label(&self.author, &self.which())
    }
}

/// Which site of an author's a manifest is of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Which {
    /// The one that has no name.
    Root,
    /// One that has a name: what its author called it.
    Named(String),
    /// A site as it was at one moment: the id of the event that is so.
    Snapshot(EventId),
}

/// What a site's manifest says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub author: PublicKey,
    /// Which of its author's sites it is.
    pub which: Which,
    /// What it says it is called, if it says.
    pub title: Option<String>,
    /// What it says it is about, if it says.
    pub description: Option<String>,
    /// How many files it has: paths that each name a file by its hash.
    pub files: usize,
}

/// Whether `hash` is what a SHA-256 hash is written as: 64 hexadecimal
/// figures.
fn is_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Site {
    /// What `event` says, if it is the manifest of a site that has a
    /// file, or a snapshot of one: one without a file is no site.
    pub fn of(event: &Event) -> Option<Self> {
        let which = match event.kind {
            kind if kind == NAMED_SITE_KIND => Which::Named(event.tags.identifier().filter(|name| !name.is_empty())?.to_string()),
            kind if kind == ROOT_SITE_KIND => Which::Root,
            kind if kind == SNAPSHOT_KIND => Which::Snapshot(event.id),
            _ => return None,
        };
        let tags = || event.tags.iter().map(|tag| tag.as_slice());
        let said = |name: &str, max: usize| {
            tags().find(|tag| tag.first().is_some_and(|first| first == name)).and_then(|tag| {
                let said: String = tag.get(1)?.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
                Some(truncate_chars(said.trim(), max).into_owned()).filter(|said| !said.is_empty())
            })
        };
        let is_file = |tag: &&[String]| {
            tag.first().is_some_and(|first| first == "path")
                && tag.get(1).is_some_and(|path| path.starts_with('/'))
                && tag.get(2).is_some_and(|hash| is_hash(hash))
        };
        let files = tags().filter(is_file).count();
        (files > 0).then(|| Self {
            author: event.pubkey,
            which,
            title: said("title", TITLE_MAX_CHARS),
            description: said("description", DESCRIPTION_MAX_CHARS),
            files,
        })
    }

    /// The name a host on the web knows the site by (see
    /// [`host_label`]).
    pub fn host_label(&self) -> Option<String> {
        host_label(&self.author, &self.which)
    }

    /// What its author called it, if it has a name.
    pub fn name(&self) -> Option<&str> {
        match &self.which {
            Which::Named(name) => Some(name),
            Which::Root | Which::Snapshot(_) => None,
        }
    }
}

/// `bytes`, a number of 256 bits, in base 36: figures and then small
/// letters, 50 of them, as NIP-5A writes a key or an id in the name of
/// a host.
fn base36(bytes: &[u8; 32]) -> String {
    let mut number = *bytes;
    let mut written = [b'0'; 50];
    for place in written.iter_mut().rev() {
        // Long division of the whole number by 36: what is left over is
        // the figure for this place.
        let mut left: u32 = 0;
        for byte in &mut number {
            let value = (left << 8) | u32::from(*byte);
            *byte = (value / 36) as u8;
            left = value % 36;
        }
        // Under 36, so it is a figure of that base: never the `0` it
        // would be otherwise.
        *place = char::from_digit(left, 36).map_or(b'0', |figure| figure as u8);
    }
    String::from_utf8_lossy(&written).into_owned()
}

/// The name a host on the web knows the site `which` of `author` by,
/// which stands before the host's own in the address of the site there
/// (NIP-5A): the author's `npub`, for the site that has no name; their
/// key in base 36 and then the name, for one that has; and `v` and the
/// id in base 36, for a snapshot. `None` for a site whose name no host
/// can be asked under: longer than fits, or not small letters, figures
/// and hyphens, or ending in a hyphen.
pub fn host_label(author: &PublicKey, which: &Which) -> Option<String> {
    match which {
        Which::Root => author.to_bech32().ok(),
        Which::Named(name) => {
            let fits = !name.is_empty()
                && name.len() <= NAME_MAX_CHARS
                && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && !name.ends_with('-');
            fits.then(|| format!("{}{name}", base36(&author.to_bytes())))
        }
        Which::Snapshot(id) => Some(format!("v{}", base36(id.as_bytes()))),
    }
}

/// Where the site a host knows as `label` is on the host `gateway`.
pub fn at_gateway(label: &str, gateway: &str) -> String {
    format!("https://{label}.{gateway}/")
}

#[cfg(test)]
mod tests {
    use super::{NAMED_SITE_KIND, ROOT_SITE_KIND, SNAPSHOT_KIND, Site, SiteLink, Which, at_gateway, base36, host_label};
    use nostr_sdk::prelude::{
        Coordinate, Event, EventBuilder, FinalizeEvent, FromBech32, Keys, Kind, Nip19Coordinate, PublicKey, Tag,
    };

    const A: &str = "186ea5fd14e88fd1ac49351759e7ab906fa94892002b60bf7f5a428f28ca1c99";
    const B: &str = "a1b2c3d4e5f6789012345678901234567890abcdef1234567890abcdef123456";

    fn file(path: &str, hash: &str) -> Tag {
        Tag::custom("path", [path, hash])
    }

    fn tag(name: &str, said: &str) -> Tag {
        Tag::custom(name, [said])
    }

    fn manifest(kind: Kind, tags: Vec<Tag>) -> Event {
        EventBuilder::new(kind, "").tags(tags).finalize(&Keys::generate()).unwrap()
    }

    #[test]
    fn a_manifest_says_what_the_site_is_and_how_much_it_has() {
        let event = manifest(
            NAMED_SITE_KIND,
            vec![
                Tag::identifier("observer"),
                file("/index.html", A),
                file("/archive.html", &B.to_uppercase()),
                file("no-root.html", A),
                file("/short.html", "abc"),
                Tag::custom("path", ["/alone.html"]),
                tag("title", "  The Observer\n "),
                tag("description", "A daily front page"),
            ],
        );
        let site = Site::of(&event).unwrap();
        assert_eq!(site.author, event.pubkey);
        assert_eq!((site.which.clone(), site.name()), (Which::Named("observer".into()), Some("observer")));
        assert_eq!(site.title.as_deref(), Some("The Observer"));
        assert_eq!(site.description.as_deref(), Some("A daily front page"));
        assert_eq!(site.files, 2, "only what names a file by its hash, at a path from the root");

        // The one without a name says nothing of what it is called; and
        // a snapshot is known by its own id.
        let root = Site::of(&manifest(ROOT_SITE_KIND, vec![file("/index.html", A)])).unwrap();
        assert_eq!((root.which.clone(), root.name()), (Which::Root, None));
        assert_eq!((root.title, root.description), (None, None));
        let event = manifest(SNAPSHOT_KIND, vec![file("/index.html", A), tag("title", "As it was")]);
        let snapshot = Site::of(&event).unwrap();
        assert_eq!((snapshot.which, snapshot.title.as_deref()), (Which::Snapshot(event.id), Some("As it was")));
    }

    #[test]
    fn what_is_no_site_is_none() {
        // Another kind; a named site without a name; and one without a
        // file.
        assert_eq!(Site::of(&manifest(Kind::TextNote, vec![file("/index.html", A)])), None);
        assert_eq!(Site::of(&manifest(NAMED_SITE_KIND, vec![file("/index.html", A)])), None);
        assert_eq!(Site::of(&manifest(ROOT_SITE_KIND, vec![tag("title", "Empty")])), None);
        assert_eq!(Site::of(&manifest(SNAPSHOT_KIND, vec![file("/not-hex.html", &"z".repeat(64))])), None);
    }

    #[test]
    fn a_site_is_named_by_the_address_of_its_manifest() {
        let author = Keys::generate().public_key();
        let at = |kind: Kind, name: &str| {
            SiteLink::at(Nip19Coordinate::new(Coordinate::new(kind, author).identifier(name), []), "naddr1…".into())
        };
        let named = at(NAMED_SITE_KIND, "observer").unwrap();
        assert_eq!((named.author, named.identifier.as_deref(), named.kind()), (author, Some("observer"), NAMED_SITE_KIND));
        let root = at(ROOT_SITE_KIND, "").unwrap();
        assert_eq!((root.identifier.as_deref(), root.kind()), (None, ROOT_SITE_KIND));
        // A named site without a name, a snapshot, which has no address,
        // and what is no site.
        for (kind, name) in [(NAMED_SITE_KIND, ""), (SNAPSHOT_KIND, ""), (Kind::LongFormTextNote, "observer")] {
            assert_eq!(at(kind, name), None);
        }

        let keys = Keys::generate();
        let event = EventBuilder::new(NAMED_SITE_KIND, "")
            .tags([Tag::identifier("observer"), file("/index.html", A)])
            .finalize(&keys)
            .unwrap();
        let site = Site::of(&event).unwrap();
        assert!(!named.names(&site), "another's");
        assert!(SiteLink { author: keys.public_key(), ..named.clone() }.names(&site));
        assert!(!SiteLink { author: keys.public_key(), ..root }.names(&site));
    }

    #[test]
    fn a_host_knows_a_site_by_a_name_made_of_whose_it_is_and_what_it_is_called() {
        // A key and the name it comes to, as a host that serves the site
        // answers for it.
        let author = PublicKey::from_bech32("npub1c09t5gp382u2g37e4tjs73002pdgg4x9wj8kpcxwqy65r7qwyreq42tecr").unwrap();
        let in_base36 = "4vocpq5ifrli7defj2b20peamvtpjuwrconqyi0ad3ra279xiq";
        assert_eq!(base36(&author.to_bytes()), in_base36);
        assert_eq!(base36(&[0; 32]), "0".repeat(50));
        assert_eq!(base36(&[255; 32]).len(), 50);

        let named = |name: &str| host_label(&author, &Which::Named(name.into()));
        assert_eq!(named("observer"), Some(format!("{in_base36}observer")));
        assert_eq!(named("a-13-long-one"), Some(format!("{in_base36}a-13-long-one")));
        // Too long, not what such a name is made of, or none.
        for bad in ["a-14-long-name", "Observer", "my site", "ends-", "é", ""] {
            assert_eq!(named(bad), None, "{bad:?}");
        }
        // The one without a name is known by its author's key as it is
        // written, and a snapshot by its id.
        assert_eq!(
            host_label(&author, &Which::Root).as_deref(),
            Some("npub1c09t5gp382u2g37e4tjs73002pdgg4x9wj8kpcxwqy65r7qwyreq42tecr")
        );
        let event = manifest(SNAPSHOT_KIND, vec![file("/index.html", A)]);
        let label = host_label(&event.pubkey, &Which::Snapshot(event.id)).unwrap();
        assert!(label.len() == 51 && label.starts_with('v'));
        assert_eq!(Site::of(&event).unwrap().host_label(), Some(label));

        assert_eq!(at_gateway("abc", "nsite.example"), "https://abc.nsite.example/");
    }
}
