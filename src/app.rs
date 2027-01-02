// SPDX-License-Identifier: MIT

//! The application: init, the subscriptions, and `update`.
//!
//! This module wires up the [`cosmic::Application`] trait — defining the
//! init, update, view, and subscription lifecycle — and re-exports the
//! core types ([`AppModel`], [`Message`], [`ViewState`]) that the rest
//! of the crate depends on.
//!
//! ```mermaid
//! flowchart TD
//!     init["init: the config is read, and four things start at once"] --> running
//!     subgraph running["For as long as the session"]
//!         direction LR
//!         subscription["subscription: two timers, the config watch, pictures and previews asked for"]
//!         update["update: one match over every Message, each arm a handler"]
//!         button["the button in the panel: another process"]
//!         window["view_window: the popup, when it is open"]
//!         subscription -->|"messages"| update
//!         window -->|"messages"| update
//!         button -->|"TogglePopup"| subscription
//!         update -->|"the model changed"| window
//!     end
//! ```
//!
//! What starts at `init`, and in which order the answers matter, is in
//! [`crate::guide::architecture`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use cosmic::cosmic_config::{self, CosmicConfigEntry};
use cosmic::iced::Subscription;
use cosmic::iced::event::Status;
use cosmic::iced::keyboard::key::Named;
use cosmic::iced::keyboard::{self, Key};
use cosmic::iced::runtime::core::event::wayland::LayerEvent;
use cosmic::iced::runtime::core::event::{PlatformSpecific, wayland};
use cosmic::iced::window::Id;
use cosmic::prelude::*;
use cosmic::widget::segmented_button;
use tokio::sync::Mutex;

use crate::bolt;
use crate::button;
use crate::config::Config;
use crate::disk_cache::DiskCache;
use crate::drafts::{self, Drafts};
use crate::emoji;
use crate::fl;
use crate::fonts;
use crate::http;
use crate::images::{self, ImageStore};
use crate::logging;
use crate::nostr::account::{self, Signer};
use crate::nostr::client::{self, NostrService};
use crate::nostr::engagement::Mark;
use crate::nostr::feed::FeedMode;
use crate::previews::PreviewStore;
use crate::requests;
use crate::video::Videos;

// Re-export types from state and messages modules
pub use crate::messages::Message;
use crate::nostr::notifications::Tab;
pub use crate::state::{AppModel, BookmarkState, FeedState, LoginProgress, MediaState, RelaysState, ViewState};
use crate::state::{NotificationsState, PopupKeyboard, REACTIONS_OFFERED, Spelling, Step, Trust};

/// The name the panel, the settings and the keyring know Avestruz by.
pub const APP_ID: &str = "io.github.cosmic-applet-avestruz";

/// Run the program as the window: the whole client, with no window of its
/// own until the button in the panel asks for the popup (see
/// [`crate::button`]). It stays when the popup closes, and leaves when
/// the button does.
pub fn run() -> cosmic::iced::Result {
    let settings =
        cosmic::app::Settings::default().no_main_window(true).exit_on_close(false).default_text_size(14.0).transparent(true);
    cosmic::app::run::<AppModel>(settings, ())
}

/// How often the feed is looked at for new notes: while the popup is open,
/// and while it is closed.
const NEW_NOTES_EVERY_OPEN: Duration = Duration::from_secs(60);

/// How often the composer says anew how far the files on their way to a
/// media server have got.
const UPLOADS_SHOWN_EVERY: Duration = Duration::from_millis(250);
const NEW_NOTES_EVERY_CLOSED: Duration = Duration::from_secs(5 * 60);

/// How often it is seen whether the event store is to let go of what is
/// old: it does so once a day, and the day may begin at any time.
const SWEEP_LOOK_EVERY: Duration = Duration::from_secs(60 * 60);

impl cosmic::Application for AppModel {
    type Executor = cosmic::executor::Default;

    type Flags = ();

    type Message = Message;

    /// Unique identifier in RDNN (reverse domain name notation) format.
    const APP_ID: &'static str = APP_ID;

    fn core(&self) -> &cosmic::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut cosmic::Core {
        &mut self.core
    }

