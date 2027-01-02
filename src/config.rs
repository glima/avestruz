// SPDX-License-Identifier: MIT

//! The settings, as they are kept between runs.
//!
//! Settings are stored via COSMIC's config system and survive restarts.
//! Secrets are not settings: an account's secret key is in the system keyring
//! (see [`crate::nostr::account`]), and only its public half is named here.
//!
//! # The names the data is kept under
//!
//! The applet is `cosmic-ext-applet-avestruz`, with the id
//! [`APP_ID`](crate::app::APP_ID): the `cosmic-` names are for COSMIC's
//! own software, and what others make for it is asked to be `cosmic-ext-`.
//! Its data is kept under other names: the settings under [`SETTINGS_ID`],
//! and the keys, the events, the drafts, the fonts and the pictures under
//! [`DATA_NAME`]. These are the names the versions up to 0.1.9 go by, and
//! keep their data under. So an upgrade finds what the version before it
//! left, and has nothing to move: what is not moved cannot be lost in the
//! moving, and a key cannot be had again.

use std::collections::BTreeMap;

use cosmic::cosmic_config::{self, CosmicConfigEntry, cosmic_config_derive::CosmicConfigEntry};
use serde::{Deserialize, Serialize};

use crate::emoji::Used;
use crate::nostr::feed::FeedMode;

/// The name COSMIC's config system keeps the settings under. It is not the
/// applet's [`APP_ID`](crate::app::APP_ID): see the [module](self).
pub const SETTINGS_ID: &str = "io.github.cosmic-applet-avestruz";

/// The name everything else is kept under: the keyring's service, and the
/// applet's folder in the user's data directory and in their cache. It is
/// not the applet's name: see the [module](self).
pub const DATA_NAME: &str = "cosmic-applet-avestruz";

/// The relays a new installation reads from: three large public relays.
pub const DEFAULT_RELAYS: [&str; 3] = ["wss://relay.damus.io", "wss://nos.lol", "wss://relay.primal.net"];

/// How much is logged, to the journal or the terminal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogLevel {
    /// Only errors.
    Error,
    /// Warnings and errors.
    Warn,
    /// Informational messages and above (the default).
    #[default]
    Info,
    /// Debug messages and above.
    Debug,
    /// Everything.
    Trace,
}

impl LogLevel {
    /// Every level, from the least said to the most.
    pub const ALL: [Self; 5] = [Self::Error, Self::Warn, Self::Info, Self::Debug, Self::Trace];

    /// The `EnvFilter` base directive for this level.
    pub fn as_filter_str(&self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }

    /// The label for the settings dropdown. The names of the levels are
    /// technical, and the same in every language.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::Warn => "Warning",
            Self::Info => "Info (default)",
            Self::Debug => "Debug",
            Self::Trace => "Trace",
        }
    }
}

impl AsRef<str> for LogLevel {
    fn as_ref(&self) -> &str {
        self.display_name()
    }
}

/// How large the text of notes is set: unless the settings say otherwise,
/// and at the least and the most they can say.
pub const NOTE_TEXT_SIZE_DEFAULT: u16 = 13;
pub const NOTE_TEXT_SIZE_MIN: u16 = 10;
pub const NOTE_TEXT_SIZE_MAX: u16 = 24;

/// For how many days the event store keeps what it can ask the relays for
/// again, unless the settings say otherwise; and the numbers of days the
/// settings offer, of which `0` is for good.
pub const KEEP_DAYS_DEFAULT: u32 = 30;
pub const KEEP_DAYS_CHOICES: [u32; 5] = [7, 30, 90, 365, 0];

