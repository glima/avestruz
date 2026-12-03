// SPDX-License-Identifier: MIT

//! Who is in the account's network, as a provider of trust scores says
//! (NIP-85).
//!
//! An account may name, in a list of its own (kind 10040), somebody who
//! works out how far it can trust other people: a *provider*, and the
//! relay the provider keeps its answers on. An answer is a card (kind
//! 30382) the provider signs about one person, for this account, with
//! their rank from 0 to 100 on it. The account's network is then itself,
//! those it follows, and whoever the provider ranks at
//! [`MIN_RANK`] or higher. Somebody the provider has no card for is
//! outside it.
//!
//! Nothing here is built in: with no such list, there is no network, and
//! nothing is told apart by it. Which provider to trust, and with whose
//! notes, is the account's to say.
//!
//! A card is asked for when there is a use for it, about the people a
//! conversation on show is among and those who wrote to the account,
//! and kept in the event store with
//! everything else the relays sent. A person asked about once is not
//! asked about again while Avestruz runs.
//!
//! That the provider had *no* card for somebody is no event, and the
//! store can't keep it: it is kept beside it ([`Unranked`]), so that
//! whoever was outside the network the last time is outside it at once
//! the next time Avestruz runs, and not only when the provider's relay
//! has answered again. It is asked again all the same, once each run,
//! the first time they turn up: a provider may come to rank somebody.
//! What was not asked about for [`UNRANKED_KEPT_DAYS`] days is let go of.
//!
//! ```mermaid
//! flowchart TD
//!     person["Somebody who wrote in a conversation"] --> own{"The account itself, or somebody it follows?"}
//!     own -->|"yes"| inside["In the network"]
//!     own -->|"no"| asked{"Did the provider's relay answer about them?"}
//!     asked -->|"not yet, or it did not answer"| before{"Did it have no card for them, the last time it was asked?"}
//!     before -->|"yes"| outside
//!     before -->|"no"| unknown["Not known: nothing is made of it"]
//!     asked -->|"yes"| card{"Is there a card, with a rank of 5 or more?"}
//!     card -->|"yes"| inside
//!     card -->|"no"| outside["Outside the network"]
//! ```
//!
//! What is made of it is in [`crate::nostr::thread`] and in
//! [`crate::nostr::notifications`]: a note from outside the network
//! starts folded, in a conversation and among what the account is told
//! of.
//!
//! Only what the list says in the open is read. A provider the list
//! names in its encrypted part is not looked for: reading it would ask
//! the signer, which may be remote, every time Avestruz starts.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use nostr_sdk::prelude::{Event, Filter, Kind, PublicKey, RelayUrl};
use serde::{Deserialize, Serialize};

use crate::nostr::beside_store;

/// The kind of the list an account names its providers in.
pub const PROVIDERS_KIND: Kind = Kind::Custom(10040);

/// The kind of a card: what a provider says of one person.
pub const CARD_KIND: Kind = Kind::Custom(30382);

/// What a list calls the provider of ranks: the kind of its cards, and
/// which of the things on them it is trusted for.
const RANK_SERVICE: &str = "30382:rank";

/// The lowest rank that is in the network.
pub const MIN_RANK: u32 = 5;

/// How many people one filter asks about.
const PEOPLE_PER_FILTER: usize = 100;

/// Who works out ranks for the account, and where their cards are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    /// Who signs the cards.
    pub key: PublicKey,
    /// The relay the cards are on.
    pub relay: RelayUrl,
}

/// The provider of ranks that `list`, an account's list of providers,
/// names in the open: the first it names, if it names several.
pub fn rank_provider(list: &Event) -> Option<Provider> {
    list.tags.iter().find_map(|tag| match tag.as_slice() {
        [service, key, relay, ..] if service == RANK_SERVICE => {
            Some(Provider { key: PublicKey::parse(key).ok()?, relay: RelayUrl::parse(relay).ok()? })
        }
        _ => None,
    })
}

