// SPDX-License-Identifier: MIT

//! The relay client and the local event store behind it.
//!
//! [`NostrService`] wraps the `nostr-sdk` relay pool. Every event a relay sends
//! is checked (signature and id) by the SDK and kept in an LMDB store, so what
//! was seen once is there at once on the next start, before any relay answers.
//!
//! Each relay is asked for itself, and which of them sent a note is kept
//! (see [`Sightings`]): the pool, asked as one, gives each event once and
//! says no more than who was first.
//!
//! There are two pools. One holds the account's own relays: those the
//! config names, and those the account's relay list (NIP-65) says it writes
//! to. They are asked about everything, and are where what the account
//! writes goes. The other holds other people's relays, the ones their
//! relay lists name: asked about those people alone, for what the
//! account's own relays may not have, and sent what is meant for them (see
//! [`crate::nostr::outbox`]). They come and go: so many at a time, each
//! let go of when it has not been used for a while.
//!
//! ```mermaid
//! flowchart TB
//!     subgraph service["NostrService"]
//!         home["The home pool: the account's own relays"]
//!         others["The pool of other people's relays"]
//!         private["The relay it runs itself"]
//!         store[("One event store")]
//!     end
//!     asked["A question"] -->|"about anyone"| home
//!     asked -->|"about the people who list a relay"| others
//!     written["What the account writes"] --> home
//!     written -->|"if it names someone"| others
//!     draft["A draft"] --> private
//!     home --> store
//!     others --> store
//!     private --> store
//!     store -->|"what is shown is read from here"| shown["The model"]
//! ```
//!
//! # Finding one's way in this file
//!
//! It is long, and in this order:
//!
//! | Part | What is there |
//! |---|---|
//! | The constants | Every timeout and limit, each with its reason |
//! | The types | [`Reach`], [`Source`], [`RelayUse`], and the errors: [`FetchError`], [`PublishError`], [`FollowError`], [`ListError`] |
//! | Opening, and asking a relay | [`NostrService::open`], and the private `ask`, `fetch`, `gather` |
//! | Other people's relays | The private `relays_of`, `reach_for`, `connect_to`, `ask_their_relays` |
//! | The account's own relays | [`NostrService::use_relays_of`], and the config's standing down |
//! | Events | [`NostrService::event`], [`NostrService::publish`], [`NostrService::standing`] |
//! | Notes | [`NostrService::thread`], [`NostrService::cached_feed`], [`NostrService::fetch_feed`] |
//! | Lists | [`NostrService::set_following`], [`NostrService::set_bookmarked`], and the private `list_to_change` they both stand on |
//! | Drafts | [`NostrService::keep_draft`], [`NostrService::kept_drafts`] |
//! | Searching | [`NostrService::search`] |
//! | The account's relay lists | [`NostrService::relay_lists`], [`NostrService::set_advertised_relays`], [`NostrService::set_listed_relays`] |
//! | Profiles | [`NostrService::cached_profiles`], [`NostrService::fetch_profiles`] |
//! | The tests | Against relays started in the test: see [`crate::guide::testing`] |
//!
//! The decisions all of this carries out (which relay is asked what,
//! whose word is taken for a relay, where what is written goes) are told
//! in one place, with their diagrams: [`crate::guide::relays`].

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use futures_util::future::{join, join_all};
use nostr_lmdb::NostrLmdb;
use nostr_sdk::prelude::{
    Client, Event, EventBuilder, EventId, Filter, Kind, PublicKey, RelayStatus, RelayUrl, ReqExitPolicy, SleepWhenIdle, Tag,
    Timestamp, Url,
};

use crate::drafts::Draft;
use crate::nostr::account::{SignError, Signer};
use crate::nostr::app::{self, App, AppLink, RECOMMENDATION_KIND};
use crate::nostr::article::{self, ARTICLE_KIND, ArticleLink, CLASSIFIED_KIND};
use crate::nostr::blossom;
use crate::nostr::bookmarks::{self, Bookmarks, PrivateTags};
use crate::nostr::compose::Target;
use crate::nostr::contacts;
use crate::nostr::content::QUOTE_DEPTH;
use crate::nostr::coverage::Coverage;
use crate::nostr::engagement::{self, Doer, Left, Standing};
use crate::nostr::feed::{self, FetchedPage, Listing};
use crate::nostr::kept_drafts::{self, DRAFT_KIND};
use crate::nostr::models::{HANDLER_KIND, HandlerAddress, Note, Profile, ReplyTo, Repost, reply_to};
use crate::nostr::notifications::{self, NOTIFICATIONS_PAGE, Notification};
use crate::nostr::outbox::{self, Listed, ListedRelay, Whereabouts};
use crate::nostr::private_relay::PrivateRelay;
use crate::nostr::publication::PUBLICATION_KINDS;
use crate::nostr::relay_lists::{self, Kept, ListedRelays, RelayLists, Section};
use crate::nostr::search::{self, Found, SearchFor};
use crate::nostr::sightings::Sightings;
use crate::nostr::site::{NAMED_SITE_KIND, ROOT_SITE_KIND, SNAPSHOT_KIND, Site, SiteLink};
use crate::nostr::stream::{STREAM_KIND, Stream, StreamLink};
use crate::nostr::sweep;
use crate::nostr::trust::{self, Asking, Provider, Ranks, Unranked};
use crate::nostr::video_event::VIDEO_KINDS;
use crate::nostr::watched::Watched;
use crate::nostr::zap::Zapped;

/// How many notes one page of a feed asks for.
pub const FEED_PAGE: usize = 50;

/// How long a request waits for a first relay to connect before giving up.
const CONNECT_WAIT: Duration = Duration::from_secs(5);

/// How long after startup a request still waits for relays that are in the
/// middle of connecting, so the first page comes from all of them rather
/// than from whichever answered first. After this, a relay that is still
/// trying is left out of a request instead of holding it up.
const CONNECT_GRACE: Duration = Duration::from_secs(2);

/// How often the relays' connection states are looked at while waiting.
const CONNECT_POLL: Duration = Duration::from_millis(100);

/// How long relays get to answer a request. Every query has one, so nothing
/// loads forever on a relay that stopped answering.
pub(crate) const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

/// How many of other people's relays one question reaches for, and how
/// many are kept in their pool once those in use are done with, unless
/// said otherwise.
pub(crate) const REACH_CAP: usize = 20;

/// How many relays each person is read from, the account's own among them,
/// when their relay list names as many.
pub(crate) const RELAYS_PER_PERSON: usize = 2;

/// How many of the relays a person reads are sent what is meant for them:
/// all of them (NIP-65), as far as a list that is what a list should be
/// goes. Reading from two of somebody's relays finds what they wrote, as
/// they write to all of theirs; what is sent to two of the relays they
/// read is found only if their client looks on those two. A list that
/// names more than this many is not followed to its end.
pub(crate) const DELIVERED_PER_PERSON: usize = 8;

/// How long a relay somebody reads gets to connect before it is given up
/// on, when there is something to send it: longer than when it is asked
/// for what may well be had already (see [`REACH_CONNECT_WAIT`]). What is
/// written is written once, and waits.
pub(crate) const DELIVERY_CONNECT_WAIT: Duration = Duration::from_secs(5);

/// How long one of other people's relays gets to connect, and to answer.
/// Shorter than the account's own get: they are asked for what may well be
/// had already, and a list of notes waits for the slowest of them.
pub(crate) const REACH_CONNECT_WAIT: Duration = Duration::from_secs(2);
pub(crate) const REACH_TIMEOUT: Duration = Duration::from_secs(6);

/// How long a relay that did not connect, said no to what it was asked,
/// or did not answer in time is left alone, and the others asked without
/// it; and how near the time it had counts as running out of it.
pub(crate) const REACH_AVOID: Duration = Duration::from_secs(10 * 60);
const TIMEOUT_SLACK: Duration = Duration::from_millis(250);

/// How long one of other people's relays stays connected with nothing
/// asked of it, how long it stays in the pool unused, and how lately it
/// must have been used not to be let go of to make room for another.
pub(crate) const REACH_SLEEP: Duration = Duration::from_secs(2 * 60);
pub(crate) const REACH_KEEP: Duration = Duration::from_secs(15 * 60);
const REACH_BUSY: Duration = Duration::from_secs(60);

/// How long someone's relay list is taken as known before the relays are
/// asked for it again.
pub(crate) const RELAY_LISTS_FRESH: Duration = Duration::from_secs(60 * 60);

/// How long a relay that searches gets to answer.
pub(crate) const SEARCH_TIMEOUT: Duration = Duration::from_secs(8);

/// How long the relay of a provider of trust scores gets to say what it
/// has of the people in a conversation, which waits for it.
pub(crate) const TRUST_TIMEOUT: Duration = Duration::from_secs(5);

/// How many of the relays an account's own relay list says it writes to
/// are joined to the ones the config names.
pub(crate) const ACCOUNT_RELAYS_MAX: usize = 8;

/// How many of the people a note names are taken for part of its
/// conversation, when their relays are asked about it.
pub(crate) const THREAD_PEOPLE: usize = 5;

/// The kinds of event that are sent to the people they name, as well as
/// to the account's own relays: what is said to someone, or done to what
/// they wrote. Not a contact list, say, which names everyone followed.
const DELIVERED_KINDS: [Kind; 5] = [Kind::TextNote, Kind::Comment, Kind::Repost, Kind::GenericRepost, Kind::Reaction];

/// How far other people's relays are reached for.
#[derive(Debug, Clone, Copy)]
pub struct Reach {
    /// How many of them one question reaches for, and how many are kept
    /// once those in use are done with.
    pub cap: usize,
    /// Whether a relay that somebody's relay list names is one to connect
    /// to.
    pub accepts: fn(&RelayUrl) -> bool,
    /// Whether a relay the config names is on this machine or this
    /// network: one that stays in use whatever the account's relay list
    /// says, since no list would name it.
    pub local: fn(&RelayUrl) -> bool,
}

impl Default for Reach {
    fn default() -> Self {
        Self { cap: REACH_CAP, accepts: outbox::public, local: |relay| relay.is_localhost() || relay.is_local_addr() }
    }
}

/// The account's own relays: those the config names, those its relay
/// list names, and which of them are in use.
///
/// The config's are where an account is until it says where it is: where
/// its lists are looked for, and where it reads and writes while it has
/// no relay list. Once one of the relays its list says it writes to is
/// connected, those are its own, and the config's stand down: they are
/// not asked and not written to. Except those on this machine or this
/// network, which no list would name and which are there to be used.
#[derive(Default)]
struct Own {
    /// The relays the config names.
    config: Vec<RelayUrl>,
    /// The relays the account's relay list says it writes to, so many of
    /// them.
    listed: Vec<RelayUrl>,
    /// Those of `listed` that were put in the pool for it, the config not
    /// naming them, and are taken out when the list no longer does.
    added: Vec<RelayUrl>,
    /// Whether the config's relays stand down.
    stood_down: bool,
}

/// Which pool a relay is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pool {
    /// The account's own relays.
    Home,
    /// Other people's.
    Others,
}

/// What is remembered of reaching for other people's relays.
#[derive(Default)]
struct Reached {
    /// When each person's relay list was last asked of the relays.
    lists_asked: HashMap<PublicKey, Instant>,
    /// When each of other people's relays was last used.
    used: HashMap<RelayUrl, Instant>,
    /// When each relay, of either pool, last failed: did not connect,
    /// said no, or did not answer in time.
    failed: HashMap<RelayUrl, Instant>,
    /// The relays profiles and relay lists are looked up on, beside the
    /// account's own: those its list of them names.
    lookup: Vec<RelayUrl>,
    /// The relays the account never connects to on anyone's word.
    blocked: HashSet<RelayUrl>,
    /// Those of other people's relays that said no to what they were
    /// asked, in so many words: not asked again for as long as this runs
    /// (see [`says_no_for_good`]).
    refused: HashSet<RelayUrl>,
}

/// How a relay this is connected to has been doing, since the applet
/// started: what the relays page says under its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayUse {
    /// Whether it is connected now.
    pub connected: bool,
    /// How many bytes it sent, and how many were sent to it.
    pub received: usize,
    pub sent: usize,
    /// How many times it was connected to, and how many of those worked.
    pub attempts: usize,
    pub succeeded: usize,
    /// How long it takes to answer, on average, if that was measured.
    pub latency: Option<Duration>,
}

/// Why a relay sent nothing when it was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Unanswered {
    /// It said no, in these words: what it closed the question with.
    Refused(String),
    /// It could not be asked: it is not connected, or not in the pool.
    Failed(String),
}

impl fmt::Display for Unanswered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(why) | Self::Failed(why) => f.write_str(why),
        }
    }
}

/// Whether a relay that closed a question with `why` will say the same
/// to the next one: it wants to know who asks (`auth-required`), takes no
/// questions or not this kind (`restricted`, `blocked`, a bad request, an
/// error of its own making). All it may say but that it is asked too
/// often (`rate-limited`), which passes.
///
/// Such a relay is one somebody's relay list names and this client has
/// no use for: asking it again is a connection, a wait and a line in the
/// journal for nothing, every time.
pub(crate) fn says_no_for_good(why: &str) -> bool {
    !why.trim_start().to_ascii_lowercase().starts_with("rate-limited")
}

/// What a relay sent when it was asked.
struct Asked {
    events: Vec<Event>,
    /// It said that was all before its time ran out.
    in_time: bool,
}

/// How many notes of a conversation one request asks for. A thread that
/// went everywhere has thousands; this many are read, and held, at most.
const THREAD_LIMIT: usize = 300;

/// A conversation with fewer notes than this naming its root is asked about
/// again, for the notes that name only the note they answer. A larger one
/// has enough to show without the second request.
const THREAD_ASK_AGAIN_UNDER: usize = 50;

/// How many notes up from the one a thread was opened for are looked for one
/// by one, when nothing else brought them.
const THREAD_ANCESTORS: usize = 5;

/// Where events are looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The local event store: what is known already, at once.
    Store,
    /// The relays: what there is now, after a wait.
    Relays,
}

/// How long the relays get to send the notes that the notes of a page
/// quote, and again for those that these quote in turn. The page waits
/// for them, so that a note is shown with what it quotes or without, and
/// not first one way and then the other.
const QUOTES_WAIT: Duration = Duration::from_secs(4);

/// How long the relays get to send what a client says of itself, all of
/// them between them: whoever asked is looking at "Looking it up" until
/// then, and the relays of whoever signed it have to be found first.
const HANDLER_WAIT: Duration = Duration::from_secs(8);

/// How many of somebody's recommendations of apps are asked for: one for
/// each kind of event they recommend any for, which is a few.
const RECOMMENDATIONS_LIMIT: usize = 100;

/// How many notes one filter asks for by id.
const IDS_PER_FILTER: usize = 100;

/// How long each relay gets to say whether it took an event.
pub(crate) const PUBLISH_TIMEOUT: Duration = Duration::from_secs(10);

/// How long the relays get to say which of them has an event that is about
/// to be pointed at. Short: what points at it goes out without, rather
/// than late.
const HOLDER_WAIT: Duration = Duration::from_secs(3);

/// How many notes one request asks about at a time, when asking what was
/// made of them, and how many events of a kind it asks for: a note that
/// went everywhere has more reactions than are worth carrying.
const ENGAGEMENT_NOTES_PER_REQUEST: usize = 25;
const ENGAGEMENT_LIMIT: usize = 500;

/// How many events of a kind the store is read for, for as many notes. More
/// than a request brings, since the store keeps what earlier requests
/// brought.
const ENGAGEMENT_STORE_LIMIT: usize = 5_000;

/// How long the receipt of a zap is waited for after its invoice is shown:
/// about as long as such an invoice can be paid.
const RECEIPT_WAIT: Duration = Duration::from_secs(10 * 60);

/// How long to wait before listening again, when the relays stopped
/// answering in the middle of waiting for a receipt.
const RECEIPT_RETRY: Duration = Duration::from_secs(5);

/// How many of a note's newest receipts are looked at when the listening
/// starts: enough to find one that arrived just before.
const RECEIPT_LIMIT: usize = 20;

/// Why an event did not go out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublishError {
    /// It could not be signed.
    Sign(SignError),
    /// Not one relay is connected, nor became so while waiting.
    NoRelayReachable,
    /// Every relay asked turned it down, or didn't answer: what one of them
    /// said.
    Refused(String),
    /// The relay pool refused the request.
    Failed(String),
}

/// Why a request to the relays brought nothing back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// Not one relay is connected, nor became so while waiting.
    NoRelayReachable,
    /// The relay pool refused the request.
    Failed(String),
    /// Some relays answered and some didn't, and those that did have no
    /// list of the account's. Only said where that is not the same as
    /// there being none: before a list is written, which would replace
    /// the one a relay that didn't answer may have.
    Incomplete,
}

/// One page of what an account is told of.
#[derive(Debug, Clone, Default)]
pub struct Notified {
    /// What the events of the page tell of: fewer than there were events,
    /// when some had nothing to tell.
    pub notifications: Vec<Notification>,
    /// When the oldest event of the page was written: where the page
    /// before it ends.
    pub oldest: Option<u64>,
    /// Whether the page was as many events as were asked for: there may
    /// be older ones.
    pub full: bool,
}

/// How long the relays are given to send the notes notifications are
/// about, which only say what was answered or reacted to.
const ABOUT_WAIT: Duration = Duration::from_secs(4);

/// Where the event store lives: the user's data directory, not the cache.
/// It is what the embedded relay will serve, so it is not disposable.
pub fn default_store_path() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join(crate::config::DATA_NAME).join("events")
}

/// How many authors one filter names. Relays refuse filters past some size,
/// each its own; a long follow list is asked about in filters of this many.
const AUTHORS_PER_FILTER: usize = 250;

/// The kinds of event a row shows as a note: text notes; comments
/// (NIP-22), which are replies to what is not a text note; highlights
/// (NIP-84), each a passage somebody marked in something they read;
/// articles (NIP-23) and classified listings (NIP-99), each of which a
/// row shows the card of, and magazines, their issues and ebooks, which
/// are shown as articles are; websites kept on Nostr (NIP-5A) and
/// snapshots of them, likewise; and video events (NIP-71), each a video
/// posted as a thing of its own.
const NOTE_KINDS: [Kind; 15] = [
    Kind::TextNote,
    Kind::Comment,
    Kind::Highlight,
    ARTICLE_KIND,
    CLASSIFIED_KIND,
    PUBLICATION_KINDS[0],
    PUBLICATION_KINDS[1],
    PUBLICATION_KINDS[2],
    ROOT_SITE_KIND,
    NAMED_SITE_KIND,
    SNAPSHOT_KIND,
    VIDEO_KINDS[0],
    VIDEO_KINDS[1],
    VIDEO_KINDS[2],
    VIDEO_KINDS[3],
];

/// Whether events of `kind` are something a row here shows, or a page:
/// what a row shows as a note, a repost of one, and a profile. What an
/// app says it shows is told apart by it (see
/// [`crate::views::components::app_card`]).
pub(crate) fn is_shown(kind: Kind) -> bool {
    NOTE_KINDS.contains(&kind) || matches!(kind, Kind::Metadata | Kind::Repost | Kind::GenericRepost)
}

/// The kinds of event that answer another: what a conversation is made
/// of, under the note that started it.
const REPLY_KINDS: [Kind; 2] = [Kind::TextNote, Kind::Comment];

/// The kinds of event a list of what people posted is asked for: what a
/// row shows as a note, and the reposts of such (NIP-18), each of which
/// lists the note it passes on.
const LISTED_KINDS: [Kind; 17] = [
    Kind::TextNote,
    Kind::Comment,
    Kind::Highlight,
    ARTICLE_KIND,
    CLASSIFIED_KIND,
    PUBLICATION_KINDS[0],
    PUBLICATION_KINDS[1],
    PUBLICATION_KINDS[2],
    ROOT_SITE_KIND,
    NAMED_SITE_KIND,
    SNAPSHOT_KIND,
    VIDEO_KINDS[0],
    VIDEO_KINDS[1],
    VIDEO_KINDS[2],
    VIDEO_KINDS[3],
    Kind::Repost,
    Kind::GenericRepost,
];

/// What a list of what people posted is made of, as numbers in order:
/// what the stretches the store is said to have all of are stretches of
/// (see [`Coverage::load`]).
fn listed_kinds() -> Vec<u16> {
    let mut kinds: Vec<u16> = LISTED_KINDS.iter().map(|kind| kind.as_u16()).collect();
    kinds.sort_unstable();
    kinds
}

/// The filters that ask for one page of the notes of `authors`: text notes
/// and comments, the `limit` newest written at or before `until`. One filter for every
/// [`AUTHORS_PER_FILTER`] authors, and none for nobody.
///
/// Each filter of a long list comes back with its own newest `limit`, which
/// [`feed::newest`] cuts as it cuts the answers of several relays, and for
/// the same reason.
/// The filters that ask for the events `ids` name: one for every
/// [`IDS_PER_FILTER`] of them.
fn filters_by_id(ids: &[EventId]) -> Vec<Filter> {
    ids.chunks(IDS_PER_FILTER).map(|chunk| Filter::new().ids(chunk.iter().copied())).collect()
}

/// What an event that is known by an address is known by: its kind, who
/// wrote it, and what they called it, if events of that kind are called
/// anything; and a relay that has it, when whatever named it says.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Addressed {
    kind: Kind,
    author: PublicKey,
    /// `None` for the one event of its kind that an author has.
    identifier: Option<String>,
    relay: Option<RelayUrl>,
}

impl Addressed {
    /// Whether `event` is a version of what this is the address of.
    fn is(&self, event: &Event) -> bool {
        event.kind == self.kind
            && event.pubkey == self.author
            && self.identifier.as_deref().is_none_or(|called| event.tags.identifier().unwrap_or_default() == called)
    }
}

impl From<&ArticleLink> for Addressed {
    fn from(link: &ArticleLink) -> Self {
        Self { kind: link.kind, author: link.author, identifier: Some(link.identifier.clone()), relay: link.relay.clone() }
    }
}

impl From<&HandlerAddress> for Addressed {
    fn from(address: &HandlerAddress) -> Self {
        let HandlerAddress { author, identifier, relay } = address.clone();
        Self { kind: HANDLER_KIND, author, identifier: Some(identifier), relay }
    }
}

impl From<&AppLink> for Addressed {
    fn from(link: &AppLink) -> Self {
        Self::from(&link.address)
    }
}

impl From<&SiteLink> for Addressed {
    fn from(link: &SiteLink) -> Self {
        Self { kind: link.kind(), author: link.author, identifier: link.identifier.clone(), relay: link.relay.clone() }
    }
}

impl From<&StreamLink> for Addressed {
    fn from(link: &StreamLink) -> Self {
        Self { kind: STREAM_KIND, author: link.author, identifier: Some(link.identifier.clone()), relay: link.relay.clone() }
    }
}

/// The filters that ask for what `addresses` are the addresses of: one
/// for each kind of each of those who wrote them, naming what they called
/// theirs, where events of that kind are called anything.
fn filters_by_address(addresses: &[Addressed]) -> Vec<Filter> {
    let mut theirs: BTreeMap<(Kind, PublicKey), Option<Vec<&str>>> = BTreeMap::new();
    for address in addresses {
        let called = theirs.entry((address.kind, address.author)).or_insert_with(|| Some(Vec::new()));
        match (&address.identifier, called.as_mut()) {
            (Some(identifier), Some(called)) => called.push(identifier.as_str()),
            // The one of its kind: whatever it is called, it is asked for.
            _ => *called = None,
        }
    }
    theirs
        .into_iter()
        .map(|((kind, author), called)| {
            let filter = Filter::new().kind(kind).author(author);
            match called {
                Some(called) => filter.identifiers(called),
                None => filter,
            }
        })
        .collect()
}

fn feed_filters(listing: Listing, authors: &[PublicKey], until: Option<u64>, limit: usize) -> Vec<Filter> {
    let page = match listing {
        Listing::Notes => Filter::new().kinds(LISTED_KINDS),
        Listing::Articles => Filter::new().kind(ARTICLE_KIND),
    }
    .limit(limit);
    let page = match until {
        Some(until) => page.until(Timestamp::from_secs(until)),
        None => page,
    };
    authors.chunks(AUTHORS_PER_FILTER).map(|chunk| page.clone().authors(chunk.iter().copied())).collect()
}

/// The filters that ask what was made of `notes`: the replies (notes and
/// comments), reposts, reactions and zap receipts that name them, `limit` of
/// each at most, and the reactions and reposts of `account`, which must not
/// be among those left out.
fn engagement_filters(notes: &[EventId], account: Option<PublicKey>, limit: usize) -> Vec<Filter> {
    let about = |kinds: &[Kind]| Filter::new().kinds(kinds.iter().copied()).events(notes.iter().copied());
    let mut filters: Vec<Filter> = [
        &[Kind::TextNote][..],
        &[Kind::Comment],
        // Of either kind, a repost is one repost.
        &[Kind::Repost, Kind::GenericRepost],
        &[Kind::Reaction],
        &[Kind::ZapReceipt],
    ]
    .into_iter()
    .map(|kinds| about(kinds).limit(limit))
    .collect();
    if let Some(account) = account {
        filters.push(about(&[Kind::Reaction, Kind::Repost, Kind::GenericRepost]).author(account));
    }
    filters
}

/// Why an account's contact list was not changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowError {
    /// The newest list could not be asked for, and changing an older one
    /// would undo whatever came after it.
    Fetch(FetchError),
    /// The relays have no list of the account's. Writing a first one is
    /// for the account to decide: it replaces any list kept elsewhere.
    NoList,
    /// The changed list did not go out.
    Publish(PublishError),
}

/// Why a list an account keeps part of to itself (its bookmarks, its
/// search relays) or its relay list was not read, or not changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListError {
    /// The newest list could not be asked for, and changing an older one
    /// would undo whatever came after it.
    Fetch(FetchError),
    /// The relays have no list of the account's. Writing a first one is
    /// for the account to decide: it replaces any list kept elsewhere.
    NoList,
    /// What the list keeps to itself could not be read: it was not
    /// decrypted, or is not what such a list holds. A list written
    /// without it would lose it.
    Unreadable(SignError),
    /// The changed list did not go out.
    Publish(PublishError),
}

/// The newest of `events`, which are the versions of something only the
/// last of which counts: a contact list, a bookmark list. `None` if there
/// is none.
fn newest(events: impl IntoIterator<Item = Event>) -> Option<Event> {
    events.into_iter().max_by_key(|event| event.created_at)
}

/// Each author's newest profile among `events`.
fn newest_profiles(events: impl IntoIterator<Item = Event>) -> Vec<(PublicKey, Profile)> {
    let mut newest: HashMap<PublicKey, Event> = HashMap::new();
    for event in events {
        match newest.get(&event.pubkey) {
            Some(known) if known.created_at >= event.created_at => {}
            _ => {
                newest.insert(event.pubkey, event);
            }
        }
    }
    newest.into_iter().map(|(author, event)| (author, Profile::of(&event))).collect()
}

/// The Nostr client: a relay pool over a local event store. Cheap to clone;
/// clones share the pool and the store.
#[derive(Clone)]
pub struct NostrService {
    /// The pool of the account's own relays, over the event store.
    client: Client,
    /// The pool of other people's relays, over the same store.
    others: Client,
    /// The relay this runs itself, over the same store, for what is the
    /// account's alone.
    private: PrivateRelay,
    /// How far other people's relays are reached for.
    reach: Reach,
    /// What is remembered of reaching for them.
    reached: Arc<Mutex<Reached>>,
    /// Held while relays are being connected to in the pool of other
    /// people's: two questions that reach for the same relay at once
    /// would each take the other's connecting for a relay that didn't.
    reaching: Arc<tokio::sync::Mutex<()>>,
    /// The account's own relays, and which are in use.
    own: Arc<Mutex<Own>>,
    /// Held while the account's relays are changed, so that one
    /// account's are out before another's are in.
    joining: Arc<tokio::sync::Mutex<()>>,
    /// When the relays were first told to connect.
    opened_at: Instant,
    /// Which relays each note was seen on, since then.
    sightings: Arc<Mutex<Sightings>>,
    /// Which stretches of each list the store has all of, and the file
    /// that is kept in.
    coverage: Arc<Mutex<Coverage>>,
    coverage_path: PathBuf,
    /// Held while that file is written, so that what is written last is
    /// what was kept last.
    covering: Arc<tokio::sync::Mutex<()>>,
    /// Who the account's provider of trust scores had no card for, the
    /// last time it was asked, and the file that is kept in (see
    /// [`trust::Unranked`]).
    unranked: Arc<tokio::sync::Mutex<Unranked>>,
    unranked_path: PathBuf,
    /// How far in each video was when it was left, and the file that is
    /// kept in (see [`Watched`]).
    watched: Arc<Mutex<Watched>>,
    watched_path: PathBuf,
    /// Held while that file is written, so that what is written last is
    /// what was kept last.
    watching: Arc<tokio::sync::Mutex<()>>,
}

impl fmt::Debug for NostrService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NostrService").finish_non_exhaustive()
    }
}

impl NostrService {
    /// Open the event store at `store_path` and start connecting to `relays`.
    /// Returns once the store is open; relays connect in the background.
    pub async fn open(store_path: PathBuf, relays: Vec<String>) -> Result<Self, String> {
        Self::open_reaching(store_path, relays, Reach::default()).await
    }

    /// As [`Self::open`], reaching for other people's relays as far as
    /// `reach` says.
    pub async fn open_reaching(store_path: PathBuf, relays: Vec<String>, reach: Reach) -> Result<Self, String> {
        tokio::fs::create_dir_all(&store_path).await.map_err(|e| format!("{}: {e}", store_path.display()))?;
        let store = NostrLmdb::open(&store_path).await.map_err(|e| e.to_string())?;
        let client = Client::builder().database(store).build();
        // Other people's relays are let go of when nothing is asked of
        // them, and woken when something is.
        let others = Client::builder()
            .database(client.database().clone())
            .sleep_when_idle(SleepWhenIdle::Enabled { timeout: REACH_SLEEP })
            .build();

        let mut config = Vec::new();
        for url in &relays {
            match RelayUrl::parse(url) {
                Ok(relay) => match client.add_relay(&relay).await {
                    Ok(_) => config.push(relay),
                    Err(e) => tracing::warn!("relay {url} was not added: {e}"),
                },
                Err(e) => tracing::warn!("relay {url} was not added: {e}"),
            }
        }
        client.connect().await;
        tracing::info!("event store open at {}; connecting to {} relay(s)", store_path.display(), relays.len());

        // The relay of this machine, for what goes to no other.
        let private = PrivateRelay::over(client.database().clone());

        let coverage_path = Coverage::path_in(&store_path);
        let coverage = Coverage::load(&coverage_path, &listed_kinds()).await;
        let unranked_path = Unranked::path_in(&store_path);
        let unranked = Unranked::load(&unranked_path, Timestamp::now().as_secs()).await;
        let watched_path = Watched::path_in(&store_path);
        let watched = Watched::load(&watched_path).await;

        Ok(Self {
            client,
            others,
            private,
            reach,
            reached: Arc::default(),
            reaching: Arc::default(),
            own: Arc::new(Mutex::new(Own { config, ..Own::default() })),
            joining: Arc::default(),
            opened_at: Instant::now(),
            sightings: Arc::default(),
            coverage: Arc::new(Mutex::new(coverage)),
            coverage_path,
            covering: Arc::default(),
            unranked: Arc::new(tokio::sync::Mutex::new(unranked)),
            unranked_path,
            watched: Arc::new(Mutex::new(watched)),
            watched_path,
            watching: Arc::default(),
        })
    }

    /// Which stretches of each list the store has all of.
    fn coverage(&self) -> MutexGuard<'_, Coverage> {
        self.coverage.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change what is kept of which stretches the store has all of, and
    /// write it down. Not being able to costs asking the relays again.
    async fn cover(&self, change: impl FnOnce(&mut Coverage)) {
        let _covering = self.covering.lock().await;
        let kept = {
            let mut coverage = self.coverage();
            let before = coverage.clone();
            change(&mut coverage);
            (*coverage != before).then(|| coverage.clone())
        };
        if let Some(kept) = kept
            && let Err(e) = kept.save(&self.coverage_path).await
        {
            tracing::warn!("{} could not be written: {e}", self.coverage_path.display());
        }
    }

    /// How far in each video was when it was left.
    fn watched(&self) -> MutexGuard<'_, Watched> {
        self.watched.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How far in the video or the sound at `url` was when it was last
    /// left, in seconds, if it was left some way in (see
    /// [`crate::nostr::watched`]).
    pub fn left_at(&self, url: &str) -> Option<f64> {
        self.watched().left_at(url)
    }

    /// Each of `left` is the address of a video and how far in it was
    /// left at `now`, or nothing if it is left nowhere any more: keep
    /// that, from this moment on. Returns whether anything is other than
    /// it was, which is when it is to be written down (see
    /// [`Self::write_watched`]).
    pub fn note_left(&self, left: &[(String, Option<f64>)], now: u64) -> bool {
        let mut watched = self.watched();
        let before = watched.clone();
        for (url, at) in left {
            watched.note(url, *at, now);
        }
        *watched != before
    }

    /// Write down where videos were left, as that is kept now. Not being
    /// able to costs a video starting over the next time.
    pub async fn write_watched(&self) {
        let _watching = self.watching.lock().await;
        let kept = self.watched().clone();
        if let Err(e) = kept.save(&self.watched_path).await {
            tracing::warn!("{} could not be written: {e}", self.watched_path.display());
        }
    }

    /// How far back from the moment `at` the store has all that `authors`
    /// posted that the relays had when they were asked: a list of theirs
    /// can be read from the store that far, without asking again (see
    /// [`crate::nostr::coverage`]). `None` if it has not all there is at
    /// `at`.
    pub fn covered_back_from(&self, authors: &[PublicKey], at: u64) -> Option<u64> {
        self.coverage().back_from(authors, at)
    }

    /// The relays a request can be sent to now: those that are connected.
    ///
    /// A request is only sent to these. Sent to the whole pool, it would
    /// wait its full timeout on every relay that is down, and one dead relay
    /// would make every page slow.
    ///
    /// With none connected, waits up to [`CONNECT_WAIT`] for the first. Just
    /// after startup it also gives relays that are still connecting until
    /// [`CONNECT_GRACE`] to join.
    async fn reachable_relays(&self) -> Vec<RelayUrl> {
        let deadline = Instant::now() + CONNECT_WAIT;
        loop {
            let mut reachable = Vec::new();
            let mut connecting = false;
            let in_use = self.in_use();
            for (url, relay) in self.client.relays().await.into_iter().filter(|(url, _)| in_use.contains(url)) {
                match relay.status() {
                    // A sleeping relay was connected, idled, and wakes when asked.
                    RelayStatus::Connected | RelayStatus::Sleeping => reachable.push(url),
                    RelayStatus::Initialized | RelayStatus::Pending | RelayStatus::Connecting => connecting = true,
                    RelayStatus::Disconnected | RelayStatus::Terminated | RelayStatus::Banned | RelayStatus::Shutdown => {}
                }
            }
            let settled = !connecting || self.opened_at.elapsed() >= CONNECT_GRACE;
            if (!reachable.is_empty() && settled) || Instant::now() >= deadline {
                return reachable;
            }
            tokio::time::sleep(CONNECT_POLL).await;
        }
    }