/// Configuration for Avestruz
#[derive(Debug, Clone, CosmicConfigEntry, PartialEq)]
#[version = 1]
pub struct Config {
    /// The signed-in account, as an `npub`. `None` when signed out.
    pub account: Option<String>,
    /// The relays to read from, as `wss://` URLs.
    pub relays: Vec<String>,
    /// How much is logged.
    pub log_level: LogLevel,
    /// How large the text of notes is set. Read through
    /// [`Config::note_text_size`]: the file is anyone's to edit.
    pub note_text_size: u16,
    /// Which notes the feed and the profiles show: with replies, without,
    /// or the articles alone.
    pub feed_mode: FeedMode,
    /// For how many days the event store keeps other people's notes and
    /// what was made of them (see [`crate::nostr::sweep`]). `0` keeps them
    /// for good.
    pub keep_days: u32,
    /// Whether the popup stays where it is, over other windows, when
    /// something else is clicked, until it is told to go (see
    /// [`crate::handlers::navigation`]). Off unless it was turned on.
    pub keep_open: bool,
    /// Whether the notes, replies and comments published say that this
    /// client wrote them (see [`crate::nostr::compose::client_tag`]). Off
    /// unless it was turned on: what one writes with is one's own to tell.
    pub name_client: bool,
    /// Whether GitHub is asked, once each time this runs, if a newer
    /// release is out (see [`crate::update_check`]). On unless it was
    /// turned off.
    pub check_for_updates: bool,
    /// The emoji reacted with, how often and when last: what is offered
    /// first to react with (see [`crate::emoji`]). Kept on this machine
    /// only.
    pub reaction_emojis: Vec<Used>,
    /// When each account last looked at its notifications, in seconds
    /// since the Unix epoch, by `npub`: what was written after is new to
    /// it. Kept on this machine only.
    pub notifications_seen: BTreeMap<String, u64>,
}