/// Who `card` is about, and the rank it gives them, if it gives one.
/// `None` of a card that is about nobody.
pub fn rank_on(card: &Event) -> Option<(PublicKey, Option<u32>)> {
    let field = |name: &str| {
        card.tags.iter().find_map(|tag| match tag.as_slice() {
            [first, value, ..] if first == name => Some(value.as_str()),
            _ => None,
        })
    };
    let subject = PublicKey::parse(field("d")?).ok()?;
    Some((subject, field("rank").and_then(|rank| rank.parse().ok())))
}

/// The filters that ask for the cards of `provider` about `people`.
pub fn card_filters(provider: &Provider, people: &[PublicKey]) -> Vec<Filter> {
    people
        .chunks(PEOPLE_PER_FILTER)
        .map(|chunk| Filter::new().kind(CARD_KIND).author(provider.key).identifiers(chunk.iter().map(PublicKey::to_hex)))
        .collect()
}

/// What the provider said of the people it was asked about: a rank, or
/// that it has none for them. Of anybody else, nothing is known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ranks(HashMap<PublicKey, Option<u32>>);

impl Ranks {
    /// The provider gave `person` this rank, or has none for them.
    pub fn set(&mut self, person: PublicKey, rank: Option<u32>) {
        self.0.insert(person, rank);
    }

    /// Take in what `other` knows, which is newer.
    pub fn extend(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    /// Whether the provider was asked about `person`, and answered.
    pub fn has(&self, person: &PublicKey) -> bool {
        self.0.contains_key(person)
    }

    /// Whether the provider was asked about `person` and gave them no
    /// rank: it has no card for them, or one that says nothing of it.
    pub fn unranked(&self, person: &PublicKey) -> bool {
        self.0.get(person).is_some_and(Option::is_none)
    }

    /// Whether the provider ranks `person` high enough to be in the
    /// network. `None` if it was not asked about them.
    pub fn in_network(&self, person: &PublicKey) -> Option<bool> {
        self.0.get(person).map(|rank| rank.is_some_and(|rank| rank >= MIN_RANK))
    }

    /// How many of those it was asked about it does not rank high
    /// enough to be in the network.
    pub fn outside(&self) -> usize {
        self.0.values().filter(|rank| rank.is_none_or(|rank| rank < MIN_RANK)).count()
    }

    /// How many people it was asked about.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether it was asked about nobody.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The account's network, as things stand: who it is, who it follows,
/// and what its provider said, if it has one.
#[derive(Debug, Clone, Copy)]
pub struct Network<'a> {
    pub me: Option<PublicKey>,
    pub follows: &'a HashSet<PublicKey>,
    /// `None` with no provider: there is then no network to be outside of.
    pub ranks: Option<&'a Ranks>,
}

impl Network<'_> {
    /// Whether `person` is in the network: `Some(false)` only of
    /// somebody the provider was asked about and does not rank high
    /// enough. `None` while that is not known. With no provider,
    /// everybody is.
    pub fn has(&self, person: &PublicKey) -> Option<bool> {
        let Some(ranks) = self.ranks else {
            return Some(true);
        };
        if self.me == Some(*person) || self.follows.contains(person) {
            return Some(true);
        }
        ranks.in_network(person)
    }

    /// Those of `people` the provider is still to be asked about, each
    /// once: not the account, nor who it follows, nor anybody it
    /// answered about already. Nobody, with no provider.
    pub fn to_ask_about(&self, people: impl IntoIterator<Item = PublicKey>) -> Vec<PublicKey> {
        let Some(ranks) = self.ranks else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        people
            .into_iter()
            .filter(|person| self.me != Some(*person) && !self.follows.contains(person) && !ranks.has(person))
            .filter(|person| seen.insert(*person))
            .collect()
    }
}

/// For how many days it is kept that a provider had no card for
/// somebody, counted from when it was last asked about them.
pub const UNRANKED_KEPT_DAYS: u64 = 30;