    /// Initializes the application with any given flags and startup commands.
    fn init(core: cosmic::Core, _flags: Self::Flags) -> (Self, Task<cosmic::Action<Self::Message>>) {
        let config = cosmic_config::Config::new(Self::APP_ID, Config::VERSION)
            .map(|context| match Config::get_entry(&context) {
                Ok(config) => config,
                Err((_errors, config)) => config,
            })
            .unwrap_or_default();

        // Log as much as the settings say, unless `RUST_LOG` does, which
        // keeps precedence as it had in `main`.
        if !logging::level_set_by_environment() {
            logging::set_console_level(config.log_level);
        }

        // Before anything is drawn: emoji would come out blank, or from
        // a text font, otherwise.
        fonts::prepare();

        // Open the event store and start connecting to relays, off the main
        // thread.
        let open_task = Task::perform(NostrService::open(client::default_store_path(), config.relays.clone()), |result| {
            cosmic::Action::App(Message::NostrReady(result))
        });

        // Someone signed in before: straight to their feed, and ask the
        // keyring whether their secret key is there.
        let (view_state, restore_task) = match &config.account {
            Some(npub) => (
                ViewState::Feed,
                Task::perform(account::restore(npub.clone()), |result| cosmic::Action::App(Message::AccountRestored(result))),
            ),
            None => (ViewState::Login, Task::none()),
        };

        let draft_path = drafts::default_draft_path();

        // The ways a list of notes is read, for the control that
        // chooses between them, with the one kept from last time chosen.
        let feed_modes = FeedMode::ALL
            .into_iter()
            .fold(segmented_button::Model::builder(), |modes, mode| {
                let label = match mode {
                    FeedMode::Notes => fl!("feed-mode-notes"),
                    FeedMode::Replies => fl!("feed-mode-replies"),
                    FeedMode::Articles => fl!("feed-mode-articles"),
                };
                modes.insert(|choice| {
                    let choice = choice.text(label).data(mode);
                    if mode == config.feed_mode { choice.activate() } else { choice }
                })
            })
            .build();

        // Writing a note and looking at how it would show, for the control
        // that chooses: writing, until the look is asked for.
        let compose_tabs = [false, true]
            .into_iter()
            .fold(segmented_button::Model::builder(), |tabs, preview| {
                let label = if preview { fl!("compose-tab-preview") } else { fl!("compose-tab-write") };
                tabs.insert(|choice| {
                    let choice = choice.text(label).data(preview);
                    if preview { choice } else { choice.activate() }
                })
            })
            .build();

        // Which notifications show, for the control that chooses.
        let notification_tabs = Tab::ALL
            .into_iter()
            .fold(segmented_button::Model::builder(), |tabs, tab| {
                let label = match tab {
                    Tab::All => fl!("notifications-tab-all"),
                    Tab::Mentions => fl!("notifications-tab-mentions"),
                    Tab::Reactions => fl!("notifications-tab-reactions"),
                    Tab::Zaps => fl!("notifications-tab-zaps"),
                };
                tabs.insert(|choice| {
                    let choice = choice.text(label).data(tab);
                    if tab == Tab::All { choice.activate() } else { choice }
                })
            })
            .build();

        let reaction_suggestions = emoji::suggested(&config.reaction_emojis, REACTIONS_OFFERED);

        // Views ask the store for pictures; the store sends the addresses
        // it doesn't have down a channel, which a subscription drains.
        let (image_store, image_requests) = ImageStore::new(images::DEFAULT_BUDGET_BYTES);
        // And for what the pages notes link to say of themselves, likewise.
        let (preview_store, preview_requests) = PreviewStore::new();

        let mut app = AppModel {
            core,
            config,
            popup: None,
            keeper: Id::unique(),
            bolt: None,
            popup_unfocused_at: None,
            popup_keyboard: PopupKeyboard::default(),
            unread_told: false,
            view_state,
            screen: None,
            nostr: None,
            account: None,
            login_input: String::new(),
            login_input_hidden: true,
            login_error: None,
            login_refusal: None,
            login_progress: LoginProgress::Idle,
            signer: Signer::default(),
            following: FeedState::new(0),
            following_aside: None,
            follows: None,
            feeds_made: 0,
            feed_checked_at: None,
            feed_modes,
            notifications: NotificationsState::default(),
            notification_tabs,
            pages: Vec::new(),
            composer: None,
            compose_tabs,
            drafts: Drafts::default(),
            draft_path: draft_path.clone(),
            drafts_kept: HashMap::new(),
            drafts_asked: false,
            zap: None,
            engagement: HashMap::new(),
            engagement_asked: HashMap::new(),
            seen_on: HashMap::new(),
            pending_marks: HashSet::new(),
            repost_menu: None,
            reaction_menu: None,
            who_menu: None,
            via_menu: None,
            seen_menu: None,
            reaction_suggestions,
            share_copied: None,
            share_menu: None,
            site_opening: None,
            picture_copied: None,
            enlarged: None,
            bookmarks: BookmarkState::Unknown,
            bookmarks_asked_at: None,
            bookmark_pending: None,
            bookmark_first_list: false,
            swept_at: None,
            menu_open: false,
            relays: RelaysState::default(),
            media: MediaState::default(),
            profiles: HashMap::new(),
            profiles_requested: HashSet::new(),
            nip05: HashMap::new(),
            follow_pending: None,
            images: image_store,
            image_requests: Arc::new(Mutex::new(image_requests)),
            previews: preview_store,
            videos: Videos::default(),
            preview_requests: Arc::new(Mutex::new(preview_requests)),
            http: http::client(),
            avatars_kept: Arc::new(DiskCache::of_avatars()),
            stills_kept: Arc::new(DiskCache::of_stills()),
            error_message: None,
            trust: Trust::default(),
            available_update: None,
            update_check_started: false,
            spelling: Spelling::Reading,
        };

        let draft_task = Task::perform(drafts::load(draft_path), |text| cosmic::Action::App(Message::DraftLoaded(text)));

        // Before any popup: see `keep_what_is_copied`.
        let keeper = app.keep_what_is_copied();
        let measured = app.measure_screen_soon();
        let update = app.check_for_update_if_asked_to();
        // What was kept on disk and not asked for in a long time goes,
        // once a run, and off the main thread.
        let swept = {
            let kept = [("avatars", app.avatars_kept.clone()), ("stills of videos", app.stills_kept.clone())];
            Task::future(async move {
                for (what, disk) in kept {
                    let swept = tokio::task::spawn_blocking(move || disk.sweep(SystemTime::now())).await;
                    if let Ok((gone, bytes)) = swept {
                        tracing::debug!("{what} kept on disk: {gone} taken out, {} KiB stay", bytes / 1024);
                    }
                }
            })
            .discard()
        };
        // The dictionary what is written is checked against, if the
        // system has one.
        let dictionary = Self::read_dictionary();
        (app, Task::batch([keeper, open_task, restore_task, draft_task, measured, update, swept, dictionary]))
    }

    /// Escape, pressed where nothing in the popup had a use for it of its
    /// own (an open dropdown has: it closes). libcosmic listens for the key
    /// and asks here what it means, which by default is nothing.
    fn on_escape(&mut self) -> Task<cosmic::Action<Self::Message>> {
        self.handle_escape()
    }

    fn on_close_requested(&self, id: Id) -> Option<Message> {
        Some(Message::PopupClosed(id))
    }