impl Config {
    /// How large the text of notes is set, within what can be read.
    pub fn note_text_size(&self) -> u16 {
        self.note_text_size.clamp(NOTE_TEXT_SIZE_MIN, NOTE_TEXT_SIZE_MAX)
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            account: None,
            relays: DEFAULT_RELAYS.map(String::from).to_vec(),
            log_level: LogLevel::default(),
            note_text_size: NOTE_TEXT_SIZE_DEFAULT,
            feed_mode: FeedMode::default(),
            keep_days: KEEP_DAYS_DEFAULT,
            keep_open: false,
            name_client: false,
            check_for_updates: true,
            reaction_emojis: Vec::new(),
            notifications_seen: BTreeMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    //! The applet's name and id are written in several places that no
    //! compiler compares: the sources, the desktop entries, the metadata,
    //! the justfile and the three kinds of package. And the names its data
    //! is kept under are not its own (see the [module](super)), which a
    //! search and replace would not know.

    use super::{DATA_NAME, SETTINGS_ID};

    /// The applet's binary, Cargo package and distribution package.
    const NAME: &str = "cosmic-ext-applet-avestruz";
    /// The applet's id: what the panel and the desktop know it by.
    const ID: &str = "io.github.glima.CosmicExtAppletAvestruz";

    const CARGO: &str = include_str!("../Cargo.toml");
    const JUSTFILE: &str = include_str!("../justfile");
    const SPEC: &str = include_str!("../packaging/rpm/cosmic-ext-applet-avestruz.spec.in");
    const RELEASE: &str = include_str!("../.github/workflows/release.yml");
    const ENTRY: &str = include_str!("../resources/app.desktop");
    const OPEN_ENTRY: &str = include_str!("../resources/app-open.desktop");
    const METADATA: &str = include_str!("../resources/app.metainfo.xml");

    /// Fails unless `file`, which is called `called`, has `line` as one of
    /// its lines, surrounding space aside.
    #[track_caller]
    fn has_line(called: &str, file: &str, line: &str) {
        assert!(file.lines().any(|l| l.trim() == line), "{called} has no line `{line}`");
    }

    #[test]
    fn the_data_is_kept_where_versions_up_to_0_1_9_keep_it() {
        assert_eq!(SETTINGS_ID, "io.github.cosmic-applet-avestruz");
        assert_eq!(DATA_NAME, "cosmic-applet-avestruz");
    }

    #[test]
    fn what_users_are_told_of_their_data_names_where_it_is() {
        let security = include_str!("../SECURITY.md");
        for told in [
            format!("(service `{DATA_NAME}`)"),
            format!("`$XDG_DATA_HOME/{DATA_NAME}/events`"),
            format!("`secret-tool clear service {DATA_NAME}`"),
        ] {
            assert!(security.contains(&told), "SECURITY.md does not say {told}");
        }
        let readme = include_str!("../README.md");
        for told in [
            format!("| COSMIC config, `{SETTINGS_ID}` |"),
            format!("The system keyring, service `{DATA_NAME}`"),
            format!("`~/.local/share/{DATA_NAME}/events` (LMDB)"),
            format!("`~/.local/share/{DATA_NAME}/draft.txt`"),
            format!("`~/.local/share/{DATA_NAME}/fonts/`"),
            format!("`~/.cache/{DATA_NAME}/avatars/`"),
        ] {
            assert!(readme.contains(&told), "README.md does not say {told}");
        }
        // The script that fetches a font puts it where fonts are read from.
        let fonts = include_str!("../tools/emoji-font-setup.sh");
        assert!(fonts.contains(&format!("/.local/share}}/{DATA_NAME}/fonts\n")));
    }

    #[test]
    fn the_running_applet_has_the_name_and_the_id_it_is_installed_under() {
        assert_eq!(crate::app::APP_ID, ID);
        assert_eq!(env!("CARGO_PKG_NAME"), NAME);
    }

    #[test]
    fn the_desktop_entries_and_the_metadata_name_the_applet() {
        has_line("app.desktop", ENTRY, &format!("Exec={NAME}"));
        has_line("app.desktop", ENTRY, &format!("Icon={ID}-symbolic"));
        has_line("app-open.desktop", OPEN_ENTRY, &format!("Exec={NAME} --open %u"));
        has_line("app-open.desktop", OPEN_ENTRY, &format!("Icon={ID}"));
        has_line("app.metainfo.xml", METADATA, &format!("<id>{ID}</id>"));
        has_line("app.metainfo.xml", METADATA, &format!("<launchable type=\"desktop-id\">{ID}.desktop</launchable>"));
        has_line("app.metainfo.xml", METADATA, &format!("<binary>{NAME}</binary>"));
    }

    #[test]
    fn every_way_of_installing_it_uses_the_same_name_and_id() {
        // `just install`.
        has_line("justfile", JUSTFILE, &format!("name := '{NAME}'"));
        has_line("justfile", JUSTFILE, &format!("appid := '{ID}'"));
        // The .deb and the .rpm of a release.
        for kind in ["[package.metadata.deb]", "[package.metadata.generate-rpm]"] {
            let section = CARGO.split_once(kind).map(|(_, rest)| rest).unwrap_or_else(|| panic!("no {kind}"));
            assert!(section.trim_start().starts_with(&format!("name = \"{NAME}\"")), "{kind} is not named {NAME}");
        }
        for path in [
            format!("usr/share/applications/{ID}.desktop"),
            format!("usr/share/applications/{ID}.open.desktop"),
            format!("usr/share/metainfo/{ID}.metainfo.xml"),
            format!("usr/share/icons/hicolor/scalable/apps/{ID}.svg"),
            format!("usr/share/icons/hicolor/symbolic/apps/{ID}-symbolic.svg"),
            format!("usr/share/icons/hicolor/scalable/apps/{ID}-symbolic.svg"),
        ] {
            // Twice: as a .deb and as an .rpm.
            assert_eq!(CARGO.matches(&path).count(), 2, "{path}");
        }
        // The program goes into `usr/bin/` by the name it is built under.
        assert_eq!(CARGO.matches(&format!("target/release/{NAME}\"")).count(), 2);
        // The tarball of a release.
        has_line("release.yml", RELEASE, &format!("APP_ID: {ID}"));
        has_line("release.yml", RELEASE, &format!("BINARY: {NAME}"));
        // The COPR package.
        has_line("the spec", SPEC, &format!("%global appid {ID}"));
        has_line("the spec", SPEC, &format!("Name:           {NAME}"));
    }

    #[test]
    fn its_packages_take_the_place_of_the_package_versions_up_to_0_1_9_are() {
        assert!(CARGO.contains("conflicts = \"cosmic-applet-avestruz\"\nreplaces = \"cosmic-applet-avestruz\"\n"), "the .deb");
        assert!(CARGO.contains("[package.metadata.generate-rpm.obsoletes]\ncosmic-applet-avestruz = \"< 0.1.10\"\n"), "the .rpm");
        has_line("the spec", SPEC, "Obsoletes:      cosmic-applet-avestruz < 0.1.10");
        has_line("the spec", SPEC, "Provides:       cosmic-applet-avestruz = %{version}-%{release}");
        // And `just install` removes what an install of one left.
        has_line("justfile", JUSTFILE, &format!("replaced-name := '{DATA_NAME}'"));
        has_line("justfile", JUSTFILE, &format!("replaced-appid := '{SETTINGS_ID}'"));
    }
}
