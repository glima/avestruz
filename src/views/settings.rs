// SPDX-License-Identifier: MIT

//! The settings view for Avestruz: under its logo and version, who is
//! signed in, signing out, how large notes are set, how long they are
//! kept, and how much is logged; and at the end, where the source is.

use cosmic::Element;
use cosmic::iced::widget::text::{Span, Wrapping};
use cosmic::iced::widget::{rich_text, span};
use cosmic::iced::{Alignment, Color, Length};
use cosmic::widget::{self, button, container, text};

use crate::config::{KEEP_DAYS_CHOICES, LogLevel, NOTE_TEXT_SIZE_MAX, NOTE_TEXT_SIZE_MIN};
use crate::fl;
use crate::messages::Message;
use crate::nostr::account::Account;
use crate::nostr::models::{display_name, short_npub};
use crate::nostr::trust::MIN_RANK;
use crate::spelling::Missing;
use crate::state::{AppModel, Spelling};
use crate::views::components::{app_icon, avatar, page_scroller};

/// How wide the account's picture is in the settings: as in a note's row.
const ACCOUNT_AVATAR_SIZE: f32 = 36.0;

/// How large the logo is over the settings: large enough to be looked at,
/// and no banner.
const LOGO_SIZE: u16 = 96;

/// Where the source is: the repository `Cargo.toml` names.
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The version this was built as: what a report of something wrong is to
/// say.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How the address of the repository shows: without `https://`, which
/// tells nobody anything.
fn repository_label() -> &'static str {
    REPOSITORY.strip_prefix("https://").unwrap_or(REPOSITORY)
}

/// Over the settings: the logo, what it is the logo of, and which version
/// this is.
fn settings_about<'a>() -> Element<'a, Message> {
    widget::Column::new()
        .push(widget::icon::icon(app_icon()).size(LOGO_SIZE))
        .push(text(fl!("app-name")).size(18).font(cosmic::font::bold()))
        .push(text(fl!("settings-version", version = VERSION)).size(11))
        .spacing(4)
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .into()
}

/// Under the settings: where the source is, which opens in the browser.
fn settings_source<'a>() -> Element<'a, Message> {
    let accent: Color = cosmic::theme::active().cosmic().accent_text_color().into();
    let spans: Vec<Span<'a, String>> = vec![span(repository_label()).color(accent).underline(true).link(REPOSITORY.to_string())];
    let link = rich_text(spans).size(12).wrapping(Wrapping::WordOrGlyph).on_link_click(Message::OpenUrl);
    container(link).center_x(Length::Fill).into()
}