    /// Nothing: there is no window but the popup. The button that opens it
    /// is in the panel, and another process (see [`crate::button`]).
    fn view(&self) -> Element<'_, Self::Message> {
        cosmic::widget::Space::new().into()
    }

    /// The popup is drawn using this view method. The surface that keeps
    /// what is copied shows nothing.
    fn view_window(&self, id: Id) -> Element<'_, Self::Message> {
        if id == self.keeper {
            return cosmic::widget::Space::new().into();
        }
        if let Some(striking) = self.bolt.as_ref().filter(|striking| striking.surface == id) {
            return crate::views::bolt::view_bolt(striking);
        }
        self.view_popup(id)
    }

    /// Register subscriptions for this application.
    fn subscription(&self) -> Subscription<Self::Message> {
        // The feed is looked at for new notes every so often: often while
        // the popup is open, now and then while it isn't. They wait to be
        // asked for either way.
        let look_every = if self.popup.is_some() { NEW_NOTES_EVERY_OPEN } else { NEW_NOTES_EVERY_CLOSED };

        // A video that plays is looked at for its next picture, and one
        // that is held now and then, while there is one.
        let video = self.videos.tick_every(self.popup.is_some());

        // How far the files on their way have got is shown as it changes.
        let uploading = self.popup.is_some() && !self.media.uploads.is_empty();

        Subscription::batch([
            if uploading {
                cosmic::iced::time::every(UPLOADS_SHOWN_EVERY).map(|_| Message::UploadTick)
            } else {
                Subscription::none()
            },
            video.map_or_else(Subscription::none, |every| cosmic::iced::time::every(every).map(|_| Message::VideoTick)),
            // A bolt that strikes is looked at for as long as it does.
            if self.bolt.is_some() {
                cosmic::iced::time::every(bolt::LOOKED_AT_EVERY).map(|_| Message::BoltTick)
            } else {
                Subscription::none()
            },
            cosmic::iced::time::every(look_every).map(|_| Message::CheckForNewNotes),
            cosmic::iced::time::every(SWEEP_LOOK_EVERY).map(|_| Message::SweepStore),
            // Watch for application configuration changes.
            self.core().watch_config::<Config>(Self::APP_ID).map(|update| Message::UpdateConfig(update.config)),
            // Pictures the views asked for and didn't have: one `LoadImage`
            // each. `handle_load_image` decides which are actually fetched.
            requests::subscription(&self.image_requests, Message::LoadImage),
            // The pages notes link to, likewise: one `LoadPreview` each.
            requests::subscription(&self.preview_requests, Message::LoadPreview),
            // What the button in the panel says: that it was pressed, and
            // in the end that it is gone.
            Subscription::run(from_button),
            // And what is said from outside: that a key was pressed that
            // the desktop was told opens it.
            Subscription::run(from_outside),
            // The popup lost the keyboard: something else was clicked. And
            // the keys of a list, where no widget had a use for the key: a
            // text being typed takes them for itself. What they do is in
            // `handlers::keys`.
            cosmic::iced::event::listen_with(from_event),
        ])
    }

    /// Handles messages emitted by the application and its widgets.
    ///
    /// This function dispatches messages to the appropriate handler modules:
    /// - `handlers::navigation` - The popup, which view it shows, and the pages opened over the feed
    /// - `handlers::auth` - Signing in and out
    /// - `handlers::feed` - Loading the feed, other lists of notes, and authors' profiles
    /// - `handlers::thread` - Opening a note's thread
    /// - `handlers::profile` - Opening someone's profile
    /// - `handlers::compose` - Writing and publishing notes, replies and quotes
    /// - `handlers::media` - The account's media servers, and attaching files to what is being written
    /// - `handlers::keys` - The keyboard, on a list: stepping through it, opening a row, going back
    /// - `handlers::engagement` - What was made of notes, and liking and reposting them
    /// - `handlers::bookmarks` - What the account has bookmarked, and bookmarking a note
    /// - `handlers::zap` - Zapping a note: the invoice, and its receipt
    /// - `handlers::images` - Fetching the pictures views ask for
    /// - `handlers::previews` - Asking the pages notes link to what they say of themselves
    /// - `handlers::video` - Playing a video, and finding what there is to play of a YouTube one
    /// - `handlers::share` - Copying a link to a note that anyone can open
    /// - `handlers::screenshot` - Taking a picture of the popup, from the popup
    /// - `handlers::settings` - The settings: how large notes are set, how long they are kept, how much is logged
    /// - `handlers::store` - Having the event store let go of what is old
    /// - `handlers::notifications` - What others did that concerns the account
    ///
    /// Messages are not logged wholesale: several carry a page of notes, and
    /// one carries what is typed in the sign-in field. Handlers log what
    /// happened instead.
    fn update(&mut self, message: Self::Message) -> Task<cosmic::Action<Self::Message>> {
        // Whatever else the message does: if it says a relay answered,
        // what says that none could be reached is taken down.
        if message.says_a_relay_answered() {
            self.relays_answered();
        }
        let task = self.handle(message);
        // Whatever the message did to what is being written, the words of
        // it the dictionary does not have are marked.
        self.spell_what_is_written();
        // Whatever the message did to a video, where it is left by now is
        // kept; and one that it started is told where it was left.
        let kept = self.keep_where_videos_were_left();
        // Whatever the message did, a picture shown enlarged is over the
        // profile it is on, and nowhere else.
        self.enlarged_stays_on_its_profile();
        // Whatever the message did, the list on show may have got its
        // first rows by it, or be another list: it has a row marked.
        self.mark_where_the_view_is(false);
        // Whatever the message did, the notifications may have come into
        // view by it, or gone out of it.
        self.watch_notifications();
        // The button in the panel shows whether there are any not looked
        // at: it is told when that changes.
        let unread = self.unread_notifications() > 0;
        if unread != self.unread_told {
            self.unread_told = unread;
            button::tell_unread(unread);
        }
        Task::batch([task, kept])
    }

    fn style(&self) -> Option<cosmic::iced::theme::Style> {
        Some(cosmic::applet::style())
    }
}