    /// Which relays each note was seen on. What is kept there is whole
    /// after every change to it, so it is as good after a panic as before.
    fn sightings(&self) -> MutexGuard<'_, Sightings> {
        self.sightings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The relays each of `notes` was seen on, for those that were seen on
    /// any.
    pub fn seen_on(&self, notes: &[EventId]) -> HashMap<EventId, Vec<RelayUrl>> {
        let sightings = self.sightings();
        notes.iter().map(|note| (*note, sightings.of(note))).filter(|(_, relays)| !relays.is_empty()).collect()
    }

    /// The pool `pool` names.
    fn pool(&self, pool: Pool) -> &Client {
        match pool {
            Pool::Home => &self.client,
            Pool::Others => &self.others,
        }
    }

    /// What `relay`, of the pool `pool`, sends for `filters`, until it says
    /// that is all or `timeout` has passed. An event it sends that can't be
    /// taken (a bad signature, say) is left out, and the rest still counts.
    ///
    /// A relay that says no to the question (it wants to know who asks, it
    /// keeps no such events) and sends nothing is an error. One that ran
    /// out of time is not, and what it sent counts; that it did is said
    /// with what it sent.
    async fn ask(&self, pool: Pool, relay: &RelayUrl, filters: Vec<Filter>, timeout: Duration) -> Result<Asked, Unanswered> {
        let started = Instant::now();
        let failed = |e: &dyn fmt::Display| Unanswered::Failed(e.to_string());
        let connection = self.pool(pool).relay(relay).await.map_err(|e| failed(&e))?.ok_or_else(|| failed(&"not in the pool"))?;
        let mut sent = connection.stream_events(filters).timeout(timeout).await.map_err(|e| failed(&e))?;
        let mut events = Vec::new();
        let mut refusal = None;
        while let Some(event) = sent.next().await {
            match event {
                Ok(event) => events.push(event),
                Err(e) => refusal = Some(e.to_string()),
            }
        }
        match refusal {
            Some(refusal) if events.is_empty() => Err(Unanswered::Refused(refusal)),
            refusal => {
                if let Some(refusal) = refusal {
                    tracing::warn!("{relay} sent an event that was not taken: {refusal}");
                }
                Ok(Asked { events, in_time: started.elapsed() + TIMEOUT_SLACK < timeout })
            }
        }
    }

    /// Leave `relay` alone for a while: it said no, or did not answer in
    /// time, and everything asked of it meanwhile would wait as long.
    fn leave_alone(&self, relay: &RelayUrl, why: &str) {
        tracing::debug!("{relay} is left alone for a while: {why}");
        self.reached().failed.insert(relay.clone(), Instant::now());
    }

    /// The relays that are being left alone, and those the account has
    /// blocked or that said no for good, which always are.
    fn left_alone(&self) -> HashSet<RelayUrl> {
        let now = Instant::now();
        let mut reached = self.reached();
        reached.failed.retain(|_, at| now.duration_since(*at) < REACH_AVOID);
        reached.failed.keys().chain(&reached.blocked).chain(&reached.refused).cloned().collect()
    }

    /// The account's own relays to ask: those that are connected, less
    /// the ones being left alone, unless that leaves none.
    async fn answering_relays(&self) -> Vec<RelayUrl> {
        let connected = self.reachable_relays().await;
        let left_alone = self.left_alone();
        let answering: Vec<RelayUrl> = connected.iter().filter(|relay| !left_alone.contains(relay)).cloned().collect();
        if answering.is_empty() { connected } else { answering }
    }

    /// Ask the connected relays for the events any of `filters` matches,
    /// newest first, and note which relay sent which note.
    async fn fetch(&self, filters: Vec<Filter>) -> Result<impl Iterator<Item = Event>, FetchError> {
        self.fetch_within(filters, FETCH_TIMEOUT).await
    }

    /// As [`Self::fetch`], giving the relays `timeout` to answer. A relay
    /// that fails is left out; if every one does, that is the error.
    async fn fetch_within(&self, filters: Vec<Filter>, timeout: Duration) -> Result<impl Iterator<Item = Event>, FetchError> {
        Ok(self.fetch_from_each(filters, timeout).await?.0.into_iter())
    }

    /// As [`Self::fetch_within`], and whether every relay of the pool
    /// answered: whether what didn't come is nowhere, as far as this
    /// client can know.
    async fn fetch_from_each(&self, filters: Vec<Filter>, timeout: Duration) -> Result<(Vec<Event>, bool), FetchError> {
        let relays = self.answering_relays().await;
        if relays.is_empty() {
            return Err(FetchError::NoRelayReachable);
        }
        let asks = relays.into_iter().map(|relay| (relay, filters.clone())).collect();
        let (events, answered, failure) = self.gather(Pool::Home, asks, timeout).await;
        if answered == 0 {
            return Err(FetchError::Failed(failure.unwrap_or_default()));
        }
        let everywhere = answered == self.in_use().len();
        Ok((events, everywhere))
    }