impl AppModel {
    /// The line above the settings: the way back, and what this is.
    fn view_settings_header(&self) -> Element<'_, Message> {
        let back = button::icon(widget::icon::from_name("go-previous-symbolic"))
            .tooltip(fl!("settings-back"))
            .on_press(Message::CloseSettings);
        widget::Row::new()
            .push(back)
            .push(text(fl!("settings-title")).size(16).font(cosmic::font::bold()))
            .spacing(8)
            .align_y(Alignment::Center)
            .padding([4, 12])
            .into()
    }

    /// Who is signed in, how, and the way out.
    fn view_settings_account(&self, account: &Account) -> Element<'_, Message> {
        let name = display_name(&self.profiles, &account.public_key);
        let picture = self.profiles.get(&account.public_key).and_then(|profile| profile.picture.as_deref());
        let picture = avatar(&self.images, picture, &account.public_key, &name, ACCOUNT_AVATAR_SIZE);

        let key = if account.can_sign {
            short_npub(&account.public_key)
        } else {
            format!("{} · {}", short_npub(&account.public_key), fl!("read-only"))
        };
        // The name is cut rather than wrapped when it doesn't fit.
        let who = widget::Column::new()
            .push(container(text(name).size(13).font(cosmic::font::bold()).wrapping(Wrapping::None)).clip(true))
            .push(text(key).size(11).wrapping(Wrapping::None))
            .spacing(2)
            .width(Length::Fill);

        widget::Row::new()
            .push(picture)
            .push(who)
            .push(button::destructive(fl!("sign-out")).on_press(Message::SignOut))
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
    }

    /// How large notes are set: the size, a step at a time, and a line set
    /// in it, since the notes themselves are behind this view.
    fn view_settings_text_size(&self) -> Element<'_, Message> {
        let size = self.config.note_text_size();
        let stepper = widget::spin_button(
            size.to_string(),
            fl!("settings-text-size"),
            size,
            1,
            NOTE_TEXT_SIZE_MIN,
            NOTE_TEXT_SIZE_MAX,
            Message::SetNoteTextSize,
        );
        let chooser = widget::Row::new()
            .push(text(fl!("settings-text-size-description")).size(11).wrapping(Wrapping::WordOrGlyph).width(Length::Fill))
            .push(stepper)
            .spacing(8)
            .align_y(Alignment::Center);
        widget::Column::new()
            .push(text(fl!("settings-text-size")).size(14))
            .push(chooser)
            .push(text(fl!("settings-text-size-sample")).size(size).wrapping(Wrapping::WordOrGlyph))
            .spacing(8)
            .into()
    }

    /// For how long the event store keeps other people's notes. A number
    /// of days the config file says that is none of the choices shows as
    /// none chosen.
    fn view_settings_keeping(&self) -> Element<'_, Message> {
        let choices: Vec<String> = KEEP_DAYS_CHOICES
            .iter()
            .map(|days| match days {
                0 => fl!("settings-keep-forever"),
                days => fl!("settings-keep-days", days = days),
            })
            .collect();
        let chosen = KEEP_DAYS_CHOICES.iter().position(|days| *days == self.config.keep_days);
        widget::Column::new()
            .push(text(fl!("settings-keep")).size(14))
            .push(
                widget::dropdown(choices, chosen, |index| {
                    Message::SetKeepDays(KEEP_DAYS_CHOICES.get(index).copied().unwrap_or_default())
                })
                .width(Length::Fill),
            )
            .push(text(fl!("settings-keep-description")).size(11).wrapping(Wrapping::WordOrGlyph))
            .spacing(8)
            .into()
    }

    /// Whether what is published says this client wrote it.
    fn view_settings_name_client(&self) -> Element<'_, Message> {
        let toggle = widget::Row::new()
            .push(text(fl!("settings-name-client-description")).size(11).wrapping(Wrapping::WordOrGlyph).width(Length::Fill))
            .push(widget::toggler(self.config.name_client).on_toggle(Message::SetNameClient))
            .spacing(8)
            .align_y(Alignment::Center);
        widget::Column::new().push(text(fl!("settings-name-client")).size(14)).push(toggle).spacing(8).into()
    }

    /// Whether the popup stays open when something else is clicked.
    fn view_settings_keep_open(&self) -> Element<'_, Message> {
        let toggle = widget::Row::new()
            .push(text(fl!("settings-keep-open-description")).size(11).wrapping(Wrapping::WordOrGlyph).width(Length::Fill))
            .push(widget::toggler(self.config.keep_open).on_toggle(Message::SetKeepOpen))
            .spacing(8)
            .align_y(Alignment::Center);
        widget::Column::new().push(text(fl!("settings-keep-open")).size(14)).push(toggle).spacing(8).into()
    }

    /// Who works out the account's network, if somebody does, and what
    /// is made of it. Nothing to set: the account says who, in a list of
    /// its own (see [`crate::nostr::trust`]).
    fn view_settings_network(&self) -> Element<'_, Message> {
        let said = match &self.trust.provider {
            Some(provider) => {
                fl!("settings-network-provider", relay = provider.relay.as_str_without_trailing_slash(), rank = MIN_RANK)
            }
            None => fl!("settings-network-none"),
        };
        widget::Column::new()
            .push(text(fl!("settings-network")).size(14))
            .push(text(said).size(11).wrapping(Wrapping::WordOrGlyph))
            .spacing(8)
            .into()
    }

    /// Whether GitHub is asked, when Avestruz starts, if a newer release
    /// is out.
    fn view_settings_updates(&self) -> Element<'_, Message> {
        let toggle = widget::Row::new()
            .push(text(fl!("settings-updates-description")).size(11).wrapping(Wrapping::WordOrGlyph).width(Length::Fill))
            .push(widget::toggler(self.config.check_for_updates).on_toggle(Message::SetCheckForUpdates))
            .spacing(8)
            .align_y(Alignment::Center);
        widget::Column::new().push(text(fl!("settings-updates")).size(14)).push(toggle).spacing(8).into()
    }

    /// How much is logged: an applet has no command line to say so on.
    fn view_settings_logging(&self) -> Element<'_, Message> {
        let chosen = LogLevel::ALL.iter().position(|level| *level == self.config.log_level);
        widget::Column::new()
            .push(text(fl!("settings-logging")).size(14))
            .push(
                widget::dropdown(&LogLevel::ALL, chosen, |index| {
                    Message::SetLogLevel(LogLevel::ALL.get(index).copied().unwrap_or_default())
                })
                .width(Length::Fill),
            )
            .push(text(fl!("settings-logging-description")).size(11).wrapping(Wrapping::WordOrGlyph))
            .spacing(8)
            .into()
    }

    /// Whether what is written is checked for spelling, against which
    /// dictionary, and if it is not, why: there is nothing to set, the
    /// dictionary being the one the system has for its language (see
    /// [`crate::spelling`]).
    fn view_settings_spelling(&self) -> Element<'_, Message> {
        let said = match &self.spelling {
            Spelling::Reading => fl!("settings-spelling-reading"),
            Spelling::Ready(speller) => fl!("settings-spelling-ready", name = speller.name()),
            Spelling::Missing(Missing::Language) => fl!("settings-spelling-no-language"),
            Spelling::Missing(Missing::Dictionary(language)) => {
                fl!("settings-spelling-no-dictionary", language = language.as_str())
            }
            Spelling::Missing(Missing::Unreadable(name)) => fl!("settings-spelling-unreadable", name = name.as_str()),
        };
        widget::Column::new()
            .push(text(fl!("settings-spelling")).size(14))
            .push(text(said).size(11).wrapping(Wrapping::WordOrGlyph))
            .spacing(8)
            .into()
    }

    /// Render the settings view.
    pub fn view_settings(&self) -> Element<'_, Message> {
        let mut account = widget::Column::new().push(text(fl!("settings-account")).size(14)).spacing(8);
        // There is nobody to sign out until the account is known.
        if let Some(signed_in) = &self.account {
            account = account.push(self.view_settings_account(signed_in));
        }
        let body = widget::Column::new()
            .push(settings_about())
            .push(account)
            .push(self.view_settings_text_size())
            .push(self.view_settings_keep_open())
            .push(self.view_settings_name_client())
            .push(self.view_settings_spelling())
            .push(self.view_settings_network())
            .push(self.view_settings_keeping())
            .push(self.view_settings_updates())
            .push(self.view_settings_logging())
            .push(settings_source())
            .spacing(16);

        // In a scroller: on a small screen there is more of it than room.
        widget::Column::new()
            .push(self.view_settings_header())
            .push(widget::divider::horizontal::default())
            .push(page_scroller(container(body).padding([8, 12]).width(Length::Fill)))
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::{REPOSITORY, VERSION, repository_label};

    #[test]
    fn the_link_under_the_settings_is_to_the_repository() {
        // What `Cargo.toml` names, which is where the source is, and how
        // it shows.
        assert_eq!(REPOSITORY, "https://github.com/glima/avestruz");
        assert_eq!(repository_label(), "github.com/glima/avestruz");
        // The version is the crate's: digits and dots.
        assert!(VERSION.split('.').count() == 3 && VERSION.split('.').all(|part| part.parse::<u32>().is_ok()), "{VERSION}");
    }
}