impl AppModel {
    /// Do what `message` asks: the one place every message goes through.
    fn handle(&mut self, message: Message) -> Task<cosmic::Action<Message>> {
        match message {
            // Navigation handlers
            Message::TogglePopup => self.handle_toggle_popup(),
            Message::StepNote(step) => self.handle_step_note(step),
            Message::OpenMarked => self.handle_open_marked(),
            Message::ShareMarked => self.handle_share_marked(),
            Message::PlayMarked => self.handle_play_marked(),
            Message::Page { down } => self.handle_page(down),
            Message::FoldMarked { in_full } => self.handle_fold_marked(in_full),
            Message::StepFeedMode { after } => self.handle_step_feed_mode(after),
            Message::ReplyMarked => self.handle_reply_marked(),
            Message::RepostMarked => self.handle_repost_marked(),
            Message::ReactMarked => self.handle_react_marked(),
            Message::StepChoice(step) => self.handle_step_choice(step),
            Message::ZapMarked => self.handle_zap_marked(),
            Message::BookmarkMarked => self.handle_bookmark_marked(),
            Message::GoToBookmarks => self.handle_go_to_bookmarks(),
            Message::GoToSearch => self.handle_go_to_search(),
            Message::GoToComposer => self.handle_go_to_composer(),
            Message::GoToNotifications => self.handle_go_to_notifications(),
            Message::GoToOwnProfile => self.handle_go_to_own_profile(),
            Message::GoToAuthor => self.handle_go_to_author(),
            Message::ShowKeys => self.handle_show_keys(),
            Message::ShowWaiting => self.handle_show_waiting(),
            Message::GoBack => self.handle_go_back(),
            Message::Backspace { held } => self.handle_backspace(held),
            Message::PopupClosed(id) => self.handle_popup_closed(id),
            Message::PopupUnfocused(id) => self.handle_popup_unfocused(id),
            Message::PopupFocused(id) => self.handle_popup_focused(id),
            Message::SurfaceSized(id, size) => self.handle_surface_sized(id, size),
            Message::PopupRefocusOver(id, since) => self.handle_popup_refocus_over(id, since),
            Message::ShortcutPressed => self.handle_shortcut_pressed(),
            Message::OpenAddress(address) => self.handle_open_address(&address),
            Message::Strike => self.handle_strike(),
            Message::BoltTick => self.handle_bolt_tick(),
            Message::ButtonGone => cosmic::iced::exit(),
            Message::ScreenMeasured(screen) => {
                self.handle_screen_measured(screen);
                Task::none()
            }
            Message::ClosePage => self.handle_close_page(),
            Message::ToggleMenu => {
                self.menu_open = !self.menu_open;
                Task::none()
            }
            Message::CloseMenu => {
                self.menu_open = false;
                Task::none()
            }
            Message::OpenSettings => {
                self.handle_open_settings();
                Task::none()
            }
            Message::CloseSettings | Message::CloseKeys => self.show_list_view(),
            Message::OpenKeys => {
                self.handle_open_keys();
                Task::none()
            }

            // Search handlers
            Message::OpenSearch => self.handle_open_search(),
            Message::SearchTyped(page, typed) => {
                self.handle_search_typed(page, typed);
                Task::none()
            }
            Message::Search(page) => self.handle_search(page),
            Message::SearchShow(page, what) => self.handle_search_show(page, what),
            Message::SearchFound { page, serial, what, result } => self.handle_search_found(page, serial, what, result),

            Message::SearchNamed { page, name, person } => self.handle_search_named(page, &name, person),
            Message::RelayInfoLoaded { page, serial, info } => {
                self.handle_relay_info_loaded(page, serial, info);
                Task::none()
            }

            // Relays handlers
            Message::OpenRelays => self.handle_open_relays(),
            Message::CloseRelays => self.show_list_view(),
            Message::RelayListsLoaded { account, source, result } => self.handle_relay_lists_loaded(account, source, result),
            Message::RelayUseLoaded(in_use) => {
                self.relays.in_use = in_use;
                Task::none()
            }
            Message::RelaySaid { relay, info } => {
                self.relays.said.insert(relay, info);
                Task::none()
            }
            Message::RelayTyped(section, typed) => {
                self.relays.typed.insert(section, typed);
                Task::none()
            }
            Message::AddRelay(section) => self.handle_add_relay(section),
            Message::RemoveRelay(section, relay) => {
                self.handle_remove_relay(section, &relay);
                Task::none()
            }
            Message::ShiftRelay(section, relay, up) => {
                self.handle_shift_relay(section, &relay, up);
                Task::none()
            }
            Message::SaveRelays => self.handle_save_relays(),
            Message::RelaysSaved { account, advertised, listed } => {
                self.handle_relays_saved(account, advertised, listed);
                Task::none()
            }
            // Media handlers
            Message::OpenMedia => self.handle_open_media(),
            Message::CloseMedia => self.handle_close_media(),
            Message::MediaServersLoaded { account, source, result } => self.handle_media_servers_loaded(account, source, result),
            Message::MediaServerTyped(typed) => {
                self.media.typed = typed;
                Task::none()
            }
            Message::AddMediaServer => {
                self.handle_add_media_server();
                Task::none()
            }
            Message::RemoveMediaServer(server) => {
                self.handle_remove_media_server(&server);
                Task::none()
            }
            Message::ShiftMediaServer(server, up) => {
                self.handle_shift_media_server(&server, up);
                Task::none()
            }
            Message::SaveMediaServers => self.handle_save_media_servers(),
            Message::MediaServersSaved { account, result } => {
                self.handle_media_servers_saved(account, result);
                Task::none()
            }
            Message::AttachMedia => self.handle_attach_media(),
            Message::MediaPicked(picked) => self.handle_media_picked(picked),
            Message::ComposePaste => self.handle_compose_paste(),
            Message::ComposePasted(pasted) => self.handle_compose_pasted(pasted),
            Message::ComposePastedText { text, from } => self.handle_compose_pasted_text(text, from),
            Message::PasteAs(meant) => self.handle_paste_as(meant),
            Message::HintStep(step) => {
                self.handle_hint_step(step);
                Task::none()
            }
            Message::HintChoose(which) => self.handle_hint_choose(which),
            Message::HintClose => {
                self.handle_hint_close();
                Task::none()
            }
            Message::DictionaryRead(read) => {
                self.handle_dictionary_read(read);
                Task::none()
            }
            Message::SpellSuggest(at) => self.handle_spell_suggest(at),
            Message::DropHighlight => self.handle_drop_highlight(),
            Message::MediaUploaded { id, result } => self.handle_media_uploaded(id, result),
            Message::CancelUpload(id) => {
                self.handle_cancel_upload(id);
                Task::none()
            }
            // Nothing changed but how far they have got, which is read
            // when the view is drawn.
            Message::UploadTick => Task::none(),
            Message::ClearError => {
                self.error_message = None;
                Task::none()
            }
            Message::SetCheckForUpdates(check) => self.handle_set_check_for_updates(check),
            Message::UpdateChecked(result) => {
                self.handle_update_checked(result);
                Task::none()
            }
            Message::OpenReleaseNotes => {
                self.handle_open_release_notes();
                Task::none()
            }
            Message::DismissUpdate => {
                self.available_update = None;
                Task::none()
            }
            // Image handlers
            Message::CopyPicture(url) => self.handle_copy_picture(url),
            Message::LoadImage(request) => self.handle_load_image(request),
            Message::ImageLoaded(request, result) => {
                self.handle_image_loaded(request, result);
                Task::none()
            }
            // Link preview handlers
            Message::LoadPreview(url) => self.handle_load_preview(url),
            Message::PreviewLoaded(url, result) => {
                self.handle_preview_loaded(url, result);
                Task::none()
            }

            // Videos: the one that plays is the model's, and all there is
            // to do is tell it.
            Message::VideoPress(url) => self.handle_video_press(url),
            Message::SoundPress(url) => {
                self.videos.press_sound(&url);
                Task::none()
            }
            Message::VideoWhole(url) => {
                self.videos.fetch_whole(&url);
                Task::none()
            }
            Message::VideoFound(url, result) => {
                self.handle_video_found(&url, result);
                Task::none()
            }
            Message::VideoMute => {
                self.videos.toggle_mute();
                Task::none()
            }
            Message::VideoVolume(shown) => {
                self.videos.set_volume(shown);
                Task::none()
            }
            Message::VideoVolumeSet => {
                self.videos.volume_set();
                Task::none()
            }
            Message::VideoSound(over) => {
                self.videos.sound_over(over);
                Task::none()
            }
            Message::VideoSpeedMenu => {
                self.videos.toggle_speed_menu();
                Task::none()
            }
            Message::CloseVideoSpeedMenu => {
                self.videos.close_speed_menu();
                Task::none()
            }
            Message::VideoSpeed(speed) => {
                self.videos.set_speed(speed);
                Task::none()
            }
            Message::VideoSeeking(seconds) => {
                self.videos.seeking(seconds);
                Task::none()
            }
            Message::VideoSeek => {
                self.videos.seek();
                Task::none()
            }
            Message::VideoSkip { on } => {
                self.videos.skip(on);
                Task::none()
            }
            Message::VideoTick => {
                self.videos.tick();
                Task::none()
            }

            Message::ToggleShareMenu(id) => {
                self.handle_toggle_share_menu(id);
                Task::none()
            }
            Message::CloseShareMenu => {
                self.share_menu = None;
                Task::none()
            }
            Message::Share(id, how) => self.handle_share(id, how),

            Message::OpenNotifications => self.handle_open_notifications(),
            Message::NotificationsLoaded { account, source, older, result } => {
                self.handle_notifications_loaded(account, source, older, result)
            }
            Message::LoadOlderNotifications => self.handle_load_older_notifications(),
            Message::SelectNotificationsTab(chosen) => self.handle_select_notifications_tab(chosen),
            Message::ZapperKnown(account, result) => {
                self.handle_zapper_known(account, result);
                Task::none()
            }

            Message::ExpandNote(id) => {
                self.handle_expand_note(id);
                Task::none()
            }
            Message::CollapseNote(id) => self.handle_collapse_note(id),
            Message::AboutNamed { person, about } => self.handle_about_named(person, *about),
            Message::RecommendedApps { person, asked, apps } => self.handle_recommended_apps(person, asked, apps),
            Message::PersonListsLoaded { person, asked, lists } => self.handle_person_lists_loaded(person, asked, lists),
            Message::OpenFollowing(person) => self.handle_open_following(person),
            Message::ToggleProfileRelays(person) => {
                self.handle_toggle_profile_relays(person);
                Task::none()
            }
            Message::ShowRecommendedApp(person, which) => {
                self.handle_show_recommended_app(person, which);
                Task::none()
            }
            Message::ToggleRecommendedAppCard(person) => {
                self.handle_toggle_recommended_app_card(person);
                Task::none()
            }
            Message::ToggleAppCard(note, which) => {
                self.handle_toggle_app_card(note, which);
                Task::none()
            }
            Message::TogglePostCard(note, which) => {
                self.handle_toggle_post_card(note, which);
                Task::none()
            }

            Message::OpenUrl(url) => {
                self.handle_open_url(&url);
                Task::none()
            }
            Message::UpdateConfig(config) => self.handle_update_config(config),
            Message::SetLogLevel(level) => {
                self.handle_set_log_level(level);
                Task::none()
            }
            Message::SetNoteTextSize(size) => {
                self.handle_set_note_text_size(size);
                Task::none()
            }
            Message::SetKeepDays(days) => self.handle_set_keep_days(days),
            Message::SetKeepOpen(keep) => self.handle_set_keep_open(keep),
            Message::SetNameClient(name) => {
                self.handle_set_name_client(name);
                Task::none()
            }
            Message::SweepStore => self.sweep_store(),

            // Auth handlers
            Message::LoginInputChanged(input) => {
                self.handle_login_input_changed(input);
                Task::none()
            }
            Message::ToggleLoginInputVisibility => {
                self.login_input_hidden = !self.login_input_hidden;
                Task::none()
            }
            Message::SubmitLogin => self.handle_submit_login(),
            Message::CancelLogin => {
                self.signer.cancel_sign_in();
                Task::none()
            }
            Message::CopyClientKey => self.handle_copy_client_key(),
            Message::LoginComplete(result) => self.handle_login_complete(result),
            Message::AccountRestored(result) => self.handle_account_restored(result),
            Message::SignOut => self.handle_sign_out(),
            Message::SignedOut(result) => {
                self.handle_signed_out(result);
                Task::none()
            }

            // Feed handlers
            Message::NostrReady(result) => self.handle_nostr_ready(result),
            Message::FeedCached(id, result) => self.handle_feed_cached(id, result),
            Message::RefreshFeed => self.handle_refresh_feed(),
            Message::FeedFetched { list, page, until, result } => self.handle_feed_fetched(list, page, until, result),
            Message::OlderCached { list, until, result } => self.handle_older_cached(list, until, result),
            Message::CheckForNewNotes => self.handle_check_for_new_notes(),
            Message::ShowNewNotes(id) => self.show_new_notes(id),
            Message::LoadOlderNotes(id) => self.handle_load_older_notes(id),
            Message::SelectFeedMode(chosen) => self.handle_select_feed_mode(chosen),
            Message::ContactsLoaded { feed, source, result } => self.handle_contacts_loaded(feed, source, result),
            Message::ProfilesCached { requested, found } => self.handle_profiles_cached(requested, found),
            Message::ProfilesFetched(found) => self.handle_profiles_fetched(found),

            // Thread handlers
            Message::OpenThread(id, whereabouts) => self.handle_open_thread(id, whereabouts),
            Message::OpenArticle(link) => self.handle_open_article(link),
            Message::ArticleFound(found) => self.handle_article_found(found),
            Message::OpenSite(link) => self.handle_open_site(link),
            Message::SiteOpened(opened) => {
                self.handle_site_opened(opened);
                Task::none()
            }
            Message::ThreadLoaded { focused, source, result, ranks } => self.handle_thread_loaded(focused, source, result, ranks),
            Message::ShowReply(id) => {
                self.handle_show_reply(id);
                Task::none()
            }
            Message::TrustProviderLoaded { account, source, result } => {
                self.handle_trust_provider_loaded(account, source, result)
            }
            Message::NotificationRanksLoaded { provider, source, people, ranks } => {
                self.handle_notification_ranks_loaded(&provider, source, people, ranks)
            }

            // Profile handlers
            Message::OpenProfile(public_key) => self.handle_open_profile(public_key),
            Message::CopyNpub(public_key) => self.handle_copy_npub(public_key),
            Message::EnlargePicture(person) => {
                self.handle_enlarge_picture(person);
                Task::none()
            }
            Message::CloseEnlarged => {
                self.enlarged = None;
                Task::none()
            }
            Message::ShowProfileCode(person) => {
                self.handle_show_profile_code(person);
                Task::none()
            }
            Message::Nip05Checked { person, name, verified } => {
                self.handle_nip05_checked(person, &name, verified);
                Task::none()
            }
            Message::Follow { person, follow, first_list } => self.handle_follow(person, follow, first_list),
            Message::FollowChanged { account, person, result } => self.handle_follow_changed(account, person, result),

            // Engagement handlers
            Message::EngagementLoaded { source, account, result } => {
                self.handle_engagement_loaded(source, account, result);
                Task::none()
            }
            Message::ToggleReactionMenu(id) => {
                self.handle_toggle_reaction_menu(id);
                Task::none()
            }
            Message::CloseReactionMenu => {
                self.reaction_menu = None;
                Task::none()
            }
            Message::OpenEmojiPicker => self.handle_open_emoji_picker(),
            Message::EmojiSearchSubmitted => self.handle_emoji_search_submitted(),
            Message::EmojiSearchTyped(typed) => {
                self.handle_emoji_search_typed(typed);
                Task::none()
            }
            Message::EmojiGroup(group) => {
                self.handle_emoji_group(group);
                Task::none()
            }
            Message::React(id, reaction) => self.handle_react(id, reaction),
            Message::ToggleRepostMenu(id) => {
                self.handle_toggle_repost_menu(id);
                Task::none()
            }
            Message::CloseRepostMenu => {
                self.repost_menu = None;
                Task::none()
            }
            Message::Repost(id) => self.handle_mark(id, Mark::Repost),
            Message::ShowWho(note, what) => self.handle_show_who(note, what),
            Message::WhoLoaded { note, what, result } => self.handle_who_loaded(note, what, result),
            Message::CloseWho => {
                self.who_menu = None;
                Task::none()
            }
            Message::ShowVia(note, address) => self.handle_show_via(note, address),
            Message::ViaLoaded { address, asked, said } => {
                self.handle_via_loaded(&address, asked, said);
                Task::none()
            }
            Message::CloseVia => {
                self.via_menu = None;
                Task::none()
            }
            Message::ToggleSeenOn(note) => {
                self.handle_toggle_seen_on(note);
                Task::none()
            }
            Message::CloseSeenOn => {
                self.seen_menu = None;
                Task::none()
            }
            Message::OpenRelay(relay) => self.handle_open_relay(relay),
            Message::LoadOlderRelayNotes(page) => self.handle_load_older_relay_notes(page),
            Message::OlderRelayNotesLoaded { page, serial, result } => self.handle_older_relay_notes_loaded(page, serial, result),
            Message::TakeScreenshot => self.handle_take_screenshot(),
            Message::ScreenshotTaken(taken) => {
                self.handle_screenshot_taken(taken);
                Task::none()
            }
            Message::Marked { note, mark, result } => {
                self.handle_marked(note, mark, result);
                Task::none()
            }

            // Bookmark handlers
            Message::BookmarksLoaded { account, source, result } => self.handle_bookmarks_loaded(account, source, result),
            Message::Bookmark(id) => self.handle_bookmark(id),
            Message::Bookmarked { account, note, result } => {
                self.handle_bookmarked(account, note, result);
                Task::none()
            }
            Message::OpenBookmarks => self.handle_open_bookmarks(),
            Message::LoadBookmarkedNotes(page) => self.handle_load_bookmarked_notes(page),
            Message::BookmarkedNotesLoaded { page, taken, from, to, notes } => {
                self.handle_bookmarked_notes_loaded(page, taken, from, to, notes)
            }

            // Zap handlers
            Message::ZapNote(id) => self.handle_zap_note(id),
            Message::ZapPerson(person) => self.handle_zap_person(person),
            Message::ZapAmountChanged(amount) => {
                self.handle_zap_amount_changed(&amount);
                Task::none()
            }
            Message::ZapCommentChanged(comment) => {
                self.handle_zap_comment_changed(&comment);
                Task::none()
            }
            Message::RequestZapInvoice => self.handle_request_zap_invoice(),
            Message::ZapInvoiceReady { zapped, result } => self.handle_zap_invoice_ready(zapped, result),
            Message::CopyZapInvoice => self.handle_copy_zap_invoice(),
            Message::ZapReceiptAwaited { zapped, paid } => self.handle_zap_receipt_awaited(zapped, paid),
            Message::CloseZap => self.handle_close_zap(),

            // Composer handlers
            Message::DraftKept { account, target, draft, result } => self.handle_draft_kept(account, target, draft, result),
            Message::KeptDraftsLoaded { account, result } => {
                self.handle_kept_drafts_loaded(account, result);
                Task::none()
            }
            Message::DraftLoaded(text) => {
                self.handle_draft_loaded(text);
                Task::none()
            }
            Message::ComposeNote => self.handle_compose_note(),
            Message::ComposeReply(id) => self.handle_compose_reply(id),
            Message::ComposeQuote(id) => self.handle_compose_quote(id),
            Message::ComposeEdited(action) => {
                self.handle_compose_edited(action);
                Task::none()
            }
            Message::SelectComposeTab(chosen) => self.handle_select_compose_tab(chosen),
            Message::ToggleComposePreview => self.handle_toggle_compose_preview(),
            Message::ComposePreviewed(note) => self.handle_compose_previewed(note),
            Message::CloseComposer => self.handle_close_composer(),
            Message::ComposerRubbedOut => self.handle_composer_rubbed_out(),
            Message::DiscardDraft => self.handle_discard_draft(),
            Message::ResumeComposer => self.handle_resume_composer(),
            Message::Publish => self.handle_publish(),
            Message::Published { target, result } => self.handle_published(target, result),
        }
    }
}

