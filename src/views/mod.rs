// SPDX-License-Identifier: MIT

//! What each view looks like, and the components they share.
//!
//! A view is a method on [`AppModel`](crate::state::AppModel) that takes
//! `&self` and returns widgets. It can't change the model: what it wants
//! done, it says in the messages its widgets send. It is built again
//! whenever the model changed, and from nothing whenever the popup opens.
//!
//! ```mermaid
//! flowchart LR
//!     panel["the button in the panel: another process"] -->|"pressed"| popup["popup: an error banner, over the view on show"]
//!     popup --> state{"ViewState"}
//!     state -->|"Login"| login
//!     state -->|"Feed"| feed
//!     state -->|"Page"| page{"The last page opened"}
//!     state -->|"Compose"| compose
//!     state -->|"Zap"| zap
//!     state -->|"Settings"| settings
//!     state -->|"Relays"| relays
//!     state -->|"Media"| media
//!     page --> thread
//!     page --> profile
//!     page --> bookmarks
//!     page --> search
//!     page --> notifications
//!     feed --> rows["components: a VirtualList of note rows"]
//!     thread --> rows
//!     profile --> rows
//!     bookmarks --> rows
//!     search --> rows
//!     notifications --> rows
//! ```
//!
//! Why nothing that matters is kept in a widget is in
//! [`crate::guide::architecture`], and what keeps a list from moving
//! under its reader in [`crate::guide::decisions`].

pub mod bolt;
pub mod bookmarks;
pub mod components;
pub mod compose;
pub mod feed;
pub mod keys;
pub mod login;
pub mod media;
pub mod notifications;
pub mod popup;
pub mod profile;
pub mod relays;
pub mod search;
pub mod settings;
pub mod thread;
pub mod zap;
