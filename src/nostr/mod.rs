// SPDX-License-Identifier: MIT

//! Everything that speaks Nostr: the relay client and its local event store,
//! the signed-in account and its key, and the models the views are built from.
//!
//! Nothing here knows of the toolkit: no module names a widget, a
//! message or the model. Three modules do the talking, four more ask a
//! web server one thing each, and the rest are pure: an event goes in
//! and something for a view comes out, or what someone meant goes in and
//! an unsigned event comes out.
//!
//! ```mermaid
//! flowchart LR
//!     subgraph talk["What talks"]
//!         client["client: relays and the store"]
//!         account["account: the keyring, a remote signer"]
//!         private["private_relay: the relay it runs itself"]
//!     end
//!     subgraph web["What asks a web server one thing"]
//!         nip05
//!         zap
//!         relay_info
//!         blossom
//!     end
//!     subgraph read["Events read: what a view shows"]
//!         models
//!         content
//!         markdown
//!         thread
//!         feed
//!         engagement
//!         video_event
//!         search
//!     end
//!     subgraph write["Events made: unsigned, for the signer"]
//!         compose
//!         contacts
//!         bookmarks
//!         relay_lists
//!         kept_drafts
//!     end
//!     subgraph choose["What is decided"]
//!         outbox["outbox: which relays to ask"]
//!         sweep["sweep: what the store lets go of"]
//!         sightings["sightings: which relay sent what"]
//!     end
//!     client -->|"reads into"| read
//!     client -->|"signs and sends"| write
//!     client -->|"goes by"| choose
//!     client --> account
//!     client --> private
//! ```
//!
//! Which NIP and which kind each of these speaks is in
//! [`crate::guide::protocol`], and what is decided about relays in
//! [`crate::guide::relays`].

pub mod account;
pub mod app;
pub mod article;
pub mod beside_store;
pub mod blossom;
pub mod bookmarks;
pub mod client;
pub mod compose;
pub mod contacts;
pub mod content;
pub mod coverage;
pub mod domains;
pub mod engagement;
pub mod feed;
pub mod kept_drafts;
pub mod markdown;
pub mod mentions;
pub mod models;
pub mod nip05;
pub mod notifications;
pub mod outbox;
pub mod private_relay;
pub mod publication;
pub mod relay_info;
pub mod relay_lists;
pub mod search;
pub mod share;
pub mod sightings;
pub mod site;
pub mod stream;
pub mod sweep;
pub mod thread;
pub mod trust;
pub mod video_event;
pub mod watched;
pub mod zap;