/// What an event asks for, if anything: a key pressed, the popup getting
/// the keyboard or losing it, a surface getting its size.
fn from_event(event: cosmic::iced::Event, status: Status, window: Id) -> Option<Message> {
    match event {
        cosmic::iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, repeat, .. }) => {
            from_key(&key, modifiers, repeat, status)
        }
        cosmic::iced::Event::PlatformSpecific(PlatformSpecific::Wayland(wayland::Event::Layer(LayerEvent::Unfocused, _, id))) => {
            Some(Message::PopupUnfocused(id))
        }
        cosmic::iced::Event::PlatformSpecific(PlatformSpecific::Wayland(wayland::Event::Layer(LayerEvent::Focused, _, id))) => {
            Some(Message::PopupFocused(id))
        }
        cosmic::iced::Event::Window(
            cosmic::iced::window::Event::Opened { size, .. } | cosmic::iced::window::Event::Resized(size),
        ) => Some(Message::SurfaceSized(window, size)),
        _ => None,
    }
}

/// What a key pressed asks for: what it asks wherever the keyboard is,
/// and otherwise, where no widget had a use for it (a text being typed
/// takes its keys for itself), what it asks of a list. What those do is
/// in `handlers::keys`.
fn from_key(key: &Key, modifiers: keyboard::Modifiers, repeat: bool, status: Status) -> Option<Message> {
    if !repeat && let Some(asked) = key_anywhere(key, modifiers) {
        return Some(asked);
    }
    if status != Status::Ignored || modifiers.alt() || modifiers.logo() {
        return None;
    }
    // Ctrl+Enter is the text's while the keyboard is in it. Where it is
    // not, as when the text is not what shows, it publishes all the same.
    if !repeat && modifiers.control() && matches!(key, Key::Named(Named::Enter)) {
        return Some(Message::Publish);
    }
    if modifiers.command() {
        return None;
    }
    key_around_a_list(key, modifiers, repeat).or_else(|| key_on_the_marked(key)).or_else(|| key_to_a_place(key))
}