/// The file that is kept in, in the directory of the event store.
const UNRANKED_FILE: &str = "unranked.json";

/// Who each provider had no card for, and when it last said so: what
/// the event store can't keep, there being no event that says it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unranked {
    /// By provider, and then by whom it had no card for, both as hex:
    /// when it was last asked about them, in seconds.
    by: HashMap<String, HashMap<String, u64>>,
}

impl Unranked {
    /// Whether `provider` had no card for `person` when it was last
    /// asked about them, and that is not too long before `now`.
    pub fn has(&self, provider: &PublicKey, person: &PublicKey, now: u64) -> bool {
        let asked = self.by.get(&provider.to_hex()).and_then(|people| people.get(&person.to_hex()));
        asked.is_some_and(|asked| now.saturating_sub(*asked) <= UNRANKED_KEPT_DAYS * 24 * 60 * 60)
    }

    /// `provider` was asked about `person` at `now`, and had a card for
    /// them or (`unranked`) had none.
    pub fn set(&mut self, provider: &PublicKey, person: &PublicKey, unranked: bool, now: u64) {
        let people = self.by.entry(provider.to_hex()).or_default();
        if unranked {
            people.insert(person.to_hex(), now);
        } else {
            people.remove(&person.to_hex());
        }
    }

    /// Let go of what was last said too long before `now`.
    pub fn forget_old(&mut self, now: u64) {
        for people in self.by.values_mut() {
            people.retain(|_, asked| now.saturating_sub(*asked) <= UNRANKED_KEPT_DAYS * 24 * 60 * 60);
        }
        self.by.retain(|_, people| !people.is_empty());
    }

    /// Where this is kept, for the store in `store`.
    pub fn path_in(store: &Path) -> PathBuf {
        store.join(UNRANKED_FILE)
    }

    /// What `path` says, less what is too old at `now`; or nothing, if
    /// it says nothing that can be read.
    pub async fn load(path: &Path, now: u64) -> Self {
        let mut kept: Self = beside_store::load(path).await;
        kept.forget_old(now);
        kept
    }

    /// Write this to `path`, whole or not at all.
    pub async fn save(&self, path: &Path) -> std::io::Result<()> {
        beside_store::save(self, path).await
    }
}

/// What the provider is asked with, about those who wrote in a
/// conversation: who it is, and the network as it stood when the
/// question was put together, which says who need not be asked about.
#[derive(Debug, Clone)]
pub struct Asking {
    pub provider: Provider,
    pub me: Option<PublicKey>,
    pub follows: HashSet<PublicKey>,
    pub ranks: Ranks,
}

impl Asking {
    /// Those of `people` the provider is to be asked about (see
    /// [`Network::to_ask_about`]).
    pub fn about(&self, people: impl IntoIterator<Item = PublicKey>) -> Vec<PublicKey> {
        Network { me: self.me, follows: &self.follows, ranks: Some(&self.ranks) }.to_ask_about(people)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Asking, CARD_KIND, MIN_RANK, Network, PROVIDERS_KIND, Provider, Ranks, UNRANKED_KEPT_DAYS, Unranked, card_filters,
        rank_on, rank_provider,
    };
    use nostr_sdk::prelude::{Event, EventBuilder, FinalizeEvent, Keys, PublicKey, RelayUrl, Tag};
    use std::collections::HashSet;

    fn provider() -> Provider {
        Provider { key: Keys::generate().public_key(), relay: RelayUrl::parse("wss://scores.example.com").unwrap() }
    }

    fn list(tags: &[&[&str]]) -> Event {
        let tags = tags.iter().map(|tag| Tag::parse(tag.iter().copied()).unwrap());
        EventBuilder::new(PROVIDERS_KIND, "").tags(tags).finalize(&Keys::generate()).unwrap()
    }