    /// What the relays of `asks`, which are of the pool `pool`, send for
    /// the filters each is asked with, each event once and the newest
    /// first; how many of them answered; and what one that didn't said.
    /// Which relay sent which note is noted, and a relay that could not
    /// be asked, or ran out of time, is left alone for a while.
    ///
    /// One of other people's relays that said no is not asked again for
    /// as long as this runs, by this or by any other question (see
    /// [`says_no_for_good`]): it is said so once, and left out here from
    /// then on.
    async fn gather(
        &self,
        pool: Pool,
        mut asks: Vec<(RelayUrl, Vec<Filter>)>,
        timeout: Duration,
    ) -> (Vec<Event>, usize, Option<String>) {
        if pool == Pool::Others {
            let reached = self.reached();
            asks.retain(|(relay, _)| !reached.refused.contains(relay));
        }
        let answers = join_all(asks.iter().map(|(relay, filters)| self.ask(pool, relay, filters.clone(), timeout))).await;

        let mut events: HashMap<EventId, Event> = HashMap::new();
        let mut failure = None;
        let mut answered = 0;
        let (mut slow, mut refused, mut for_good) = (Vec::new(), Vec::new(), Vec::new());
        {
            let mut sightings = self.sightings();
            for ((relay, _), answer) in asks.iter().zip(answers) {
                match answer {
                    Ok(asked) => {
                        answered += 1;
                        if !asked.in_time {
                            slow.push(relay);
                        }
                        for event in asked.events {
                            if NOTE_KINDS.contains(&event.kind) {
                                sightings.record(event.id, relay);
                            }
                            events.entry(event.id).or_insert(event);
                        }
                    }
                    Err(Unanswered::Refused(why)) if pool == Pool::Others && says_no_for_good(&why) => {
                        for_good.push(relay);
                        tracing::warn!("{relay} said no, and is not asked again until Avestruz starts again: {why}");
                        failure = Some(why);
                    }
                    Err(e) => {
                        let why = e.to_string();
                        tracing::warn!("{relay} could not be asked: {why}");
                        refused.push((relay, why.clone()));
                        failure = Some(why);
                    }
                }
            }
        }
        for relay in slow {
            self.leave_alone(relay, "it did not answer in time");
        }
        // One of the account's own that says no to one question may have
        // an answer to the next, and said no at once: it is asked again.
        if pool == Pool::Others {
            for (relay, why) in refused {
                self.leave_alone(relay, &why);
            }
            self.reached().refused.extend(for_good.into_iter().cloned());
        }
        let mut events: Vec<Event> = events.into_values().collect();
        events.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| a.id.cmp(&b.id)));
        (events, answered, failure)
    }

    // =========================================================================
    // Other people's relays
    // =========================================================================

    /// What is remembered of reaching for other people's relays. Whole
    /// after every change to it, as [`Self::sightings`] is.
    fn reached(&self) -> MutexGuard<'_, Reached> {
        self.reached.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The relays `people` list for `listed`, for those of them who have a
    /// relay list with any that may be connected to.
    ///
    /// The account's own relays are asked for the lists of those not asked
    /// about lately, and what they send is the store's, which is what is
    /// read: a list seen once is known without a relay, and the newest
    /// seen is the one that counts. With `patient`, their answer is
    /// waited for; without, only when the store knows nobody's list, and
    /// otherwise it serves the next time: a list of notes is not kept
    /// waiting for lists that seldom change.
    async fn relays_of(&self, people: &[PublicKey], listed: Listed, patient: bool) -> HashMap<PublicKey, Vec<RelayUrl>> {
        let now = Instant::now();
        let stale: Vec<PublicKey> = {
            let mut reached = self.reached();
            let stale: Vec<PublicKey> = people
                .iter()
                .filter(|person| reached.lists_asked.get(person).is_none_or(|at| now.duration_since(*at) >= RELAY_LISTS_FRESH))
                .copied()
                .collect();
            // Marked before they are asked for, so that they are asked for once.
            reached.lists_asked.extend(stale.iter().map(|person| (*person, now)));
            stale
        };
        let mut lists = self.stored_relay_lists(people).await;
        if !stale.is_empty() {
            if patient || lists.is_empty() {
                self.ask_for_relay_lists(stale).await;
                lists = self.stored_relay_lists(people).await;
            } else {
                // What the store has serves now, and what the relays have
                // since serves the next time.
                let service = self.clone();
                tokio::spawn(async move { service.ask_for_relay_lists(stale).await });
            }
        }
        lists
            .into_iter()
            .map(|list| {
                let mut relays = outbox::relays(&list, listed);
                relays.retain(|relay| (self.reach.accepts)(relay));
                (list.pubkey, relays)
            })
            .filter(|(_, relays)| !relays.is_empty())
            .collect()
    }

    /// The filters that ask for the relay lists of `people`.
    fn relay_lists_of(people: &[PublicKey]) -> Vec<Filter> {
        people
            .chunks(AUTHORS_PER_FILTER)
            .map(|chunk| Filter::new().kind(Kind::RelayList).authors(chunk.iter().copied()))
            .collect()
    }

    /// Ask the account's own relays for the relay lists of `people`, for
    /// the store's sake: it is what is read. If they can't be asked,
    /// `people` count as not asked about.
    async fn ask_for_relay_lists(&self, people: Vec<PublicKey>) {
        let filters = Self::relay_lists_of(&people);
        let (own, _looked_up) = join(self.fetch_within(filters.clone(), REACH_TIMEOUT), self.ask_lookup(filters)).await;
        if let Err(e) = own {
            tracing::warn!("{} relay list(s) could not be asked for: {e:?}", people.len());
            let mut reached = self.reached();
            for person in &people {
                reached.lists_asked.remove(person);
            }
        }
    }

    /// The newest relay list of each of `people` that the store has one of.
    async fn stored_relay_lists(&self, people: &[PublicKey]) -> Vec<Event> {
        let mut newest: HashMap<PublicKey, Event> = HashMap::new();
        for list in self.events(Source::Store, Self::relay_lists_of(people)).await.unwrap_or_default() {
            match newest.get(&list.pubkey) {
                Some(known) if known.created_at >= list.created_at => {}
                _ => {
                    newest.insert(list.pubkey, list);
                }
            }
        }
        newest.into_values().collect()
    }

    /// The relays to ask about, or send to, the people of `listed`, beside
    /// the account's own, and who is on each: so many for each person, as
    /// many in all as may be reached for, none that failed lately, and
    /// only those that are connected now. See [`outbox::plan`].
    async fn reach_for(&self, listed: &HashMap<PublicKey, Vec<RelayUrl>>) -> Vec<(RelayUrl, Vec<PublicKey>)> {
        if listed.is_empty() || self.reach.cap == 0 {
            return Vec::new();
        }
        let home: HashSet<RelayUrl> = self.in_use().into_iter().collect();
        let planned = outbox::plan(listed, &home, &self.left_alone(), RELAYS_PER_PERSON, self.reach.cap);
        if planned.is_empty() {
            return Vec::new();
        }
        let wanted = planned.len();
        let reached = self.connected(planned).await;
        let said = |(relay, people): &(RelayUrl, Vec<PublicKey>)| {
            format!("{} for {}", relay.as_str_without_trailing_slash(), people.len())
        };
        tracing::debug!(
            "{} people with a relay list: {} of {wanted} of their relays reached ({})",
            listed.len(),
            reached.len(),
            reached.iter().map(said).collect::<Vec<_>>().join(", ")
        );
        reached
    }

    /// Those of `planned`, each a relay and what it is wanted for, whose
    /// relay is in the pool of other people's relays and connected, once
    /// all have been given the time to connect. The pool is then no bigger
    /// than it may be, but for the relays in use.
    ///
    /// The only way into [`Self::connect_to`], which is not to be in
    /// twice at once for the same relay.
    async fn connected<T>(&self, planned: Vec<(RelayUrl, T)>) -> Vec<(RelayUrl, T)> {
        self.connected_within(planned, REACH_CONNECT_WAIT).await
    }

    /// As [`Self::connected`], each given `wait` to connect.
    async fn connected_within<T>(&self, planned: Vec<(RelayUrl, T)>, wait: Duration) -> Vec<(RelayUrl, T)> {
        // One question's relays at a time: the next finds those it shares
        // with this one connected already.
        let _reaching = self.reaching.lock().await;
        let connected = join_all(planned.iter().map(|(relay, _)| self.connect_to(relay, wait))).await;
        self.let_go_of_unused().await;
        planned.into_iter().zip(connected).filter(|(_, connected)| *connected).map(|(planned, _)| planned).collect()
    }

    /// What the relays `said` to have something send of it: each relay is
    /// asked, with the filters `asking` makes of them, for what it is
    /// said to have. A relay that may not be
    /// connected to, or is being left alone, is not asked, and neither is
    /// one of the account's own, which were asked; if there are more than
    /// may be reached for, the ones said to have the most are. Nothing,
    /// and never an error, when none is reached: this is on top of what
    /// was had.
    async fn ask_where_said<T: Clone>(&self, said: &[(T, RelayUrl)], asking: impl Fn(&[T]) -> Vec<Filter>) -> Vec<Event> {
        if said.is_empty() || self.reach.cap == 0 {
            return Vec::new();
        }
        let home: HashSet<RelayUrl> = self.in_use().into_iter().collect();
        let left_alone = self.left_alone();
        // Ordered, so that the same relays are asked every time.
        let mut having: BTreeMap<&RelayUrl, Vec<T>> = BTreeMap::new();
        for (note, relay) in said {
            if (self.reach.accepts)(relay) && !home.contains(relay) && !left_alone.contains(relay) {
                having.entry(relay).or_default().push(note.clone());
            }
        }
        let mut having: Vec<(RelayUrl, Vec<T>)> = having.into_iter().map(|(relay, notes)| (relay.clone(), notes)).collect();
        having.sort_by_key(|(_, notes)| std::cmp::Reverse(notes.len()));
        having.truncate(self.reach.cap);
        let asks: Vec<(RelayUrl, Vec<Filter>)> =
            self.connected(having).await.into_iter().map(|(relay, notes)| (relay, asking(&notes))).collect();
        if asks.is_empty() {
            return Vec::new();
        }
        let asked = asks.len();
        let (events, answered, _) = self.gather(Pool::Others, asks, REACH_TIMEOUT).await;
        tracing::debug!("{} note(s) from {answered} of {asked} relay(s) said to have them", events.len());
        events
    }

    /// Have `relay` in the pool of other people's relays, connected,
    /// given `wait` to connect if it is not. Returns whether it is. One
    /// that doesn't connect is taken out again, and left alone for a while.
    async fn connect_to(&self, relay: &RelayUrl, wait: Duration) -> bool {
        if self.reached().blocked.contains(relay) {
            return false;
        }
        let connected = |status: RelayStatus| matches!(status, RelayStatus::Connected | RelayStatus::Sleeping);
        let status = match self.others.relay(relay).await {
            Ok(Some(known)) => known.status(),
            _ => {
                if let Err(e) = self.others.add_relay(relay).await {
                    tracing::warn!("{relay} was not added to the pool: {e}");
                }
                RelayStatus::Initialized
            }
        };
        if !connected(status) {
            let _connecting = self.others.try_connect_relay(relay, wait).await;
        }
        let now_connected = matches!(self.others.relay(relay).await, Ok(Some(known)) if connected(known.status()));
        if now_connected {
            self.reached().used.insert(relay.clone(), Instant::now());
        } else {
            self.leave_alone(relay, "it did not connect");
            self.reached().used.remove(relay);
            if let Err(e) = self.others.remove_relay(relay).force().await {
                tracing::debug!("{relay} could not be taken out of the pool: {e}");
            }
        }
        now_connected
    }

    /// Take out of the pool of other people's relays those that have not
    /// been used for a while, and, if there are more than may be reached
    /// for, the ones used longest ago; but none used just now, which may
    /// be in the middle of answering.
    async fn let_go_of_unused(&self) {
        let pooled: Vec<RelayUrl> = self.others.relays().await.into_keys().collect();
        let now = Instant::now();
        let let_go: Vec<RelayUrl> = {
            let mut reached = self.reached();
            let unused = |relay: &RelayUrl| reached.used.get(relay).map_or(Duration::MAX, |at| now.duration_since(*at));
            let pooled = pooled.into_iter().map(|relay| (unused(&relay), relay)).collect();
            let let_go = outbox::to_let_go(pooled, self.reach.cap, REACH_KEEP, REACH_BUSY);
            for relay in &let_go {
                reached.used.remove(relay);
            }
            let_go
        };
        for relay in let_go {
            tracing::debug!("{relay} is let go of");
            if let Err(e) = self.others.remove_relay(&relay).force().await {
                tracing::debug!("{relay} could not be taken out of the pool: {e}");
            }
        }
    }

    /// What the relays that `people` list for `listed` send about them,
    /// beside what the account's own relays have: each relay reached for
    /// is asked with the filters `asking` makes for the people who list it.
    /// Nothing, when nobody lists a relay that is reached; never an error,
    /// since what is asked for here is on top of what was had. See
    /// [`Self::relays_of`] for `patient`.
    async fn ask_their_relays(
        &self,
        people: &[PublicKey],
        listed: Listed,
        patient: bool,
        asking: impl Fn(&[PublicKey]) -> Vec<Filter>,
    ) -> Vec<Event> {
        if people.is_empty() {
            return Vec::new();
        }
        let listed = self.relays_of(people, listed, patient).await;
        let asks: Vec<(RelayUrl, Vec<Filter>)> = self
            .reach_for(&listed)
            .await
            .into_iter()
            .map(|(relay, people)| (relay, asking(&people)))
            .filter(|(_, filters)| !filters.is_empty())
            .collect();
        if asks.is_empty() {
            return Vec::new();
        }
        let asked = asks.len();
        let (events, answered, _) = self.gather(Pool::Others, asks, REACH_TIMEOUT).await;
        tracing::debug!("{} event(s) from {answered} of {asked} of other people's relays", events.len());
        events
    }

    /// The account's own relays and which are in use, whole after every
    /// change, as [`Self::sightings`] is.
    fn own(&self) -> MutexGuard<'_, Own> {
        self.own.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The account's own relays that are in use, connected or not: those
    /// its relay list says it writes to, and those the config names
    /// unless they stand down (see [`Own`]).
    fn in_use(&self) -> Vec<RelayUrl> {
        let own = self.own();
        let stays = |relay: &&RelayUrl| !own.stood_down || (self.reach.local)(relay) || own.listed.contains(relay);
        let mut in_use: Vec<RelayUrl> = own.config.iter().filter(stays).cloned().collect();
        for relay in &own.listed {
            if !in_use.contains(relay) {
                in_use.push(relay.clone());
            }
        }
        in_use
    }

    /// Have the relays that the relay list of `account` says it writes
    /// to, so many of them, be its own: where what it wrote is and where
    /// what it writes goes, in place of those the config names once one
    /// of them is connected (see [`Own`]). Those of the account before,
    /// if any, are taken out first; with no account, that is all, and the
    /// config's relays are the ones in use. Returns how many joined the
    /// pool.
    ///
    /// The list the store has is gone by at once, and the newest the
    /// relays have when they have answered.
    pub async fn use_relays_of(&self, account: Option<PublicKey>) -> usize {
        // The relay of this machine takes its account's events, and
        // nobody's when nobody is signed in.
        self.private.set_owner(account);
        let Some(account) = account else {
            return self.join_account_relays(Vec::new()).await;
        };
        // The account's own word: any relay it names, on this machine too.
        let writes = |list: &Event| outbox::relays(list, Listed::Write);
        let stored = self.stored_list(Kind::RelayList, account).await;
        if let Some(stored) = &stored {
            self.join_account_relays(writes(stored)).await;
        }
        let list = match self.newest_list(Kind::RelayList, account).await {
            Ok(list) => list,
            Err(e) => {
                tracing::warn!("the account's relay list could not be asked for: {e:?}");
                stored
            }
        };
        self.join_account_relays(list.as_ref().map(writes).unwrap_or_default()).await
    }

    /// Have `writes`, so many of them, be the relays the account's relay
    /// list names as its own: those that were put in the pool for it and
    /// are not among them are taken out, those that are stay as they are,
    /// connected, and the new ones get a moment to connect. Whether the
    /// config's relays stand down is settled by whether any of `writes`
    /// is connected then. Returns how many are in the pool for the
    /// account's list.
    async fn join_account_relays(&self, writes: Vec<RelayUrl>) -> usize {
        let wanted: Vec<RelayUrl> = writes.into_iter().filter(|relay| !relay.is_onion()).take(ACCOUNT_RELAYS_MAX).collect();
        let _joining = self.joining.lock().await;
        let before = self.own().added.clone();
        for relay in before.iter().filter(|relay| !wanted.contains(relay)) {
            if let Err(e) = self.client.remove_relay(relay).force().await {
                tracing::warn!("{relay} could not be taken out of the pool: {e}");
            }
        }
        let (mut added, mut new) = (Vec::new(), Vec::new());
        for relay in &wanted {
            if before.contains(relay) {
                added.push(relay.clone());
                continue;
            }
            match self.client.add_relay(relay).await {
                // Not one the config names: it is here for the account.
                Ok(true) => new.push(relay.clone()),
                // One the config names, which may have been hung up on.
                Ok(false) => {
                    if let Err(e) = self.client.connect_relay(relay).await {
                        tracing::warn!("{relay} could not be told to connect: {e}");
                    }
                }
                Err(e) => tracing::warn!("{relay} was not added to the pool: {e}"),
            }
        }
        let connecting = new.iter().map(|relay| self.client.try_connect_relay(relay, REACH_CONNECT_WAIT));
        join_all(connecting).await;
        added.extend(new);

        let pool = self.client.relays().await;
        let connected = |relay: &RelayUrl| {
            pool.get(relay).is_some_and(|known| matches!(known.status(), RelayStatus::Connected | RelayStatus::Sleeping))
        };
        let stood_down = wanted.iter().any(connected);
        let joined = added.len();
        {
            let mut own = self.own();
            (own.listed, own.added, own.stood_down) = (wanted, added, stood_down);
        }
        tracing::info!("{joined} relay(s) of the account's relay list joined its own; the config's stand down: {stood_down}");
        self.settle_config_relays().await;
        joined
    }

    /// Have the config's relays that are in use connected, and hang up on
    /// those that stand down: after a while, so that what was asked of
    /// them before they did is answered.
    async fn settle_config_relays(&self) {
        let in_use = self.in_use();
        let config = self.own().config.clone();
        for relay in config.iter().filter(|relay| in_use.contains(relay)) {
            if let Err(e) = self.client.connect_relay(relay).await {
                tracing::warn!("{relay} could not be told to connect: {e}");
            }
        }
        if config.iter().all(|relay| in_use.contains(relay)) {
            return;
        }
        let service = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(FETCH_TIMEOUT).await;
            // As things stand by now: an account may have left meanwhile.
            let in_use = service.in_use();
            for relay in config.iter().filter(|relay| !in_use.contains(relay)) {
                tracing::debug!("{relay}, which the config names, stands down");
                if let Err(e) = service.client.disconnect_relay(relay).await {
                    tracing::debug!("{relay} could not be hung up on: {e}");
                }
            }
        });
    }

    // =========================================================================
    // Events
    // =========================================================================

    /// The event `id`, if the store has it.
    pub async fn stored_event(&self, id: EventId) -> Option<Event> {
        self.events(Source::Store, vec![Filter::new().id(id)]).await.ok()?.into_iter().next()
    }

    /// The event `id`, which is a note on show: the store's, or, since
    /// the store lets go of what is old while it may still be showing (see
    /// [`sweep`]), the one the relays send again: the account's own, and
    /// then the ones `author` writes to. `None` if none of them has it.
    pub async fn event(&self, id: EventId, author: PublicKey) -> Option<Event> {
        if let Some(stored) = self.stored_event(id).await {
            return Some(stored);
        }
        let is_it = |event: &Event| event.id == id;
        if let Ok(mut fetched) = self.fetch_within(filters_by_id(&[id]), QUOTES_WAIT).await
            && let Some(event) = fetched.find(is_it)
        {
            return Some(event);
        }
        let whereabouts = Whereabouts { author: Some(author), relay: None };
        self.events_elsewhere(&[(id, &whereabouts)], QUOTES_WAIT).await.into_iter().find(is_it)
    }

    /// Have the store let go of what was written at `before` or earlier
    /// and can be asked of the relays again (see [`sweep`]): not what
    /// `account` wrote or `bookmarked`. Returns how many events went.
    pub async fn sweep(&self, account: PublicKey, bookmarked: &HashSet<EventId>, before: Timestamp) -> Result<usize, String> {
        // Before anything goes: nothing may be said to be all there that
        // is on its way out.
        self.cover(|coverage| coverage.forget(before.as_secs())).await;
        // Where videos were left is kept as long as notes are.
        let forgotten = {
            let mut watched = self.watched();
            let before_that = watched.clone();
            watched.forget(before.as_secs());
            *watched != before_that
        };
        if forgotten {
            self.write_watched().await;
        }
        sweep::sweep(self.client.database().as_ref(), account, bookmarked, before).await
    }

    /// A connected relay that has the event `id`: where someone else can be
    /// told to look for it. The first to send it; `None` if none does
    /// before long.
    pub async fn relay_holding(&self, id: EventId) -> Option<RelayUrl> {
        let filter = Filter::new().id(id).limit(1);
        let targets: HashMap<RelayUrl, Vec<Filter>> =
            self.answering_relays().await.into_iter().map(|url| (url, vec![filter.clone()])).collect();
        if targets.is_empty() {
            return None;
        }
        let mut answers = self.client.stream_events(targets).timeout(HOLDER_WAIT).await.ok()?;
        while let Some((relay, event)) = answers.next().await {
            if event.is_ok_and(|event| event.id == id) {
                return Some(relay);
            }
        }
        None
    }

    /// Have `signer` sign the event `unsigned` describes as `author`, and
    /// send it to the connected relays.
    pub async fn sign_and_publish(
        &self,
        signer: &Signer,
        author: PublicKey,
        unsigned: EventBuilder,
    ) -> Result<Event, PublishError> {
        let event = signer.sign(author, unsigned).await.map_err(PublishError::Sign)?;
        let accepted = self.publish(&event).await?;
        tracing::info!("published {} (kind {}) to {accepted} relay(s)", event.id, event.kind.as_u16());
        Ok(event)
    }

    /// How `notes` stand, as far as `source` knows: what was made of them,
    /// with the likes and reposts of `account` told apart, and which relays
    /// they were seen on.
    ///
    /// The count is always of what the store holds. Asking the relays
    /// brings what they have into the store first, so an answer from them
    /// is never less than the store's own.
    ///
    /// The relays are asked for the notes themselves as well: each that
    /// sends one has it, and is one of those it was [seen on](Standing).
    pub async fn standing(
        &self,
        source: Source,
        notes: Vec<EventId>,
        account: Option<PublicKey>,
    ) -> Result<Standing, FetchError> {
        let mut events = Vec::new();
        for chunk in notes.chunks(ENGAGEMENT_NOTES_PER_REQUEST) {
            if source == Source::Relays {
                let mut filters = engagement_filters(chunk, account, ENGAGEMENT_LIMIT);
                filters.push(Filter::new().ids(chunk.iter().copied()));
                // Fetched for the store's sake: it is what is counted.
                let _into_the_store = self.fetch(filters).await?;
            }
            events.extend(self.events(Source::Store, engagement_filters(chunk, account, ENGAGEMENT_STORE_LIMIT)).await?);
        }
        let seen_on = self.seen_on(&notes);
        Ok(Standing { engagement: engagement::tally(events, &notes.into_iter().collect(), account), seen_on })
    }

    /// Who left `what` on `note`, as far as the store holds: the same
    /// events its count is of (see [`Self::standing`]), so that who is
    /// listed is who was counted.
    pub async fn who_did(&self, note: EventId, what: Left) -> Result<Vec<Doer>, FetchError> {
        let filter = Filter::new().kinds(what.kinds().iter().copied()).event(note).limit(ENGAGEMENT_STORE_LIMIT);
        let events = self.events(Source::Store, vec![filter]).await?;
        Ok(engagement::who_did(events, note, what))
    }

    /// What the client at `address` says of itself (NIP-89), as far as
    /// the store has it: the newest it has seen, read as a profile is.
    pub async fn stored_handler(&self, address: &HandlerAddress) -> Option<Profile> {
        let stored = self.events(Source::Store, vec![address.filter()]).await.ok()?;
        newest_handler(stored)
    }

    /// What the client at `address` says of itself, after asking for it:
    /// the account's own relays, the relays whoever signed it writes to,
    /// and the relay the address is said to be on, all at once and with
    /// [`HANDLER_WAIT`] between them. The newest of what they sent and
    /// what the store had; `None` if nobody has it.
    pub async fn fetch_handler(&self, address: &HandlerAddress) -> Option<Profile> {
        let asking = address.filter();
        let own = async { self.fetch_within(vec![asking.clone()], QUOTES_WAIT).await.map(Iterator::collect).unwrap_or_default() };
        let theirs = self.ask_their_relays(std::slice::from_ref(&address.author), Listed::Write, true, |_| vec![asking.clone()]);
        let said = self.ask_where_named(address.relay.as_ref(), vec![asking.clone()]);
        let sent: Vec<Event> = match tokio::time::timeout(HANDLER_WAIT, join(own, join(theirs, said))).await {
            Ok((own, (theirs, said))) => [own, theirs, said].concat(),
            Err(_) => {
                tracing::debug!("the relays a client's handler may be on took too long to ask");
                Vec::new()
            }
        };
        // A relay sends what it is asked for or it doesn't: only what is
        // at the address counts. The store's too: what was sent is in it.
        let stored = self.events(Source::Store, vec![asking.clone()]).await.unwrap_or_default();
        newest_handler(sent.into_iter().chain(stored).filter(|event| address.is_of(event)).collect())
    }

    /// The apps `person` recommends (NIP-89), each as it says what it is,
    /// as far as the store has them: what a profile lists at once, of
    /// somebody whose profile was opened before.
    pub async fn stored_recommended_apps(&self, person: PublicKey) -> Vec<App> {
        self.recommended_apps(person, Source::Store).await
    }

    /// The apps `person` recommends, after asking for them: the
    /// account's own relays and those `person` writes to are asked for
    /// what they recommend, with [`HANDLER_WAIT`] between them, and then
    /// each app is asked for where it may be (see
    /// [`Self::addressed_at`]), afresh, since an app says something else
    /// of itself with every release. What the store had counts too.
    pub async fn fetch_recommended_apps(&self, person: PublicKey) -> Vec<App> {
        self.recommended_apps(person, Source::Relays).await
    }

    /// The apps `person` recommends, in the order they recommend them
    /// in, as far as `source` has what they recommend and the apps
    /// themselves. One that is nowhere is left out.
    async fn recommended_apps(&self, person: PublicKey, source: Source) -> Vec<App> {
        let asking = Filter::new().kind(RECOMMENDATION_KIND).author(person).limit(RECOMMENDATIONS_LIMIT);
        let mut said = self.events(Source::Store, vec![asking.clone()]).await.unwrap_or_default();
        if source == Source::Relays {
            let own =
                async { self.fetch_within(vec![asking.clone()], QUOTES_WAIT).await.map(Iterator::collect).unwrap_or_default() };
            let theirs = self.ask_their_relays(std::slice::from_ref(&person), Listed::Write, true, |_| vec![asking.clone()]);
            match tokio::time::timeout(HANDLER_WAIT, join(own, theirs)).await {
                Ok((own, theirs)) => said.extend([own, theirs].concat()),
                Err(_) => tracing::debug!("the relays somebody's recommendations may be on took too long to ask"),
            }
        }
        // A relay sends what it is asked for or it doesn't: only what
        // they recommend counts.
        said.retain(|event| event.kind == RECOMMENDATION_KIND && event.pubkey == person);
        let addresses = app::recommended(&said);
        let wanted: Vec<Addressed> = addresses.iter().map(Addressed::from).collect();
        let found: Vec<App> = self.addressed_at(&wanted, source, QUOTES_WAIT, true).await.iter().filter_map(App::of).collect();
        addresses.iter().filter_map(|address| found.iter().find(|app| app.is_at(address)).cloned()).collect()
    }

    /// What `relay`, which something is said to be on, sends for
    /// `filters`, beside what the account's own relays have. As with
    /// [`Self::ask_where_said`], it is not asked if it may not be
    /// connected to, is being left alone, or is one of the account's own,
    /// which were asked; nothing, and never an error, when it isn't.
    async fn ask_where_named(&self, relay: Option<&RelayUrl>, filters: Vec<Filter>) -> Vec<Event> {
        let Some(relay) = relay.filter(|relay| self.reach.cap > 0 && (self.reach.accepts)(relay)) else {
            return Vec::new();
        };
        if self.in_use().contains(relay) || self.left_alone().contains(relay) {
            return Vec::new();
        }
        let asks = self.connected(vec![(relay.clone(), filters)]).await;
        if asks.is_empty() {
            return Vec::new();
        }
        self.gather(Pool::Others, asks, REACH_TIMEOUT).await.0
    }

    /// Listen on the connected relays for the receipts of `zapped` until
    /// one of them `is_it`: those of the note, if a note was zapped, and
    /// otherwise those of whoever was. Returns whether one was; `false`
    /// when the relays stopped sending first.
    async fn receipts_until(&self, zapped: Zapped, is_it: &impl Fn(&Event) -> bool) -> bool {
        let relays = self.reachable_relays().await;
        let receipts = Filter::new().kind(Kind::ZapReceipt).limit(RECEIPT_LIMIT);
        let filter = match zapped.note {
            Some(note) => receipts.event(note),
            None => receipts.pubkey(zapped.recipient),
        };
        let targets: HashMap<RelayUrl, Vec<Filter>> = relays.into_iter().map(|url| (url, vec![filter.clone()])).collect();
        if targets.is_empty() {
            return false;
        }
        // One request, kept open: what the relays have now, and whatever
        // arrives after.
        let listening = self
            .client
            .stream_events(targets)
            .timeout(RECEIPT_WAIT)
            .policy(ReqExitPolicy::WaitDurationAfterEOSE(RECEIPT_WAIT))
            .await;
        let Ok(mut receipts) = listening else {
            return false;
        };
        while let Some((_, receipt)) = receipts.next().await {
            if receipt.is_ok_and(|receipt| is_it(&receipt)) {
                return true;
            }
        }
        false
    }

    /// Wait for the receipt that says the invoice `bolt11`, which zaps
    /// `zapped`, was paid. Returns whether it came within [`RECEIPT_WAIT`].
    ///
    /// The receipt is kept in the store as everything a relay sends is, so
    /// the count of a note that was zapped has it afterwards.
    pub async fn await_zap_receipt(&self, zapped: Zapped, bolt11: String) -> bool {
        let is_it = |receipt: &Event| {
            receipt
                .tags
                .iter()
                .any(|tag| tag.kind() == "bolt11" && tag.content().is_some_and(|invoice| invoice.eq_ignore_ascii_case(&bolt11)))
        };
        let waiting = async {
            // Relays drop connections; a wait this long outlives some.
            while !self.receipts_until(zapped, &is_it).await {
                tokio::time::sleep(RECEIPT_RETRY).await;
            }
        };
        tokio::time::timeout(RECEIPT_WAIT, waiting).await.is_ok()
    }

    /// Send `event` to the connected relays. It has gone out when at least
    /// one took it, and is then kept in the store as well, as anything a
    /// relay sends is. Returns how many took it.
    ///
    /// An event no relay took is not kept: the store would show as
    /// published what nobody else can see.
    pub async fn publish(&self, event: &Event) -> Result<usize, PublishError> {
        let (own, theirs) = join(self.send_home(event), self.deliver(event)).await;
        let took: Vec<RelayUrl> = match own {
            Ok(own) => own.into_iter().chain(theirs).collect(),
            Err(e) if theirs.is_empty() => return Err(e),
            Err(e) => {
                tracing::warn!("none of the account's own relays took the event: {e:?}");
                theirs
            }
        };
        if let Err(e) = self.client.database().save_event(event).await {
            tracing::warn!("the published event could not be kept in the store: {e}");
        }
        if NOTE_KINDS.contains(&event.kind) {
            // The relays that took it have it.
            let mut sightings = self.sightings();
            for relay in &took {
                sightings.record(event.id, relay);
            }
        }
        Ok(took.len())
    }

    /// Send `event` to the account's own relays that are connected: those
    /// that took it, or why none did.
    async fn send_home(&self, event: &Event) -> Result<Vec<RelayUrl>, PublishError> {
        let relays = self.reachable_relays().await;
        if relays.is_empty() {
            return Err(PublishError::NoRelayReachable);
        }
        let output = self
            .client
            .send_event(event)
            .to(relays)
            .save_into_database(false)
            .ok_timeout(PUBLISH_TIMEOUT)
            .await
            .map_err(|e| PublishError::Failed(e.to_string()))?;
        if output.success.is_empty() {
            let reason = output.failed.into_values().next().unwrap_or_default();
            return Err(PublishError::Refused(reason));
        }
        for (relay, reason) in &output.failed {
            tracing::warn!("{relay} did not take the event: {reason}");
        }
        Ok(output.success.into_keys().collect())
    }

    /// The relays to send what is meant for the people of `listed`,
    /// beside the account's own, which are sent it as it is: every relay
    /// each of them reads, up to [`DELIVERED_PER_PERSON`] for each and no
    /// more in all than may be reached for, and of those the ones that
    /// connect. See [`outbox::plan`].
    ///
    /// Not as a question is asked (see [`Self::reach_for`]), of a relay or
    /// two that will do: where somebody looks for what is said to them is
    /// theirs to say, and all of it is where it goes. Nor is a relay passed
    /// over for having failed lately, or for having said no to a question:
    /// one that lets nobody read may well take what is written to somebody
    /// it knows, and what is written is written once. Only those the
    /// account never connects to are left out.
    async fn reach_to_deliver(&self, listed: &HashMap<PublicKey, Vec<RelayUrl>>) -> Vec<RelayUrl> {
        if listed.is_empty() || self.reach.cap == 0 {
            return Vec::new();
        }
        let home: HashSet<RelayUrl> = self.in_use().into_iter().collect();
        let never = self.reached().blocked.clone();
        let planned = outbox::plan(listed, &home, &never, DELIVERED_PER_PERSON, self.reach.cap);
        self.connected_within(planned, DELIVERY_CONNECT_WAIT).await.into_iter().map(|(relay, _)| relay).collect()
    }

    /// Send `event` to the people it names, if it is of a kind that is
    /// meant for them: to the relays they read, as their relay lists have
    /// them (see [`Self::reach_to_deliver`]).
    /// Returns those that took it. That none did is no error: it is on the
    /// account's own relays, where anyone can find it.
    async fn deliver(&self, event: &Event) -> Vec<RelayUrl> {
        if !DELIVERED_KINDS.contains(&event.kind) {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        let people: Vec<PublicKey> =
            event.tags.public_keys().filter(|person| *person != event.pubkey && seen.insert(*person)).collect();
        if people.is_empty() {
            return Vec::new();
        }
        let listed = self.relays_of(&people, Listed::Read, true).await;
        // How many relays those it names read that are not the account's
        // own: what it is to reach, said beside what it did.
        let home: HashSet<RelayUrl> = self.in_use().into_iter().collect();
        let theirs: HashSet<&RelayUrl> = listed.values().flatten().filter(|relay| !home.contains(*relay)).collect();
        let relays = self.reach_to_deliver(&listed).await;
        let unreached: Vec<&str> =
            theirs.iter().filter(|relay| !relays.contains(*relay)).map(|relay| relay.as_str_without_trailing_slash()).collect();
        let named = format!("{} of the {} people {} names have a relay list", listed.len(), people.len(), event.id);
        if relays.is_empty() {
            if !theirs.is_empty() {
                tracing::warn!("{named}, and none of the relays they read was reached ({})", unreached.join(", "));
            }
            return Vec::new();
        }
        match self.others.send_event(event).to(relays).save_into_database(false).ok_timeout(PUBLISH_TIMEOUT).await {
            Ok(output) => {
                let refused: Vec<String> = output
                    .failed
                    .iter()
                    .map(|(relay, reason)| format!("{}: {reason}", relay.as_str_without_trailing_slash()))
                    .collect();
                tracing::info!(
                    "{named}: {} of the {} relays they read took it; not reached: [{}]; said no: [{}]",
                    output.success.len(),
                    theirs.len(),
                    unreached.join(", "),
                    refused.join("; ")
                );
                output.success.into_keys().collect()
            }
            Err(e) => {
                tracing::warn!("the event could not be sent to the people it names: {e}");
                Vec::new()
            }
        }
    }

    /// The events any of `filters` matches, according to `source`. A store
    /// that can't be read knows of none.
    async fn events(&self, source: Source, filters: Vec<Filter>) -> Result<Vec<Event>, FetchError> {
        match source {
            Source::Relays => Ok(self.fetch(filters).await?.collect()),
            Source::Store => {
                let mut events = Vec::new();
                for filter in filters {
                    match self.client.database().query(filter).await {
                        Ok(found) => events.extend(found),
                        Err(e) => tracing::warn!("the event store could not be read: {e}"),
                    }
                }
                Ok(events)
            }
        }
    }

    /// The notes `wanted`, each as a row shows it, as far as `source` has
    /// them: the store, and for the relays' turn the relays as well, for
    /// the ones the store doesn't have, which get `wait` to send them: the
    /// account's own, and then, for a note `wanted` knows more of, the
    /// relays its author writes to and the relay it is said to be on. One
    /// that isn't found is left out, and so is one that is no note a row
    /// shows.
    async fn notes_by_id(
        &self,
        wanted: &HashMap<EventId, Whereabouts>,
        source: Source,
        wait: Duration,
    ) -> HashMap<EventId, Note> {
        let known = wanted;
        let wanted: Vec<EventId> = wanted.keys().copied().collect();
        let mut found: HashMap<EventId, Event> = HashMap::new();
        if let Ok(stored) = self.events(Source::Store, filters_by_id(&wanted)).await {
            found.extend(stored.into_iter().map(|event| (event.id, event)));
        }
        let missing: Vec<EventId> = wanted.iter().filter(|id| !found.contains_key(id)).copied().collect();
        if source == Source::Relays && !missing.is_empty() {
            match self.fetch_within(filters_by_id(&missing), wait).await {
                Ok(fetched) => found.extend(fetched.map(|event| (event.id, event))),
                Err(e) => tracing::warn!("{} note(s) could not be asked for by id: {e:?}", missing.len()),
            }
            // Those the account's own relays don't have may be elsewhere.
            // Given as long as the others were, and no longer: a list of
            // notes waits here.
            let elsewhere: Vec<(EventId, &Whereabouts)> = missing
                .iter()
                .filter(|id| !found.contains_key(id))
                .filter_map(|id| known.get(id).map(|whereabouts| (*id, whereabouts)))
                .collect();
            found.extend(self.events_elsewhere(&elsewhere, wait).await.into_iter().map(|event| (event.id, event)));
        }

        found
            .into_values()
            .filter(|event| wanted.contains(&event.id) && NOTE_KINDS.contains(&event.kind))
            .map(|event| (event.id, Note::from(event)))
            .collect()
    }

    /// Those of the events `sought` that the relays they may be on have,
    /// beside the account's own: the relays an event's author writes to,
    /// if who that is is known, and the relay it is said to be on. They
    /// get `wait` between them; nothing, if that runs out, or if nothing
    /// is known of where any is.
    async fn events_elsewhere(&self, sought: &[(EventId, &Whereabouts)], wait: Duration) -> Vec<Event> {
        let written_by = |people: &[PublicKey]| -> Vec<EventId> {
            let written = |known: &Whereabouts| known.author.is_some_and(|author| people.contains(&author));
            sought.iter().filter(|(_, known)| written(known)).map(|(id, _)| *id).collect()
        };
        let people: Vec<PublicKey> = {
            let mut seen = HashSet::new();
            sought.iter().filter_map(|(_, known)| known.author).filter(|author| seen.insert(*author)).collect()
        };
        let said: Vec<(EventId, RelayUrl)> =
            sought.iter().filter_map(|(id, known)| known.relay.clone().map(|relay| (*id, relay))).collect();
        if people.is_empty() && said.is_empty() {
            return Vec::new();
        }
        let theirs = self.ask_their_relays(&people, Listed::Write, true, |people| filters_by_id(&written_by(people)));
        match tokio::time::timeout(wait, join(theirs, self.ask_where_said(&said, filters_by_id))).await {
            Ok((theirs, said)) => theirs.into_iter().chain(said).collect(),
            Err(_) => {
                tracing::debug!("the relays {} event(s) may be on took too long to ask", sought.len());
                Vec::new()
            }
        }
    }

    /// What `addresses` are the addresses of, the newest version of
    /// each, as far as `source` has them: the store, and for the relays'
    /// turn the relays as well, for those the store doesn't have, which
    /// get `wait` to send them: the account's own, and then the relays
    /// their authors write to and the relay each is said to be on. One
    /// that isn't found is left out.
    ///
    /// What the store has is not asked for again: one that was changed
    /// since is the one the store has, until something else brings the
    /// newer one. Unless they are asked for `afresh`, for what is shown
    /// as what it now says and changes often: then the relays are asked
    /// for all of them, the store's too.
    async fn addressed_at(&self, addresses: &[Addressed], source: Source, wait: Duration, afresh: bool) -> Vec<Event> {
        if addresses.is_empty() {
            return Vec::new();
        }
        let mut found = self.events(Source::Store, filters_by_address(addresses)).await.unwrap_or_default();
        let missing = |found: &[Event]| -> Vec<Addressed> {
            addresses.iter().filter(|address| !found.iter().any(|event| address.is(event))).cloned().collect()
        };
        let missing = |found: &[Event]| if afresh { addresses.to_vec() } else { missing(found) };
        let wanted = missing(&found);
        if source == Source::Relays && !wanted.is_empty() {
            match self.fetch_within(filters_by_address(&wanted), wait).await {
                Ok(fetched) => found.extend(fetched),
                Err(e) => tracing::warn!("{} event(s) could not be asked for by address: {e:?}", wanted.len()),
            }
            let wanted = missing(&found);
            if !wanted.is_empty() {
                let people: Vec<PublicKey> = {
                    let mut seen = HashSet::new();
                    wanted.iter().map(|address| address.author).filter(|author| seen.insert(*author)).collect()
                };
                let written_by = |people: &[PublicKey]| -> Vec<Addressed> {
                    wanted.iter().filter(|address| people.contains(&address.author)).cloned().collect()
                };
                let said: Vec<(Addressed, RelayUrl)> =
                    wanted.iter().filter_map(|address| address.relay.clone().map(|relay| (address.clone(), relay))).collect();
                let theirs =
                    self.ask_their_relays(&people, Listed::Write, true, |people| filters_by_address(&written_by(people)));
                match tokio::time::timeout(wait, join(theirs, self.ask_where_said(&said, filters_by_address))).await {
                    Ok((theirs, said)) => found.extend(theirs.into_iter().chain(said)),
                    Err(_) => tracing::debug!("the relays {} addressed event(s) may be on took too long to ask", wanted.len()),
                }
            }
        }
        // The newest version of each, and nothing that was not asked for.
        found.sort_by_key(|event| std::cmp::Reverse(event.created_at));
        addresses.iter().filter_map(|address| found.iter().find(|event| address.is(event)).cloned()).collect()
    }

    /// The articles `links` are the addresses of, the newest version of
    /// each, as far as `source` has them (see [`Self::addressed_at`]).
    async fn articles_at(&self, links: &[ArticleLink], source: Source, wait: Duration) -> Vec<Event> {
        let addresses: Vec<Addressed> = links.iter().map(Addressed::from).collect();
        self.addressed_at(&addresses, source, wait, false).await
    }

    /// The websites `links` are the addresses of, as the newest manifest
    /// of each says, as far as `source` has them (see
    /// [`Self::addressed_at`]). One whose manifest lists no file is none.
    async fn sites_at(&self, links: &[SiteLink], source: Source, wait: Duration) -> Vec<Site> {
        let addresses: Vec<Addressed> = links.iter().map(Addressed::from).collect();
        self.addressed_at(&addresses, source, wait, false).await.iter().filter_map(Site::of).collect()
    }

    /// The apps `links` are the addresses of, as the newest event of each
    /// says (NIP-89), as far as `source` has them (see
    /// [`Self::addressed_at`]). Asked for afresh: an app says something
    /// else of itself with every release, and the one the store has is
    /// what it said when it was last looked at.
    async fn apps_at(&self, links: &[AppLink], source: Source, wait: Duration) -> Vec<App> {
        let addresses: Vec<Addressed> = links.iter().map(Addressed::from).collect();
        self.addressed_at(&addresses, source, wait, true).await.iter().filter_map(App::of).collect()
    }

    /// The live streams `links` are the addresses of, as the newest
    /// event of each says (NIP-53), as far as `source` has them (see
    /// [`Self::addressed_at`]). Asked for afresh, as apps are: the
    /// event of a stream is replaced as it goes on, and says it is over
    /// when it is.
    async fn streams_at(&self, links: &[StreamLink], source: Source, wait: Duration) -> Vec<Stream> {
        let addresses: Vec<Addressed> = links.iter().map(Addressed::from).collect();
        self.addressed_at(&addresses, source, wait, true).await.iter().filter_map(Stream::of).collect()
    }

    /// The article `link` is the address of, as the event it is now: the
    /// newest version there is of it, on the relays or else in the store.
    /// What opens an article that was not at hand where it was named.
    pub async fn article(&self, link: ArticleLink) -> Option<Event> {
        self.articles_at(std::slice::from_ref(&link), Source::Relays, FETCH_TIMEOUT).await.into_iter().next()
    }

    /// `notes`, each with the notes its row shows it quoting, and those
    /// with the notes they quote in turn, [`QUOTE_DEPTH`] notes deep and no
    /// deeper, as far as `source` has them (see [`Self::notes_by_id`]);
    /// and each, quoted ones too, with the articles, the websites, the
    /// live streams and the apps its row shows it naming (see
    /// [`Self::articles_at`], [`Self::sites_at`], [`Self::streams_at`],
    /// [`Self::apps_at`]).
    async fn with_quotes(&self, notes: Vec<Note>, source: Source) -> Vec<Note> {
        // With where each is, as far as the address that names it says.
        let quoted_by = |notes: &mut dyn Iterator<Item = &Note>| -> HashMap<EventId, Whereabouts> {
            notes.flat_map(|note| note.quotes_shown().map(|quote| (quote.id, quote.whereabouts()))).collect()
        };
        // What is quoted is found a level at a time, from the notes down.
        let mut levels: Vec<HashMap<EventId, Note>> = Vec::new();
        let mut wanted = quoted_by(&mut notes.iter());
        while !wanted.is_empty() && levels.len() < QUOTE_DEPTH {
            let found = self.notes_by_id(&wanted, source, QUOTES_WAIT).await;
            wanted = quoted_by(&mut found.values());
            levels.push(found);
        }
        // The articles any of them names, each asked for once.
        let mut links: Vec<ArticleLink> = Vec::new();
        for note in notes.iter().chain(levels.iter().flat_map(HashMap::values)) {
            for link in note.articles_shown() {
                if !links.contains(link) {
                    links.push(link.clone());
                }
            }
        }
        let articles: Vec<Note> = self.articles_at(&links, source, QUOTES_WAIT).await.into_iter().map(Note::from).collect();
        // And the websites, likewise.
        let mut sites: Vec<SiteLink> = Vec::new();
        for note in notes.iter().chain(levels.iter().flat_map(HashMap::values)) {
            for link in note.sites_shown() {
                if !sites.contains(link) {
                    sites.push(link.clone());
                }
            }
        }
        let sites = self.sites_at(&sites, source, QUOTES_WAIT).await;
        // And the apps.
        let mut apps: Vec<AppLink> = Vec::new();
        for note in notes.iter().chain(levels.iter().flat_map(HashMap::values)) {
            for link in note.apps_shown() {
                if !apps.contains(link) {
                    apps.push(link.clone());
                }
            }
        }
        let apps = self.apps_at(&apps, source, QUOTES_WAIT).await;
        // And the live streams.
        let mut streams: Vec<StreamLink> = Vec::new();
        for note in notes.iter().chain(levels.iter().flat_map(HashMap::values)) {
            for link in note.streams_shown() {
                if !streams.contains(link) {
                    streams.push(link.clone());
                }
            }
        }
        let streams = self.streams_at(&streams, source, QUOTES_WAIT).await;
        let named = |note: Note, quoted: &HashMap<EventId, Note>| {
            note.with_quoted(quoted).with_articles(&articles).with_sites(&sites).with_apps(&apps).with_streams(&streams)
        };
        // And put together from the deepest up: each note with the notes
        // it quotes, which have theirs already.
        let mut quoted: HashMap<EventId, Note> = HashMap::new();
        for level in levels.into_iter().rev() {
            quoted = level.into_iter().map(|(id, note)| (id, named(note, &quoted))).collect();
        }
        notes.into_iter().map(|note| named(note, &quoted)).collect()
    }

    /// The notes `listed` names, in its order, each as a row shows it,
    /// with the notes it quotes: from the store, and from the relays for
    /// those the store doesn't have, the account's own and then wherever
    /// `listed` says each may be. One that nobody has is left out, and so
    /// is one that is no note a row shows.
    pub async fn notes_listed(&self, listed: Vec<(EventId, Whereabouts)>) -> Vec<Note> {
        let ids: Vec<EventId> = listed.iter().map(|(id, _)| *id).collect();
        let wanted: HashMap<EventId, Whereabouts> = listed.into_iter().collect();
        let mut found = self.notes_by_id(&wanted, Source::Relays, FETCH_TIMEOUT).await;
        let notes = ids.iter().filter_map(|id| found.remove(id)).collect();
        self.with_quotes(notes, Source::Relays).await
    }

    /// `event`, which the store just got, as a row shows it: with the
    /// notes it quotes, if the store has them.
    pub async fn note(&self, event: Event) -> Note {
        let mut notes = self.with_quotes(vec![Note::from(event.clone())], Source::Store).await;
        notes.pop().unwrap_or_else(|| Note::from(event))
    }

    /// `note`, which is being written, with the notes it quotes: from the
    /// store, and from the relays for those the store doesn't have, as a
    /// list of notes would look for them.
    pub async fn quoting(&self, note: Note) -> Note {
        let mut notes = self.with_quotes(vec![note.clone()], Source::Relays).await;
        notes.pop().unwrap_or(note)
    }

    /// The conversation the note `focused` is part of, as far as `source`
    /// knows it: the note in full, and the others as rows show them. Empty
    /// if the note itself is not to be found.
    ///
    /// Three questions are asked, as Vega asks them. Which notes name the
    /// conversation's root (and the root itself), which is asked of the
    /// relays of those whose conversation it is as well; then, if those are few,
    /// which notes name any of them, since some clients tag only the note
    /// they answer; and last, one at a time, the notes between the focused
    /// one and the root that neither brought.
    ///
    /// Naming a note is not answering it: a note that only cites one of
    /// these is no part of the conversation, and is left out.
    pub async fn thread(&self, source: Source, focused: EventId, whereabouts: &Whereabouts) -> Result<Vec<Note>, FetchError> {
        // The store may have the note when it is the relays' turn: they are
        // then not asked for it again.
        let mut note = self.events(Source::Store, vec![Filter::new().id(focused)]).await?.into_iter().next();
        if note.is_none() && source == Source::Relays {
            note = self.events(source, vec![Filter::new().id(focused)]).await?.into_iter().next();
        }
        // Not on the account's own relays: where whatever named it said.
        if note.is_none() && source == Source::Relays {
            let elsewhere = self.events_elsewhere(&[(focused, whereabouts)], FETCH_TIMEOUT).await;
            note = elsewhere.into_iter().find(|event| event.id == focused);
        }
        let Some(note) = note else {
            return Ok(Vec::new());
        };
        let root = reply_to(&note).map_or(focused, |reply| reply.root);
        let mut parent = reply_to(&note).map(|reply| reply.parent);
        // Whose conversation it is, as far as the note says: who wrote
        // it, and the first few of those it names.
        let people: Vec<PublicKey> = {
            let mut seen = HashSet::new();
            let named = std::iter::once(note.pubkey).chain(note.tags.public_keys());
            named.filter(|person| seen.insert(*person)).take(THREAD_PEOPLE).collect()
        };
        let mut found: HashMap<EventId, Event> = HashMap::from([(focused, note)]);

        let naming = |ids: Vec<EventId>| Filter::new().kinds(REPLY_KINDS).events(ids).limit(THREAD_LIMIT);
        // Relays are free to send more than the limit asks for, so it is
        // kept to here: the root, and so many of the rest.
        let keep = |found: &mut HashMap<EventId, Event>, events: Vec<Event>| {
            let (roots, rest): (Vec<Event>, Vec<Event>) = events.into_iter().partition(|event| event.id == root);
            found.extend(roots.into_iter().chain(rest.into_iter().take(THREAD_LIMIT)).map(|event| (event.id, event)));
        };

        let mut filters = vec![naming(vec![root])];
        if root != focused {
            filters.push(Filter::new().id(root));
        }
        // What answers an article names it by its address, which stays
        // when the article is changed: the id it had when it was
        // answered may be of a version that is gone. And so with a
        // classified listing and with what is published as a file, and
        // with a video that is known by an address.
        let by_address = |kind: Kind| article::is_article(kind) || VIDEO_KINDS.contains(&kind);
        let address = found.get(&focused).filter(|note| by_address(note.kind)).and_then(Event::coordinate);
        if let Some(address) = &address {
            filters.push(Filter::new().kinds(REPLY_KINDS).coordinate(address).limit(THREAD_LIMIT));
        }
        // Naming an article is not answering it either: a tag marked
        // `mention` only cites it.
        let named = address.as_ref().map(ToString::to_string);
        let answers_article = |event: &Event| {
            let names = |tag: &[String]| {
                tag.first().is_some_and(|name| name == "a")
                    && tag.get(1) == named.as_ref()
                    && tag.get(3).is_none_or(|marker| marker != "mention")
            };
            named.is_some() && event.id != focused && event.tags.iter().any(|tag| names(tag.as_slice()))
        };
        // The account's own relays, and the relays of those whose
        // conversation it is: what they wrote is where they write, and
        // what was written to them is where they read.
        let theirs = async {
            match source {
                Source::Relays => self.ask_their_relays(&people, Listed::Either, true, |_| filters.clone()).await,
                Source::Store => Vec::new(),
            }
        };
        let (own, theirs) = join(self.events(source, filters.clone()), theirs).await;
        keep(&mut found, own?);
        keep(&mut found, theirs);

        if found.len() < THREAD_ASK_AGAIN_UNDER {
            let known = found.keys().copied().collect();
            keep(&mut found, self.events(source, vec![naming(known)]).await?);
        }

        let mut ancestors = HashSet::new();
        for _ in 0..THREAD_ANCESTORS {
            let Some(id) = parent else {
                break;
            };
            if let Entry::Vacant(missing) = found.entry(id) {
                let Some(event) = self.events(source, vec![Filter::new().id(id)]).await?.into_iter().next() else {
                    break;
                };
                missing.insert(event);
            }
            ancestors.insert(id);
            parent = found.get(&id).and_then(reply_to).map(|reply| reply.parent);
        }

        let belongs = |event: &Event| {
            event.id == focused
                || event.id == root
                || ancestors.contains(&event.id)
                || reply_to(event).is_some_and(|reply| reply.root == root || found.contains_key(&reply.parent))
                || answers_article(event)
        };
        let strangers: Vec<EventId> = found.values().filter(|event| !belongs(event)).map(|event| event.id).collect();
        for id in strangers {
            found.remove(&id);
        }

        // What answers the article and names nothing else that is here
        // answers the article as it is now.
        let to_article: HashSet<EventId> = found
            .values()
            .filter(|event| answers_article(event) && !reply_to(event).is_some_and(|reply| found.contains_key(&reply.parent)))
            .map(|event| event.id)
            .collect();
        let notes = found.into_values().map(|event| {
            if event.id == focused {
                return Note::in_full(&event);
            }
            let answers = to_article.contains(&event.id);
            let mut note = Note::from(event);
            if answers {
                note.reply_to = Some(ReplyTo { root: focused, parent: focused });
            }
            note
        });
        Ok(self.with_quotes(notes.collect(), source).await)
    }

    /// The newest notes of `authors` that are already in the store.
    pub async fn cached_feed(&self, listing: Listing, authors: &[PublicKey], limit: usize) -> Result<Vec<Note>, String> {
        Ok(self.cached_page(listing, authors, None, limit).await?.notes)
    }

    /// One page of the notes of `authors` that are already in the store:
    /// the `limit` newest written at `until` or before, or the newest
    /// there are. As [`Self::fetch_feed`] gives it, of what the store has.
    pub async fn cached_page(
        &self,
        listing: Listing,
        authors: &[PublicKey],
        until: Option<u64>,
        limit: usize,
    ) -> Result<FetchedPage, String> {
        let mut events = Vec::new();
        for filter in feed_filters(listing, authors, until, limit) {
            events.extend(self.client.database().query(filter).await.map_err(|e| e.to_string())?);
        }
        Ok(self.page_of(events, limit, Source::Store).await)
    }

    /// The page of a list that `events` make, which is what was given for
    /// it: its `limit` newest, each as what it lists. A note lists
    /// itself. A repost lists the note it passes on, as reposted by
    /// whoever did, when they did: the note it carries, if that is the
    /// note it says it is, which is then kept in the store as any other
    /// that was received is; or else the note `source` has by that name
    /// (see [`Self::notes_by_id`]), and nothing if nobody has it.
    ///
    /// A note is listed once: of all that list it, a repost or itself,
    /// the newest does, and whoever else reposted it is named with
    /// whoever that repost is by (see [`Repost::also`]). Each comes with the
    /// notes it quotes, as far as `source` has them.
    async fn page_of(&self, events: Vec<Event>, limit: usize, source: Source) -> FetchedPage {
        let events = feed::newest(events, limit, |event| (event.created_at.as_secs(), event.id));
        let reaches_back_to = events.last().map(|event| event.created_at.as_secs());
        let full = events.len() >= limit;

        // Newest first: the first to list a note is the one that does.
        let mut listed = HashSet::new();
        let mut page: Vec<(EventId, Option<Repost>)> = Vec::new();
        let mut notes: HashMap<EventId, Note> = HashMap::new();
        let mut sought: HashMap<EventId, Whereabouts> = HashMap::new();
        for event in events {
            if NOTE_KINDS.contains(&event.kind) {
                if listed.insert(event.id) {
                    page.push((event.id, None));
                    notes.insert(event.id, Note::from(event));
                }
                continue;
            }
            let Some(reposted) = engagement::reposted(&event, &NOTE_KINDS) else {
                continue;
            };
            if !listed.insert(reposted.note) {
                // Listed already: for a newer repost of it, which whoever
                // this one is by is named with; or for itself.
                if let Some((_, Some(repost))) = page.iter_mut().find(|(id, _)| *id == reposted.note) {
                    repost.joined_by([event.pubkey]);
                }
                continue;
            }
            page.push((reposted.note, Some(Repost { by: event.pubkey, at: event.created_at.as_secs(), also: Vec::new() })));
            match reposted.carried {
                Some(carried) => {
                    if let Err(e) = self.client.database().save_event(&carried).await {
                        tracing::warn!("a reposted note could not be kept in the store: {e}");
                    }
                    notes.insert(reposted.note, Note::from(carried));
                }
                None => {
                    sought.insert(reposted.note, reposted.whereabouts);
                }
            }
        }
        if !sought.is_empty() {
            let found = self.notes_by_id(&sought, source, QUOTES_WAIT).await;
            tracing::debug!("{} of {} reposted note(s) that came without the note were found", found.len(), sought.len());
            notes.extend(found);
        }
        let notes = page
            .into_iter()
            .filter_map(|(id, repost)| {
                let note = notes.remove(&id)?;
                Some(Note { repost, ..note })
            })
            .collect();
        FetchedPage { notes: self.with_quotes(notes, source).await, reaches_back_to, full }
    }

    /// One page of the notes of `authors` from the relays: the `limit`
    /// newest written at or before `until`, or the newest of all, of what
    /// the account's own relays have and what the relays the authors
    /// write to have. Nobody's notes are none, without asking.
    ///
    /// A page of what they posted is noted as what the store now has all
    /// of (see [`crate::nostr::coverage`]); a page of their articles
    /// alone is not: it says nothing of the rest.
    pub async fn fetch_feed(
        &self,
        listing: Listing,
        authors: &[PublicKey],
        until: Option<u64>,
        limit: usize,
    ) -> Result<FetchedPage, FetchError> {
        let filters = feed_filters(listing, authors, until, limit);
        if filters.is_empty() {
            return Ok(FetchedPage::default());
        }
        // The account's own relays about everyone, and at the same time
        // the relays the authors write to, each about those who do.
        let theirs = self.ask_their_relays(authors, Listed::Write, false, |people| feed_filters(listing, people, until, limit));
        let (own, theirs) = join(self.fetch(filters), theirs).await;
        let (events, all_asked): (Vec<Event>, bool) = match own {
            Ok(own) => (own.chain(theirs).collect(), true),
            Err(e) if theirs.is_empty() => return Err(e),
            Err(e) => {
                tracing::warn!("the account's own relays could not be asked for notes: {e:?}");
                (theirs, false)
            }
        };
        let page = self.page_of(events, limit, Source::Relays).await;
        // From where it was asked, or from its newest note, down to
        // where it reaches, the store now has what the relays had. Not
        // if the account's own could not be asked: they may have more.
        let from_the_top = until.or_else(|| page.notes.iter().map(Note::listed_at).max());
        let all_asked = all_asked && listing == Listing::Notes;
        if let (true, Some(back_to), Some(top)) = (all_asked, page.reaches_back_to, from_the_top) {
            let now = Timestamp::now().as_secs();
            self.cover(|coverage| coverage.add(authors, back_to, top, now)).await;
        }
        Ok(page)
    }

    // =========================================================================
    // Notifications
    // =========================================================================

    /// What `source` has to tell `account` of: one page of the events
    /// that name it, the newest written after `since` and at or before
    /// `until` where those are given, each read with the note it is about
    /// (see [`notifications`]).
    ///
    /// The relays asked are the account's own and the ones its relay list
    /// says it reads: where others send what they write to it (NIP-65).
    pub async fn notifications(
        &self,
        source: Source,
        account: PublicKey,
        since: Option<u64>,
        until: Option<u64>,
    ) -> Result<Notified, FetchError> {
        let filter = notifications::filter(account, since, until, NOTIFICATIONS_PAGE);
        let mut events: Vec<Event> = match source {
            Source::Store => self.events(Source::Store, vec![filter]).await?,
            Source::Relays => {
                let whose = [account];
                let inbox = self.ask_their_relays(&whose, Listed::Read, true, |_| vec![filter.clone()]);
                let (own, inbox) = join(self.fetch(vec![filter.clone()]), inbox).await;
                match own {
                    Ok(own) => own.chain(inbox).collect(),
                    Err(e) if inbox.is_empty() => return Err(e),
                    Err(e) => {
                        tracing::warn!("the account's own relays could not be asked what names it: {e:?}");
                        inbox
                    }
                }
            }
        };
        let mut seen = HashSet::new();
        events.retain(|event| seen.insert(event.id));
        events.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
        // A page is the newest so many, whatever the relays sent: what is
        // older is asked for from where this one ends.
        let full = events.len() >= NOTIFICATIONS_PAGE;
        events.truncate(NOTIFICATIONS_PAGE);
        let oldest = events.last().map(|event| event.created_at.as_secs());

        // The notes they are about say what they are: an answer to the
        // account, or to someone else; a reaction to a note of its own.
        let wanted: HashMap<EventId, Whereabouts> =
            events.iter().filter_map(notifications::about).map(|id| (id, Whereabouts::default())).collect();
        let at_hand = self.notes_by_id(&wanted, source, ABOUT_WAIT).await;
        let mut read: Vec<Notification> =
            events.iter().filter_map(|event| notifications::read(event, account, &at_hand)).collect();

        // Those that are notes show as notes do: with what they quote.
        let notes: Vec<Note> = read.iter().filter_map(|notification| notification.note.clone()).collect();
        let mut with_quotes: HashMap<EventId, Note> =
            self.with_quotes(notes, source).await.into_iter().map(|note| (note.id, note)).collect();
        for notification in &mut read {
            if let Some(note) = with_quotes.remove(&notification.id) {
                notification.note = Some(note);
            }
        }
        Ok(Notified { notifications: read, oldest, full })
    }

    /// The newest list of `kind` that `account` wrote, of those in the
    /// store, if it has one: a contact list, a bookmark list.
    async fn stored_list(&self, kind: Kind, account: PublicKey) -> Option<Event> {
        let filter = Filter::new().kind(kind).author(account);
        match self.client.database().query(filter).await {
            Ok(events) => newest(events),
            Err(e) => {
                tracing::warn!("a list (kind {}) could not be read from the store: {e}", kind.as_u16());
                None
            }
        }
    }

    /// The newest list of `kind` that `account` wrote, after asking the
    /// relays for it, and whether every relay of the pool answered. What
    /// the relays send is kept in the store, which only ever keeps the
    /// newest list, so the store is read as well: a relay that is behind
    /// doesn't undo a newer list already seen.
    async fn asked_list(&self, kind: Kind, account: PublicKey) -> Result<(Option<Event>, bool), FetchError> {
        let filter = Filter::new().kind(kind).author(account).limit(1);
        let (fetched, everywhere) = self.fetch_from_each(vec![filter], FETCH_TIMEOUT).await?;
        Ok((newest(self.stored_list(kind, account).await.into_iter().chain(fetched)), everywhere))
    }

    /// The newest list of `kind` that `account` wrote, after asking the
    /// relays for it. `None` if none of those that answered has one.
    async fn newest_list(&self, kind: Kind, account: PublicKey) -> Result<Option<Event>, FetchError> {
        Ok(self.asked_list(kind, account).await?.0)
    }

    /// The newest list of `kind` that `account` wrote, to be written again
    /// with a change. `None`, which is leave to write a first one, only if
    /// every relay of the pool answered and none has one: a relay that
    /// didn't answer may be the one that does, and a first list would
    /// replace it there as everywhere.
    async fn list_to_change(&self, kind: Kind, account: PublicKey) -> Result<Option<Event>, FetchError> {
        match self.asked_list(kind, account).await? {
            (None, false) => Err(FetchError::Incomplete),
            (list, _) => Ok(list),
        }
    }

    /// Who works out ranks for `account`, by the list it names its
    /// providers of trust scores in (NIP-85, see [`trust`]): the list in
    /// the store, or the newest the relays have. `None` if it has no
    /// such list, or names nobody for ranks in the open.
    pub async fn trust_provider(&self, account: PublicKey, source: Source) -> Result<Option<Provider>, FetchError> {
        let list = match source {
            Source::Store => self.stored_list(trust::PROVIDERS_KIND, account).await,
            Source::Relays => self.newest_list(trust::PROVIDERS_KIND, account).await?,
        };
        Ok(list.as_ref().and_then(trust::rank_provider))
    }

    /// The conversation around the note `focused`, as [`Self::thread`]
    /// gives it, and what the account's provider of trust scores says of
    /// those who wrote in it, if it has one (`asking`): of those `source`
    /// knows to have written in it, less who need not be asked about.
    ///
    /// The relays are asked about everybody the store has in the
    /// conversation, and not only those whose notes the relays sent
    /// this time: an answer the store had before, which no relay
    /// answering now has, is shown all the same, and what it is shown
    /// as is the provider's to say.
    pub async fn thread_with_ranks(
        &self,
        source: Source,
        focused: EventId,
        whereabouts: &Whereabouts,
        asking: Option<&Asking>,
    ) -> (Result<Vec<Note>, FetchError>, Ranks) {
        let result = self.thread(source, focused, whereabouts).await;
        let Some(asking) = asking else {
            return (result, Ranks::default());
        };
        let mut wrote: Vec<PublicKey> = result.iter().flatten().map(|note| note.author).collect();
        if source == Source::Relays
            && let Ok(stored) = self.thread(Source::Store, focused, whereabouts).await
        {
            wrote.extend(stored.iter().map(|note| note.author));
        }
        let ranks = self.trust_ranks(&asking.provider, &asking.about(wrote), source).await;
        (result, ranks)
    }

    /// What `provider` says of `people`, as far as `source` knows.
    ///
    /// The store has the cards that were received before, and so knows
    /// of those it has one for. The provider's relay, which the account
    /// itself named, is asked about them all, and what it sends is kept
    /// in the store: if it answers in full, those it sent no card for
    /// have none. If it does not (it could not be reached, it ran out
    /// of time, it went away while answering), they are no better known
    /// than before: somebody is only outside the network on the
    /// provider's word, never for want of it.
    ///
    /// That it had no card for somebody is kept beside the store (see
    /// [`trust::Unranked`]), and is what the store knows of them the
    /// next time, at once: the relay is asked again all the same.
    pub async fn trust_ranks(&self, provider: &Provider, people: &[PublicKey], source: Source) -> Ranks {
        let mut ranks = Ranks::default();
        let filters = trust::card_filters(provider, people);
        if filters.is_empty() {
            return ranks;
        }
        // What the provider's own cards among `cards` say goes into
        // `ranks`; who they are about is the answer.
        let read = |ranks: &mut Ranks, cards: &[Event]| -> HashSet<PublicKey> {
            let said = cards.iter().filter(|card| card.pubkey == provider.key).filter_map(trust::rank_on);
            said.map(|(person, rank)| {
                ranks.set(person, rank);
                person
            })
            .collect()
        };
        for filter in filters.clone() {
            match self.client.database().query(filter).await {
                Ok(cards) => drop(read(&mut ranks, &cards.into_iter().collect::<Vec<_>>())),
                Err(e) => tracing::warn!("the cards of trust could not be read from the store: {e}"),
            }
        }
        // Whom it had no card for, the last time it was asked.
        let now = Timestamp::now().as_secs();
        {
            let unranked = self.unranked.lock().await;
            for person in people {
                if !ranks.has(person) && unranked.has(&provider.key, person, now) {
                    ranks.set(*person, None);
                }
            }
        }
        if source == Source::Store {
            return ranks;
        }

        let relay = &provider.relay;
        let pool = if self.reachable_relays().await.contains(relay) {
            Pool::Home
        } else if self.connected(vec![(relay.clone(), ())]).await.is_empty() {
            tracing::warn!("{relay}, where the cards of trust are, could not be reached");
            return ranks;
        } else {
            Pool::Others
        };
        match self.ask(pool, relay, filters, TRUST_TIMEOUT).await {
            Ok(Asked { events, in_time }) => {
                let carded = read(&mut ranks, &events);
                // A relay that went away in the middle of answering
                // sends no more, as one that has no more does: only one
                // that is still there said that was all.
                let still_there =
                    matches!(self.pool(pool).relay(relay).await, Ok(Some(there)) if there.status() == RelayStatus::Connected);
                // All it has was sent: whoever it sent nothing of has no
                // card, which is kept for the next time.
                if in_time && still_there {
                    let mut unranked = self.unranked.lock().await;
                    let before = unranked.clone();
                    for person in people {
                        if !carded.contains(person) {
                            ranks.set(*person, None);
                        }
                        unranked.set(&provider.key, person, !carded.contains(person), now);
                    }
                    unranked.forget_old(now);
                    // Written while it is held: what is written last is
                    // what was kept last.
                    if *unranked != before
                        && let Err(e) = unranked.save(&self.unranked_path).await
                    {
                        tracing::warn!("{} could not be written: {e}", self.unranked_path.display());
                    }
                }
            }
            Err(e) => tracing::warn!("{relay} could not be asked for cards of trust: {e}"),
        }
        ranks
    }

    /// Who `person` follows and which relays they list, by the lists in
    /// the store: what a profile says of them at once.
    pub async fn stored_person_lists(&self, person: PublicKey) -> PersonLists {
        PersonLists::of(
            self.stored_list(Kind::ContactList, person).await.as_ref(),
            self.stored_list(Kind::RelayList, person).await.as_ref(),
        )
    }

    /// Who `person` follows and which relays they list, after asking for
    /// their contact list (kind 3) and their relay list (NIP-65): the
    /// account's own relays, and those `person` writes to, where theirs
    /// are whatever the account's have. The newest of each, the store's
    /// included; one that nobody has is `None`.
    pub async fn fetch_person_lists(&self, person: PublicKey) -> PersonLists {
        const KINDS: [Kind; 2] = [Kind::ContactList, Kind::RelayList];
        let asking = Filter::new().kinds(KINDS).author(person);
        let own = async { self.fetch_within(vec![asking.clone()], QUOTES_WAIT).await.map(Iterator::collect).unwrap_or_default() };
        let theirs = self.ask_their_relays(std::slice::from_ref(&person), Listed::Write, true, |_| vec![asking.clone()]);
        let sent: Vec<Event> = match tokio::time::timeout(HANDLER_WAIT, join(own, theirs)).await {
            Ok((own, theirs)) => [own, theirs].concat(),
            Err(_) => {
                tracing::debug!("the relays somebody's lists may be on took too long to ask");
                Vec::new()
            }
        };
        // A relay sends what it is asked for or it doesn't: only their
        // own lists count. The store's too: what was sent is in it, and
        // it may have a newer one.
        let mut lists: HashMap<Kind, Event> = HashMap::new();
        let mut candidates = sent;
        for kind in KINDS {
            candidates.extend(self.stored_list(kind, person).await);
        }
        for list in candidates.into_iter().filter(|list| list.pubkey == person && KINDS.contains(&list.kind)) {
            match lists.get(&list.kind) {
                Some(known) if known.created_at >= list.created_at => {}
                _ => {
                    lists.insert(list.kind, list);
                }
            }
        }
        PersonLists::of(lists.get(&Kind::ContactList), lists.get(&Kind::RelayList))
    }

    /// Who `account` follows, by the contact list already in the store.
    /// `None` if the store has no list of theirs.
    pub async fn cached_contacts(&self, account: PublicKey) -> Option<Vec<PublicKey>> {
        self.stored_list(Kind::ContactList, account).await.as_ref().map(contacts::followed)
    }

    /// Who `account` follows, after asking the relays for their contact
    /// list. `None` if nobody has a list of theirs.
    pub async fn fetch_contacts(&self, account: PublicKey) -> Result<Option<Vec<PublicKey>>, FetchError> {
        Ok(self.newest_list(Kind::ContactList, account).await?.as_ref().map(contacts::followed))
    }

    /// Have `account` follow `person` (`follow`) or stop following them:
    /// its newest contact list, asked of the relays just now, signed again
    /// with that one change and sent out. Returns who `account` follows
    /// after it.
    ///
    /// With no list anywhere, a first one is only written if `first_list`
    /// says so; otherwise that is the error, and nothing is sent.
    pub async fn set_following(
        &self,
        signer: &Signer,
        account: PublicKey,
        person: PublicKey,
        follow: bool,
        first_list: bool,
    ) -> Result<Vec<PublicKey>, FollowError> {
        let list = self.list_to_change(Kind::ContactList, account).await.map_err(FollowError::Fetch)?;
        if list.is_none() && follow && !first_list {
            return Err(FollowError::NoList);
        }
        let unchanged = || list.as_ref().map(contacts::followed).unwrap_or_default();
        let Some(changed) = contacts::changed(list.as_ref(), person, follow, Timestamp::now()) else {
            return Ok(unchanged());
        };
        let sent = self.sign_and_publish(signer, account, changed).await.map_err(FollowError::Publish)?;
        Ok(contacts::followed(&sent))
    }

    /// The bookmarks of `account` that `list`, its newest bookmark list,
    /// keeps to itself, which `signer` decrypts.
    ///
    /// `known` is what was read before. If it was read from this very
    /// list, it is the answer, and nothing is decrypted again: a remote
    /// signer may ask a person about each request.
    async fn read_bookmarks(
        &self,
        signer: &Signer,
        account: PublicKey,
        list: Option<Event>,
        known: Option<Bookmarks>,
    ) -> Result<Bookmarks, ListError> {
        let Some(list) = list else {
            return Ok(Bookmarks::default());
        };
        if let Some(known) = known.filter(|known| known.list().is_some_and(|read| read.id == list.id)) {
            return Ok(known);
        }
        let private = Self::read_private(signer, account, &list).await?;
        Ok(Bookmarks::new(Some(list), private))
    }

    /// The tags `list` keeps to itself (NIP-51), which `signer` decrypts.
    /// A list that keeps nothing to itself has no content, and is not
    /// taken to the signer.
    async fn read_private(signer: &Signer, account: PublicKey, list: &Event) -> Result<PrivateTags, ListError> {
        if list.content.trim().is_empty() {
            return Ok(Vec::new());
        }
        let json = signer.decrypt_from_self(account, &list.content).await.map_err(ListError::Unreadable)?;
        bookmarks::decode(&json).map_err(|e| ListError::Unreadable(SignError::Cipher(e)))
    }

    /// `private`, the tags a list keeps to itself, as its content:
    /// encrypted by `signer` to `account` itself, or nothing at all when
    /// there are none.
    async fn written_private(signer: &Signer, account: PublicKey, private: &PrivateTags) -> Result<String, ListError> {
        if private.is_empty() {
            return Ok(String::new());
        }
        let sign_error = |e| ListError::Publish(PublishError::Sign(e));
        signer.encrypt_to_self(account, &bookmarks::encode(private)).await.map_err(sign_error)
    }

    /// The bookmarks of `account`, as far as `source` knows: by the list
    /// in the store, or by the newest the relays have. An account with no
    /// list has none. See [`Self::read_bookmarks`] for `known`.
    pub async fn bookmarks(
        &self,
        source: Source,
        signer: &Signer,
        account: PublicKey,
        known: Option<Bookmarks>,
    ) -> Result<Bookmarks, ListError> {
        let list = match source {
            Source::Store => self.stored_list(Kind::Bookmarks, account).await,
            Source::Relays => self.newest_list(Kind::Bookmarks, account).await.map_err(ListError::Fetch)?,
        };
        self.read_bookmarks(signer, account, list, known).await
    }

    /// Have `account` bookmark `note` (`bookmark`), privately, or take its
    /// bookmark off: its newest bookmark list, asked of the relays just
    /// now, with that one change to what it keeps to itself, encrypted
    /// anew, signed and sent out. What the list says to anyone goes out
    /// as it came. Returns the account's bookmarks after it. See
    /// [`Self::read_bookmarks`] for `known`.
    ///
    /// With no list anywhere, a first one is only written if `first_list`
    /// says so; otherwise that is the error, and nothing is sent. Nor is
    /// anything sent when what the list keeps to itself can't be read.
    pub async fn set_bookmarked(
        &self,
        signer: &Signer,
        account: PublicKey,
        note: EventId,
        bookmark: bool,
        first_list: bool,
        known: Option<Bookmarks>,
    ) -> Result<Bookmarks, ListError> {
        let list = self.list_to_change(Kind::Bookmarks, account).await.map_err(ListError::Fetch)?;
        if list.is_none() && bookmark && !first_list {
            return Err(ListError::NoList);
        }
        let current = self.read_bookmarks(signer, account, list, known).await?;
        // Where the note is, for whoever reads the list elsewhere.
        let hint = self.seen_on(&[note]).remove(&note).and_then(|relays| relays.into_iter().next());
        let Some(private) = current.changed(note, hint.as_ref(), bookmark) else {
            return Ok(current);
        };
        let content = Self::written_private(signer, account, &private).await?;
        let unsigned = bookmarks::list(current.list(), content, Timestamp::now());
        let sent = self.sign_and_publish(signer, account, unsigned).await.map_err(ListError::Publish)?;
        Ok(Bookmarks::new(Some(sent), private))
    }

    // =========================================================================
    // Drafts
    // =========================================================================

    /// Have the relay of this machine keep `text` as the draft of
    /// `account` for `target`: a draft wrap (see [`kept_drafts`]), which
    /// `signer` encrypts to the account itself and signs, in place of the
    /// one it had, with `said` for what it says of the files it links to.
    /// A blank `text` is a draft done with, and is kept as that. It goes
    /// to that relay and to no other.
    pub async fn keep_draft(
        &self,
        signer: &Signer,
        account: PublicKey,
        target: Target,
        draft: &Draft,
        said: &[Tag],
    ) -> Result<(), String> {
        let which = Filter::new().kind(DRAFT_KIND).author(account).identifier(kept_drafts::identifier(target));
        let earlier = newest(self.private.ask(which).await?);
        let now = Timestamp::now();
        let content = if draft.is_blank() {
            String::new()
        } else {
            let written = kept_drafts::written(account, draft, said, now);
            signer.encrypt_to_self(account, &written).await.map_err(|e| format!("{e:?}"))?
        };
        let unsigned = kept_drafts::wrap(target, kept_drafts::kind_of(draft), content, earlier.as_ref(), now);
        let event = signer.sign(account, unsigned).await.map_err(|e| format!("{e:?}"))?;
        self.private.send(&event).await
    }

    /// The drafts of `account` that the relay of this machine keeps, each
    /// with what it is a draft of and what it says of the files it links
    /// to: those of this client's that are not done with, which `signer`
    /// decrypts. One that can't be read is left out.
    pub async fn kept_drafts(&self, signer: &Signer, account: PublicKey) -> Result<Vec<(Target, Draft, Vec<Tag>)>, String> {
        let wraps = self.private.ask(Filter::new().kind(DRAFT_KIND).author(account)).await?;
        let mut drafts = Vec::new();
        for wrap in &wraps {
            let Some((target, content)) = kept_drafts::kept(wrap).filter(|(_, content)| !content.trim().is_empty()) else {
                continue;
            };
            match signer.decrypt_from_self(account, content).await {
                Ok(json) => drafts.extend(kept_drafts::draft_of(&json).map(|draft| (target, draft, kept_drafts::said_of(&json)))),
                Err(e) => tracing::warn!("a draft could not be read: {e:?}"),
            }
        }
        Ok(drafts)
    }

    // =========================================================================
    // Searching
    // =========================================================================

    /// What `relays`, the account's search relays, find of `what` for
    /// `words` (NIP-50), the best matches first, as each relay had them
    /// (see [`search::ranked`]).
    ///
    /// The relays are the account's own word, and any it names is asked:
    /// where it is, if it is one of the account's own, and otherwise among
    /// other people's relays, where it is let go of when it is not used.
    /// What was searched for goes to those relays and nowhere else: it is
    /// not logged, and not kept.
    async fn search_events(&self, relays: &[RelayUrl], words: &str, what: SearchFor) -> Result<Vec<Event>, FetchError> {
        Ok(search::ranked(self.ask_named(relays, search::filter(words, what)).await?))
    }

    /// What each of `relays`, which the account itself named, sends for
    /// `filter`: one answer for each that gave one, as it gave it. That
    /// none of them is reached, or that none answers, is the error.
    async fn ask_named(&self, relays: &[RelayUrl], filter: Filter) -> Result<Vec<Vec<Event>>, FetchError> {
        let home: HashSet<RelayUrl> = self.reachable_relays().await.into_iter().collect();
        let (own, others): (Vec<RelayUrl>, Vec<RelayUrl>) = relays.iter().cloned().partition(|relay| home.contains(relay));
        let others = self.connected(others.into_iter().map(|relay| (relay, ())).collect()).await;
        let asks: Vec<(Pool, RelayUrl)> = own
            .into_iter()
            .map(|relay| (Pool::Home, relay))
            .chain(others.into_iter().map(|(relay, ())| (Pool::Others, relay)))
            .collect();
        if asks.is_empty() {
            return Err(FetchError::NoRelayReachable);
        }
        let asking = asks.iter().map(|(pool, relay)| self.ask(*pool, relay, vec![filter.clone()], SEARCH_TIMEOUT));
        let answers = join_all(asking).await;

        let mut found = Vec::new();
        let mut failure = None;
        {
            let mut sightings = self.sightings();
            for ((_, relay), answer) in asks.iter().zip(answers) {
                match answer {
                    Ok(asked) => {
                        for event in asked.events.iter().filter(|event| NOTE_KINDS.contains(&event.kind)) {
                            sightings.record(event.id, relay);
                        }
                        found.push(asked.events);
                    }
                    Err(e) => {
                        tracing::warn!("{relay} could not be searched: {e}");
                        failure = Some(e.to_string());
                    }
                }
            }
        }
        if found.is_empty() {
            return Err(FetchError::Failed(failure.unwrap_or_default()));
        }
        tracing::debug!("{} relay(s) the account named were asked: {} answered", asks.len(), found.len());
        Ok(found)
    }

    /// The notes `relay` got last, as rows show them, the newest first:
    /// what a relay is like, for whoever typed its address or pressed it
    /// where a note was seen on it. Or, with `until`, the last of those
    /// written then or before: the page after the one that ended there.
    /// The account's own word, as its search relays are; and as with
    /// those, a relay it has blocked is not connected to.
    pub async fn relay_notes(&self, relay: &RelayUrl, until: Option<u64>) -> Result<Vec<Note>, FetchError> {
        let answers = self.ask_named(std::slice::from_ref(relay), search::latest_notes(until)).await?;
        let mut events: Vec<Event> = answers.into_iter().flatten().filter(|event| NOTE_KINDS.contains(&event.kind)).collect();
        events.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| a.id.cmp(&b.id)));
        let notes = events.into_iter().map(Note::from).collect();
        Ok(self.with_quotes(notes, Source::Relays).await)
    }

    /// What the account's search relays `relays` find of `what` for
    /// `words`: people with their profiles, or notes as rows show them,
    /// with the notes they quote. See [`Self::search_events`].
    pub async fn search(&self, relays: &[RelayUrl], words: &str, what: SearchFor) -> Result<Found, FetchError> {
        let events = self.search_events(relays, words, what).await?;
        match what {
            SearchFor::People => {
                // Each person once, where they first came; with their
                // profile as it stands now, which the store knows.
                let mut seen = HashSet::new();
                let ranked: Vec<PublicKey> = events
                    .iter()
                    .filter(|event| event.kind == Kind::Metadata)
                    .map(|event| event.pubkey)
                    .filter(|person| seen.insert(*person))
                    .collect();
                let mut profiles: HashMap<PublicKey, Profile> = newest_profiles(events).into_iter().collect();
                profiles.extend(self.cached_profiles(ranked.clone()).await);
                let people = ranked.into_iter().filter_map(|person| profiles.remove(&person).map(|profile| (person, profile)));
                Ok(Found::People(people.collect()))
            }
            SearchFor::Notes => {
                let notes = events.into_iter().filter(|event| NOTE_KINDS.contains(&event.kind)).map(Note::from).collect();
                Ok(Found::Notes(self.with_quotes(notes, Source::Relays).await))
            }
        }
    }

    // =========================================================================
    // The account's relays
    // =========================================================================

    /// The relays of `account` that `list`, its newest list of one kind,
    /// names, with those it keeps to itself if `open` says to read them:
    /// that takes the signer, which may ask a person about each request.
    /// A list with no content keeps nothing, and is not taken to the
    /// signer. If `known` was read from this very list, it is the answer,
    /// and nothing is decrypted again.
    async fn read_listed(
        signer: &Signer,
        account: PublicKey,
        list: Option<Event>,
        known: Option<&ListedRelays>,
        open: bool,
    ) -> ListedRelays {
        let Some(list) = list else {
            return ListedRelays::default();
        };
        let same = |known: &&ListedRelays| known.list().is_some_and(|read| read.id == list.id);
        // Unless it left unread what is now to be read.
        if let Some(known) = known.filter(same).filter(|known| !open || *known.kept() != Kept::Unread) {
            return known.clone();
        }
        if !open && !list.content.trim().is_empty() {
            return ListedRelays::new(Some(list), Kept::Unread);
        }
        let kept = match Self::read_private(signer, account, &list).await {
            Ok(private) => Kept::Read(private),
            Err(ListError::Unreadable(why)) => {
                tracing::warn!("what a list (kind {}) keeps to itself could not be read: {why:?}", list.kind.as_u16());
                Kept::Unreadable(why)
            }
            // Reading asks no relay and sends nothing.
            Err(_) => Kept::Unread,
        };
        ListedRelays::new(Some(list), kept)
    }

    /// The newest list of each of `kinds` that `account` wrote, after
    /// asking the relays for them in one question. As
    /// [`Self::newest_list`], for several.
    async fn newest_lists(&self, kinds: &[Kind], account: PublicKey) -> Result<HashMap<Kind, Event>, FetchError> {
        let filter = Filter::new().kinds(kinds.iter().copied()).author(account);
        let (fetched, _) = self.fetch_from_each(vec![filter], FETCH_TIMEOUT).await?;
        let mut lists: HashMap<Kind, Event> = HashMap::new();
        let mut take = |list: Event| match lists.get(&list.kind) {
            Some(known) if known.created_at >= list.created_at => {}
            _ => {
                lists.insert(list.kind, list);
            }
        };
        fetched.into_iter().for_each(&mut take);
        for kind in kinds {
            self.stored_list(*kind, account).await.into_iter().for_each(&mut take);
        }
        Ok(lists)
    }

    /// The relay lists of `account`, as far as `source` knows: its relay
    /// list (NIP-65) and its other lists of relays (see
    /// [`relay_lists`]), by the lists in the store or by the newest the
    /// relays have. What the lists of `open` keep to themselves is read,
    /// and the others' is left unread. `known` is what was read before:
    /// nothing is decrypted twice.
    ///
    /// A list whose private part can't be read is no error: the relays it
    /// names for anyone are there, with why the others aren't.
    pub async fn relay_lists(
        &self,
        source: Source,
        signer: &Signer,
        account: PublicKey,
        known: Option<RelayLists>,
        open: &[Section],
    ) -> Result<RelayLists, FetchError> {
        let kinds: Vec<Kind> =
            std::iter::once(Kind::RelayList).chain(Section::LISTS.iter().map(|section| section.kind())).collect();
        let mut lists = match source {
            Source::Store => {
                let mut lists = HashMap::new();
                for kind in &kinds {
                    lists.extend(self.stored_list(*kind, account).await.map(|list| (*kind, list)));
                }
                lists
            }
            Source::Relays => self.newest_lists(&kinds, account).await?,
        };
        let advertised = lists.remove(&Kind::RelayList);
        let mut listed = HashMap::new();
        for section in Section::LISTS {
            let known = known.as_ref().and_then(|known| known.listed.get(&section));
            let read = Self::read_listed(signer, account, lists.remove(&section.kind()), known, open.contains(&section)).await;
            listed.insert(section, read);
        }
        Ok(RelayLists { advertised, listed })
    }

    /// Have the relay list (NIP-65) of `account` name `outbox` for the
    /// relays it writes to and `inbox` for those it reads: its newest
    /// list, asked of the relays just now, with its relays replaced and
    /// the rest as it was, signed and sent out, to the relays it wrote to
    /// before and to those it writes to now, which are its own from then
    /// on. Returns the list after it; nothing is sent when it says so
    /// already.
    ///
    /// With no list anywhere, a first one is only written if `first_list`
    /// says so; otherwise that is the error, and nothing is sent.
    pub async fn set_advertised_relays(
        &self,
        signer: &Signer,
        account: PublicKey,
        outbox: &[RelayUrl],
        inbox: &[RelayUrl],
        first_list: bool,
    ) -> Result<Option<Event>, ListError> {
        let list = self.list_to_change(Kind::RelayList, account).await.map_err(ListError::Fetch)?;
        let Some(unsigned) = relay_lists::advertised_list(list.as_ref(), outbox, inbox, Timestamp::now()) else {
            return Ok(list);
        };
        if list.is_none() && !first_list {
            return Err(ListError::NoList);
        }
        let event = signer.sign(account, unsigned).await.map_err(|e| ListError::Publish(PublishError::Sign(e)))?;
        // Told to the relays it leaves as well as to those it joins:
        // whoever asks either finds where the account is now.
        let before = self.own().listed.clone();
        let both = outbox.iter().chain(&before).cloned().collect();
        self.join_account_relays(both).await;
        let published = self.publish(&event).await;
        self.join_account_relays(outbox.to_vec()).await;
        let accepted = published.map_err(ListError::Publish)?;
        tracing::info!("published the relay list {} to {accepted} relay(s)", event.id);
        Ok(Some(event))
    }

    /// Have the relays of `section`, one of the lists of `relay` tags of
    /// `account`, be `relays`: its newest list of that kind, asked of the
    /// relays just now, with that change (see [`ListedRelays::changed`]),
    /// what it keeps to itself encrypted anew, signed and sent out.
    /// Returns the list's relays after it. See [`Self::read_listed`] for
    /// `known`.
    ///
    /// With no list anywhere, a first one is only written if `first_list`
    /// says so; otherwise that is the error, and nothing is sent. Nor is
    /// anything sent when what the list keeps to itself can't be read.
    pub async fn set_listed_relays(
        &self,
        signer: &Signer,
        account: PublicKey,
        section: Section,
        relays: &[RelayUrl],
        first_list: bool,
        known: Option<ListedRelays>,
    ) -> Result<ListedRelays, ListError> {
        let list = self.list_to_change(section.kind(), account).await.map_err(ListError::Fetch)?;
        let current = Self::read_listed(signer, account, list, known.as_ref(), true).await;
        if let Kept::Unreadable(why) = current.kept() {
            return Err(ListError::Unreadable(why.clone()));
        }
        let Some((tags, private)) = current.changed(section, relays) else {
            return Ok(current);
        };
        if current.list().is_none() && !first_list {
            return Err(ListError::NoList);
        }
        let content = Self::written_private(signer, account, &private).await?;
        let unsigned = relay_lists::listed(section, current.list(), tags, content, Timestamp::now());
        let sent = self.sign_and_publish(signer, account, unsigned).await.map_err(ListError::Publish)?;
        Ok(ListedRelays::new(Some(sent), Kept::Read(private)))
    }

    /// The media server list of `account` (BUD-03, kind 10063), as far as
    /// `source` knows: its newest. `None` if it has none there.
    pub async fn media_server_list(&self, source: Source, account: PublicKey) -> Result<Option<Event>, FetchError> {
        match source {
            Source::Store => Ok(self.stored_list(Kind::BlossomServerList, account).await),
            Source::Relays => self.newest_list(Kind::BlossomServerList, account).await,
        }
    }

    /// Have the media servers of `account` be `servers`, the one files
    /// are sent to first at the head: its newest server list, asked of
    /// the relays just now, with its servers replaced and the rest as it
    /// was, signed and sent out. Returns the list after it; nothing is
    /// sent when it says so already.
    ///
    /// With no list anywhere, a first one is only written if `first_list`
    /// says so; otherwise that is the error, and nothing is sent.
    pub async fn set_media_servers(
        &self,
        signer: &Signer,
        account: PublicKey,
        servers: &[Url],
        first_list: bool,
    ) -> Result<Option<Event>, ListError> {
        let list = self.list_to_change(Kind::BlossomServerList, account).await.map_err(ListError::Fetch)?;
        let Some(unsigned) = blossom::server_list(list.as_ref(), servers, Timestamp::now()) else {
            return Ok(list);
        };
        if list.is_none() && !first_list {
            return Err(ListError::NoList);
        }
        let sent = self.sign_and_publish(signer, account, unsigned).await.map_err(ListError::Publish)?;
        Ok(Some(sent))
    }

    /// How every relay this is connected to has been doing: the account's
    /// own, and other people's that are in their pool now. A relay that
    /// is in both counts as the account's own.
    pub async fn relay_use(&self) -> HashMap<RelayUrl, RelayUse> {
        let mut in_use = HashMap::new();
        for pool in [&self.others, &self.client] {
            for (url, relay) in pool.relays().await {
                let stats = relay.stats();
                let doing = RelayUse {
                    connected: matches!(relay.status(), RelayStatus::Connected | RelayStatus::Sleeping),
                    received: stats.bytes_received(),
                    sent: stats.bytes_sent(),
                    attempts: stats.attempts(),
                    succeeded: stats.success(),
                    latency: stats.latency(),
                };
                in_use.insert(url, doing);
            }
        }
        in_use
    }

    /// Go by these of the account's relays from now on: `lookup`, where
    /// profiles and relay lists that its own relays don't have are looked
    /// up, and `blocked`, which are never connected to on anyone's word.
    /// Relay lists are looked for again when there are other relays to
    /// look on.
    pub fn use_listed(&self, lookup: Vec<RelayUrl>, blocked: Vec<RelayUrl>) {
        let mut reached = self.reached();
        if reached.lookup != lookup {
            reached.lists_asked.clear();
            reached.lookup = lookup;
        }
        reached.blocked = blocked.into_iter().collect();
    }

    /// What the relays that look things up send for `filters`, beside
    /// what the account's own have: those of them that are not its own,
    /// which were asked. Nothing, and never an error, when there are
    /// none, or none answers.
    async fn ask_lookup(&self, filters: Vec<Filter>) -> Vec<Event> {
        let in_use = self.in_use();
        let relays: Vec<RelayUrl> = self.reached().lookup.iter().filter(|relay| !in_use.contains(relay)).cloned().collect();
        if relays.is_empty() || filters.is_empty() {
            return Vec::new();
        }
        let asks = self.connected(relays.into_iter().map(|relay| (relay, filters.clone())).collect()).await;
        if asks.is_empty() {
            return Vec::new();
        }
        let asked = asks.len();
        let (events, answered, _) = self.gather(Pool::Others, asks, REACH_TIMEOUT).await;
        tracing::debug!("{} event(s) looked up on {answered} of {asked} relay(s)", events.len());
        events
    }

    /// The profiles of `authors` that are already in the store.
    pub async fn cached_profiles(&self, authors: Vec<PublicKey>) -> Vec<(PublicKey, Profile)> {
        let filter = Filter::new().kind(Kind::Metadata).authors(authors);
        match self.client.database().query(filter).await {
            Ok(events) => newest_profiles(events),
            Err(e) => {
                tracing::warn!("profiles could not be read from the store: {e}");
                Vec::new()
            }
        }
    }

    /// The profiles of `authors`, after asking the relays for them. As with
    /// a contact list, what the relays send is kept in the store, which only
    /// ever keeps the newest, and the answer is read back from there: a
    /// relay that is behind doesn't undo a newer profile already seen.
    pub async fn fetch_profiles(&self, authors: Vec<PublicKey>) -> Vec<(PublicKey, Profile)> {
        // Many at once, when it is everyone the account follows: in
        // filters no relay finds too long.
        let asking = |chunk: &[PublicKey]| Filter::new().kind(Kind::Metadata).authors(chunk.iter().copied());
        let fetched = match self.fetch(authors.chunks(AUTHORS_PER_FILTER).map(asking).collect()).await {
            Ok(events) => newest_profiles(events),
            Err(e) => {
                tracing::warn!("profiles could not be fetched: {e:?}");
                return Vec::new();
            }
        };
        let mut profiles: HashMap<PublicKey, Profile> = fetched.into_iter().collect();
        profiles.extend(self.cached_profiles(authors).await);
        profiles.into_iter().collect()
    }

    /// The profiles of those of `people` that the account's own relays
    /// don't have, after asking the relays those people write to. Asked
    /// for beside [`Self::fetch_profiles`], which answers sooner for most:
    /// who is still missing is seen once the relay lists are known, by
    /// when the account's own relays have had their say.
    pub async fn fetch_profiles_where_written(&self, people: Vec<PublicKey>) -> Vec<(PublicKey, Profile)> {
        self.relays_of(&people, Listed::Write, true).await;
        let known: HashSet<PublicKey> =
            self.cached_profiles(people.clone()).await.into_iter().map(|(person, _)| person).collect();
        let missing: Vec<PublicKey> = people.into_iter().filter(|person| !known.contains(person)).collect();
        let profiles_of = |people: &[PublicKey]| -> Vec<Filter> {
            let asking = |chunk: &[PublicKey]| Filter::new().kind(Kind::Metadata).authors(chunk.iter().copied());
            people.chunks(AUTHORS_PER_FILTER).map(asking).collect()
        };
        // Where they write, and where everyone's profile is looked up.
        let theirs = self.ask_their_relays(&missing, Listed::Write, true, profiles_of);
        let (theirs, looked_up) = join(theirs, self.ask_lookup(profiles_of(&missing))).await;
        if theirs.is_empty() && looked_up.is_empty() {
            return Vec::new();
        }
        self.cached_profiles(missing).await
    }
}

