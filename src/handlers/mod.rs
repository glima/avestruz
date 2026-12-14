// SPDX-License-Identifier: MIT

//! What happens on each message: the handlers.
//!
//! Every handler is a method on [`AppModel`](crate::state::AppModel),
//! called from the one `match` in [`crate::app`]. A handler changes the
//! model at once, and returns a `Task` for whatever takes time, whose
//! answer comes back as another message. Nothing else changes the model.
//!
//! ```mermaid
//! flowchart LR
//!     message["A Message"] --> update["app: update"]
//!     update --> handler["One handler"]
//!     handler -->|"at once"| model[("The model")]
//!     handler -->|"returns"| task["A Task: the store, a relay, the signer, the web"]
//!     task -->|"its answer, as a Message"| update
//! ```
//!
//! They are split by what happens: each of the modules under this page
//! says what it handles.
//!
//! What several of them do together, in order, is in
//! [`crate::guide::flows`].

pub mod auth;
pub mod bolt;
pub mod bookmarks;
pub mod completing;
pub mod compose;
pub mod engagement;
pub mod feed;
pub mod images;
pub mod keys;
pub mod media;
pub mod navigation;
pub mod notifications;
pub mod pasting;
pub mod previews;
pub mod profile;
pub mod relays;
pub mod screenshot;
pub mod search;
pub mod settings;
pub mod share;
pub mod site;
pub mod spelling;
pub mod store;
pub mod thread;
pub mod via;
pub mod video;
pub mod zap;