    fn card(provider: &Keys, tags: &[&[&str]]) -> Event {
        let tags = tags.iter().map(|tag| Tag::parse(tag.iter().copied()).unwrap());
        EventBuilder::new(CARD_KIND, "").tags(tags).finalize(provider).unwrap()
    }

    #[test]
    fn the_provider_of_ranks_is_the_one_the_list_names_for_them() {
        let (provider, other) = (Keys::generate().public_key().to_hex(), Keys::generate().public_key().to_hex());
        // As a list is written: one provider for several things, and
        // what wrote the list.
        let named = list(&[
            &["30382:followers", &other, "wss://other.example.com"],
            &["30382:rank", &provider, "wss://scores.example.com"],
            &["30382:rank", &other, "wss://other.example.com"],
            &["client", "Something"],
        ]);
        let found = rank_provider(&named).unwrap();
        assert_eq!(found.key.to_hex(), provider);
        assert_eq!(found.relay, RelayUrl::parse("wss://scores.example.com").unwrap());

        // One that names none for ranks, or names it badly, has none.
        assert_eq!(rank_provider(&list(&[&["30382:followers", &other, "wss://other.example.com"]])), None);
        assert_eq!(rank_provider(&list(&[&["30382:rank", &provider]])), None);
        assert_eq!(rank_provider(&list(&[&["30382:rank", "nobody", "wss://scores.example.com"]])), None);
        assert_eq!(rank_provider(&list(&[&["30382:rank", &provider, "not a relay"]])), None);
        assert_eq!(rank_provider(&list(&[])), None);
    }

    #[test]
    fn a_card_says_who_it_is_about_and_their_rank() {
        let provider = Keys::generate();
        let subject = Keys::generate().public_key();
        let about = subject.to_hex();
        let read = rank_on(&card(&provider, &[&["d", &about], &["rank", "90"], &["followers", "531"]]));
        assert_eq!(read, Some((subject, Some(90))));
        // A card may say other things and no rank, or a rank that is none.
        assert_eq!(rank_on(&card(&provider, &[&["d", &about], &["followers", "3"]])), Some((subject, None)));
        assert_eq!(rank_on(&card(&provider, &[&["d", &about], &["rank", "high"]])), Some((subject, None)));
        assert_eq!(rank_on(&card(&provider, &[&["d", &about], &["rank", "-3"]])), Some((subject, None)));
        // One about nobody says nothing.
        assert_eq!(rank_on(&card(&provider, &[&["rank", "90"]])), None);
        assert_eq!(rank_on(&card(&provider, &[&["d", "somebody"], &["rank", "90"]])), None);
    }