/// What a key asks for wherever the keyboard is in the popup: no text
/// takes these for itself.
fn key_anywhere(key: &Key, modifiers: keyboard::Modifiers) -> Option<Message> {
    if !modifiers.control() {
        return None;
    }
    match key.as_ref() {
        // A picture of the popup.
        Key::Character("s" | "S") if modifiers.shift() => Some(Message::TakeScreenshot),
        // What is being written, as it would show, and back to writing
        // it.
        Key::Character("p" | "P") if !modifiers.shift() && !modifiers.alt() && !modifiers.logo() => {
            Some(Message::ToggleComposePreview)
        }
        _ => None,
    }
}

/// The keys that move around a list and what is over it: from row to
/// row, by the page, back, and between the choices above it.
fn key_around_a_list(key: &Key, modifiers: keyboard::Modifiers, repeat: bool) -> Option<Message> {
    match key.as_ref() {
        Key::Character("j") => Some(Message::StepNote(Step::Next)),
        Key::Character("k") => Some(Message::StepNote(Step::Previous)),
        Key::Named(Named::Home) => Some(Message::StepNote(Step::Top)),
        Key::Named(Named::PageDown) => Some(Message::Page { down: true }),
        Key::Named(Named::PageUp) => Some(Message::Page { down: false }),
        Key::Character("h") => Some(Message::GoBack),
        Key::Named(Named::Backspace) => Some(Message::Backspace { held: repeat }),
        Key::Character(".") => Some(Message::ShowWaiting),
        // With Shift, the arrows to the side are the choice's above the
        // list. Without, they are the marked note's.
        Key::Named(Named::ArrowRight) if modifiers.shift() => Some(Message::StepFeedMode { after: true }),
        Key::Named(Named::ArrowLeft) if modifiers.shift() => Some(Message::StepFeedMode { after: false }),
        Key::Named(Named::ArrowDown) => Some(Message::StepChoice(Step::Next)),
        Key::Named(Named::ArrowUp) => Some(Message::StepChoice(Step::Previous)),
        _ => None,
    }
}

