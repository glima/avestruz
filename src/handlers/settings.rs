// SPDX-License-Identifier: MIT

//! Changing settings, and taking changes made elsewhere.
//!
//! A setting changed here is written to COSMIC's config store and applied
//! at once. One changed elsewhere (another instance, a hand in the config
//! files) arrives through the config watch, and is applied the same.
//!
//! Whether a newer release is out is asked from here too, once each time
//! Avestruz runs, if the settings say so (see [`crate::update_check`]):
//! when it starts, or when the setting is turned on. A release that is
//! newer is said so over whatever the popup shows, until that is
//! dismissed or the setting turned off.

use crate::config::{Config, LogLevel, NOTE_TEXT_SIZE_MAX, NOTE_TEXT_SIZE_MIN};
use cosmic::prelude::*;

use crate::logging;
use crate::messages::Message;
use crate::state::{AppModel, Page};
use crate::update_check::{self, AvailableUpdate};
use crate::views::components::RowHeights;

impl AppModel {
    /// How much to log was chosen in the settings: keep it, and log that
    /// much from now on, without a restart.
    pub fn handle_set_log_level(&mut self, level: LogLevel) {
        tracing::info!("Setting console log level to {}", level.as_filter_str());
        self.config.log_level = level;
        self.save_config("log level");
        logging::set_console_level(level);
    }

    /// How large notes are set was chosen in the settings: keep it. The
    /// rows are other heights from now on.
    pub fn handle_set_note_text_size(&mut self, size: u16) {
        let size = size.clamp(NOTE_TEXT_SIZE_MIN, NOTE_TEXT_SIZE_MAX);
        if size == self.config.note_text_size {
            return;
        }
        self.config.note_text_size = size;
        self.save_config("note text size");
        self.forget_row_heights();
    }

    /// Ask GitHub whether a newer release is out, if the settings say to
    /// and it was not asked already since this started.
    pub(crate) fn check_for_update_if_asked_to(&mut self) -> Task<cosmic::Action<Message>> {
        if !self.config.check_for_updates || self.update_check_started {
            return Task::none();
        }
        self.update_check_started = true;
        Task::perform(update_check::check(self.http.clone()), |result| cosmic::Action::App(Message::UpdateChecked(result)))
    }

    /// Whether to ask if a newer release is out was chosen in the
    /// settings: keep it. Turned on, it is asked now, unless it was
    /// already; turned off, what was found is no longer said.
    pub fn handle_set_check_for_updates(&mut self, check: bool) -> Task<cosmic::Action<Message>> {
        if check == self.config.check_for_updates {
            return Task::none();
        }
        self.config.check_for_updates = check;
        self.save_config("whether a newer release is asked about");
        self.apply_check_for_updates()
    }

    /// Do as the settings say about asking for a newer release, which
    /// just changed: see [`Self::handle_set_check_for_updates`].
    fn apply_check_for_updates(&mut self) -> Task<cosmic::Action<Message>> {
        if !self.config.check_for_updates {
            self.available_update = None;
        }
        self.check_for_update_if_asked_to()
    }

    /// GitHub was asked whether a newer release is out. One that is is
    /// kept, to be said. A check that failed is no news, and shows
    /// nothing; neither does an answer that comes after the setting was
    /// turned off.
    pub fn handle_update_checked(&mut self, result: Result<Option<AvailableUpdate>, String>) {
        if !self.config.check_for_updates {
            return;
        }
        match result {
            Ok(Some(update)) => {
                tracing::info!("Avestruz {} is out: {}", update.version, update.url);
                self.available_update = Some(update);
            }
            Ok(None) => tracing::debug!("no release is newer than the one running"),
            Err(e) => tracing::debug!("a newer release could not be asked about: {e}"),
        }
    }

    /// Open the page of the newer release in the browser, where what is
    /// new in it is said.
    pub fn handle_open_release_notes(&mut self) {
        if let Some(url) = self.available_update.as_ref().map(|update| update.url.clone()) {
            self.handle_open_url(&url);
        }
    }

    /// Whether what is published names this client was chosen in the
    /// settings: keep it. What goes out from now on says so, or doesn't;
    /// what went out already stays as it was signed.
    pub fn handle_set_name_client(&mut self, name: bool) {
        if name == self.config.name_client {
            return;
        }
        self.config.name_client = name;
        self.save_config("whether what is published names this client");
    }

    /// How long the event store keeps other people's notes was chosen in
    /// the settings: keep it, and have the store let go now of what is
    /// older than that.
    pub fn handle_set_keep_days(&mut self, days: u32) -> Task<cosmic::Action<Message>> {
        if days == self.config.keep_days {
            return Task::none();
        }
        self.config.keep_days = days;
        self.save_config("days kept");
        self.swept_at = None;
        self.sweep_store()
    }

    /// Forget how tall the rows of every list measured: they are about to
    /// be set in another size, and measure again as they come into view.
    fn forget_row_heights(&mut self) {
        self.following.heights = RowHeights::default();
        if let Some(aside) = &mut self.following_aside {
            aside.heights = RowHeights::default();
        }
        for page in &mut self.pages {
            match page {
                Page::Thread(state) => state.heights = RowHeights::default(),
                Page::Profile(state) => {
                    state.notes.heights = RowHeights::default();
                    if let Some(aside) = &mut state.notes_aside {
                        aside.heights = RowHeights::default();
                    }
                }
                Page::Bookmarks(page) => page.notes.heights = RowHeights::default(),
                Page::Search(page) => page.heights = RowHeights::default(),
                Page::Notifications(page) => page.heights = RowHeights::default(),
            }
        }
    }

    /// The config changed on disk. A new log level is logged at from now
    /// on, unless `RUST_LOG` says how much to log; notes are set in a new
    /// size; the lists show the notes they are now to show; and the event
    /// store lets go of what is older than it is now to keep.
    pub fn handle_update_config(&mut self, config: Config) -> Task<cosmic::Action<Message>> {
        if config.log_level != self.config.log_level && !logging::level_set_by_environment() {
            logging::set_console_level(config.log_level);
        }
        let resized = config.note_text_size() != self.config.note_text_size();
        let read_before = self.config.feed_mode;
        let read_another_way = config.feed_mode != read_before;
        let kept_another_while = config.keep_days != self.config.keep_days;
        let checks_another_way = config.check_for_updates != self.config.check_for_updates;
        self.config = config;
        self.suggest_reactions();
        if resized {
            self.forget_row_heights();
        }
        let shown = if read_another_way { self.show_feed_mode(read_before) } else { Task::none() };
        let swept = if kept_another_while {
            self.swept_at = None;
            self.sweep_store()
        } else {
            Task::none()
        };
        let checked = if checks_another_way { self.apply_check_for_updates() } else { Task::none() };
        Task::batch([shown, swept, checked])
    }
}