    #[test]
    fn who_a_provider_had_no_card_for_is_kept_for_a_while() {
        const DAY: u64 = 24 * 60 * 60;
        let [provider, other, spammer, stranger] = [(); 4].map(|()| Keys::generate().public_key());
        let mut unranked = Unranked::default();
        let asked = 1_000 * DAY;
        unranked.set(&provider, &spammer, true, asked);
        assert!(unranked.has(&provider, &spammer, asked));
        // Of nobody else, and not on another provider's word.
        assert!(!unranked.has(&provider, &stranger, asked));
        assert!(!unranked.has(&other, &spammer, asked));
        // For so many days, and no longer.
        assert!(unranked.has(&provider, &spammer, asked + UNRANKED_KEPT_DAYS * DAY));
        assert!(!unranked.has(&provider, &spammer, asked + UNRANKED_KEPT_DAYS * DAY + 1));
        // Asked again, it is kept from then.
        unranked.set(&provider, &spammer, true, asked + 10 * DAY);
        assert!(unranked.has(&provider, &spammer, asked + UNRANKED_KEPT_DAYS * DAY + 1));
        // What is too old is let go of, and a provider with nobody left.
        unranked.set(&other, &stranger, true, asked);
        unranked.forget_old(asked + UNRANKED_KEPT_DAYS * DAY + 1);
        assert_eq!(unranked.by.len(), 1);
        assert!(unranked.has(&provider, &spammer, asked + 11 * DAY));
        // A card turned up: they are no longer among those without one.
        unranked.set(&provider, &spammer, false, asked + 11 * DAY);
        assert!(!unranked.has(&provider, &spammer, asked + 11 * DAY));

        // It is read back as it was written, less what is too old by then.
        let directory = std::env::temp_dir().join(format!("avestruz-test-unranked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = Unranked::path_in(&directory);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            assert_eq!(Unranked::load(&path, asked).await, Unranked::default());
            let mut kept = Unranked::default();
            kept.set(&provider, &spammer, true, asked);
            kept.set(&provider, &stranger, true, asked + 20 * DAY);
            kept.save(&path).await.unwrap();
            assert_eq!(Unranked::load(&path, asked + 20 * DAY).await, kept);
            let later = Unranked::load(&path, asked + 40 * DAY).await;
            assert!(!later.has(&provider, &spammer, asked + 40 * DAY) && later.has(&provider, &stranger, asked + 40 * DAY));
            assert_eq!(later.by.values().map(|people| people.len()).sum::<usize>(), 1);
        });
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn cards_are_asked_of_the_provider_about_so_many_people_at_a_time() {
        let provider = provider();
        let people: Vec<PublicKey> = (0..150).map(|_| Keys::generate().public_key()).collect();
        let filters = card_filters(&provider, &people);
        assert_eq!(filters.len(), 2);
        let about = card(&Keys::generate(), &[&["d", &people[0].to_hex()], &["rank", "9"]]);
        // Only the provider's own cards are asked for.
        assert!(!filters[0].match_event(&about, Default::default()));
        assert!(card_filters(&provider, &[]).is_empty());
    }

    #[test]
    fn the_network_is_the_account_who_it_follows_and_who_is_ranked_high_enough() {
        let [me, friend, ranked, low, unranked, stranger] = [(); 6].map(|()| Keys::generate().public_key());
        let follows: HashSet<PublicKey> = [friend].into();
        let mut ranks = Ranks::default();
        ranks.set(ranked, Some(MIN_RANK));
        ranks.set(low, Some(MIN_RANK - 1));
        ranks.set(unranked, None);
        // Somebody followed is in it whatever the provider says.
        ranks.set(friend, None);
        let network = Network { me: Some(me), follows: &follows, ranks: Some(&ranks) };

        assert_eq!(network.has(&me), Some(true));
        assert_eq!(network.has(&friend), Some(true));
        assert_eq!(network.has(&ranked), Some(true));
        assert_eq!(network.has(&low), Some(false));
        assert_eq!(network.has(&unranked), Some(false));
        assert_eq!(network.has(&stranger), None, "not asked about yet");
        // Only who nothing is known of is asked about, each once.
        assert_eq!(network.to_ask_about([me, stranger, friend, ranked, stranger, low]), [stranger]);

        // With no provider there is no outside, and nobody to ask about.
        let none = Network { me: Some(me), follows: &follows, ranks: None };
        assert_eq!(none.has(&stranger), Some(true));
        assert!(none.to_ask_about([stranger]).is_empty());

        // What is known later replaces what was known.
        let mut newer = Ranks::default();
        newer.set(low, Some(50));
        ranks.extend(newer);
        assert_eq!((ranks.in_network(&low), ranks.len(), ranks.is_empty()), (Some(true), 4, false));
        // The friend the provider has no card for, and the one unranked.
        assert_eq!(ranks.outside(), 2);
        assert!(ranks.unranked(&unranked) && !ranks.unranked(&low) && !ranks.unranked(&stranger));

        // A question put together from the same is about the same people.
        let asking = Asking { provider: provider(), me: Some(me), follows, ranks };
        assert_eq!(asking.about([me, stranger, friend, ranked, stranger]), [stranger]);
    }
}