/// The keys that do something to the note that is marked, or with it.
fn key_on_the_marked(key: &Key) -> Option<Message> {
    match key.as_ref() {
        Key::Named(Named::Enter) => Some(Message::OpenMarked),
        Key::Character("l") => Some(Message::ReactMarked),
        Key::Character("y") => Some(Message::ShareMarked),
        Key::Character(" ") => Some(Message::PlayMarked),
        Key::Named(Named::ArrowRight) => Some(Message::FoldMarked { in_full: true }),
        Key::Named(Named::ArrowLeft) => Some(Message::FoldMarked { in_full: false }),
        Key::Character("r") => Some(Message::ReplyMarked),
        Key::Character("R") => Some(Message::RepostMarked),
        Key::Character("z") => Some(Message::ZapMarked),
        Key::Character("b") => Some(Message::BookmarkMarked),
        Key::Character("a") => Some(Message::GoToAuthor),
        _ => None,
    }
}

/// The keys that go somewhere else in the popup.
fn key_to_a_place(key: &Key) -> Option<Message> {
    match key.as_ref() {
        Key::Character("c") => Some(Message::GoToComposer),
        Key::Character("B") => Some(Message::GoToBookmarks),
        Key::Character("s") => Some(Message::GoToSearch),
        Key::Character("n") => Some(Message::GoToNotifications),
        Key::Character("p") => Some(Message::GoToOwnProfile),
        Key::Character("?") => Some(Message::ShowKeys),
        _ => None,
    }
}