/// What somebody's lists say of them, for their profile: who they
/// follow, and which relays they list. Each is `None` where they have no
/// such list, as far as was found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersonLists {
    /// Who their contact list (kind 3) follows, each once, in its order.
    pub following: Option<Vec<PublicKey>>,
    /// The relays their relay list (NIP-65) names, with what each is for.
    pub relays: Option<Vec<ListedRelay>>,
}

impl PersonLists {
    /// What the contact list `contacts` and the relay list `relays` say.
    fn of(contacts: Option<&Event>, relays: Option<&Event>) -> Self {
        Self { following: contacts.map(contacts::followed), relays: relays.map(outbox::listed_relays) }
    }
}

/// What a client says of itself in the newest of `events`, which are its
/// handler events (NIP-89): read as a profile is, since that is how it is
/// written. `None` if there are none.
fn newest_handler(events: Vec<Event>) -> Option<Profile> {
    events.into_iter().max_by_key(|event| event.created_at).map(|event| Profile::from_content(&event.content))
}

#[cfg(test)]
mod tests {
    use super::{
        AUTHORS_PER_FILTER, FetchError, FollowError, ListError, NostrService, PublishError, Reach, Source, feed_filters, newest,
        newest_profiles, says_no_for_good,
    };
    use crate::drafts::Draft;
    use crate::nostr::account::testing::{Approves, with_remote_signer_for};
    use crate::nostr::account::{SignError, Signer};
    use crate::nostr::article::{ARTICLE_KIND, CLASSIFIED_KIND};
    use crate::nostr::blossom;
    use crate::nostr::bookmarks::{self, Bookmarks, PrivateTags};
    use crate::nostr::compose;
    use crate::nostr::compose::{Highlighted, Target};
    use crate::nostr::content::{FEED_NOTE_MAX_CHARS, Segment};
    use crate::nostr::engagement::{self, Engagement, Reaction};
    use crate::nostr::feed::Listing;
    use crate::nostr::kept_drafts::DRAFT_KIND;
    use crate::nostr::models::{HANDLER_KIND, HandlerAddress, Note, Profile, ReplyTo};
    use crate::nostr::outbox::Whereabouts;
    use crate::nostr::relay_lists::{Kept, RelayLists, Section};
    use crate::nostr::search::{Found, SearchFor};
    use nostr_connect::prelude::{Nip04, Nip44};
    use nostr_sdk::prelude::{
        Event, EventBuilder, EventId, Filter, FinalizeEvent, Keys, Kind, LocalRelay, MachineReadablePrefix, Nip19Coordinate,
        Nip19Event, PublicKey, QueryPolicy, QueryPolicyResult, RelayUrl, Tag, Timestamp, ToBech32, Url, WritePolicy,
        WritePolicyResult,
    };
    use std::collections::{HashMap, HashSet};
    use std::future::Future;
    use std::net::SocketAddr;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    fn people(count: usize) -> Vec<PublicKey> {
        (0..count).map(|_| Keys::generate().public_key()).collect()
    }