/// What is said to the window from outside, as messages: a keyboard
/// shortcut of the desktop's was pressed. Its own message, and not the
/// button's: a popup that is kept open is given the keyboard back by the
/// key, and closed by the button (see
/// [`AppModel::handle_shortcut_pressed`]). Or it was asked for a bolt of
/// lightning, to see one; or to show what an address names, as a
/// `nostr:` link opened anywhere on the desktop asks.
fn from_outside() -> impl cosmic::iced::futures::Stream<Item = Message> {
    use cosmic::iced::futures::StreamExt;
    button::from_outside(button::socket_path()).map(|said| match said {
        button::Said::Toggle => Message::ShortcutPressed,
        button::Said::Strike => Message::Strike,
        button::Said::Open(address) => Message::OpenAddress(address),
    })
}

/// What the button in the panel says, as messages.
fn from_button() -> impl cosmic::iced::futures::Stream<Item = Message> {
    button::from_button(Message::TogglePopup, Message::ButtonGone)
}

#[cfg(test)]
mod tests {
    use cosmic::iced::event::Status;
    use cosmic::iced::keyboard::key::Named;
    use cosmic::iced::keyboard::{Key, Modifiers};

    use super::from_key;
    use crate::messages::Message;
    use crate::state::Step;

    /// What `key`, pressed once with `modifiers` held, asks for.
    fn pressed(key: Key, modifiers: Modifiers, status: Status) -> Option<Message> {
        from_key(&key, modifiers, false, status)
    }

    fn letter(letter: &str) -> Key {
        Key::Character(letter.into())
    }

    #[test]
    fn a_key_asks_something_of_a_list_only_where_no_widget_had_a_use_for_it() {
        let none = Modifiers::empty();
        assert!(matches!(pressed(letter("j"), none, Status::Ignored), Some(Message::StepNote(Step::Next))));
        assert!(pressed(letter("j"), none, Status::Captured).is_none(), "a text being typed took it");
        for held in [Modifiers::CTRL, Modifiers::ALT, Modifiers::LOGO] {
            assert!(pressed(letter("j"), held, Status::Ignored).is_none(), "{held:?}");
        }
        // Shift is part of which letter it is.
        assert!(matches!(pressed(letter("b"), none, Status::Ignored), Some(Message::BookmarkMarked)));
        assert!(matches!(pressed(letter("B"), Modifiers::SHIFT, Status::Ignored), Some(Message::GoToBookmarks)));
        assert!(pressed(letter("x"), none, Status::Ignored).is_none());
        // A key held down asks again, and Backspace says that it is.
        let held = from_key(&Key::Named(Named::Backspace), none, true, Status::Ignored);
        assert!(matches!(held, Some(Message::Backspace { held: true })));
    }

    #[test]
    fn the_arrows_to_the_side_are_the_marked_notes_and_with_shift_the_choices() {
        let (right, left) = (Key::Named(Named::ArrowRight), Key::Named(Named::ArrowLeft));
        let none = Modifiers::empty();
        assert!(matches!(pressed(right.clone(), none, Status::Ignored), Some(Message::FoldMarked { in_full: true })));
        assert!(matches!(pressed(left.clone(), none, Status::Ignored), Some(Message::FoldMarked { in_full: false })));
        assert!(matches!(pressed(right, Modifiers::SHIFT, Status::Ignored), Some(Message::StepFeedMode { after: true })));
        assert!(matches!(pressed(left, Modifiers::SHIFT, Status::Ignored), Some(Message::StepFeedMode { after: false })));
    }

    #[test]
    fn the_keys_of_the_popup_are_its_wherever_the_keyboard_is_and_ctrl_enter_where_the_text_left_it() {
        let both = Modifiers::CTRL | Modifiers::SHIFT;
        for status in [Status::Ignored, Status::Captured] {
            assert!(matches!(pressed(letter("S"), both, status), Some(Message::TakeScreenshot)));
            assert!(matches!(pressed(letter("p"), Modifiers::CTRL, status), Some(Message::ToggleComposePreview)));
        }
        // Once for a press, however long the key is held; and Ctrl+Shift+P
        // is neither of them.
        assert!(from_key(&letter("S"), both, true, Status::Ignored).is_none());
        assert!(pressed(letter("P"), both, Status::Ignored).is_none());
        // Without Ctrl they are what they are on a list.
        assert!(matches!(pressed(letter("p"), Modifiers::empty(), Status::Ignored), Some(Message::GoToOwnProfile)));
        assert!(matches!(pressed(letter("s"), Modifiers::empty(), Status::Ignored), Some(Message::GoToSearch)));

        let enter = Key::Named(Named::Enter);
        assert!(matches!(pressed(enter.clone(), Modifiers::CTRL, Status::Ignored), Some(Message::Publish)));
        assert!(matches!(pressed(enter.clone(), both, Status::Ignored), Some(Message::Publish)));
        assert!(pressed(enter.clone(), Modifiers::CTRL, Status::Captured).is_none(), "the text publishes with it itself");
        assert!(pressed(enter.clone(), Modifiers::CTRL | Modifiers::ALT, Status::Ignored).is_none());
        assert!(from_key(&enter, Modifiers::CTRL, true, Status::Ignored).is_none());
        assert!(matches!(pressed(enter, Modifiers::empty(), Status::Ignored), Some(Message::OpenMarked)));
    }
}