    /// A note saying `text`, written at `at`, with the `e` tags `(id,
    /// marker)`, an empty marker being none.
    fn note(text: &str, at: u64, tags: &[(EventId, &str)]) -> Event {
        let tags = tags.iter().map(|(id, marker)| match *marker {
            "" => Tag::parse(["e", &id.to_hex()]).unwrap(),
            marker => Tag::parse(["e", &id.to_hex(), "", marker]).unwrap(),
        });
        EventBuilder::new(Kind::TextNote, text)
            .tags(tags)
            .custom_created_at(Timestamp::from_secs(at))
            .finalize(&Keys::generate())
            .unwrap()
    }

    /// What the store knows of the thread of `focused` when it holds
    /// `events`: the ids, sorted, and how many characters the focused note
    /// shows.
    fn thread_in_store(name: &str, events: &[Event], focused: EventId) -> (Vec<EventId>, usize) {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let notes = runtime.block_on(async {
            let service = NostrService::open(path.clone(), Vec::new()).await.unwrap();
            for event in events {
                service.client.database().save_event(event).await.unwrap();
            }
            service.thread(Source::Store, focused, &Whereabouts::default()).await.unwrap()
        });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&path);

        let shown = notes.iter().find(|note| note.id == focused).map_or(0, |note| note.content.line_chars.iter().sum::<usize>());
        let mut ids: Vec<EventId> = notes.iter().map(|note| note.id).collect();
        ids.sort();
        (ids, shown)
    }

    fn sorted(mut ids: Vec<EventId>) -> Vec<EventId> {
        ids.sort();
        ids
    }

    #[test]
    fn a_thread_is_the_root_what_names_it_and_what_names_those() {
        let long = "word ".repeat(FEED_NOTE_MAX_CHARS);
        let root = note("it starts", 100, &[]);
        let first = note("an answer", 200, &[(root.id, "root")]);
        let focused = note(&long, 300, &[(root.id, "root"), (first.id, "reply")]);
        // Tags only the note it answers, as some clients do.
        let deeper = note("an answer to the answer", 400, &[(focused.id, "")]);
        // Cites a note of the thread without answering anything.
        let citing = note("look at this", 450, &[(first.id, "mention")]);
        let elsewhere = note("another conversation", 500, &[]);
        let events = [root.clone(), first.clone(), focused.clone(), deeper.clone(), citing, elsewhere];

        let (ids, shown) = thread_in_store("thread", &events, focused.id);

        assert_eq!(ids, sorted(vec![root.id, first.id, focused.id, deeper.id]));
        assert_eq!(shown, long.trim().chars().count(), "the note the thread is for shows in full");
    }

    #[test]
    fn a_thread_reaches_for_the_parents_that_nothing_else_brought() {
        // The parent names a root of its own, which nobody has; the focused
        // note names another. Only the walk up from the note finds the parent.
        let (lost_root, other_root) = (EventId::from_byte_array([1; 32]), EventId::from_byte_array([2; 32]));
        let parent = note("the parent", 100, &[(lost_root, "root")]);
        let focused = note("the note", 200, &[(other_root, "root"), (parent.id, "reply")]);

        let (ids, _) = thread_in_store("parents", &[parent.clone(), focused.clone()], focused.id);

        assert_eq!(ids, sorted(vec![parent.id, focused.id]));
    }

    #[test]
    fn a_thread_of_comments_is_what_they_are_about_and_the_comments_under_it() {
        let keys = Keys::generate();
        let at = |builder: EventBuilder, at: u64| builder.custom_created_at(Timestamp::from_secs(at)).finalize(&keys).unwrap();
        let comment = |text: &str, on: &Event, when: u64| at(compose::build(text, Some(on), keys.public_key()), when);

        let picture = at(EventBuilder::new(Kind::Custom(20), "a heron"), 100);
        let first = comment("what a bird", &picture, 200);
        let answer = comment("isn't it", &first, 300);
        let other = comment("lovely", &picture, 400);
        let elsewhere = note("another conversation", 500, &[]);
        let events = [picture.clone(), first.clone(), answer.clone(), other.clone(), elsewhere];

        // Opened for the answer to a comment: the picture, both comments on
        // it, and the answer.
        let (ids, _) = thread_in_store("comments", &events, answer.id);
        assert_eq!(ids, sorted(vec![picture.id, first.id, answer.id, other.id]));
    }

    /// A relay that takes nothing.
    #[derive(Debug)]
    struct TakesNothing;

    impl WritePolicy for TakesNothing {
        fn admit_event<'a>(
            &'a self,
            _event: &'a Event,
            _addr: &'a SocketAddr,
        ) -> Pin<Box<dyn Future<Output = WritePolicyResult> + Send + 'a>> {
            Box::pin(async { WritePolicyResult::reject(MachineReadablePrefix::Blocked, "not here") })
        }
    }

    /// Publish a note to a relay in this process, which takes it or (with
    /// `refusing`) doesn't. Returns what publishing said, and whether the
    /// store has the note afterwards.
    fn publish_to_a_relay(name: &str, refusing: bool) -> (Result<usize, PublishError>, bool) {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let outcome = runtime.block_on(async {
            let builder = LocalRelay::builder();
            let relay = if refusing { builder.write_policy(TakesNothing).build() } else { builder.build() };
            relay.run().await.unwrap();
            let service = NostrService::open(path.clone(), vec![relay.url().await.to_string()]).await.unwrap();

            let event = note("hello", 100, &[]);
            let result = service.publish(&event).await;
            let stored = service.stored_event(event.id).await.is_some();
            relay.shutdown();
            (result, stored)
        });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&path);
        outcome
    }

    #[test]
    fn what_was_made_of_a_note_is_counted_from_the_store_which_the_relays_fill() {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-engagement", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (me, about) = (Keys::generate(), note("it starts", 100, &[]));
        let (before, after) = runtime.block_on(async {
            let relay = LocalRelay::builder().build();
            relay.run().await.unwrap();
            let like = |keys: &Keys| EventBuilder::new(Kind::Reaction, "+").tag(Tag::event(about.id)).finalize(keys).unwrap();
            let repost = engagement::repost(&about, None).finalize(&me).unwrap();
            for event in
                [about.clone(), note("an answer", 200, &[(about.id, "root")]), like(&me), like(&Keys::generate()), repost]
            {
                relay.add_event(event).await.unwrap();
            }
            let service = NostrService::open(path.clone(), vec![relay.url().await.to_string()]).await.unwrap();

            let url = relay.url().await;
            let ask = |source| service.standing(source, vec![about.id], Some(me.public_key()));
            let before = ask(Source::Store).await.unwrap();
            let after = ask(Source::Relays).await.unwrap();
            assert_eq!(ask(Source::Store).await.unwrap(), after, "what the relays sent is the store's now");
            relay.shutdown();
            assert_eq!(after.seen_on, HashMap::from([(about.id, vec![url])]), "the relay that has the note said so");
            (before, after)
        });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&path);

        assert_eq!(before.engagement.get(&about.id), Some(&Engagement::default()), "nothing known yet");
        assert!(before.seen_on.is_empty(), "and seen nowhere: no relay was asked");
        assert_eq!(
            after.engagement.get(&about.id),
            Some(&Engagement { replies: 1, reposts: 1, reposted: true, likes: 2, reaction: Some(Reaction::Like), zap_sats: 0 })
        );
    }

    #[test]
    fn a_page_comes_with_the_notes_its_notes_quote_and_the_store_keeps_them() {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-quotes", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (me, them) = (Keys::generate(), Keys::generate());
        let at = |builder: EventBuilder, keys: &Keys, at: u64| {
            builder.custom_created_at(Timestamp::from_secs(at)).finalize(keys).unwrap()
        };
        let address = |event: &Event| format!("nostr:{}", event.id.to_bech32().unwrap());
        // A chain of quotes, three notes long under the note of mine: the
        // custom, the note that passed it on, and the one that did so again.
        let innermost = at(EventBuilder::new(Kind::TextNote, "where it started"), &them, 70);
        let inner = at(EventBuilder::new(Kind::TextNote, format!("the custom {}", address(&innermost))), &them, 80);
        // A note, a picture (which is no note a row shows), and a note
        // nobody has; and a note of mine that quotes all three.
        let quoted = at(EventBuilder::new(Kind::TextNote, format!("worth a second look {}", address(&inner))), &them, 100);
        let picture = at(EventBuilder::new(Kind::Custom(20), "a heron"), &them, 110);
        let lost = at(EventBuilder::new(Kind::TextNote, "nobody kept this"), &them, 120);
        let text = format!("look {} {} {}", address(&quoted), address(&picture), address(&lost));
        let quoting = at(EventBuilder::new(Kind::TextNote, text), &me, 200);

        let (before, fetched, cached, thread) = runtime.block_on(async {
            let relay = LocalRelay::builder().build();
            relay.run().await.unwrap();
            for event in [innermost.clone(), inner.clone(), quoted.clone(), picture.clone(), quoting.clone()] {
                relay.add_event(event).await.unwrap();
            }
            let service = NostrService::open(path.clone(), vec![relay.url().await.to_string()]).await.unwrap();
            let authors = [me.public_key()];

            // The store has the note already, and not what it quotes.
            service.client.database().save_event(&quoting).await.unwrap();
            let before = service.cached_feed(Listing::Notes, &authors, 50).await.unwrap();
            let fetched = service.fetch_feed(Listing::Notes, &authors, None, 50).await.unwrap().notes;
            // The relays are gone: what they sent is the store's now.
            relay.shutdown();
            let cached = service.cached_feed(Listing::Notes, &authors, 50).await.unwrap();
            let thread = service.thread(Source::Store, quoting.id, &Whereabouts::default()).await.unwrap();
            (before, fetched, cached, thread)
        });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&path);

        let quoted_by = |notes: &[Note]| -> Vec<EventId> {
            assert_eq!(notes.iter().map(|note| note.id).collect::<Vec<_>>(), [quoting.id]);
            notes[0].quoted.iter().map(|note| note.id).collect()
        };
        assert!(quoted_by(&before).is_empty(), "the store alone has nothing to show for them");
        assert_eq!(quoted_by(&fetched), [quoted.id], "the note; not the picture, and not what nobody has");
        assert_eq!(quoted_by(&cached), [quoted.id]);
        assert_eq!(quoted_by(&thread), [quoted.id]);
        assert_eq!(fetched[0].content.quotes.len(), 3, "all three are named, and two show as links");

        // The note quoted comes with the note it quotes, and that one
        // without: two notes deep, and the third is a link.
        for notes in [&fetched, &cached, &thread] {
            let first = &notes[0].quoted[0];
            assert_eq!(first.quoted.iter().map(|note| note.id).collect::<Vec<_>>(), [inner.id]);
            assert!(first.quoted[0].quoted.is_empty(), "no deeper");
            assert_eq!(first.quoted[0].content.quotes.iter().map(|quote| quote.id).collect::<Vec<_>>(), [innermost.id]);
        }
    }

    #[test]
    fn a_note_is_seen_on_the_relays_that_have_it_and_on_those_that_took_it() {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-seen", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let keys = Keys::generate();
        let at = |text: &str, at: u64| {
            EventBuilder::new(Kind::TextNote, text).custom_created_at(Timestamp::from_secs(at)).finalize(&keys).unwrap()
        };
        let (everywhere, on_one, mine) = (at("on both", 300), at("on the first", 200), at("just written", 400));
        let (first, second, feed, seen) = runtime.block_on(async {
            let (first, second) = (LocalRelay::builder().build(), LocalRelay::builder().build());
            first.run().await.unwrap();
            second.run().await.unwrap();
            first.add_event(everywhere.clone()).await.unwrap();
            first.add_event(on_one.clone()).await.unwrap();
            second.add_event(everywhere.clone()).await.unwrap();
            let urls = (first.url().await, second.url().await);
            let service = NostrService::open(path.clone(), vec![urls.0.to_string(), urls.1.to_string()]).await.unwrap();

            // A page of the feed says where its notes are; and publishing
            // a note, which relays took it.
            let feed = service.fetch_feed(Listing::Notes, &[keys.public_key()], None, 50).await.unwrap().notes;
            service.publish(&mine).await.unwrap();
            let seen = service.seen_on(&[everywhere.id, on_one.id, mine.id, EventId::from_byte_array([9; 32])]);
            first.shutdown();
            second.shutdown();
            (urls.0, urls.1, feed, seen)
        });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&path);

        let ids: Vec<EventId> = feed.iter().map(|note| note.id).collect();
        assert_eq!(ids, [everywhere.id, on_one.id], "each note once, newest first, whoever sent it");
        let on = |id: EventId| {
            let mut relays = seen.get(&id).cloned().unwrap_or_default();
            relays.sort();
            relays
        };
        let mut both = vec![first.clone(), second];
        both.sort();
        assert_eq!(on(everywhere.id), both);
        assert_eq!(on(on_one.id), [first]);
        assert_eq!(on(mine.id), both);
        assert_eq!(seen.len(), 3, "a note nobody sent is seen nowhere");
    }

    #[test]
    fn the_relay_that_has_an_event_is_the_one_pointed_at() {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-holder", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (held, missing) = (note("here", 100, &[]), note("nowhere", 200, &[]));
        let (with, without, holder, nobody) = runtime.block_on(async {
            let (with, without) = (LocalRelay::builder().build(), LocalRelay::builder().build());
            with.run().await.unwrap();
            without.run().await.unwrap();
            with.add_event(held.clone()).await.unwrap();
            let urls = (with.url().await, without.url().await);
            let service = NostrService::open(path.clone(), vec![urls.1.to_string(), urls.0.to_string()]).await.unwrap();

            let found = (service.relay_holding(held.id).await, service.relay_holding(missing.id).await);
            with.shutdown();
            without.shutdown();
            (urls.0, urls.1, found.0, found.1)
        });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&path);

        assert_ne!(with, without);
        assert_eq!(holder, Some(with));
        assert_eq!(nobody, None);
    }

    #[test]
    fn the_receipt_of_a_zap_is_waited_for_and_then_counted() {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-receipt", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let about = note("it starts", 100, &[]);
        let zapped = crate::nostr::zap::Zapped { recipient: about.pubkey, note: Some(about.id) };
        let receipt = |invoice: &str| {
            EventBuilder::new(Kind::ZapReceipt, "")
                .tags([Tag::event(about.id), Tag::custom("bolt11", [invoice])])
                .finalize(&Keys::generate())
                .unwrap()
        };
        let (paid, counted) = runtime.block_on(async {
            let relay = LocalRelay::builder().build();
            relay.run().await.unwrap();
            // Someone else's zap of the same note is there already.
            relay.add_event(receipt("lnbc10u1theirs")).await.unwrap();
            let service = NostrService::open(path.clone(), vec![relay.url().await.to_string()]).await.unwrap();

            let waiting =
                tokio::time::timeout(Duration::from_secs(10), service.await_zap_receipt(zapped, "lnbc210n1mine".into()));
            let paying = async {
                tokio::time::sleep(Duration::from_millis(500)).await;
                // As a wallet service may write it: in capitals.
                assert!(relay.notify_event(receipt("LNBC210N1MINE")));
            };
            let (paid, ()) = tokio::join!(waiting, paying);
            let counted = service.standing(Source::Store, vec![about.id], None).await.unwrap().engagement;

            // A zap of somebody, for no note of theirs: its receipt
            // names them alone, and is told by its invoice likewise.
            let person = crate::nostr::zap::Zapped { recipient: about.pubkey, note: None };
            let theirs = |invoice: &str| {
                EventBuilder::new(Kind::ZapReceipt, "")
                    .tags([Tag::public_key(about.pubkey), Tag::custom("bolt11", [invoice])])
                    .finalize(&Keys::generate())
                    .unwrap()
            };
            relay.add_event(theirs("lnbc10u1another")).await.unwrap();
            let waiting =
                tokio::time::timeout(Duration::from_secs(10), service.await_zap_receipt(person, "lnbc500n1tothem".into()));
            let paying = async {
                tokio::time::sleep(Duration::from_millis(500)).await;
                assert!(relay.notify_event(theirs("lnbc500n1tothem")));
            };
            let (paid_them, ()) = tokio::join!(waiting, paying);
            assert_eq!(paid_them, Ok(true), "the receipt of a zap that is for no note");
            relay.shutdown();
            (paid, counted)
        });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&path);

        assert_eq!(paid, Ok(true), "the receipt for this invoice, not the one that was there");
        assert_eq!(counted.get(&about.id).map(|engagement| engagement.zap_sats), Some(1_021), "both are in the store");
    }

    #[test]
    fn a_published_event_is_kept_once_a_relay_took_it() {
        assert_eq!(publish_to_a_relay("published", false), (Ok(1), true));
    }

    #[test]
    fn an_event_no_relay_took_is_not_kept_and_says_why() {
        let (result, stored) = publish_to_a_relay("refused", true);
        match result {
            Err(PublishError::Refused(reason)) => assert!(reason.contains("not here"), "{reason}"),
            other => panic!("refused, not {other:?}"),
        }
        assert!(!stored, "nobody else can see it: the store doesn't show it either");
    }

    #[test]
    fn notes_named_by_id_come_in_the_order_they_were_named_from_the_store_or_the_relays() {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-listed", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let address = |event: &Event| format!("nostr:{}", event.id.to_bech32().unwrap());
        let (kept, far) = (note("in the store", 100, &[]), note("on the relay", 200, &[]));
        let quoting = EventBuilder::new(Kind::TextNote, format!("on the relay too, quoting {}", address(&far)))
            .custom_created_at(Timestamp::from_secs(300))
            .finalize(&Keys::generate())
            .unwrap();
        let picture = EventBuilder::new(Kind::Custom(20), "a heron").finalize(&Keys::generate()).unwrap();
        let lost = note("nobody kept this", 400, &[]);

        let (listed, again) = runtime.block_on(async {
            let relay = LocalRelay::builder().build();
            relay.run().await.unwrap();
            for event in [far.clone(), quoting.clone(), picture.clone()] {
                relay.add_event(event).await.unwrap();
            }
            let service = NostrService::open(path.clone(), vec![relay.url().await.to_string()]).await.unwrap();
            service.client.database().save_event(&kept).await.unwrap();

            let ids: Vec<(EventId, Whereabouts)> =
                [quoting.id, lost.id, kept.id, picture.id, far.id].map(|id| (id, Whereabouts::default())).to_vec();
            let listed = service.notes_listed(ids.clone()).await;
            // The relay is gone: what it sent is the store's now.
            relay.shutdown();
            (listed, service.notes_listed(ids).await)
        });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&path);

        // The one nobody has and the one that is no note are left out.
        let ids = |notes: &[Note]| notes.iter().map(|note| note.id).collect::<Vec<_>>();
        assert_eq!(ids(&listed), [quoting.id, kept.id, far.id]);
        assert_eq!(ids(&listed[0].quoted), [far.id], "with what it quotes");
        assert_eq!(ids(&again), ids(&listed));
    }

    /// Run `test` with `count` relays in this process and a client whose
    /// own relay is the first of them. It takes anyone's word for a relay,
    /// since none of these is on the open internet, and reaches for `cap`
    /// of other people's at a time.
    fn with_relays<F: Future<Output = ()>>(
        name: &str,
        count: usize,
        cap: usize,
        test: impl FnOnce(NostrService, Vec<LocalRelay>, Vec<RelayUrl>) -> F,
    ) {
        with_relays_reaching(name, count, Reach { cap, accepts: |_| true, ..Reach::default() }, test);
    }

    /// As [`with_relays`], reaching as far as `reach` says.
    fn with_relays_reaching<F: Future<Output = ()>>(
        name: &str,
        count: usize,
        reach: Reach,
        test: impl FnOnce(NostrService, Vec<LocalRelay>, Vec<RelayUrl>) -> F,
    ) {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let mut relays = Vec::new();
            let mut urls = Vec::new();
            for _ in 0..count {
                let relay = LocalRelay::builder().build();
                relay.run().await.unwrap();
                urls.push(relay.url().await);
                relays.push(relay);
            }
            let service = NostrService::open_reaching(path.clone(), vec![urls[0].to_string()], reach).await.unwrap();
            tokio::time::timeout(Duration::from_secs(60), test(service, relays.clone(), urls)).await.unwrap();
            for relay in relays {
                relay.shutdown();
            }
        });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&path);
    }

    /// The relay list of `keys`: the relays it writes to, and those it reads.
    fn relay_list(keys: &Keys, write: &[&RelayUrl], read: &[&RelayUrl]) -> Event {
        let marked = |relays: &[&RelayUrl], marker: &str| -> Vec<Tag> {
            relays.iter().map(|relay| Tag::parse(["r", relay.as_str(), marker]).unwrap()).collect()
        };
        EventBuilder::new(Kind::RelayList, "")
            .tags(marked(write, "write").into_iter().chain(marked(read, "read")))
            .finalize(keys)
            .unwrap()
    }

    /// A note by `keys`, written at `at`, with `tags`.
    fn note_by(keys: &Keys, text: &str, at: u64, tags: Vec<Tag>) -> Event {
        EventBuilder::new(Kind::TextNote, text).tags(tags).custom_created_at(Timestamp::from_secs(at)).finalize(keys).unwrap()
    }

    /// Whether the relay at `relay` has the event `id`, asked by a client
    /// of its own.
    async fn holds(relay: &RelayUrl, id: EventId) -> bool {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-holds-{}", std::process::id(), id.to_hex()));
        let _ = std::fs::remove_dir_all(&path);
        let asking = NostrService::open(path.clone(), vec![relay.to_string()]).await.unwrap();
        let held = asking.events(Source::Relays, vec![Filter::new().id(id)]).await.is_ok_and(|events| !events.is_empty());
        let _ = std::fs::remove_dir_all(&path);
        held
    }

    fn ids(notes: &[Note]) -> Vec<EventId> {
        notes.iter().map(|note| note.id).collect()
    }

    #[test]
    fn a_note_the_store_let_go_of_is_asked_of_the_relays_again() {
        with_relays("swept-note", 2, 20, async |service, relays, urls| {
            let (me, near, far) = (Keys::generate(), Keys::generate(), Keys::generate());
            let here = note_by(&near, "on my relay", 300, vec![]);
            let there = note_by(&far, "on theirs", 200, vec![]);
            relays[0].add_event(relay_list(&far, &[&urls[1]], &[])).await.unwrap();
            relays[0].add_event(here.clone()).await.unwrap();
            relays[1].add_event(there.clone()).await.unwrap();
            let authors = [near.public_key(), far.public_key()];
            assert_eq!(service.fetch_feed(Listing::Notes, &authors, None, 50).await.unwrap().notes.len(), 2);

            // Swept, neither is in the store, and each is found again
            // where it is: on the account's relay, and where its author
            // writes.
            let swept = service.sweep(me.public_key(), &std::collections::HashSet::new(), Timestamp::from_secs(1_000)).await;
            assert_eq!(swept, Ok(2));
            assert!(service.stored_event(here.id).await.is_none() && service.stored_event(there.id).await.is_none());
            assert_eq!(service.event(here.id, near.public_key()).await, Some(here));
            assert_eq!(service.event(there.id, far.public_key()).await, Some(there.clone()));
            // What the relays sent is the store's again.
            assert_eq!(service.stored_event(there.id).await, Some(there));
            assert_eq!(service.event(id(9), far.public_key()).await, None);
        });
    }

    #[test]
    fn what_somebody_reposted_is_listed_once_as_they_reposted_it() {
        with_relays("reposts", 2, 20, async |service, relays, urls| {
            let (friend, other, stranger) = (Keys::generate(), Keys::generate(), Keys::generate());
            let repost_at = |event: &Event, by: &Keys, at: u64| {
                engagement::repost(event, None).custom_created_at(Timestamp::from_secs(at)).finalize(by).unwrap()
            };
            // A note of a stranger's that two of those followed reposted,
            // each carrying it; one of the friend's own, reposted by the
            // other; one that is reposted by name alone and is on
            // another relay; and one nobody has.
            let carried = note_by(&stranger, "worth passing on", 100, vec![]);
            let own = note_by(&friend, "my own", 150, vec![]);
            let named = note_by(&stranger, "only named", 120, vec![]);
            let gone = note_by(&stranger, "nobody kept this", 110, vec![]);
            let naming = |event: &Event, by: &Keys, at: u64| {
                let tags = [Tag::parse(["e", &event.id.to_hex(), urls[1].as_str()]).unwrap(), Tag::public_key(event.pubkey)];
                EventBuilder::new(Kind::Repost, "").tags(tags).custom_created_at(Timestamp::from_secs(at)).finalize(by).unwrap()
            };
            let reposts = [
                repost_at(&carried, &friend, 300),
                repost_at(&carried, &other, 400),
                repost_at(&own, &other, 350),
                naming(&named, &friend, 250),
                naming(&gone, &friend, 200),
            ];
            for event in reposts.iter().chain([&own]) {
                relays[0].add_event(event.clone()).await.unwrap();
            }
            relays[1].add_event(named.clone()).await.unwrap();

            let authors = [friend.public_key(), other.public_key()];
            let page = service.fetch_feed(Listing::Notes, &authors, None, 50).await.unwrap();
            // Newest first by when each was reposted; each note once, as
            // the newest that lists it does: the other's repost, and not
            // the friend's earlier one, nor the note for itself.
            assert_eq!(ids(&page.notes), [carried.id, own.id, named.id]);
            let by: Vec<_> = page.notes.iter().map(|note| note.repost.as_ref().map(|repost| (repost.by, repost.at))).collect();
            assert_eq!(by, [Some((other.public_key(), 400)), Some((other.public_key(), 350)), Some((friend.public_key(), 250))]);
            // Whoever else reposted it is named with whoever it is listed
            // for: the friend, with the other, and nobody with the rest.
            let also: Vec<_> = page.notes.iter().map(|note| note.repost.as_ref().map(|repost| repost.also.clone())).collect();
            assert_eq!(also, [Some(vec![friend.public_key()]), Some(vec![]), Some(vec![])]);
            // The note is its author's still, written when it was.
            assert_eq!((page.notes[0].author, page.notes[0].created_at), (stranger.public_key(), 100));
            assert_eq!(page.notes[0].listed_at(), 400);
            // The page reaches back to the oldest of what it was made
            // of, which brought no note; and it is not a full one.
            assert_eq!((page.reaches_back_to, page.full), (Some(150), false));

            // What a repost carried is in the store, as any note
            // received is; and what was only named is, once found.
            assert!(service.stored_event(carried.id).await.is_some());
            assert!(service.stored_event(named.id).await.is_some());
            // The store alone gives the same page.
            let cached = service.cached_feed(Listing::Notes, &authors, 50).await.unwrap();
            assert_eq!(ids(&cached), [carried.id, own.id, named.id]);
            let listed_for = cached[0].repost.as_ref().map(|repost| repost.everyone().collect::<Vec<_>>());
            assert_eq!(listed_for, Some(vec![other.public_key(), friend.public_key()]));

            // A passage one of them marked in something they read (NIP-84)
            // is listed as their notes are, with the note it is from.
            let tags = vec![Tag::event(carried.id), Tag::custom("comment", ["this, exactly"])];
            let marked = EventBuilder::new(Kind::Highlight, "worth passing")
                .tags(tags)
                .custom_created_at(Timestamp::from_secs(500))
                .finalize(&friend)
                .unwrap();
            relays[0].add_event(marked.clone()).await.unwrap();
            let page = service.fetch_feed(Listing::Notes, &authors, None, 50).await.unwrap().notes;
            assert_eq!(page[0].id, marked.id);
            assert_eq!(page[0].content.highlight.as_ref().map(|passage| passage.text.as_str()), Some("worth passing"));
            assert_eq!(page[0].quoted(carried.id).map(|quoted| quoted.id), Some(carried.id), "what it is from is under it");
            assert!(!page[0].is_reply(), "it answers nothing: it is among the notes");
            // The rest of the list is as it was: the note it is from is
            // under it, and in its own place as well.
            assert_eq!(ids(&page), [marked.id, carried.id, own.id, named.id]);
        });
    }

    #[test]
    fn notes_are_read_from_the_relays_their_authors_write_to() {
        with_relays("outbox-feed", 3, 20, async |service, relays, urls| {
            let (near, far, nowhere) = (Keys::generate(), Keys::generate(), Keys::generate());
            // One writes to the account's own relay, one elsewhere, and
            // one has no relay list: all three lists are on the own relay.
            let here = note_by(&near, "on my relay", 300, vec![]);
            let there = note_by(&far, "on theirs", 200, vec![]);
            let older = note_by(&far, "on theirs, long ago", 100, vec![]);
            let lost = note_by(&nowhere, "on a relay nobody names", 250, vec![]);
            relays[0].add_event(relay_list(&near, &[&urls[0]], &[])).await.unwrap();
            relays[0].add_event(relay_list(&far, &[&urls[1]], &[])).await.unwrap();
            relays[0].add_event(here.clone()).await.unwrap();
            relays[1].add_event(there.clone()).await.unwrap();
            relays[1].add_event(older.clone()).await.unwrap();
            relays[2].add_event(lost.clone()).await.unwrap();

            let authors = [near.public_key(), far.public_key(), nowhere.public_key()];
            let page = service.fetch_feed(Listing::Notes, &authors, None, 50).await.unwrap().notes;
            assert_eq!(ids(&page), [here.id, there.id, older.id], "newest first, from wherever they are");
            // Each was seen on the relay that sent it.
            let seen = service.seen_on(&[here.id, there.id]);
            assert_eq!(seen.get(&here.id), Some(&vec![urls[0].clone()]));
            assert_eq!(seen.get(&there.id), Some(&vec![urls[1].clone()]));
            // Only the relay someone writes to is in the pool of other
            // people's, and the account's own pool is as it was.
            assert_eq!(service.others.relays().await.into_keys().collect::<Vec<_>>(), [urls[1].clone()]);
            assert_eq!(service.client.relays().await.len(), 1);

            // A page further back comes from there as well, and what came
            // is in the store.
            let before = service.fetch_feed(Listing::Notes, &authors, Some(150), 50).await.unwrap().notes;
            assert_eq!(ids(&before), [older.id]);
            assert!(service.stored_event(there.id).await.is_some());

            // With the own relay gone, their relays still answer: the
            // lists are in the store.
            relays[0].shutdown();
            tokio::time::sleep(Duration::from_millis(300)).await;
            let without = service.fetch_feed(Listing::Notes, &[far.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&without), [there.id, older.id]);
        });
    }

    #[test]
    fn what_the_relays_gave_of_a_list_is_known_to_be_all_there() {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-covered", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let relay = LocalRelay::builder().build();
            relay.run().await.unwrap();
            let (me, them) = (Keys::generate(), Keys::generate());
            let notes: Vec<Event> = [500, 400, 300, 200, 100].map(|at| note_by(&them, &format!("at {at}"), at, vec![])).to_vec();
            for note in &notes {
                relay.add_event(note.clone()).await.unwrap();
            }
            let authors = [them.public_key()];
            let service = NostrService::open(path.clone(), vec![relay.url().await.to_string()]).await.unwrap();
            assert_eq!(service.covered_back_from(&authors, 500), None, "nothing was asked yet");

            // The newest page: from its newest note down to where it
            // reaches. And the page before it, from where that was asked.
            let newest = service.fetch_feed(Listing::Notes, &authors, None, 2).await.unwrap();
            assert_eq!(ids(&newest.notes), [notes[0].id, notes[1].id]);
            assert_eq!(service.covered_back_from(&authors, 500), Some(400));
            assert_eq!(service.covered_back_from(&authors, 399), None);
            let older = service.fetch_feed(Listing::Notes, &authors, Some(400), 3).await.unwrap();
            assert_eq!(ids(&older.notes), [notes[1].id, notes[2].id, notes[3].id]);
            assert_eq!(service.covered_back_from(&authors, 500), Some(200));
            // Of anybody else's notes nothing is known.
            assert_eq!(service.covered_back_from(&[me.public_key()], 500), None);

            // The store gives the same pages, without the relays.
            relay.shutdown();
            let cached = service.cached_page(Listing::Notes, &authors, Some(400), 3).await.unwrap();
            assert_eq!(ids(&cached.notes), ids(&older.notes));
            assert_eq!((cached.reaches_back_to, cached.full), (Some(200), true));
            let end = service.cached_page(Listing::Notes, &authors, Some(199), 3).await.unwrap();
            assert_eq!((ids(&end.notes), end.reaches_back_to, end.full), (vec![], None, false));

            // It is known the next time, too.
            drop(service);
            let again = NostrService::open(path.clone(), Vec::new()).await.unwrap();
            assert_eq!(again.covered_back_from(&authors, 450), Some(200));
            // And not of what a sweep took out.
            let swept = again.sweep(me.public_key(), &HashSet::new(), Timestamp::from_secs(300)).await.unwrap();
            assert_eq!(swept, 2);
            assert_eq!(again.covered_back_from(&authors, 450), Some(301));
            assert_eq!(again.covered_back_from(&authors, 300), None);
        });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn where_a_video_was_left_is_known_the_next_time_and_goes_with_a_sweep() {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-watched", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let (first, second) = ("https://example.com/a.mp4", "https://example.com/b.mp4");
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let me = Keys::generate();
            let service = NostrService::open(path.clone(), Vec::new()).await.unwrap();
            assert_eq!(service.left_at(first), None);
            // Kept at once, before it is written down; and saying of one
            // that is kept nothing of that it is left nowhere is no news.
            assert!(service.note_left(&[(first.to_string(), Some(72.5)), (second.to_string(), None)], 200));
            assert_eq!(service.left_at(first), Some(72.5));
            assert!(!service.note_left(&[(second.to_string(), None)], 210));
            assert!(service.note_left(&[(second.to_string(), Some(15.0))], 400));
            service.write_watched().await;

            // It is known the next time.
            drop(service);
            let again = NostrService::open(path.clone(), Vec::new()).await.unwrap();
            assert_eq!((again.left_at(first), again.left_at(second)), (Some(72.5), Some(15.0)));
            // A sweep takes what was left at or before its limit, as it
            // takes the notes written then; and that is written down.
            again.sweep(me.public_key(), &HashSet::new(), Timestamp::from_secs(300)).await.unwrap();
            assert_eq!((again.left_at(first), again.left_at(second)), (None, Some(15.0)));
            drop(again);
            let last = NostrService::open(path.clone(), Vec::new()).await.unwrap();
            assert_eq!((last.left_at(first), last.left_at(second)), (None, Some(15.0)));
            // One that played out is kept nothing of.
            assert!(last.note_left(&[(second.to_string(), None)], 500));
            assert_eq!(last.left_at(second), None);
        });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn who_is_in_the_network_is_asked_of_the_relay_the_account_named() {
        use crate::nostr::trust::{Asking, CARD_KIND, PROVIDERS_KIND, Provider, Ranks, Unranked};

        with_relays("trust", 2, 20, async |service, relays, urls| {
            let (me, provider, ranked, low, unranked) =
                (Keys::generate(), Keys::generate(), Keys::generate(), Keys::generate(), Keys::generate());
            let tagged = |kind: Kind, tags: &[&[&str]], keys: &Keys| {
                let tags = tags.iter().map(|tag| Tag::parse(tag.iter().copied()).unwrap());
                EventBuilder::new(kind, "").tags(tags).finalize(keys).unwrap()
            };
            // The account's list is on its own relay, and names a provider
            // whose cards are on another.
            let by = provider.public_key().to_hex();
            let named = [&["30382:rank", by.as_str(), urls[1].as_str()][..]];
            relays[0].add_event(tagged(PROVIDERS_KIND, &named, &me)).await.unwrap();
            assert_eq!(service.trust_provider(me.public_key(), Source::Store).await.unwrap(), None);
            let found = service.trust_provider(me.public_key(), Source::Relays).await.unwrap();
            assert_eq!(found, Some(Provider { key: provider.public_key(), relay: urls[1].clone() }));
            assert_eq!(service.trust_provider(me.public_key(), Source::Store).await.unwrap(), found, "it is kept");
            let found = found.unwrap();
            // Somebody else has no such list.
            assert_eq!(service.trust_provider(ranked.public_key(), Source::Relays).await.unwrap(), None);

            // The provider has a card for two of three people; and
            // somebody else wrote one about the third, which is nothing.
            let card = |about: &Keys, rank: &str, by: &Keys| {
                tagged(CARD_KIND, &[&["d", &about.public_key().to_hex()], &["rank", rank]], by)
            };
            relays[1].add_event(card(&ranked, "90", &provider)).await.unwrap();
            relays[1].add_event(card(&low, "2", &provider)).await.unwrap();
            relays[1].add_event(card(&unranked, "99", &me)).await.unwrap();

            let people = [ranked.public_key(), low.public_key(), unranked.public_key()];
            // The store knows nothing until the relay was asked.
            assert_eq!(service.trust_ranks(&found, &people, Source::Store).await, Ranks::default());
            // One at a time: the relay of these tests, asked for the
            // cards about several people at once, looks for the first.
            let mut ranks = Ranks::default();
            for person in &people {
                ranks.extend(service.trust_ranks(&found, std::slice::from_ref(person), Source::Relays).await);
            }
            let in_network = |ranks: &Ranks| people.map(|person| ranks.in_network(&person));
            assert_eq!(in_network(&ranks), [Some(true), Some(false), Some(false)]);
            // Of nobody, nothing is asked.
            assert!(service.trust_ranks(&found, &[], Source::Relays).await.is_empty());

            // The cards it sent are in the store, which knows those two
            // from now on, all asked about at once. That it had none
            // for the third is kept beside the store, and written down
            // for the next time Avestruz runs.
            let stored = service.trust_ranks(&found, &people, Source::Store).await;
            assert_eq!(in_network(&stored), [Some(true), Some(false), Some(false)]);
            let now = Timestamp::now().as_secs();
            let written = Unranked::load(&service.unranked_path, now).await;
            assert_eq!(people.map(|person| written.has(&found.key, &person, now)), [false, false, true]);
            // Of somebody it was never asked about, nothing is known.
            let never = Keys::generate().public_key();
            assert_eq!(service.trust_ranks(&found, &[never], Source::Store).await.in_network(&never), None);

            // The provider comes to rank the third: asked again, the
            // relay says so, and they are no longer kept as unranked.
            relays[1].add_event(card(&unranked, "40", &provider)).await.unwrap();
            let third = [unranked.public_key()];
            assert_eq!(service.trust_ranks(&found, &third, Source::Relays).await.in_network(&third[0]), Some(true));
            assert_eq!(service.trust_ranks(&found, &third, Source::Store).await.in_network(&third[0]), Some(true));
            assert!(!Unranked::load(&service.unranked_path, now).await.has(&found.key, &third[0], now));
            let people = [ranked.public_key(), low.public_key(), never];
            let in_network = |ranks: &Ranks| people.map(|person| ranks.in_network(&person));
            // A conversation is asked about with those who wrote in it:
            // the relays have what started it, and the store alone an
            // answer to it, which no relay has any more.
            let stranger = Keys::generate();
            let started = note_by(&me, "what started it", 100, vec![]);
            let answer = note_by(&stranger, "an answer", 200, vec![Tag::parse(["e", &started.id.to_hex(), "", "root"]).unwrap()]);
            relays[0].add_event(started.clone()).await.unwrap();
            service.client.database().save_event(&started).await.unwrap();
            service.client.database().save_event(&answer).await.unwrap();
            let asking =
                Asking { provider: found.clone(), me: Some(me.public_key()), follows: HashSet::new(), ranks: Ranks::default() };
            let whereabouts = Whereabouts::default();
            // The store knows of no card of theirs, and says nothing.
            let (stored, ranks) = service.thread_with_ranks(Source::Store, started.id, &whereabouts, Some(&asking)).await;
            let mut both = ids(&stored.unwrap());
            both.sort();
            assert_eq!(both, sorted(vec![started.id, answer.id]));
            assert!(ranks.is_empty());
            // The relays send the note that started it and not the
            // answer, and whoever wrote the answer is asked about all
            // the same: the provider has no card for them.
            let (fetched, ranks) = service.thread_with_ranks(Source::Relays, started.id, &whereabouts, Some(&asking)).await;
            assert!(fetched.unwrap().iter().all(|note| note.id != answer.id));
            assert_eq!(ranks.in_network(&stranger.public_key()), Some(false));
            assert_eq!(ranks.in_network(&me.public_key()), None, "the account itself is not asked about");
            // With no provider, nobody is asked anything.
            let (plain, ranks) = service.thread_with_ranks(Source::Relays, started.id, &whereabouts, None).await;
            assert!(plain.is_ok() && ranks.is_empty());

            // Nor is anything said of somebody new when the relay is not
            // there to be asked: nobody is outside for want of an answer.
            let nowhere = Provider { relay: RelayUrl::parse("ws://127.0.0.1:9").unwrap(), ..found.clone() };
            let unanswered = service.trust_ranks(&nowhere, &people, Source::Relays).await;
            assert_eq!(in_network(&unanswered), [Some(true), Some(false), None]);
        });
    }

    /// A relay that says no to every question, in the words of `prefix`,
    /// and counts how often it was asked.
    #[derive(Debug)]
    struct SaysNo {
        prefix: MachineReadablePrefix,
        asked: Arc<AtomicUsize>,
    }

    impl QueryPolicy for SaysNo {
        fn admit_query<'a>(
            &'a self,
            _query: &'a mut Filter,
            _addr: &'a SocketAddr,
        ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let prefix = self.prefix.clone();
            Box::pin(async move { QueryPolicyResult::reject(prefix, "not for you") })
        }
    }

    #[test]
    fn a_relay_of_somebody_elses_that_says_no_is_not_asked_again() {
        // Asked too often passes; anything else a relay closes a question
        // with is what it will say to the next.
        for why in ["auth-required: authenticate with AUTH before subscribing", "restricted: this relay does not accept REQs"] {
            assert!(says_no_for_good(why), "{why}");
        }
        for why in
            ["ERROR: bad req: filter validation failed: kind not allowed: 1", "error: search filter is required", "blocked: no"]
        {
            assert!(says_no_for_good(why), "{why}");
        }
        assert!(!says_no_for_good("rate-limited: slow down"));
        assert!(!says_no_for_good(" Rate-Limited: slow down"));

        with_relays("refused", 2, 20, async |service, relays, urls| {
            // Two relays that say no: one for good, one for now.
            let saying_no = |prefix: MachineReadablePrefix| async move {
                let asked = Arc::new(AtomicUsize::new(0));
                let relay = LocalRelay::builder().query_policy(SaysNo { prefix, asked: asked.clone() }).build();
                relay.run().await.unwrap();
                (relay.url().await, relay, asked)
            };
            let (closed, closed_relay, closed_asked) = saying_no(MachineReadablePrefix::AuthRequired).await;
            let (busy, busy_relay, busy_asked) = saying_no(MachineReadablePrefix::RateLimited).await;

            // Two people write to one of them each, and both to one that
            // answers.
            let (far, further) = (Keys::generate(), Keys::generate());
            let there = note_by(&far, "on theirs", 200, vec![]);
            relays[0].add_event(relay_list(&far, &[&closed, &urls[1]], &[])).await.unwrap();
            relays[0].add_event(relay_list(&further, &[&busy, &urls[1]], &[])).await.unwrap();
            relays[1].add_event(there.clone()).await.unwrap();

            let authors = [far.public_key(), further.public_key()];
            let page = service.fetch_feed(Listing::Notes, &authors, None, 50).await.unwrap().notes;
            assert_eq!(ids(&page), [there.id], "the relay that answers is not held up by those that say no");
            let (asked_closed, asked_busy) = (closed_asked.load(Ordering::SeqCst), busy_asked.load(Ordering::SeqCst));
            assert!(asked_closed > 0 && asked_busy > 0, "both were asked: {asked_closed}, {asked_busy}");
            assert_eq!(service.reached().refused.iter().collect::<Vec<_>>(), [&closed], "one said no for good");

            // Neither is asked the next thing: one for as long as this
            // runs, the other for a while. And the one that answers is.
            let again = service.fetch_feed(Listing::Notes, &authors, Some(250), 50).await.unwrap().notes;
            assert_eq!(ids(&again), [there.id]);
            assert_eq!(closed_asked.load(Ordering::SeqCst), asked_closed);
            assert_eq!(busy_asked.load(Ordering::SeqCst), asked_busy);
            assert!(service.left_alone().contains(&closed) && service.left_alone().contains(&busy));

            // Nor is the one that said no for good when it is asked for
            // by name, on somebody's word: an address that names it.
            let named = service.ask_where_named(Some(&closed), feed_filters(Listing::Notes, &authors, None, 50)).await;
            assert!(named.is_empty());
            assert_eq!(closed_asked.load(Ordering::SeqCst), asked_closed);

            closed_relay.shutdown();
            busy_relay.shutdown();
        });
    }

    #[test]
    fn no_more_of_other_peoples_relays_are_reached_for_than_may_be() {
        // Two authors on two relays, and room for one.
        with_relays("outbox-cap", 3, 1, async |service, relays, urls| {
            let (one, other) = (Keys::generate(), Keys::generate());
            relays[0].add_event(relay_list(&one, &[&urls[1]], &[])).await.unwrap();
            relays[0].add_event(relay_list(&other, &[&urls[2]], &[])).await.unwrap();
            relays[1].add_event(note_by(&one, "on one", 100, vec![])).await.unwrap();
            relays[2].add_event(note_by(&other, "on the other", 200, vec![])).await.unwrap();

            let page = service.fetch_feed(Listing::Notes, &[one.public_key(), other.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(page.len(), 1, "one relay was asked, and not the other");
            assert_eq!(service.others.relays().await.len(), 1);
        });
        // And none at all when none may be.
        with_relays("outbox-none", 2, 0, async |service, relays, urls| {
            let far = Keys::generate();
            relays[0].add_event(relay_list(&far, &[&urls[1]], &[])).await.unwrap();
            relays[1].add_event(note_by(&far, "on theirs", 100, vec![])).await.unwrap();
            assert!(service.fetch_feed(Listing::Notes, &[far.public_key()], None, 50).await.unwrap().notes.is_empty());
            assert!(service.others.relays().await.is_empty());
        });
    }

    #[test]
    fn a_relay_on_this_machine_is_not_connected_to_on_somebody_elses_word() {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-outbox-word", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let (mine, theirs) = (LocalRelay::builder().build(), LocalRelay::builder().build());
            mine.run().await.unwrap();
            theirs.run().await.unwrap();
            let far = Keys::generate();
            mine.add_event(relay_list(&far, &[&theirs.url().await], &[])).await.unwrap();
            theirs.add_event(note_by(&far, "on theirs", 100, vec![])).await.unwrap();

            // As the applet opens it: what a list names has to be public.
            let service = NostrService::open(path.clone(), vec![mine.url().await.to_string()]).await.unwrap();
            assert!(service.fetch_feed(Listing::Notes, &[far.public_key()], None, 50).await.unwrap().notes.is_empty());
            assert!(service.others.relays().await.is_empty());
            mine.shutdown();
            theirs.shutdown();
        });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_relay_that_does_not_connect_is_left_alone_and_the_others_still_asked() {
        with_relays("outbox-dead", 2, 20, async |service, relays, urls| {
            let far = Keys::generate();
            // Nothing listens at the first relay they name.
            let dead = RelayUrl::parse("ws://127.0.0.1:9").unwrap();
            let there = note_by(&far, "on theirs", 100, vec![]);
            relays[0].add_event(relay_list(&far, &[&dead, &urls[1]], &[])).await.unwrap();
            relays[1].add_event(there.clone()).await.unwrap();

            let page = service.fetch_feed(Listing::Notes, &[far.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&page), [there.id]);
            assert_eq!(service.others.relays().await.into_keys().collect::<Vec<_>>(), [urls[1].clone()]);
            assert!(service.reached().failed.contains_key(&dead));

            // Asked again, it is not tried again: nothing waits for it.
            let asked = Instant::now();
            assert_eq!(ids(&service.fetch_feed(Listing::Notes, &[far.public_key()], None, 50).await.unwrap().notes), [there.id]);
            assert!(asked.elapsed() < Duration::from_secs(2), "{:?}", asked.elapsed());
        });
    }

    #[test]
    fn a_profile_the_accounts_relays_do_not_have_is_asked_of_where_its_person_writes() {
        with_relays("outbox-profiles", 2, 20, async |service, relays, urls| {
            let (near, far, unlisted) = (Keys::generate(), Keys::generate(), Keys::generate());
            let profile = |keys: &Keys, name: &str| {
                EventBuilder::new(Kind::Metadata, format!(r#"{{"name":"{name}"}}"#)).finalize(keys).unwrap()
            };
            relays[0].add_event(profile(&near, "Near")).await.unwrap();
            relays[0].add_event(relay_list(&far, &[&urls[1]], &[])).await.unwrap();
            relays[1].add_event(profile(&far, "Far")).await.unwrap();
            // On their relay too, which nothing says.
            relays[1].add_event(profile(&unlisted, "Unlisted")).await.unwrap();

            let people = vec![near.public_key(), far.public_key(), unlisted.public_key()];
            let own = service.fetch_profiles(people.clone()).await;
            assert_eq!(own.iter().map(|(person, _)| *person).collect::<Vec<_>>(), [near.public_key()]);

            let theirs = service.fetch_profiles_where_written(people.clone()).await;
            assert_eq!(theirs.len(), 1);
            assert_eq!(theirs[0].0, far.public_key());
            assert_eq!(theirs[0].1.name.as_deref(), Some("Far"));
            // Known by now: nobody is asked about again.
            assert!(service.fetch_profiles_where_written(vec![near.public_key(), far.public_key()]).await.is_empty());
        });
    }

    #[test]
    fn what_a_client_says_of_itself_is_asked_of_where_it_may_be_and_the_newest_counts() {
        with_relays("handlers", 3, 20, async |service, relays, urls| {
            let (near, far, hinted, nowhere) = (Keys::generate(), Keys::generate(), Keys::generate(), Keys::generate());
            let handler = |keys: &Keys, name: &str, at: u64| {
                EventBuilder::new(HANDLER_KIND, format!(r#"{{"name":"{name}","website":"https://example.com"}}"#))
                    .tag(Tag::identifier("app"))
                    .custom_created_at(Timestamp::from_secs(at))
                    .finalize(keys)
                    .unwrap()
            };
            let at = |keys: &Keys, relay: Option<&RelayUrl>| HandlerAddress {
                author: keys.public_key(),
                identifier: "app".to_string(),
                relay: relay.cloned(),
            };
            // On the account's own relay; on the relay its signer writes
            // to; and on one only its address names.
            relays[0].add_event(handler(&near, "Near", 100)).await.unwrap();
            relays[0].add_event(relay_list(&far, &[&urls[1]], &[])).await.unwrap();
            relays[1].add_event(handler(&far, "Far", 100)).await.unwrap();
            relays[2].add_event(handler(&hinted, "Hinted", 100)).await.unwrap();
            // Another of the same signer's, under another name, is not it.
            let other = EventBuilder::new(HANDLER_KIND, r#"{"name":"Other"}"#).tag(Tag::identifier("other"));
            relays[0].add_event(other.custom_created_at(Timestamp::from_secs(900)).finalize(&near).unwrap()).await.unwrap();

            let name = |said: Option<Profile>| said.and_then(|said| said.name);
            // The store has none of them until they were asked for.
            assert_eq!(service.stored_handler(&at(&near, None)).await, None);
            assert_eq!(name(service.fetch_handler(&at(&near, None)).await).as_deref(), Some("Near"));
            assert_eq!(name(service.fetch_handler(&at(&far, None)).await).as_deref(), Some("Far"));
            // Without the relay its address names, nobody has that one;
            // and nobody has one that was never written.
            assert_eq!(service.fetch_handler(&at(&hinted, None)).await, None);
            assert_eq!(name(service.fetch_handler(&at(&hinted, Some(&urls[2]))).await).as_deref(), Some("Hinted"));
            assert_eq!(service.fetch_handler(&at(&nowhere, Some(&urls[2]))).await, None);
            // It reads as a profile does, and is the store's from then on.
            let stored = service.stored_handler(&at(&near, None)).await.unwrap();
            assert_eq!(
                (stored.name.as_deref(), stored.website.map(|site| site.url).as_deref()),
                (Some("Near"), Some("https://example.com/"))
            );

            // It says something else of itself later: the newest counts.
            relays[0].add_event(handler(&near, "Nearer", 200)).await.unwrap();
            assert_eq!(name(service.stored_handler(&at(&near, None)).await).as_deref(), Some("Near"));
            assert_eq!(name(service.fetch_handler(&at(&near, None)).await).as_deref(), Some("Nearer"));
            assert_eq!(name(service.stored_handler(&at(&near, None)).await).as_deref(), Some("Nearer"));
        });
    }

    #[test]
    fn a_quoted_note_is_asked_of_where_its_address_says_it_is() {
        with_relays("outbox-quotes", 3, 20, async |service, relays, urls| {
            let (me, far, quiet) = (Keys::generate(), Keys::generate(), Keys::generate());
            let quoted = note_by(&far, "said elsewhere", 100, vec![]);
            let unsigned = note_by(&far, "said elsewhere too", 110, vec![]);
            let hinted = note_by(&quiet, "on a relay the address names", 120, vec![]);
            relays[0].add_event(relay_list(&far, &[&urls[1]], &[])).await.unwrap();
            relays[1].add_event(quoted.clone()).await.unwrap();
            relays[1].add_event(unsigned.clone()).await.unwrap();
            // Nobody's relay list names this one.
            relays[2].add_event(hinted.clone()).await.unwrap();

            // One address says who wrote the note, one says nothing, and
            // one says which relay has it.
            let with_author = Nip19Event::new(quoted.id).author(far.public_key()).to_bech32().unwrap();
            let bare = unsigned.id.to_bech32().unwrap();
            let with_relay = Nip19Event::new(hinted.id).relays([urls[2].clone()]).to_bech32().unwrap();
            let text = format!("look nostr:{with_author} and nostr:{bare} and nostr:{with_relay}");
            let quoting = note_by(&me, &text, 200, vec![]);
            relays[0].add_event(quoting.clone()).await.unwrap();

            let page = service.fetch_feed(Listing::Notes, &[me.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&page), [quoting.id]);
            assert_eq!(
                ids(&page[0].quoted),
                [quoted.id, hinted.id],
                "found where its author writes, and on the relay its address names"
            );
            assert_eq!(service.seen_on(&[hinted.id]).get(&hinted.id), Some(&vec![urls[2].clone()]));
        });
    }

    #[test]
    fn a_search_asks_the_accounts_search_relays_and_no_others() {
        with_relays("search", 3, 20, async |service, relays, urls| {
            let (author, other) = (Keys::generate(), Keys::generate());
            let profile = |keys: &Keys, name: &str| {
                EventBuilder::new(Kind::Metadata, format!(r#"{{"name":"{name}"}}"#)).finalize(keys).unwrap()
            };
            let wanted = note_by(&author, "tokens for friends", 100, vec![]);
            relays[1].add_event(wanted.clone()).await.unwrap();
            // An article is searched for with the notes.
            let article = article_by(&author, "on-tokens", "All there is to say of tokens.", 150);
            relays[1].add_event(article.clone()).await.unwrap();
            relays[1].add_event(note_by(&author, "something else", 200, vec![])).await.unwrap();
            relays[1].add_event(profile(&author, "Karnage")).await.unwrap();
            relays[1].add_event(profile(&other, "Somebody")).await.unwrap();
            // A relay that is not searched has a match nobody finds.
            relays[2].add_event(note_by(&other, "tokens elsewhere", 300, vec![])).await.unwrap();

            let searched = [urls[1].clone()];
            let Found::Notes(notes) = service.search(&searched, "tokens", SearchFor::Notes).await.unwrap() else {
                panic!("notes were searched for");
            };
            assert_eq!(sorted(ids(&notes)), sorted(vec![wanted.id, article.id]));
            assert!(notes.iter().any(|note| note.id == article.id && note.article.is_some()), "as its card");
            assert_eq!(service.seen_on(&[wanted.id]).get(&wanted.id), Some(&vec![urls[1].clone()]));
            let Found::People(people) = service.search(&searched, "karnage", SearchFor::People).await.unwrap() else {
                panic!("people were searched for");
            };
            assert_eq!(people.len(), 1);
            assert_eq!((people[0].0, people[0].1.name.as_deref()), (author.public_key(), Some("Karnage")));
            assert_eq!(service.others.relays().await.into_keys().collect::<Vec<_>>(), searched);

            // One of the account's own relays that searches is asked where it is.
            let at_home = note_by(&other, "tokens at home", 400, vec![]);
            relays[0].add_event(at_home.clone()).await.unwrap();
            let both = [urls[0].clone(), urls[1].clone()];
            let Found::Notes(notes) = service.search(&both, "tokens", SearchFor::Notes).await.unwrap() else {
                panic!("notes were searched for");
            };
            assert_eq!(sorted(ids(&notes)), sorted(vec![wanted.id, article.id, at_home.id]));
            assert_eq!(service.others.relays().await.len(), 1);

            // Two searches at once, as a search page makes them, reach
            // for the same relay and both get its answer.
            let newly = [urls[2].clone()];
            let (one, other) = futures_util::future::join(
                service.search(&newly, "tokens", SearchFor::Notes),
                service.search(&newly, "tokens", SearchFor::People),
            )
            .await;
            assert!(matches!(one, Ok(Found::Notes(notes)) if notes.len() == 1));
            assert!(matches!(other, Ok(Found::People(people)) if people.is_empty()));

            // A relay's own notes, for whoever names it: the newest first.
            let later = note_by(&author, "later, on the same relay", 500, vec![]);
            relays[2].add_event(later.clone()).await.unwrap();
            let on_relay = service.relay_notes(&urls[2], None).await.unwrap();
            assert_eq!(ids(&on_relay).first(), Some(&later.id));
            assert_eq!(on_relay.len(), 2);
            // And those before a moment, for the page after one that
            // ended there: that moment's own among them.
            let before = service.relay_notes(&urls[2], Some(499)).await.unwrap();
            assert_eq!(before.len(), 1);
            assert!(before.iter().all(|note| note.id != later.id));
            assert_eq!(ids(&service.relay_notes(&urls[2], Some(500)).await.unwrap()).first(), Some(&later.id));

            // Nothing found is no error; nobody to ask is.
            let Found::Notes(none) = service.search(&searched, "nothing says this", SearchFor::Notes).await.unwrap() else {
                panic!("notes were searched for");
            };
            assert!(none.is_empty());
            let dead = [RelayUrl::parse("ws://127.0.0.1:9").unwrap()];
            assert!(matches!(service.search(&dead, "tokens", SearchFor::Notes).await, Err(FetchError::NoRelayReachable)));
            assert!(matches!(service.search(&[], "tokens", SearchFor::Notes).await, Err(FetchError::NoRelayReachable)));
        });
    }

    #[test]
    fn a_thread_opens_on_a_note_that_is_only_where_its_address_says() {
        with_relays("outbox-thread-hint", 3, 20, async |service, relays, urls| {
            let (far, quiet) = (Keys::generate(), Keys::generate());
            let hinted = note_by(&quiet, "on a relay the address names", 100, vec![]);
            let written = note_by(&far, "where its author writes", 200, vec![]);
            relays[0].add_event(relay_list(&far, &[&urls[2]], &[])).await.unwrap();
            relays[1].add_event(hinted.clone()).await.unwrap();
            relays[2].add_event(written.clone()).await.unwrap();

            // With nothing said of where it is, it is not found.
            let nowhere = Whereabouts::default();
            assert!(service.thread(Source::Relays, hinted.id, &nowhere).await.unwrap().is_empty());
            assert!(service.others.relays().await.is_empty());

            let on = Whereabouts { author: None, relay: Some(urls[1].clone()) };
            assert_eq!(ids(&service.thread(Source::Relays, hinted.id, &on).await.unwrap()), [hinted.id]);
            let by = Whereabouts { author: Some(far.public_key()), relay: None };
            assert_eq!(ids(&service.thread(Source::Relays, written.id, &by).await.unwrap()), [written.id]);
            // The store's turn asks nobody, wherever the note is said to be.
            let unseen = note_by(&quiet, "another, there too", 300, vec![]);
            relays[1].add_event(unseen.clone()).await.unwrap();
            assert!(service.thread(Source::Store, unseen.id, &on).await.unwrap().is_empty());
        });
    }

    #[test]
    fn a_listed_note_is_asked_of_the_relay_it_is_said_to_be_on_and_of_where_its_author_writes() {
        with_relays("outbox-listed", 4, 20, async |service, relays, urls| {
            let (far, quiet) = (Keys::generate(), Keys::generate());
            let said = note_by(&quiet, "on the relay the list names", 100, vec![]);
            let written = note_by(&far, "where its author writes", 200, vec![]);
            let unsaid = note_by(&quiet, "on a relay nothing names", 300, vec![]);
            relays[0].add_event(relay_list(&far, &[&urls[2]], &[])).await.unwrap();
            relays[1].add_event(said.clone()).await.unwrap();
            relays[2].add_event(written.clone()).await.unwrap();
            relays[3].add_event(unsaid.clone()).await.unwrap();

            let on = |relay: &RelayUrl| Whereabouts { author: None, relay: Some(relay.clone()) };
            let by = |author: &Keys| Whereabouts { author: Some(author.public_key()), relay: None };
            let listed = vec![(said.id, on(&urls[1])), (written.id, by(&far)), (unsaid.id, Whereabouts::default())];
            let found = service.notes_listed(listed.clone()).await;
            assert_eq!(ids(&found), [said.id, written.id]);
            assert_eq!(service.seen_on(&[said.id]).get(&said.id), Some(&vec![urls[1].clone()]));

            // Said to be where it isn't: not found, and nothing fails.
            assert!(service.notes_listed(vec![(unsaid.id, on(&urls[1]))]).await.is_empty());
        });
        // Nothing is reached for when nothing may be.
        with_relays("outbox-listed-none", 2, 0, async |service, relays, urls| {
            let said = note_by(&Keys::generate(), "on the relay the list names", 100, vec![]);
            relays[1].add_event(said.clone()).await.unwrap();
            let listed = vec![(said.id, Whereabouts { author: None, relay: Some(urls[1].clone()) })];
            assert!(service.notes_listed(listed).await.is_empty());
            assert!(service.others.relays().await.is_empty());
        });
    }

    #[test]
    fn a_thread_is_asked_of_the_relays_of_those_whose_conversation_it_is() {
        with_relays("outbox-thread", 4, 20, async |service, relays, urls| {
            let (asker, answerer, third) = (Keys::generate(), Keys::generate(), Keys::generate());
            // The root is where its author writes; the answer, which is
            // the note opened, is on the account's own relay; and an
            // answer to that is where the answerer reads.
            let root = note_by(&asker, "a question", 100, vec![]);
            let naming = |parent: &Event, marker: &str| Tag::parse(["e", &parent.id.to_hex(), "", marker]).unwrap();
            let answer = note_by(&answerer, "an answer", 200, vec![naming(&root, "root"), Tag::public_key(asker.public_key())]);
            let reply = note_by(
                &third,
                "a reply to the answer",
                300,
                vec![naming(&root, "root"), naming(&answer, "reply"), Tag::public_key(answerer.public_key())],
            );
            relays[0].add_event(relay_list(&asker, &[&urls[1]], &[])).await.unwrap();
            relays[0].add_event(relay_list(&answerer, &[&urls[0]], &[&urls[2]])).await.unwrap();
            relays[0].add_event(answer.clone()).await.unwrap();
            relays[1].add_event(root.clone()).await.unwrap();
            relays[2].add_event(reply.clone()).await.unwrap();
            // A relay nobody names has an answer nobody will find.
            relays[3].add_event(note_by(&third, "unheard", 400, vec![naming(&root, "root")])).await.unwrap();

            let thread = service.thread(Source::Relays, answer.id, &Whereabouts::default()).await.unwrap();
            assert_eq!(sorted(ids(&thread)), sorted(vec![root.id, answer.id, reply.id]));
        });
    }

    /// An article of `keys`, called `identifier` and titled so, written
    /// at `at`.
    fn article_by(keys: &Keys, identifier: &str, body: &str, at: u64) -> Event {
        EventBuilder::new(ARTICLE_KIND, body)
            .tags([Tag::identifier(identifier), Tag::custom("title", [identifier])])
            .custom_created_at(Timestamp::from_secs(at))
            .finalize(keys)
            .unwrap()
    }

    /// What names the article `article` in a note: its address.
    fn naddr(article: &Event, relays: &[&RelayUrl]) -> String {
        let named = Nip19Coordinate::new(article.coordinate().unwrap(), relays.iter().map(|relay| (*relay).clone()));
        format!("nostr:{}", named.to_bech32().unwrap())
    }

    #[test]
    fn an_article_is_listed_as_its_card_and_shown_under_a_note_that_names_it() {
        with_relays("articles", 3, 20, async |service, relays, urls| {
            let (me, writer, far) = (Keys::generate(), Keys::generate(), Keys::generate());
            let mine = article_by(&me, "mine", "# A heading\n\nAnd a paragraph\nof two lines.", 100);
            // One is on the account's own relay; one where its author
            // writes; and one only where the address that names it says.
            let near = article_by(&writer, "near", "near", 90);
            let theirs = article_by(&writer, "theirs", "theirs", 80);
            let hinted = article_by(&far, "hinted", "hinted", 70);
            let lost = article_by(&far, "lost", "nobody kept it", 60);
            let text = format!(
                "read these {} {} {} {}",
                naddr(&near, &[]),
                naddr(&theirs, &[]),
                naddr(&hinted, &[&urls[2]]),
                naddr(&lost, &[])
            );
            // No more than so many are shown: the fourth is a link.
            let naming = note_by(&me, &text, 200, vec![]);
            relays[0].add_event(relay_list(&writer, &[&urls[1]], &[])).await.unwrap();
            for event in [mine.clone(), near.clone(), naming.clone()] {
                relays[0].add_event(event).await.unwrap();
            }
            relays[1].add_event(theirs.clone()).await.unwrap();
            relays[2].add_event(hinted.clone()).await.unwrap();

            let page = service.fetch_feed(Listing::Notes, &[me.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&page), [naming.id, mine.id]);
            // The article of a row is its card: it says nothing itself.
            let card = page[1].article.as_ref().unwrap();
            assert_eq!((card.title.as_str(), card.whole), ("mine", false));
            assert!(page[1].content.segments.is_empty());
            // The note is shown with the articles it names that were
            // found, wherever they were.
            assert_eq!(page[0].content.articles.len(), 4);
            assert_eq!(ids(&page[0].quoted), [near.id, theirs.id, hinted.id]);
            let links = &page[0].content.articles;
            assert_eq!(page[0].article_named(&links[1]).map(|named| named.id), Some(theirs.id));

            // A list of articles alone is asked for by itself, where
            // their author writes too; and it says nothing of what
            // else the store has of theirs.
            let theirs_alone = [writer.public_key()];
            let articles = service.fetch_feed(Listing::Articles, &theirs_alone, None, 50).await.unwrap().notes;
            assert_eq!(ids(&articles), [near.id, theirs.id]);
            assert_eq!(service.covered_back_from(&theirs_alone, 1_000), None);
            let mine_alone = service.fetch_feed(Listing::Articles, &[me.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&mine_alone), [mine.id], "and not the note");
            assert_eq!(ids(&service.cached_feed(Listing::Articles, &[me.public_key()], 50).await.unwrap()), [mine.id]);

            // Opened, it is all it says; and one that was not at hand is
            // found by its address, or not at all.
            let thread = service.thread(Source::Store, mine.id, &Whereabouts::default()).await.unwrap();
            assert!(thread[0].article.as_ref().is_some_and(|article| article.whole));
            assert!(!thread[0].content.segments.is_empty());
            assert_eq!(service.article(links[2].clone()).await.map(|event| event.id), Some(hinted.id));
            assert_eq!(service.article(links[3].clone()).await.map(|event| event.id), None);
        });
    }

    #[test]
    fn a_website_is_listed_when_it_is_published_and_shown_under_a_note_that_names_it() {
        with_relays("sites", 3, 20, async |service, relays, urls| {
            use crate::nostr::site::Which;
            use nostr_sdk::prelude::{Coordinate, Nip19Event};

            let (me, owner, far) = (Keys::generate(), Keys::generate(), Keys::generate());
            let hash = |n: u8| format!("{n:02x}").repeat(32);
            let site_by = |keys: &Keys, kind: u16, name: Option<&str>, title: &str, at: u64| {
                let tags = name
                    .map(Tag::identifier)
                    .into_iter()
                    .chain([Tag::custom("path", ["/index.html".to_string(), hash(1)]), Tag::custom("title", [title])]);
                EventBuilder::new(Kind::Custom(kind), "")
                    .tags(tags)
                    .custom_created_at(Timestamp::from_secs(at))
                    .finalize(keys)
                    .unwrap()
            };
            let named = |event: &Event, relays: &[&RelayUrl]| {
                let address = Coordinate::new(event.kind, event.pubkey).identifier(event.tags.identifier().unwrap_or_default());
                format!(
                    "nostr:{}",
                    Nip19Coordinate::new(address, relays.iter().map(|relay| (*relay).clone())).to_bech32().unwrap()
                )
            };
            // One is on the account's own relay; the owner's one site
            // without a name is where they write; one is only where the
            // address that names it says; and a snapshot is quoted by
            // its id.
            let paper = site_by(&owner, 35128, Some("paper"), "The Paper", 100);
            let home = site_by(&owner, 15128, None, "Home", 90);
            let hinted = site_by(&far, 35128, Some("blog"), "A blog", 80);
            let before = site_by(&owner, 5128, None, "The Paper, as it was", 60);
            let quoting = Nip19Event::new(before.id).to_bech32().unwrap();
            let text =
                format!("read {} {} {} and nostr:{quoting}", named(&paper, &[]), named(&home, &[]), named(&hinted, &[&urls[2]]));
            let naming = note_by(&me, &text, 200, vec![]);
            relays[0].add_event(relay_list(&owner, &[&urls[1]], &[])).await.unwrap();
            for event in [paper.clone(), before.clone(), naming.clone()] {
                relays[0].add_event(event).await.unwrap();
            }
            relays[1].add_event(home.clone()).await.unwrap();
            relays[2].add_event(hinted.clone()).await.unwrap();

            // The note is shown with the sites it names, wherever their
            // manifests were, and with the snapshot it quotes.
            let page = service.fetch_feed(Listing::Notes, &[me.public_key()], None, 50).await.unwrap().notes;
            let links = page[0].content.sites.clone();
            assert_eq!(links.len(), 3);
            let titles: Vec<_> = links.iter().map(|link| page[0].site_named(link).and_then(|site| site.title.clone())).collect();
            assert_eq!(titles, [Some("The Paper".into()), Some("Home".into()), Some("A blog".into())]);
            assert!(page[0].people().any(|person| person == far.public_key()), "whose it is is named on its card");
            let quoted = page[0].quoted(before.id).and_then(|quoted| quoted.site.clone()).unwrap();
            assert_eq!((quoted.which, quoted.title.as_deref()), (Which::Snapshot(before.id), Some("The Paper, as it was")));

            // What somebody followed published is listed among their
            // notes, each as the site it is: a site, and a snapshot.
            let theirs = service.fetch_feed(Listing::Notes, &[owner.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&theirs), [paper.id, home.id, before.id]);
            let listed: Vec<_> = theirs.iter().map(|note| note.site.as_ref().map(|site| site.which.clone())).collect();
            assert_eq!(listed, [Some(Which::Named("paper".into())), Some(Which::Root), Some(Which::Snapshot(before.id))]);
            assert!(theirs.iter().all(|note| note.content.segments.is_empty()), "a site says nothing itself");
        });
    }

    #[test]
    fn who_somebody_follows_and_the_relays_they_list_are_found_where_they_write() {
        with_relays("person-lists", 2, 20, async |service, relays, urls| {
            let (person, friend, other) = (Keys::generate(), Keys::generate(), Keys::generate());
            let contacts = |at: u64, followed: &[&Keys]| {
                EventBuilder::new(Kind::ContactList, "")
                    .tags(followed.iter().map(|keys| Tag::public_key(keys.public_key())))
                    .custom_created_at(Timestamp::from_secs(at))
                    .finalize(&person)
                    .unwrap()
            };
            // Their relay list is on the account's own relay, and says
            // they write to another, where their contact list is, the
            // newest of two; somebody else's is not theirs.
            relays[0].add_event(relay_list(&person, &[&urls[1]], &[&urls[0]])).await.unwrap();
            relays[1].add_event(contacts(100, &[&friend])).await.unwrap();
            relays[1].add_event(contacts(200, &[&friend, &other, &friend])).await.unwrap();
            relays[1]
                .add_event(
                    EventBuilder::new(Kind::ContactList, "").tag(Tag::public_key(person.public_key())).finalize(&other).unwrap(),
                )
                .await
                .unwrap();

            // Nothing of it is in the store yet.
            let stored = service.stored_person_lists(person.public_key()).await;
            assert_eq!((stored.following, stored.relays), (None, None));
            // Asked for, both are found: who they follow, each once, and
            // their relays with what each is for.
            let lists = service.fetch_person_lists(person.public_key()).await;
            assert_eq!(lists.following, Some(vec![friend.public_key(), other.public_key()]));
            let listed: Vec<(&RelayUrl, bool, bool)> =
                lists.relays.iter().flatten().map(|listed| (&listed.relay, listed.write, listed.read)).collect();
            assert_eq!(listed, [(&urls[1], true, false), (&urls[0], false, true)]);
            // And the store has them from then on.
            assert_eq!(service.stored_person_lists(person.public_key()).await, lists);
            // Somebody with no list anywhere has none.
            let none = service.fetch_person_lists(friend.public_key()).await;
            assert_eq!((none.following, none.relays), (None, None));
        });
    }

    #[test]
    fn the_apps_somebody_recommends_are_found_where_they_write_and_where_each_app_is() {
        with_relays("recommended", 3, 20, async |service, relays, urls| {
            use crate::nostr::app::{App, RECOMMENDATION_KIND};

            let (person, maker, far) = (Keys::generate(), Keys::generate(), Keys::generate());
            let app_by = |keys: &Keys, called: &str, name: &str, at: u64| {
                EventBuilder::new(HANDLER_KIND, format!(r#"{{"name":"{name}"}}"#))
                    .tag(Tag::identifier(called))
                    .custom_created_at(Timestamp::from_secs(at))
                    .finalize(keys)
                    .unwrap()
            };
            let address = |app: &Event| format!("31990:{}:{}", app.pubkey.to_hex(), app.tags.identifier().unwrap_or_default());
            let recommending = |of: &str, at: u64, apps: Vec<Vec<String>>| {
                let named = apps.into_iter().map(|fields| Tag::custom("a", fields));
                EventBuilder::new(RECOMMENDATION_KIND, "")
                    .tags(std::iter::once(Tag::identifier(of)).chain(named))
                    .custom_created_at(Timestamp::from_secs(at))
                    .finalize(&person)
                    .unwrap()
            };
            // One app is where its maker writes; one only where the
            // recommendation says it is; and one is nowhere.
            let reader = app_by(&maker, "reader", "Reader", 90);
            let player = app_by(&far, "player", "Player", 70);
            let lost = app_by(&far, "gone", "Gone", 60);
            // What they recommend is where they write, and nowhere else:
            // for notes, and later for articles.
            let for_notes = recommending("1", 100, vec![vec![address(&reader)], vec![address(&lost)]]);
            let for_articles =
                recommending("30023", 200, vec![vec![address(&player), urls[2].to_string()], vec![address(&reader)]]);
            relays[0].add_event(relay_list(&person, &[&urls[1]], &[])).await.unwrap();
            relays[0].add_event(relay_list(&maker, &[&urls[1]], &[])).await.unwrap();
            for event in [for_notes, for_articles, reader] {
                relays[1].add_event(event).await.unwrap();
            }
            relays[2].add_event(player).await.unwrap();
            // Somebody else's recommendations are not theirs.
            let others = EventBuilder::new(RECOMMENDATION_KIND, "")
                .tags([Tag::identifier("1"), Tag::custom("a", [address(&lost)])])
                .finalize(&far)
                .unwrap();
            relays[1].add_event(others).await.unwrap();

            // Nothing of it is in the store yet.
            assert!(service.stored_recommended_apps(person.public_key()).await.is_empty());
            let names = |apps: Vec<App>| apps.into_iter().map(|app| app.called()).collect::<Vec<_>>();
            // Asked for, they are found: the newest recommendation
            // first, each app once, and the one that is nowhere left out.
            assert_eq!(names(service.fetch_recommended_apps(person.public_key()).await), ["Player", "Reader"]);
            // And the store has them from then on.
            assert_eq!(names(service.stored_recommended_apps(person.public_key()).await), ["Player", "Reader"]);
            // Somebody who recommends nothing has none.
            assert!(service.fetch_recommended_apps(maker.public_key()).await.is_empty());
        });
    }

    #[test]
    fn an_app_a_note_names_is_shown_under_it_wherever_it_says_what_it_is() {
        with_relays("apps", 3, 20, async |service, relays, urls| {
            use nostr_sdk::prelude::Coordinate;

            let (me, maker, far) = (Keys::generate(), Keys::generate(), Keys::generate());
            let app_by = |keys: &Keys, called: &str, name: &str, at: u64| {
                EventBuilder::new(HANDLER_KIND, format!(r#"{{"name":"{name}","website":"https://example.com"}}"#))
                    .tags([Tag::identifier(called), Tag::custom("t", ["social"]), Tag::custom("k", ["1"])])
                    .custom_created_at(Timestamp::from_secs(at))
                    .finalize(keys)
                    .unwrap()
            };
            let named = |event: &Event, relays: &[&RelayUrl]| {
                let address = Coordinate::new(event.kind, event.pubkey).identifier(event.tags.identifier().unwrap_or_default());
                format!(
                    "nostr:{}",
                    Nip19Coordinate::new(address, relays.iter().map(|relay| (*relay).clone())).to_bech32().unwrap()
                )
            };
            // One is where its maker writes, in two versions; one is only
            // where the address that names it says; and one is nowhere.
            let (old, new) = (app_by(&maker, "reader", "Reader, as it was", 80), app_by(&maker, "reader", "Reader", 90));
            let hinted = app_by(&far, "player", "Player", 70);
            let lost = app_by(&far, "gone", "Gone", 60);
            let text = format!(
                "Enough of {} for today, and of {} and {}.",
                named(&new, &[]),
                named(&hinted, &[&urls[2]]),
                named(&lost, &[])
            );
            let naming = note_by(&me, &text, 200, vec![]);
            relays[0].add_event(relay_list(&maker, &[&urls[1]], &[])).await.unwrap();
            relays[0].add_event(naming.clone()).await.unwrap();
            for event in [old, new] {
                relays[1].add_event(event).await.unwrap();
            }
            relays[2].add_event(hinted).await.unwrap();

            let page = service.fetch_feed(Listing::Notes, &[me.public_key()], None, 50).await.unwrap().notes;
            let links = page[0].content.apps.clone();
            assert_eq!(links.len(), 3);
            let names: Vec<_> = links.iter().map(|link| page[0].app_named(link).and_then(|app| app.said.name.clone())).collect();
            assert_eq!(names, [Some("Reader".into()), Some("Player".into()), None]);
            assert!(page[0].people().any(|person| person == far.public_key()), "who speaks for it is named on its card");

            // An app says something else of itself tomorrow: what the
            // store has of it by now is not what is shown once the
            // relays were asked again.
            relays[1].add_event(app_by(&maker, "reader", "Reader, as it is now", 100)).await.unwrap();
            let page = service.fetch_feed(Listing::Notes, &[me.public_key()], None, 50).await.unwrap().notes;
            let name = page[0].app_named(&links[0]).and_then(|app| app.said.name.clone());
            assert_eq!(name.as_deref(), Some("Reader, as it is now"));
        });
    }

    #[test]
    fn a_video_event_is_listed_among_what_its_author_posted_and_opened_with_its_comments() {
        with_relays("video-events", 1, 0, async |service, relays, _urls| {
            use crate::nostr::compose;
            use crate::nostr::content::Segment;

            let (maker, watcher) = (Keys::generate(), Keys::generate());
            let video = |kind: u16, name: &str, title: &str, at: u64| {
                EventBuilder::new(Kind::Custom(kind), "")
                    .tags([
                        Tag::identifier(name),
                        Tag::custom("title", [title]),
                        Tag::custom("imeta", ["url https://example.com/clip.mp4", "image https://example.com/clip.jpg"]),
                    ])
                    .custom_created_at(Timestamp::from_secs(at))
                    .finalize(&maker)
                    .unwrap()
            };
            // One that can be changed, as it first was and as it is now;
            // a short one that can't; and a note between them.
            let (first, now) = (video(34235, "clip", "As it first was", 100), video(34235, "clip", "Finished piece", 300));
            let short = video(22, "", "A short one", 200);
            let said = note_by(&maker, "and a note", 250, vec![]);
            // What was said of the first version, by its address, and of
            // the one there is now.
            let comment = |text: &str, about: &Event, at: u64| {
                compose::build(text, Some(about), watcher.public_key())
                    .custom_created_at(Timestamp::from_secs(at))
                    .finalize(&watcher)
                    .unwrap()
            };
            let (early, late) = (comment("nice start", &first, 150), comment("looks amazing", &now, 350));
            assert_eq!((early.kind, late.kind), (Kind::Comment, Kind::Comment));
            for event in [first, now.clone(), short.clone(), said.clone(), early.clone(), late.clone()] {
                relays[0].add_event(event).await.unwrap();
            }

            // Listed with the notes, newest first: the version there is.
            let page = service.fetch_feed(Listing::Notes, &[maker.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&page), [now.id, said.id, short.id]);
            assert_eq!(page[0].content.videos.len(), 1);
            assert!(matches!(&page[0].content.segments[0], Segment::Styled { text, .. } if text == "Finished piece"));
            assert!(!page[0].is_reply());
            // And from the store, which has what the relay sent.
            let stored = service.cached_feed(Listing::Notes, &[maker.public_key()], 50).await.unwrap();
            assert_eq!(ids(&stored), [now.id, said.id, short.id]);

            // Opened, it has what answers it under it: what named the
            // version that is gone as well, by its address.
            let thread = service.thread(Source::Relays, now.id, &Whereabouts::default()).await.unwrap();
            let mut in_thread = ids(&thread);
            in_thread.sort_unstable();
            let mut expected = vec![now.id, early.id, late.id];
            expected.sort_unstable();
            assert_eq!(in_thread, expected);
            for answer in thread.iter().filter(|note| note.id != now.id) {
                assert_eq!(answer.reply_to.map(|reply| reply.parent), Some(now.id), "it answers the video as it is now");
            }
        });
    }

    #[test]
    fn a_classified_listing_is_listed_named_and_opened_as_an_article_is() {
        with_relays("classifieds", 2, 20, async |service, relays, urls| {
            let (me, seller, buyer) = (Keys::generate(), Keys::generate(), Keys::generate());
            let listing = EventBuilder::new(CLASSIFIED_KIND, "Three gears.\n\nOne owner.")
                .tags([
                    Tag::identifier("bicycle"),
                    Tag::custom("title", ["A bicycle"]),
                    Tag::custom("price", ["150", "EUR"]),
                    Tag::custom("location", ["Lisbon"]),
                    Tag::custom("image", ["https://example.com/one.jpg"]),
                    Tag::custom("image", ["https://example.com/two.jpg"]),
                ])
                .custom_created_at(Timestamp::from_secs(100))
                .finalize(&seller)
                .unwrap();
            // An article of the same name by the same hand is another
            // thing; and a listing that is not out is not read.
            let article = article_by(&seller, "bicycle", "On bicycles.", 90);
            let unlisted = EventBuilder::new(Kind::Custom(30403), "not out")
                .tags([Tag::identifier("bicycle")])
                .custom_created_at(Timestamp::from_secs(95))
                .finalize(&seller)
                .unwrap();
            let naming = note_by(&me, &format!("for sale {}", naddr(&listing, &[])), 200, vec![]);
            // Somebody asks about it, naming it by its address.
            let address = listing.coordinate().unwrap().to_string();
            let asking = EventBuilder::new(Kind::Comment, "still there?")
                .tags([
                    Tag::parse(["A", &address, ""]).unwrap(),
                    Tag::parse(["K", "30402"]).unwrap(),
                    Tag::parse(["a", &address, ""]).unwrap(),
                    Tag::parse(["k", "30402"]).unwrap(),
                ])
                .custom_created_at(Timestamp::from_secs(150))
                .finalize(&buyer)
                .unwrap();
            relays[0].add_event(relay_list(&seller, &[&urls[1]], &[])).await.unwrap();
            relays[0].add_event(naming.clone()).await.unwrap();
            for event in [listing.clone(), article.clone(), unlisted, asking.clone()] {
                relays[1].add_event(event).await.unwrap();
            }

            // Among what its author posted, it is a row of its card,
            // which says what it asks and where; and the note that
            // names it is shown with it, and not with the article.
            let theirs = service.fetch_feed(Listing::Notes, &[seller.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&theirs), [listing.id, article.id]);
            let card = theirs[0].article.as_ref().unwrap();
            let offered = card.classified.as_ref().unwrap();
            assert_eq!((card.title.as_str(), card.whole), ("A bicycle", false));
            assert_eq!(
                offered.price.as_ref().map(|price| (price.amount.as_str(), price.currency.as_str())),
                Some(("150", "EUR"))
            );
            assert_eq!(offered.location.as_deref(), Some("Lisbon"));
            assert!(theirs[0].content.segments.is_empty() && theirs[1].article.as_ref().is_some_and(|a| a.classified.is_none()));
            // A list of articles alone has no listing in it.
            let articles = service.fetch_feed(Listing::Articles, &[seller.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&articles), [article.id]);

            let page = service.fetch_feed(Listing::Notes, &[me.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&page[0].quoted), [listing.id]);
            let link = page[0].content.articles[0].clone();
            assert_eq!(link.kind, CLASSIFIED_KIND);
            assert_eq!(service.article(link).await.map(|event| event.id), Some(listing.id));

            // Opened, it is all it says, with the pictures it gives
            // beside its first under that; and what asks about it by its
            // address is under it.
            let thread = service.thread(Source::Relays, listing.id, &Whereabouts::default()).await.unwrap();
            let opened = thread.iter().find(|note| note.id == listing.id).unwrap();
            assert!(opened.article.as_ref().is_some_and(|article| article.whole));
            let pictures: Vec<&str> = opened
                .content
                .segments
                .iter()
                .filter_map(|segment| match segment {
                    Segment::Picture(which) => Some(opened.content.images[*which].url.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(pictures, ["https://example.com/two.jpg"], "the first is over what it says");
            assert!(matches!(opened.content.segments.first(), Some(Segment::Text(text)) if text.starts_with("Three gears")));
            assert!(thread.iter().any(|note| note.id == asking.id), "{:?}", ids(&thread));
        });
    }

    #[test]
    fn an_issue_of_a_magazine_is_listed_named_and_opened_as_an_article_is() {
        use crate::nostr::article::ArticleLink;
        use crate::nostr::publication::{ISSUE_KIND, MAGAZINE_KIND, Published};
        with_relays("publications", 2, 20, async |service, relays, urls| {
            let (me, publisher, reader) = (Keys::generate(), Keys::generate(), Keys::generate());
            let magazine = EventBuilder::new(MAGAZINE_KIND, "A weekly, about what the week was.")
                .tags([
                    Tag::identifier("the-weekly"),
                    Tag::custom("title", ["The Weekly"]),
                    Tag::custom("url", ["https://weekly.example.com"]),
                ])
                .custom_created_at(Timestamp::from_secs(80))
                .finalize(&publisher)
                .unwrap();
            let issue = EventBuilder::new(ISSUE_KIND, "In this one:\n\n- the week")
                .tags([
                    Tag::identifier("issue-9"),
                    Tag::custom("title", ["Issue 9"]),
                    Tag::custom("issue", ["9"]),
                    Tag::custom("url", ["https://example.com/issue-9.pdf"]),
                    Tag::custom("size", ["41298211"]),
                    Tag::custom("a", [magazine.coordinate().unwrap().to_string()]),
                ])
                .custom_created_at(Timestamp::from_secs(100))
                .finalize(&publisher)
                .unwrap();
            // An article of the same name by the same hand is another
            // thing.
            let article = article_by(&publisher, "issue-9", "On the ninth.", 90);
            let naming = note_by(&me, &format!("out now {}", naddr(&issue, &[])), 200, vec![]);
            // Somebody says something of it, naming it by its address.
            let address = issue.coordinate().unwrap().to_string();
            let saying = EventBuilder::new(Kind::Comment, "a good one")
                .tags([
                    Tag::parse(["A", &address, ""]).unwrap(),
                    Tag::parse(["K", "39731"]).unwrap(),
                    Tag::parse(["a", &address, ""]).unwrap(),
                    Tag::parse(["k", "39731"]).unwrap(),
                ])
                .custom_created_at(Timestamp::from_secs(150))
                .finalize(&reader)
                .unwrap();
            relays[0].add_event(relay_list(&publisher, &[&urls[1]], &[])).await.unwrap();
            relays[0].add_event(naming.clone()).await.unwrap();
            for event in [magazine.clone(), issue.clone(), article.clone(), saying.clone()] {
                relays[1].add_event(event).await.unwrap();
            }

            // Among what its publisher posted, the issue and the
            // magazine are each a row of their card, which says which of
            // the two it is; and neither is in a list of articles alone.
            let theirs = service.fetch_feed(Listing::Notes, &[publisher.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&theirs), [issue.id, article.id, magazine.id]);
            let published = |note: &Note| note.article.as_ref().and_then(|article| article.publication.clone());
            let card = published(&theirs[0]).unwrap();
            assert_eq!((card.what, card.issue.as_deref(), card.size), (Published::Issue, Some("9"), Some(41_298_211)));
            assert_eq!(card.file.as_deref(), Some("https://example.com/issue-9.pdf"));
            assert_eq!(card.magazine.as_deref(), Some("the-weekly"));
            assert!(theirs[0].content.segments.is_empty() && published(&theirs[1]).is_none());
            assert_eq!(published(&theirs[2]).map(|magazine| magazine.what), Some(Published::Magazine));
            let articles = service.fetch_feed(Listing::Articles, &[publisher.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&articles), [article.id]);

            // The note that names the issue is shown with it, and not
            // with the article; and its address finds it.
            let page = service.fetch_feed(Listing::Notes, &[me.public_key()], None, 50).await.unwrap().notes;
            assert_eq!(ids(&page[0].quoted), [issue.id]);
            let link = page[0].content.articles[0].clone();
            assert_eq!(link.kind, ISSUE_KIND);
            assert_eq!(service.article(link).await.map(|event| event.id), Some(issue.id));

            // Opened, it is all it says; what is said of it by its
            // address is under it; and the magazine it names is found
            // by the address the issue gives of it.
            let thread = service.thread(Source::Relays, issue.id, &Whereabouts::default()).await.unwrap();
            let opened = thread.iter().find(|note| note.id == issue.id).unwrap();
            assert!(opened.article.as_ref().is_some_and(|article| article.whole));
            assert!(matches!(opened.content.segments.first(), Some(Segment::Text(text)) if text.starts_with("In this one")));
            assert!(thread.iter().any(|note| note.id == saying.id), "{:?}", ids(&thread));
            let of = ArticleLink {
                kind: MAGAZINE_KIND,
                author: publisher.public_key(),
                identifier: card.magazine.unwrap(),
                relay: None,
                label: String::new(),
            };
            assert_eq!(service.article(of).await.map(|event| event.id), Some(magazine.id));
        });
    }

    #[test]
    fn what_answers_an_article_is_found_by_its_address() {
        with_relays("article-answers", 1, 20, async |service, relays, _| {
            let (writer, reader) = (Keys::generate(), Keys::generate());
            let article = article_by(&writer, "on-birds", "They run.", 100);
            let address = article.coordinate().unwrap().to_string();
            let old = EventId::from_byte_array([9; 32]).to_hex();
            // A comment on a version that is gone, which names the
            // article and the id it had then; an answer to that comment;
            // a reply written as a note, which names the address alone;
            // and a note that only cites the article.
            let comment = EventBuilder::new(Kind::Comment, "on what it was")
                .tags([
                    Tag::parse(["A", &address, ""]).unwrap(),
                    Tag::parse(["K", "30023"]).unwrap(),
                    Tag::parse(["a", &address, ""]).unwrap(),
                    Tag::parse(["e", &old, ""]).unwrap(),
                    Tag::parse(["k", "30023"]).unwrap(),
                ])
                .custom_created_at(Timestamp::from_secs(200))
                .finalize(&reader)
                .unwrap();
            let answer = EventBuilder::new(Kind::Comment, "on the comment")
                .tags([
                    Tag::parse(["A", &address, ""]).unwrap(),
                    Tag::parse(["K", "30023"]).unwrap(),
                    Tag::parse(["e", &comment.id.to_hex(), ""]).unwrap(),
                    Tag::parse(["k", "1111"]).unwrap(),
                ])
                .custom_created_at(Timestamp::from_secs(300))
                .finalize(&writer)
                .unwrap();
            let reply = note_by(&reader, "as a note", 400, vec![Tag::parse(["a", &address, ""]).unwrap()]);
            let citing = note_by(&reader, "see this", 500, vec![Tag::parse(["a", &address, "", "mention"]).unwrap()]);
            for event in [article.clone(), comment.clone(), answer.clone(), reply.clone(), citing] {
                relays[0].add_event(event).await.unwrap();
            }

            let thread = service.thread(Source::Relays, article.id, &Whereabouts::default()).await.unwrap();
            assert_eq!(sorted(ids(&thread)), sorted(vec![article.id, comment.id, answer.id, reply.id]));
            let answers = |id: EventId| thread.iter().find(|note| note.id == id).and_then(|note| note.reply_to);
            let to_article = Some(ReplyTo { root: article.id, parent: article.id });
            assert_eq!(answers(comment.id), to_article, "as the article is now");
            assert_eq!(answers(reply.id), to_article);
            assert_eq!(answers(answer.id).map(|reply| reply.parent), Some(comment.id));
        });
    }

    #[test]
    fn the_configs_relays_stand_down_once_the_account_says_where_it_writes() {
        // The config's relay counts as one on the open internet here: one
        // on this machine stays in use, as in every other test.
        let reach = Reach { cap: 20, accepts: |_| true, local: |_| false };
        with_relays_reaching("own-stand-down", 2, reach, async |service, relays, urls| {
            let (me, other) = (Keys::generate(), Keys::generate());
            relays[0].add_event(relay_list(&me, &[&urls[1]], &[])).await.unwrap();
            let elsewhere = note_by(&other, "on the config's relay alone", 50, vec![]);
            relays[0].add_event(elsewhere.clone()).await.unwrap();

            // With no account, the config's relay is where things are.
            let before = note_by(&me, "before", 100, vec![]);
            assert_eq!(service.publish(&before).await, Ok(1));
            assert!(holds(&urls[0], before.id).await);
            assert_eq!(
                ids(&service.fetch_feed(Listing::Notes, &[other.public_key()], None, 50).await.unwrap().notes),
                [elsewhere.id]
            );

            // The account writes to another relay: that one is its own,
            // and the config's is neither written to nor asked.
            assert_eq!(service.use_relays_of(Some(me.public_key())).await, 1);
            assert_eq!(service.reachable_relays().await, [urls[1].clone()]);
            let after = note_by(&me, "after", 200, vec![]);
            assert_eq!(service.publish(&after).await, Ok(1));
            assert!(holds(&urls[1], after.id).await && !holds(&urls[0], after.id).await);
            let unseen = note_by(&other, "on the config's relay, later", 300, vec![]);
            relays[0].add_event(unseen.clone()).await.unwrap();
            assert!(
                service
                    .fetch_feed(Listing::Notes, &[other.public_key()], Some(350), 50)
                    .await
                    .unwrap()
                    .notes
                    .iter()
                    .all(|note| note.id != unseen.id)
            );

            // Signed out, the config's relay is back in use.
            assert_eq!(service.use_relays_of(None).await, 0);
            assert_eq!(service.reachable_relays().await, [urls[0].clone()]);
            assert!(
                ids(&service.fetch_feed(Listing::Notes, &[other.public_key()], None, 50).await.unwrap().notes)
                    .contains(&unseen.id)
            );
        });
        // A relay list that names nowhere that answers changes nothing.
        with_relays_reaching("own-no-stand-down", 1, reach, async |service, relays, urls| {
            let me = Keys::generate();
            let dead = RelayUrl::parse("ws://127.0.0.1:9").unwrap();
            relays[0].add_event(relay_list(&me, &[&dead], &[])).await.unwrap();
            service.use_relays_of(Some(me.public_key())).await;
            assert_eq!(service.reachable_relays().await, [urls[0].clone()]);
            assert_eq!(service.publish(&note_by(&me, "still here", 100, vec![])).await, Ok(1));
        });
    }

    #[test]
    fn what_the_account_writes_goes_to_the_relays_its_list_names_and_to_those_it_is_meant_for() {
        with_relays("outbox-publish", 4, 20, async |service, relays, urls| {
            let (me, friend) = (Keys::generate(), Keys::generate());
            // The account writes to a relay the config doesn't name, and
            // to one it does; a friend reads a third.
            relays[0].add_event(relay_list(&me, &[&urls[0], &urls[1]], &[&urls[3]])).await.unwrap();
            relays[0].add_event(relay_list(&friend, &[&urls[3]], &[&urls[2]])).await.unwrap();
            assert_eq!(service.use_relays_of(Some(me.public_key())).await, 1);
            assert_eq!(service.client.relays().await.len(), 2);
            tokio::time::sleep(Duration::from_millis(300)).await;

            // A note that names nobody: the account's own relays, both.
            let alone = note_by(&me, "to nobody", 100, vec![]);
            assert_eq!(service.publish(&alone).await, Ok(2));
            assert!(holds(&urls[1], alone.id).await);
            assert!(!holds(&urls[2], alone.id).await);

            // A note that names the friend: their relay too, the one they
            // read and not the one they write to.
            let said = note_by(&me, "to a friend", 200, vec![Tag::public_key(friend.public_key())]);
            assert_eq!(service.publish(&said).await, Ok(3));
            assert!(holds(&urls[0], said.id).await && holds(&urls[1], said.id).await && holds(&urls[2], said.id).await);
            assert!(!holds(&urls[3], said.id).await);
            assert_eq!(service.seen_on(&[said.id]).get(&said.id).map(Vec::len), Some(3));

            // A contact list names the friend, and is not meant for them.
            let follows =
                EventBuilder::new(Kind::ContactList, "").tag(Tag::public_key(friend.public_key())).finalize(&me).unwrap();
            assert_eq!(service.publish(&follows).await, Ok(2));
            assert!(holds(&urls[1], follows.id).await);
            assert!(!holds(&urls[2], follows.id).await);

            // Signed out, the relays the list named are nobody's.
            assert_eq!(service.use_relays_of(None).await, 0);
            assert_eq!(service.client.relays().await.into_keys().collect::<Vec<_>>(), [urls[0].clone()]);
            let after = note_by(&me, "after", 300, vec![]);
            assert_eq!(service.publish(&after).await, Ok(1));
            assert!(!holds(&urls[1], after.id).await);
        });
    }

    #[test]
    fn what_names_somebody_goes_to_every_relay_they_read_whatever_was_made_of_it_before() {
        with_relays("deliver-all", 8, 20, async |service, relays, urls| {
            let (me, friend, other) = (Keys::generate(), Keys::generate(), Keys::generate());
            // The friend reads five relays, none of them the account's;
            // somebody else reads one of those and one more.
            let reads: Vec<&RelayUrl> = urls[1..6].iter().collect();
            relays[0].add_event(relay_list(&me, &[&urls[0]], &[&urls[0]])).await.unwrap();
            relays[0].add_event(relay_list(&friend, &[&urls[7]], &reads)).await.unwrap();
            relays[0].add_event(relay_list(&other, &[&urls[7]], &[&urls[5], &urls[6]])).await.unwrap();
            // Of the five: one did not connect a moment ago, one said no
            // to a question for good, one is gone, and one the account
            // never connects to.
            service.leave_alone(&urls[2], "it did not connect");
            service.reached().refused.insert(urls[3].clone());
            relays[4].shutdown();
            service.reached().blocked.insert(urls[5].clone());
            tokio::time::sleep(Duration::from_millis(300)).await;

            // A note for the friend is sent to all it can be sent to: not
            // to two of them, and not past those that failed a question.
            let said = note_by(&me, "to a friend", 100, vec![Tag::public_key(friend.public_key())]);
            assert_eq!(service.publish(&said).await, Ok(4), "the account's own, and three of the friend's");
            for took in [&urls[0], &urls[1], &urls[2], &urls[3]] {
                assert!(holds(took, said.id).await, "{took}");
            }
            for not in [&urls[5], &urls[6], &urls[7]] {
                assert!(!holds(not, said.id).await, "{not}: blocked, or read by nobody it names");
            }

            // One that names both goes where either reads.
            let both =
                note_by(&me, "to both", 200, vec![Tag::public_key(friend.public_key()), Tag::public_key(other.public_key())]);
            assert_eq!(service.publish(&both).await, Ok(5));
            assert!(holds(&urls[6], both.id).await && holds(&urls[1], both.id).await);
            assert!(!holds(&urls[5], both.id).await && !holds(&urls[7], both.id).await);
        });
    }

    #[test]
    fn the_newest_list_is_the_one_that_counts() {
        let keys = Keys::generate();
        let list =
            |at: u64| EventBuilder::new(Kind::Bookmarks, "").custom_created_at(Timestamp::from_secs(at)).finalize(&keys).unwrap();
        let (older, newer) = (list(1_000), list(2_000));
        assert_eq!(newest([older.clone(), newer.clone()]).map(|list| list.id), Some(newer.id));
        assert_eq!(newest([newer.clone(), older]).map(|list| list.id), Some(newer.id), "whichever order they arrive in");
        assert!(newest([]).is_none(), "no list at all");
    }

    fn id(byte: u8) -> EventId {
        EventId::from_byte_array([byte; 32])
    }

    fn e(note: EventId) -> Vec<String> {
        vec!["e".to_string(), note.to_hex()]
    }

    fn fields(tags: &[&[&str]]) -> PrivateTags {
        tags.iter().map(|tag| tag.iter().map(ToString::to_string).collect()).collect()
    }

    /// The bookmark list another client would have written for the account
    /// `keys`: `tags` for anyone to read, and `content`, as it stands.
    fn list_of(keys: &Keys, tags: &PrivateTags, content: &str, at: u64) -> Event {
        EventBuilder::new(Kind::Bookmarks, content)
            .tags(tags.iter().map(|tag| Tag::parse(tag).unwrap()))
            .custom_created_at(Timestamp::from_secs(at))
            .finalize(keys)
            .unwrap()
    }

    /// What `keys` encrypts to itself the new way: `private`, as a
    /// bookmark list's content.
    fn kept(keys: &Keys, private: &PrivateTags) -> String {
        keys.nip44_encrypt(&keys.public_key(), &bookmarks::encode(private)).unwrap()
    }

    /// What the bookmark list `list` of `keys` keeps to itself, read with
    /// the key itself, as another client would.
    fn kept_in(keys: &Keys, list: &Event) -> PrivateTags {
        bookmarks::decode(&keys.nip44_decrypt(&keys.public_key(), &list.content).unwrap()).unwrap()
    }

    fn tags_of(list: &Event) -> PrivateTags {
        list.tags.iter().map(|tag| tag.as_slice().to_vec()).collect()
    }

    /// Run `test` for an account whose key a remote signer keeps, which
    /// decrypts for it (`decrypting`) or won't, against a relay in this
    /// process, and `other_relays` beside it: the client, what signs for
    /// the account, and the account's key, with which another client would
    /// have written its lists.
    fn with_bookmarking_account<F: Future<Output = ()>>(
        name: &str,
        decrypting: bool,
        other_relays: &[&str],
        test: impl FnOnce(NostrService, Signer, Keys) -> F,
    ) {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let keys = Keys::generate();
        let approves = Approves { signing: true, decrypting };
        with_remote_signer_for(keys.clone(), None, approves, async |bunker| {
            let relay = bunker.relays().first().unwrap().to_string();
            let relays = std::iter::once(relay).chain(other_relays.iter().map(ToString::to_string)).collect();
            let service = NostrService::open(path.clone(), relays).await.unwrap();
            let signer = Signer::connected_to(bunker).await;
            test(service, signer, keys).await;
        });
        let _ = std::fs::remove_dir_all(&path);
    }

    /// A list of `kind` by `keys` with `tags` and `content`, written at `at`.
    fn a_list(keys: &Keys, kind: Kind, tags: &PrivateTags, content: &str, at: u64) -> Event {
        EventBuilder::new(kind, content)
            .tags(tags.iter().map(|tag| Tag::parse(tag).unwrap()))
            .custom_created_at(Timestamp::from_secs(at))
            .finalize(keys)
            .unwrap()
    }

    fn url(relay: &str) -> RelayUrl {
        RelayUrl::parse(relay).unwrap()
    }

    #[test]
    fn the_accounts_relays_are_read_from_its_lists_and_changed_as_another_client_left_them() {
        with_bookmarking_account("relays-change", true, &[], async |service, signer, keys| {
            let account = keys.public_key();
            let (home, open, kept_relay) = ("wss://home.example.com/", "wss://open.example.com/", "wss://kept.example.com/");
            // As Amethyst leaves them: unmarked relays, a tag of its own,
            // and search relays said to anyone and kept private.
            let advertised = a_list(&keys, Kind::RelayList, &fields(&[&["r", home], &["client", "Amethyst"]]), "", 1_000);
            let private = fields(&[&["relay", kept_relay]]);
            let public = fields(&[&["client", "Amethyst"], &["relay", open]]);
            let search = a_list(&keys, Kind::SearchRelays, &public, &kept(&keys, &private), 1_000);
            service.publish(&advertised).await.unwrap();
            service.publish(&search).await.unwrap();

            // Not asked to be read, what a list keeps to itself is left
            // alone: only what anyone can read is there.
            let closed = service.relay_lists(Source::Relays, &signer, account, None, &[]).await.unwrap();
            assert_eq!(closed.sets().of(Section::Search), [url(open)]);
            assert_eq!(*closed.of(Section::Search).kept(), Kept::Unread);

            let read = service.relay_lists(Source::Relays, &signer, account, Some(closed), &Section::LISTS).await.unwrap();
            let sets = read.sets();
            assert_eq!((sets.of(Section::Outbox), sets.of(Section::Inbox)), (&[url(home)][..], &[url(home)][..]));
            assert_eq!(sets.of(Section::Search), [url(open), url(kept_relay)]);
            assert!(matches!(read.of(Section::Search).kept(), Kept::Read(_)));
            assert!(sets.of(Section::Blocked).is_empty());
            let again = service.relay_lists(Source::Store, &signer, account, Some(read.clone()), &Section::LISTS).await;
            assert_eq!(again, Ok(read.clone()));

            // A relay the account now writes to is one of its own, and is
            // told so; the list is otherwise as it was.
            let joining = LocalRelay::builder().build();
            joining.run().await.unwrap();
            let joined = joining.url().await;
            let (outbox, inbox) = ([url(home), joined.clone()], [url(home)]);
            let changed = service.set_advertised_relays(&signer, account, &outbox, &inbox, false).await.unwrap().unwrap();
            assert!(changed.created_at > advertised.created_at && changed.verify().is_ok());
            assert_eq!(tags_of(&changed), fields(&[&["client", "Amethyst"], &["r", home], &["r", joined.as_str(), "write"]]));
            // The config's relay, and the two the list says it writes to.
            assert_eq!(service.client.relays().await.len(), 3);
            assert!(holds(&joined, changed.id).await);
            assert_eq!(service.stored_list(Kind::RelayList, account).await.map(|list| list.id), Some(changed.id));
            // The same relays again: nothing goes out.
            let same = service.set_advertised_relays(&signer, account, &outbox, &inbox, false).await.unwrap();
            assert_eq!(same.map(|list| list.id), Some(changed.id));
            // Left again: the relay is told that too, and is no longer one
            // of the account's.
            let left = service.set_advertised_relays(&signer, account, &[url(home)], &[], false).await.unwrap().unwrap();
            assert_eq!(tags_of(&left), fields(&[&["client", "Amethyst"], &["r", home, "write"]]));
            assert!(holds(&joined, left.id).await);
            assert_eq!(service.client.relays().await.len(), 2);
            joining.shutdown();

            // A new search relay goes where the list keeps them, to itself;
            // the others stay where they were.
            let new = "wss://new.example.com/";
            let wanted = [url(open), url(kept_relay), url(new)];
            let known = Some(read.of(Section::Search));
            let added = service.set_listed_relays(&signer, account, Section::Search, &wanted, false, known).await.unwrap();
            assert_eq!(added.relays(), wanted);
            let ours = added.list().unwrap().clone();
            assert!(ours.created_at > search.created_at && ours.verify().is_ok());
            assert_eq!(tags_of(&ours), public);
            assert_eq!(kept_in(&keys, &ours), fields(&[&["relay", kept_relay], &["relay", new]]));
            // The same again: nothing goes out. In another order, it does.
            let same = service.set_listed_relays(&signer, account, Section::Search, &wanted, false, Some(added.clone())).await;
            assert_eq!(same.unwrap().list().map(|list| list.id), Some(ours.id));
            let moved = [url(open), url(new), url(kept_relay)];
            let moved_list =
                service.set_listed_relays(&signer, account, Section::Search, &moved, false, Some(added)).await.unwrap();
            assert_eq!(moved_list.relays(), moved);
            // One said to anyone is taken out of what is said to anyone.
            let fewer = [url(kept_relay), url(new)];
            let fewer_list =
                service.set_listed_relays(&signer, account, Section::Search, &fewer, false, Some(moved_list)).await.unwrap();
            assert_eq!(tags_of(fewer_list.list().unwrap()), fields(&[&["client", "Amethyst"]]));
            let again = service.relay_lists(Source::Relays, &signer, account, None, &[Section::Search]).await.unwrap();
            assert_eq!(again.sets().of(Section::Search), fewer);
        });
    }

    #[test]
    fn a_first_relay_list_is_only_written_after_saying_so() {
        with_bookmarking_account("relays-first", true, &[], async |service, signer, keys| {
            let account = keys.public_key();
            let none = service.relay_lists(Source::Relays, &signer, account, None, &Section::LISTS).await.unwrap();
            assert_eq!(none.sets(), RelayLists::default().sets());
            assert_eq!(none.advertised, None);

            // The relay it will write to is there to answer: a first list
            // is not written while one of the account's relays doesn't.
            let writing = LocalRelay::builder().build();
            writing.run().await.unwrap();
            let (outbox, search) = ([writing.url().await], [url("wss://search.example.com")]);
            // Nothing to write is nothing to refuse.
            assert_eq!(service.set_advertised_relays(&signer, account, &[], &[], false).await, Ok(None));
            assert_eq!(service.set_advertised_relays(&signer, account, &outbox, &[], false).await, Err(ListError::NoList));
            let refused = service.set_listed_relays(&signer, account, Section::Search, &search, false, None).await;
            assert_eq!(refused, Err(ListError::NoList));
            assert_eq!(service.stored_list(Kind::RelayList, account).await, None);
            assert_eq!(service.stored_list(Kind::SearchRelays, account).await, None);

            let first = service.set_advertised_relays(&signer, account, &outbox, &[], true).await.unwrap().unwrap();
            assert_eq!(tags_of(&first), fields(&[&["r", outbox[0].as_str(), "write"]]));
            // A first search relay list says its relays to anyone, and a
            // first list of blocked relays keeps them to itself.
            let first = service.set_listed_relays(&signer, account, Section::Search, &search, true, None).await.unwrap();
            let list = first.list().unwrap();
            assert_eq!(tags_of(list), fields(&[&["relay", search[0].as_str()]]));
            assert_eq!(list.content, "");
            let blocked = [url("wss://blocked.example.com")];
            let first = service.set_listed_relays(&signer, account, Section::Blocked, &blocked, true, None).await.unwrap();
            let list = first.list().unwrap();
            assert_eq!((list.kind.as_u16(), list.tags.len()), (10006, 0));
            assert_eq!(kept_in(&keys, list), fields(&[&["relay", blocked[0].as_str()]]));
            let read = service.relay_lists(Source::Relays, &signer, account, None, &Section::LISTS).await.unwrap();
            assert_eq!(read.sets().of(Section::Blocked), blocked);
            writing.shutdown();
        });
    }

    #[test]
    fn the_accounts_media_servers_are_its_list_and_a_first_one_is_only_written_after_saying_so() {
        with_bookmarking_account("media-servers", true, &[], async |service, signer, keys| {
            let account = keys.public_key();
            let server = |name: &str| Url::parse(name).unwrap();
            let (first, second) = (server("https://one.example.com/"), server("https://two.example.com/"));
            assert_eq!(service.media_server_list(Source::Relays, account).await, Ok(None));

            let wanted = [first.clone()];
            assert_eq!(service.set_media_servers(&signer, account, &wanted, false).await, Err(ListError::NoList));
            assert_eq!(service.stored_list(Kind::BlossomServerList, account).await, None);
            let written = service.set_media_servers(&signer, account, &wanted, true).await.unwrap().unwrap();
            assert_eq!(tags_of(&written), fields(&[&["server", "https://one.example.com"]]));
            assert_eq!(written.pubkey, account);
            // The store has it at once, and the relays when asked.
            assert_eq!(service.media_server_list(Source::Store, account).await, Ok(Some(written.clone())));
            assert_eq!(service.media_server_list(Source::Relays, account).await, Ok(Some(written.clone())));
            // What it says already is not written again.
            assert_eq!(service.set_media_servers(&signer, account, &wanted, false).await, Ok(Some(written.clone())));

            // Another put first: the list that replaces it is the newer.
            let changed =
                service.set_media_servers(&signer, account, &[second.clone(), first.clone()], false).await.unwrap().unwrap();
            assert_eq!(blossom::servers(Some(&changed)), [second, first]);
            assert!(changed.created_at > written.created_at);
            assert_eq!(service.media_server_list(Source::Relays, account).await, Ok(Some(changed)));
        });
    }

    #[test]
    fn listed_relays_that_cannot_be_read_are_not_written_over() {
        with_bookmarking_account("relays-closed", false, &[], async |service, signer, keys| {
            let account = keys.public_key();
            let (open, kept_relay) = ("wss://open.example.com/", "wss://kept.example.com/");
            let private = fields(&[&["relay", kept_relay]]);
            let search = a_list(&keys, Kind::SearchRelays, &fields(&[&["relay", open]]), &kept(&keys, &private), 1_000);
            service.publish(&search).await.unwrap();

            // What anyone can read is read, and that the rest wasn't is said.
            let read = service.relay_lists(Source::Relays, &signer, account, None, &Section::LISTS).await.unwrap();
            assert_eq!(read.sets().of(Section::Search), [url(open)]);
            assert!(matches!(read.of(Section::Search).kept(), Kept::Unreadable(_)));

            let wanted = [url(open), url("wss://new.example.com")];
            let refused = service.set_listed_relays(&signer, account, Section::Search, &wanted, true, None).await;
            assert!(matches!(refused, Err(ListError::Unreadable(_))), "{refused:?}");
            assert_eq!(service.stored_list(Kind::SearchRelays, account).await.map(|list| list.id), Some(search.id));
            // The relay list keeps nothing to itself, and is changed all the same.
            let outbox = [url("wss://out.example.com")];
            assert!(service.set_advertised_relays(&signer, account, &outbox, &[], true).await.unwrap().is_some());
        });
    }

    #[test]
    fn what_the_accounts_relays_do_not_have_is_looked_up_where_its_list_says() {
        with_relays("lookup", 3, 20, async |service, relays, urls| {
            let far = Keys::generate();
            let profile = EventBuilder::new(Kind::Metadata, r#"{"name":"Far"}"#).finalize(&far).unwrap();
            let there = note_by(&far, "on theirs", 100, vec![]);
            // Their relay list and their profile are on the indexer alone,
            // and their notes where the list says.
            relays[1].add_event(relay_list(&far, &[&urls[2]], &[])).await.unwrap();
            relays[1].add_event(profile).await.unwrap();
            relays[2].add_event(there.clone()).await.unwrap();

            // With nowhere to look things up, they are not found.
            assert!(service.fetch_feed(Listing::Notes, &[far.public_key()], None, 50).await.unwrap().notes.is_empty());
            assert!(service.fetch_profiles_where_written(vec![far.public_key()]).await.is_empty());

            // With the indexer, they are, and asked for again at once.
            service.use_listed(vec![urls[1].clone()], Vec::new());
            assert_eq!(ids(&service.fetch_feed(Listing::Notes, &[far.public_key()], None, 50).await.unwrap().notes), [there.id]);
            let found = service.fetch_profiles_where_written(vec![far.public_key()]).await;
            assert_eq!(found.iter().map(|(_, profile)| profile.name.as_deref()).collect::<Vec<_>>(), [Some("Far")]);
        });
    }

    #[test]
    fn a_blocked_relay_is_never_connected_to_on_anyones_word() {
        with_relays("blocked", 3, 20, async |service, relays, urls| {
            let far = Keys::generate();
            let (blocked_note, other_note) =
                (note_by(&far, "on the blocked one", 100, vec![]), note_by(&far, "elsewhere", 200, vec![]));
            relays[0].add_event(relay_list(&far, &[&urls[1], &urls[2]], &[])).await.unwrap();
            relays[1].add_event(blocked_note.clone()).await.unwrap();
            relays[2].add_event(other_note.clone()).await.unwrap();
            service.use_listed(Vec::new(), vec![urls[1].clone()]);

            // Not for someone's notes, not for a note said to be there,
            // and not to search.
            assert_eq!(
                ids(&service.fetch_feed(Listing::Notes, &[far.public_key()], None, 50).await.unwrap().notes),
                [other_note.id]
            );
            let said = vec![(blocked_note.id, Whereabouts { author: None, relay: Some(urls[1].clone()) })];
            assert!(service.notes_listed(said).await.is_empty());
            let searched = service.search(&[urls[1].clone()], "blocked", SearchFor::Notes).await;
            assert!(matches!(searched, Err(FetchError::NoRelayReachable)));
            assert_eq!(service.others.relays().await.into_keys().collect::<Vec<_>>(), [urls[2].clone()]);
        });
    }

    #[test]
    fn a_draft_is_kept_on_the_relay_of_this_machine_and_on_no_other() {
        with_bookmarking_account("drafts", true, &[], async |service, signer, keys| {
            let account = keys.public_key();
            let reply = Target::Reply(id(1));
            // With nobody signed in, the relay of this machine takes nothing.
            assert!(service.keep_draft(&signer, account, Target::Note, &Draft::of_text("too soon"), &[]).await.is_err());
            service.use_relays_of(Some(account)).await;

            service.keep_draft(&signer, account, Target::Note, &Draft::of_text("half a thought"), &[]).await.unwrap();
            let said = Tag::parse(["imeta", "url https://cdn.example.com/abc.png", "m image/png"]).unwrap();
            service.keep_draft(&signer, account, reply, &Draft::of_text("an answer"), std::slice::from_ref(&said)).await.unwrap();
            // Written again within the second, it replaces what was there.
            service.keep_draft(&signer, account, Target::Note, &Draft::of_text("a whole thought"), &[]).await.unwrap();
            let kept = service.kept_drafts(&signer, account).await.unwrap();
            assert_eq!(kept.len(), 2, "{kept:?}");
            assert!(kept.contains(&(Target::Note, Draft::of_text("a whole thought"), Vec::new())));
            // With what it says of the file it links to.
            assert!(kept.contains(&(reply, Draft::of_text("an answer"), vec![said.clone()])));

            // A new note about a passage from a page is kept with the
            // passage and the page, and comes back as that.
            let highlighted = Highlighted { passage: "to be".to_string(), source: "https://example.com/hamlet".to_string() };
            let marked = Draft { text: "or not".to_string(), highlighted: Some(highlighted) };
            service.keep_draft(&signer, account, Target::Note, &marked, &[]).await.unwrap();
            let kept = service.kept_drafts(&signer, account).await.unwrap();
            assert!(kept.contains(&(Target::Note, marked, Vec::new())), "{kept:?}");
            let wraps = service.events(Source::Store, vec![Filter::new().kind(DRAFT_KIND).author(account)]).await.unwrap();
            assert!(wraps.iter().all(|wrap| !wrap.content.contains("to be") && !wrap.content.contains("hamlet")));

            // They are in the store, where nobody else can read them, and
            // on none of the account's other relays.
            let wraps = service.events(Source::Store, vec![Filter::new().kind(DRAFT_KIND).author(account)]).await.unwrap();
            assert_eq!(wraps.len(), 2);
            let elsewhere = service.client.relays().await.into_keys().next().unwrap();
            for wrap in &wraps {
                assert!(wrap.verify().is_ok() && !wrap.content.contains("thought") && !wrap.content.contains("answer"));
                assert!(!holds(&elsewhere, wrap.id).await);
            }

            // Done with, it is kept as that, and is no draft any more.
            service.keep_draft(&signer, account, Target::Note, &Draft::of_text("  "), &[]).await.unwrap();
            assert_eq!(service.kept_drafts(&signer, account).await.unwrap(), [(reply, Draft::of_text("an answer"), vec![said])]);
            // Signed out, the relay takes nothing again.
            service.use_relays_of(None).await;
            assert!(service.keep_draft(&signer, account, reply, &Draft::of_text("later"), &[]).await.is_err());
        });
    }

    #[test]
    fn a_bookmark_is_one_change_to_the_list_another_client_wrote() {
        with_bookmarking_account("bookmark-change", true, &[], async |service, signer, keys| {
            let account = keys.public_key();
            let public = fields(&[&["e", &id(1).to_hex()], &["t", "nostr"], &["title", "Mine"]]);
            let private = fields(&[&["e", &id(2).to_hex(), "wss://relay.example.com/"], &["a", "30023:abc:post"]]);
            let theirs = list_of(&keys, &public, &kept(&keys, &private), 1_000);
            service.publish(&theirs).await.unwrap();

            // Read: what only the account can see. What anyone can is no
            // bookmark here.
            let read = service.bookmarks(Source::Relays, &signer, account, None).await.unwrap();
            assert_eq!(read.list().map(|list| list.id), Some(theirs.id));
            assert!(read.has(&id(2)) && !read.has(&id(1)) && !read.has(&id(3)));
            assert_eq!(service.bookmarks(Source::Store, &signer, account, None).await.as_ref(), Ok(&read));

            // A note that is on the relay is bookmarked with where it is.
            let found = note("worth finding again", 500, &[]);
            service.publish(&found).await.unwrap();
            let added = service.set_bookmarked(&signer, account, found.id, true, false, Some(read)).await.unwrap();
            assert!(added.has(&found.id) && added.has(&id(2)));
            let ours = added.list().unwrap().clone();
            assert_eq!(service.stored_list(Kind::Bookmarks, account).await.map(|list| list.id), Some(ours.id));
            assert_eq!((ours.kind, ours.pubkey), (Kind::Bookmarks, account));
            assert!(ours.created_at > theirs.created_at && ours.verify().is_ok());
            assert_eq!(tags_of(&ours), public, "what anyone can read is as it was");
            let hinted = kept_in(&keys, &ours);
            assert_eq!(hinted[..2], private[..], "and so is what was kept private");
            assert_eq!(hinted[2][..2], e(found.id)[..]);
            assert!(hinted[2][2].starts_with("ws://"), "{:?}", hinted[2]);
            assert_eq!(hinted.len(), 3);

            // Bookmarked already: nothing goes out.
            let again = service.set_bookmarked(&signer, account, found.id, true, false, Some(added.clone())).await.unwrap();
            assert_eq!(again.list().map(|list| list.id), Some(ours.id));

            // A note that anyone can see in the list has no bookmark here
            // to take off: nothing goes out, and it stays where it is.
            let same = service.set_bookmarked(&signer, account, id(1), false, false, Some(again)).await.unwrap();
            assert_eq!(same.list().map(|list| list.id), Some(ours.id));
            // Bookmarked here, it is kept private as any other note is.
            let both = service.set_bookmarked(&signer, account, id(1), true, false, Some(same)).await.unwrap();
            assert!(both.has(&id(1)));
            assert_eq!(tags_of(both.list().unwrap()), public);
            assert_eq!(kept_in(&keys, both.list().unwrap()).last(), Some(&e(id(1))));

            // Taken off a note kept private, read anew from the relays.
            let least = service.set_bookmarked(&signer, account, id(2), false, false, None).await.unwrap();
            assert!(!least.has(&id(2)) && least.has(&found.id) && least.has(&id(1)));
            let list = least.list().unwrap();
            assert_eq!(tags_of(list), public, "what anyone can read is still as it was");
            assert_eq!(kept_in(&keys, list), [private[1].clone(), hinted[2].clone(), e(id(1))]);
            // The relay has the last one, and no other.
            let on_relay = service.bookmarks(Source::Relays, &signer, account, None).await.unwrap();
            assert_eq!(on_relay.list().map(|list| list.id), Some(list.id));
        });
    }

    #[test]
    fn the_first_bookmark_list_is_only_written_when_the_account_says_so() {
        with_bookmarking_account("bookmark-first", true, &[], async |service, signer, keys| {
            let account = keys.public_key();
            let none = service.bookmarks(Source::Relays, &signer, account, None).await.unwrap();
            assert_eq!(none, Bookmarks::default());

            let refused = service.set_bookmarked(&signer, account, id(1), true, false, Some(none.clone())).await;
            assert_eq!(refused, Err(ListError::NoList));
            assert!(service.stored_list(Kind::Bookmarks, account).await.is_none(), "nothing was written");
            // Taking off what isn't there needs no list either.
            assert_eq!(service.set_bookmarked(&signer, account, id(1), false, false, None).await, Ok(none));

            let first = service.set_bookmarked(&signer, account, id(1), true, true, None).await.unwrap();
            let list = first.list().unwrap();
            assert!(first.has(&id(1)) && list.tags.is_empty());
            assert_eq!(kept_in(&keys, list), [e(id(1))], "as another client reads it");

            // With nothing left to keep, the list has no content.
            let emptied = service.set_bookmarked(&signer, account, id(1), false, false, Some(first)).await.unwrap();
            let list = emptied.list().unwrap();
            assert!(!emptied.has(&id(1)) && list.tags.is_empty() && list.content.is_empty());
            // Which is read without decrypting anything, and added to.
            let read = service.bookmarks(Source::Relays, &signer, account, None).await.unwrap();
            assert_eq!(read, emptied);
            let refilled = service.set_bookmarked(&signer, account, id(2), true, false, None).await.unwrap();
            assert_eq!(kept_in(&keys, refilled.list().unwrap()), [e(id(2))]);
        });
    }

    #[test]
    fn no_first_list_is_written_while_a_relay_that_may_have_one_does_not_answer() {
        // Nothing listens at the second relay.
        with_bookmarking_account("bookmark-incomplete", true, &["ws://127.0.0.1:9"], async |service, signer, keys| {
            let account = keys.public_key();
            // To read, the relay that answers is enough.
            let none = service.bookmarks(Source::Relays, &signer, account, None).await.unwrap();
            assert_eq!(none, Bookmarks::default());

            // To write a first list, it isn't, whatever the account says.
            for first_list in [false, true] {
                let unsure = service.set_bookmarked(&signer, account, id(1), true, first_list, None).await;
                assert_eq!(unsure, Err(ListError::Fetch(FetchError::Incomplete)));
            }
            assert!(service.stored_list(Kind::Bookmarks, account).await.is_none(), "nothing was written");
            let person = Keys::generate().public_key();
            let unsure = service.set_following(&signer, account, person, true, true).await;
            assert_eq!(unsure, Err(FollowError::Fetch(FetchError::Incomplete)), "nor a first contact list");

            // A list that is found is changed, wherever it was found.
            service.publish(&list_of(&keys, &PrivateTags::new(), "", 1_000)).await.unwrap();
            let added = service.set_bookmarked(&signer, account, id(1), true, false, None).await.unwrap();
            assert_eq!(kept_in(&keys, added.list().unwrap()), [e(id(1))]);
        });
    }

    #[test]
    fn a_list_from_an_older_client_is_read_and_written_back_the_new_way() {
        with_bookmarking_account("bookmark-old", true, &[], async |service, signer, keys| {
            let account = keys.public_key();
            let private = fields(&[&["e", &id(2).to_hex()]]);
            let old_way = keys.nip04_encrypt(&account, &bookmarks::encode(&private)).unwrap();
            service.publish(&list_of(&keys, &PrivateTags::new(), &old_way, 1_000)).await.unwrap();

            let read = service.bookmarks(Source::Relays, &signer, account, None).await.unwrap();
            assert!(read.has(&id(2)));
            let added = service.set_bookmarked(&signer, account, id(3), true, false, Some(read)).await.unwrap();
            let list = added.list().unwrap();
            assert!(!list.content.contains("?iv="), "{}", list.content);
            assert_eq!(kept_in(&keys, list), [e(id(2)), e(id(3))]);
        });
    }

    #[test]
    fn a_list_that_cannot_be_read_is_not_written_over() {
        // The remote signer signs, and decrypts nothing.
        with_bookmarking_account("bookmark-unreadable", false, &[], async |service, signer, keys| {
            let account = keys.public_key();
            let private = fields(&[&["e", &id(2).to_hex()]]);
            let public = fields(&[&["e", &id(1).to_hex()]]);
            let theirs = list_of(&keys, &public, &kept(&keys, &private), 1_000);
            service.publish(&theirs).await.unwrap();

            let unread = service.bookmarks(Source::Relays, &signer, account, None).await;
            assert!(matches!(unread, Err(ListError::Unreadable(SignError::Remote(_)))), "{unread:?}");
            for bookmark in [true, false] {
                let unchanged = service.set_bookmarked(&signer, account, id(1), bookmark, true, None).await;
                assert!(matches!(unchanged, Err(ListError::Unreadable(_))), "{unchanged:?}");
            }
            assert_eq!(service.stored_list(Kind::Bookmarks, account).await.map(|list| list.id), Some(theirs.id));

            // A list read before is not decrypted again: nothing is asked
            // of the signer but to encrypt and to sign.
            let known = Bookmarks::new(Some(theirs.clone()), private.clone());
            assert_eq!(service.bookmarks(Source::Relays, &signer, account, Some(known.clone())).await.as_ref(), Ok(&known));
            let added = service.set_bookmarked(&signer, account, id(3), true, false, Some(known)).await.unwrap();
            assert_eq!(kept_in(&keys, added.list().unwrap()), [e(id(2)), e(id(3))]);
        });
    }

    #[test]
    fn what_decrypts_to_something_else_than_tags_is_not_a_list_to_change() {
        with_bookmarking_account("bookmark-not-tags", true, &[], async |service, signer, keys| {
            let account = keys.public_key();
            let words = keys.nip44_encrypt(&account, "secret words").unwrap();
            let theirs = list_of(&keys, &PrivateTags::new(), &words, 1_000);
            service.publish(&theirs).await.unwrap();

            let unread = service.bookmarks(Source::Relays, &signer, account, None).await;
            match unread {
                Err(ListError::Unreadable(SignError::Cipher(why))) => assert!(!why.contains("secret"), "{why}"),
                other => panic!("unreadable, not {other:?}"),
            }
            let unchanged = service.set_bookmarked(&signer, account, id(1), true, false, None).await;
            assert!(matches!(unchanged, Err(ListError::Unreadable(_))), "{unchanged:?}");
            assert_eq!(service.stored_list(Kind::Bookmarks, account).await.map(|list| list.id), Some(theirs.id));
        });
    }

    #[test]
    fn a_note_nobody_has_has_no_thread() {
        let (ids, _) = thread_in_store("nothing", &[note("something else", 100, &[])], EventId::from_byte_array([9; 32]));
        assert!(ids.is_empty());
    }

    #[test]
    fn a_list_of_authors_is_asked_about_in_one_filter_for_every_so_many_of_them() {
        assert_eq!(feed_filters(Listing::Notes, &people(3), None, 50).len(), 1);
        assert_eq!(feed_filters(Listing::Notes, &people(AUTHORS_PER_FILTER + 1), None, 50).len(), 2);
        assert!(feed_filters(Listing::Notes, &[], None, 50).is_empty(), "nobody followed, nothing to ask");
    }

    #[test]
    fn a_feed_filter_names_its_authors_its_page_and_only_what_a_list_is_made_of() {
        let authors = people(2);
        let filters = feed_filters(Listing::Notes, &authors, Some(1_000), 50);
        let filter = &filters[0];
        assert_eq!(filter.limit, Some(50));
        assert_eq!(filter.until, Some(Timestamp::from_secs(1_000)));
        assert_eq!(
            filter.kinds.as_ref().map(|kinds| kinds.iter().copied().collect::<Vec<_>>()),
            Some(vec![
                Kind::TextNote,
                Kind::Repost,
                Kind::GenericRepost,
                Kind::Custom(21),
                Kind::Custom(22),
                Kind::Comment,
                Kind::Custom(5128),
                Kind::Highlight,
                Kind::Custom(15128),
                ARTICLE_KIND,
                Kind::Custom(30402),
                Kind::Custom(33953),
                Kind::Custom(34235),
                Kind::Custom(34236),
                Kind::Custom(34609),
                Kind::Custom(35128),
                Kind::Custom(39731),
            ])
        );
        let articles = feed_filters(Listing::Articles, &authors, None, 50);
        assert_eq!(articles[0].kinds.as_ref().map(|kinds| kinds.iter().copied().collect::<Vec<_>>()), Some(vec![ARTICLE_KIND]));
        let named = filter.authors.as_ref().unwrap();
        assert!(authors.iter().all(|author| named.contains(author)) && named.len() == 2);
    }

    #[test]
    fn what_is_announced_as_handled_is_what_a_row_shows() {
        // Profiles, which have a page; what a row shows as a note; and
        // the two sorts of repost, which list one: what `just handler`
        // says Avestruz handles is no more and no less.
        let mut shown: Vec<u16> = [Kind::Metadata, Kind::Repost, Kind::GenericRepost]
            .iter()
            .chain(&super::NOTE_KINDS)
            .map(|kind| kind.as_u16())
            .collect();
        shown.sort_unstable();
        assert!(shown.iter().all(|kind| super::is_shown(Kind::from_u16(*kind))));
        assert!(!super::is_shown(Kind::Reaction));
        let mut announced: Vec<u16> =
            compose::justfile_list("handler-kinds").iter().map(|kind| kind.parse().expect("a kind is a number")).collect();
        announced.sort_unstable();
        assert_eq!(announced, shown);
    }

    #[test]
    fn an_author_who_published_twice_is_known_by_the_later_profile() {
        let keys = Keys::generate();
        let profile = |name: &str, at: u64| {
            EventBuilder::new(Kind::Metadata, format!(r#"{{"name":"{name}"}}"#))
                .custom_created_at(Timestamp::from_secs(at))
                .finalize(&keys)
                .unwrap()
        };

        for events in [[profile("old", 100), profile("new", 200)], [profile("new", 200), profile("old", 100)]] {
            let profiles = newest_profiles(events);
            assert_eq!(profiles.len(), 1);
            assert_eq!(profiles[0].0, keys.public_key());
            assert_eq!(profiles[0].1.name.as_deref(), Some("new"));
        }
    }
}
