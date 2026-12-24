// SPDX-License-Identifier: MIT

//! The profile view for Avestruz: who someone is and what they say of
//! themselves, following them, and under that their notes, newest first.
//!
//! All of it is in one scroller, so that reading on into the notes leaves
//! the rest behind, as wide as the popup is.
//!
//! Their picture stands over the foot of the picture across the top,
//! half on it and half under it, with a ring of what the page stands on
//! around it; and under that picture, at the other side, is what can be
//! done about them: showing their key as a code to scan, zapping them
//! if they say where, and following them. With no picture across the
//! top, the two are on a line.
//! Then their name; under it the short name they go by beside it
//! (`@name`), or else their website; and a line of where they are to be
//! had, each after a sign of what it is: the name at a domain that the
//! domain says is theirs (NIP-05), their website, and their Lightning
//! address.
//!
//! Their key as a code is laid over the profile as their picture
//! enlarged is: a QR code of a link to them (`nostr:npub1…`, NIP-21),
//! for a client on another device to scan, with the key written under
//! it and a button that copies it.
//!
//! A click on their picture shows it enlarged: whole, as it came and not
//! its round middle, as large as it is and no larger than the popup has
//! room for, over the profile, which is dimmed under it and is where it
//! was when the picture is clicked away. It is laid over the page and
//! takes no room in it: nothing on the page moves.

use cosmic::Element;
use cosmic::iced::widget::Stack;
use cosmic::iced::widget::text::Wrapping;
use cosmic::iced::{Alignment, Background, Border, Color, ContentFit, Length, Size, mouse};
use cosmic::widget::{self, button, container, text};
use nostr_sdk::prelude::{PublicKey, ToBech32};

use crate::fl;
use crate::images::{ImageShape, ImageState, ImageStore, LARGEST_AVATAR, STRIP_ASPECT};
use crate::messages::Message;
use crate::nostr::feed::FeedMode;
use crate::nostr::models::{Profile, Website, display_name};
use crate::nostr::nip05;
use crate::nostr::outbox::ListedRelay;
use crate::state::{AppModel, Enlarged, FollowProblem, Nip05State, ProfileState};
use crate::views::components::app_card::{AppShown, Showing, app_card, app_chip};
use crate::views::components::emoji_text;
use crate::views::components::note_row::relay_name;
use crate::views::components::{
    MediaPlaceholder, POPUP_MAX_WIDTH, Picture, PlaceInScroller, at_icon, avatar, code_icon, link_icon, list_scroller_holding,
    note_said, qr_picture, said_copied, waiting, zap_icon,
};

/// How wide the picture on a profile is: the largest an avatar is shown,
/// which is what avatars are kept for.
const PROFILE_AVATAR_SIZE: f32 = LARGEST_AVATAR;

/// How wide the ring around the picture on a profile is, where it
/// stands over the picture across the top; how far in from the side of
/// that it stands; and how tall the room under that picture is, in
/// which what can be done about them stands, at its foot: the picture
/// reaches down to the foot of that room, and the rest of it is over
/// the picture across the top.
const PROFILE_AVATAR_RING: f32 = 3.0;
const PROFILE_AVATAR_INSET: f32 = 12.0;
const PROFILE_UNDER_BANNER: f32 = 40.0;

/// How much the corners of the picture across the top of a profile are
/// rounded, and how tall it is at most: it comes cut to a strip, and is
/// shown as wide as the profile, which is no wider than the popup.
const PROFILE_BANNER_RADIUS: f32 = 6.0;
const PROFILE_BANNER_MAX_HEIGHT: f32 = POPUP_MAX_WIDTH / STRIP_ASPECT as f32;

/// How much of the profile shows round a picture enlarged over it, at
/// the least, how round the picture's corners are, and how dark the
/// profile is under it: dark enough that the picture is what is looked
/// at, in a light theme as in a dark one.
const ENLARGED_MARGIN: f32 = 16.0;
const ENLARGED_RADIUS: f32 = 6.0;
const ENLARGED_DIMMED: f32 = 0.72;

/// How large the room kept for an enlarged picture is across and down
/// while it is on its way: nothing says how large it will be.
const ENLARGED_WAITING: f32 = 240.0;

/// How wide a picture `size` large shows in `room`: as wide as it is, and
/// no wider or taller than the room, in its own proportions. Never
/// larger than it came.
fn enlarged_width(size: Size, room: Size) -> f32 {
    let (width, height) = (size.width.max(1.0), size.height.max(1.0));
    width.min(room.width).min(room.height * width / height).max(0.0)
}

/// How wide the code of somebody's key is shown over their profile, the
/// white around it included: what fits a popup at its narrowest with
/// the key and the button under it.
const KEY_CODE_SIZE: f32 = 240.0;

/// `shown`, for over a profile: in the middle of the profile, which is
/// dimmed. A click anywhere that `shown` does not take puts it away.
///
/// It has the pointer to itself: nothing under it is pressed, scrolled
/// or pointed at while it is there.
fn laid_over<'a>(shown: Element<'a, Message>) -> Element<'a, Message> {
    let dimmed =
        container(shown).center(Length::Fill).padding(ENLARGED_MARGIN).class(cosmic::theme::Container::custom(|theme| {
            container::Style {
                background: Some(Background::Color(Color { a: ENLARGED_DIMMED, ..Color::BLACK })),
                text_color: Some(Color::WHITE),
                border: Border { radius: theme.cosmic().corner_radii.radius_m.into(), ..Border::default() },
                ..container::Style::default()
            }
        }));
    widget::mouse_area(dimmed).on_press(Message::CloseEnlarged).interaction(mouse::Interaction::Idle).into()
}

/// The key of `person` as a code, for over their profile: the QR code
/// `code` is, of a link to them, or word that there is none; under it
/// the key itself, whole; and a button that copies it, which says so
/// once it was `copied`.
fn key_code<'a>(person: PublicKey, code: Option<&'a cosmic::widget::image::Handle>, copied: bool) -> Element<'a, Message> {
    let Ok(npub) = person.to_bech32();
    let small = |said: String| text(said).size(PROFILE_SMALL_SIZE).wrapping(Wrapping::WordOrGlyph).align_x(Alignment::Center);
    let code: Element<'a, Message> = match code {
        Some(code) => qr_picture(code, KEY_CODE_SIZE),
        None => small(fl!("profile-no-code")).into(),
    };
    let copy = button::standard(if copied { fl!("profile-npub-copied") } else { fl!("profile-copy-npub") })
        .on_press(Message::CopyNpub(person));
    let shown = widget::Column::new()
        .push(code)
        .push(small(fl!("profile-code-scan")))
        .push(small(npub))
        .push(copy)
        .spacing(8)
        .align_x(Alignment::Center)
        .max_width(KEY_CODE_SIZE);
    laid_over(shown.into())
}

/// The picture at `url` enlarged, for over a profile (see [`laid_over`]):
/// the picture as it came. A click anywhere puts it away; one with the
/// right button on the picture copies it, as it does a picture in a
/// note, and it says so if it was `copied`.
fn enlarged<'a>(images: &'a ImageStore, url: &'a str, copied: bool) -> Element<'a, Message> {
    let shown: Element<'a, Message> = match images.get(url, ImageShape::Original) {
        ImageState::Ready(loaded) => widget::responsive(move |room| {
            let size = Size::new(loaded.width as f32, loaded.height as f32);
            let picture: Element<'a, Message> =
                Picture::new(loaded).radius(ENLARGED_RADIUS).on_right_press(Message::CopyPicture(url.to_string())).into();
            let picture = if copied { said_copied(picture, PROFILE_SMALL_SIZE) } else { picture };
            container(container(picture).max_width(enlarged_width(size, room))).center(Length::Fill).into()
        })
        .into(),
        ImageState::Loading => container(waiting(MediaPlaceholder::new(None, ENLARGED_WAITING).radius(ENLARGED_RADIUS)))
            .max_width(ENLARGED_WAITING)
            .into(),
        ImageState::Failed => text(fl!("profile-picture-failed")).size(PROFILE_TEXT_SIZE).into(),
    };
    laid_over(shown)
}

/// Text sizes of a profile: the name, what the person says of themselves,
/// and the small print.
const PROFILE_NAME_SIZE: u16 = 18;
const PROFILE_TEXT_SIZE: u16 = 13;
const PROFILE_SMALL_SIZE: u16 = 11;

/// How much dimmer than the text what a number on a profile counts is.
const PROFILE_DIM: f32 = 0.7;

/// The room between two of the apps somebody recommends, across and
/// down.
const PROFILE_APP_GAP: f32 = 6.0;

/// The picture across the top of a profile: once it is here, a strip as
/// wide as the profile; until then, the room it will take; nothing, if it
/// can't be had.
fn banner<'a>(images: &'a ImageStore, url: &str) -> Option<Element<'a, Message>> {
    match images.get(url, ImageShape::Strip) {
        ImageState::Ready(loaded) => Some(
            cosmic::widget::image(loaded.handle.clone())
                .width(Length::Fill)
                .height(Length::Shrink)
                .content_fit(ContentFit::Contain)
                .border_radius([PROFILE_BANNER_RADIUS; 4])
                .into(),
        ),
        // As tall as a strip as wide as this will be, whatever its size.
        ImageState::Loading => Some(waiting(
            MediaPlaceholder::new(Some((STRIP_ASPECT * 1_000, 1_000)), PROFILE_BANNER_MAX_HEIGHT).radius(PROFILE_BANNER_RADIUS),
        )),
        ImageState::Failed => None,
    }
}

/// A line of small print, wrapped.
fn small_print<'a>(message: String) -> Element<'a, Message> {
    text(message).size(PROFILE_SMALL_SIZE).wrapping(Wrapping::WordOrGlyph).width(Length::Fill).into()
}

/// How much of the start and of the end of something long shows where
/// it is to be had, in characters: an address is told by its ends.
const IDENTITY_ENDS_CHARS: usize = 16;

/// `said`, with its middle left out if it is longer than its two ends
/// (see [`IDENTITY_ENDS_CHARS`]).
fn ends_of(said: &str) -> String {
    let long = said.chars().count();
    if long <= 2 * IDENTITY_ENDS_CHARS + 1 {
        return said.to_string();
    }
    let start = said.chars().take(IDENTITY_ENDS_CHARS);
    let end = said.chars().skip(long - IDENTITY_ENDS_CHARS);
    start.chain(std::iter::once('\u{2026}')).chain(end).collect()
}

/// What stands under the name on the profile `profile`: the short name
/// they go by beside the one that shows, as `@name`; or else their
/// website, as links show. `None` of one that says neither.
fn profile_subtitle(profile: &Profile) -> Option<String> {
    let handle = profile.handle.as_deref().map(|handle| format!("@{handle}"));
    handle.or_else(|| profile.website.as_ref().map(|website| website.label.clone()))
}

/// Where somebody is to be had, each after a sign of what it is, on a
/// line that goes on to the next where the popup is narrow: the name at
/// a domain that the domain says is theirs (`verified`), which says so
/// when it is pointed at; their `website`, which a press opens; and
/// their `lightning` address. `None` of one who gives none of them.
fn profile_identity<'a>(
    verified: Option<&'a str>,
    website: Option<&'a Website>,
    lightning: Option<&'a str>,
) -> Option<Element<'a, Message>> {
    let accent: Color = cosmic::theme::active().cosmic().accent_text_color().into();
    let said = |sign: widget::icon::Handle, said: String, color: Option<Color>| {
        let said = text(said).size(PROFILE_SMALL_SIZE).wrapping(Wrapping::None);
        let said = match color {
            Some(color) => said.class(cosmic::theme::Text::Color(color)),
            None => said,
        };
        widget::Row::new()
            .push(widget::icon::icon(sign).size(PROFILE_SMALL_SIZE + 2))
            .push(said)
            .spacing(4)
            .align_y(Alignment::Center)
    };
    let verified = verified.map(|name| -> Element<'a, Message> {
        let name = said(at_icon(), ends_of(&nip05::shown(name)), Some(accent));
        widget::tooltip(name, text(fl!("profile-verified")), widget::tooltip::Position::Bottom).into()
    });
    let website = website.map(|website| -> Element<'a, Message> {
        widget::mouse_area(said(link_icon(), ends_of(&website.label), Some(accent)))
            .on_press(Message::OpenUrl(website.url.clone()))
            .interaction(mouse::Interaction::Pointer)
            .into()
    });
    let lightning = lightning.map(|address| -> Element<'a, Message> { said(zap_icon(), ends_of(address), None).into() });
    let given: Vec<Element<'a, Message>> = [verified, website, lightning].into_iter().flatten().collect();
    (!given.is_empty()).then(|| widget::Row::with_children(given).spacing(16).wrap().vertical_spacing(4).into())
}

/// How many the person of `state` follows (`following`, if that is
/// known) and how many relays they list, on a line that is there from
/// the first, with what is not known yet left open: nothing moves when
/// it is. A press on how many they follow lists them on a page; one on
/// how many relays shows which under the line, each with what it is
/// for, and a press on one of those shows what that relay has.
fn profile_counts<'a>(state: &'a ProfileState, following: Option<usize>) -> Element<'a, Message> {
    let person = state.public_key;
    let dim = cosmic::theme::Text::Color(Color { a: PROFILE_DIM, ..cosmic::theme::active().cosmic().on_bg_color().into() });
    let counted = move |count: Option<usize>, label: String, on_press: Message| -> Element<'a, Message> {
        let number = count.map_or_else(|| "\u{2026}".to_string(), |count| count.to_string());
        let said = widget::Row::new()
            .push(text(number).size(PROFILE_TEXT_SIZE).font(cosmic::font::bold()).wrapping(Wrapping::None))
            .push(text(label).size(PROFILE_TEXT_SIZE).class(dim).wrapping(Wrapping::None))
            .spacing(4);
        // Nothing to show of none, or of what is not known yet.
        match count {
            Some(count) if count > 0 => {
                widget::mouse_area(said).on_press(on_press).interaction(mouse::Interaction::Pointer).into()
            }
            _ => said.into(),
        }
    };
    let relays = state.count_of(state.lists.relays.as_ref());
    let counts = widget::Row::new()
        .push(counted(following, fl!("profile-following"), Message::OpenFollowing(person)))
        .push(counted(relays, fl!("profile-relays", count = relays.unwrap_or(0)), Message::ToggleProfileRelays(person)))
        .spacing(16);
    let mut said = widget::Column::new().push(counts).spacing(4);
    if let Some(listed) = state.lists.relays.as_ref().filter(|_| state.relays_shown) {
        let accent: Color = cosmic::theme::active().cosmic().accent_text_color().into();
        for ListedRelay { relay, write, read } in listed {
            let name = text(relay_name(relay)).size(PROFILE_TEXT_SIZE).class(cosmic::theme::Text::Color(accent));
            let name = widget::mouse_area(name.wrapping(Wrapping::None))
                .on_press(Message::OpenRelay(relay.clone()))
                .interaction(mouse::Interaction::Pointer);
            let is_for = match (write, read) {
                (true, false) => fl!("profile-relay-write"),
                (false, true) => fl!("profile-relay-read"),
                _ => fl!("profile-relay-both"),
            };
            let is_for = text(is_for).size(PROFILE_SMALL_SIZE).class(dim).wrapping(Wrapping::None);
            said = said.push(widget::Row::new().push(name).push(is_for).spacing(8).align_y(Alignment::Center));
        }
    }
    said.into()
}

/// The top of a profile: `picture`, theirs, and `actions`, what can be
/// done about them.
///
/// With `banner`, the picture across the top, their own stands over the
/// foot of it, a little way in from its side, with a ring of what the
/// page stands on around it; and what can be done about them is under
/// the banner, at the other side. Their picture is laid over the two
/// and takes no room of its own: the top is as tall as the banner and
/// the room under it. Without, the two are on a line.
fn profile_top<'a>(
    banner: Option<Element<'a, Message>>,
    picture: Element<'a, Message>,
    actions: Element<'a, Message>,
) -> Element<'a, Message> {
    let Some(banner) = banner else {
        return widget::Row::new()
            .push(picture)
            .push(widget::space::horizontal())
            .push(actions)
            .spacing(12)
            .align_y(Alignment::End)
            .into();
    };
    let ringed_size = PROFILE_AVATAR_SIZE + 2.0 * PROFILE_AVATAR_RING;
    let ring = cosmic::theme::Container::custom(move |theme| container::Style {
        background: Some(Background::Color(theme.cosmic().bg_color().into())),
        border: Border { radius: (ringed_size / 2.0).into(), ..Border::default() },
        ..container::Style::default()
    });
    let ringed = container(picture).padding(PROFILE_AVATAR_RING).class(ring);
    let under = container(actions)
        .width(Length::Fill)
        .height(Length::Fixed(PROFILE_UNDER_BANNER))
        .align_x(Alignment::End)
        .align_y(Alignment::End);
    let across = widget::Column::new().push(banner).push(under);
    // At the foot of the two, whatever their height.
    let over = container(ringed).width(Length::Fill).height(Length::Fill).align_y(Alignment::End).padding([
        0.0,
        0.0,
        0.0,
        PROFILE_AVATAR_INSET - PROFILE_AVATAR_RING,
    ]);
    Stack::new().push(across).push(over).into()
}

/// What can be done about `person`, in a line: showing their key as a
/// code to scan; zapping them, if they are one to zap (`zapped`); and
/// `follow`, the button that follows them or no longer does, if there
/// is one.
fn profile_actions<'a>(person: PublicKey, zapped: bool, follow: Option<Element<'a, Message>>) -> Element<'a, Message> {
    let code = button::icon(code_icon()).tooltip(fl!("profile-show-code")).on_press(Message::ShowProfileCode(person));
    let zap = zapped.then(|| button::standard(fl!("profile-zap")).leading_icon(zap_icon()).on_press(Message::ZapPerson(person)));
    widget::Row::new().push(code).push_maybe(zap).push_maybe(follow).spacing(8).align_y(Alignment::Center).into()
}

impl AppModel {
    /// The line above a profile: the way back, and what this is.
    fn view_profile_header(&self) -> Element<'_, Message> {
        let back = button::icon(widget::icon::from_name("go-previous-symbolic"))
            .tooltip(fl!("profile-back"))
            .on_press(Message::ClosePage);
        widget::Row::new()
            .push(back)
            .push(text(fl!("profile-title")).size(16).font(cosmic::font::bold()))
            .spacing(8)
            .align_y(Alignment::Center)
            .padding([4, 12])
            .into()
    }

    /// The name at a domain the person of `state` gives as theirs, if the
    /// domain said it is: a name nobody vouched for is not shown.
    fn verified_name(&self, state: &ProfileState) -> Option<&str> {
        let check = self.nip05.get(&state.public_key).filter(|check| check.state == Nip05State::Verified)?;
        Some(check.name.as_str())
    }

    /// What can be done about the person of `state` (see
    /// [`profile_actions`]): they are one to zap if they say where, on
    /// a profile that is not the account's own; and following them is
    /// as [`Self::view_follow_button`] has it.
    fn view_profile_actions(&self, state: &ProfileState) -> Element<'_, Message> {
        let person = state.public_key;
        let own = self.account.as_ref().is_some_and(|account| account.public_key == person);
        let zapped = self.profiles.get(&person).is_some_and(|profile| profile.lightning.is_some()) && !own;
        profile_actions(person, zapped, self.view_follow_button(state))
    }

    /// Following the person of `state`, or no longer: for an account that
    /// can publish, on a profile that is not its own, once who it follows
    /// is known. One change at a time.
    fn view_follow_button(&self, state: &ProfileState) -> Option<Element<'_, Message>> {
        self.account.as_ref().filter(|account| account.can_sign && account.public_key != state.public_key)?;
        let following = self.follows.as_ref()?.contains(&state.public_key);
        // Pressed again after being told there is no list to add to, it
        // writes the first.
        let first_list = state.follow_problem == Some(FollowProblem::NoList);
        let follow = Message::Follow { person: state.public_key, follow: !following, first_list };
        let button = match (following, first_list) {
            (true, _) => button::standard(fl!("profile-unfollow")),
            (false, true) => button::suggested(fl!("profile-follow-anyway")),
            (false, false) => button::suggested(fl!("profile-follow")),
        };
        Some(button.on_press_maybe(self.follow_pending.is_none().then_some(follow)).into())
    }

    /// Who the profile `state` is of: the picture across its top, with
    /// their picture over the foot of it, and what can be done about
    /// them (see [`profile_top`]); their name, and what
    /// stands under it; where they are to be had; and, as far as they
    /// said, something about themselves.
    fn view_profile_person<'a>(&'a self, state: &'a ProfileState) -> Element<'a, Message> {
        let profile = self.profiles.get(&state.public_key);
        let name = display_name(&self.profiles, &state.public_key);
        let picture = profile.and_then(|profile| profile.picture.as_deref());
        let has_picture = picture.is_some();
        let picture = avatar(&self.images, picture, &state.public_key, &name, PROFILE_AVATAR_SIZE);
        // A click on their picture shows it enlarged, if they have one.
        let picture: Element<'a, Message> = if has_picture {
            widget::mouse_area(picture)
                .on_press(Message::EnlargePicture(state.public_key))
                .interaction(mouse::Interaction::Pointer)
                .into()
        } else {
            picture
        };

        // Their picture, over the foot of the one across the top, and
        // what can be done about them.
        let banner = profile.and_then(|profile| profile.banner.as_deref()).and_then(|url| banner(&self.images, url));
        let top = profile_top(banner, picture, self.view_profile_actions(state));
        // The name is cut rather than wrapped when it doesn't fit, and
        // so is what stands under it.
        let dim = cosmic::theme::Text::Color(Color { a: PROFILE_DIM, ..cosmic::theme::active().cosmic().on_bg_color().into() });
        let subtitle = profile
            .and_then(profile_subtitle)
            .map(|said| container(text(said).size(PROFILE_TEXT_SIZE).class(dim).wrapping(Wrapping::None)).clip(true));
        let who = widget::Column::new()
            .push(
                container(emoji_text::name(
                    &self.profiles,
                    &self.images,
                    &state.public_key,
                    PROFILE_NAME_SIZE,
                    cosmic::font::bold(),
                ))
                .clip(true),
            )
            .push_maybe(subtitle)
            .spacing(2)
            .width(Length::Fill);
        let identity = profile_identity(
            self.verified_name(state),
            profile.and_then(|profile| profile.website.as_ref()),
            profile.and_then(|profile| profile.lightning.as_deref()),
        );

        let mut person =
            widget::Column::new().push(top).push(who).push_maybe(identity).spacing(8).padding([12, 0]).width(Length::Fill);
        match &state.follow_problem {
            Some(FollowProblem::NoList) => person = person.push(small_print(fl!("profile-follow-no-list", name = name.as_ref()))),
            Some(FollowProblem::Failed(error)) => {
                person = person.push(
                    text(error.as_str())
                        .size(PROFILE_SMALL_SIZE + 1)
                        .class(cosmic::theme::Text::Accent)
                        .wrapping(Wrapping::WordOrGlyph),
                );
            }
            None => {}
        }

        if let Some(about) = &state.about {
            // Read as what a note says is, and drawn with what the list
            // of their notes is drawn with: whoever it names is named,
            // and a note, an article, a website or an app it names is
            // its card.
            let context = self.row_context(&state.notes.expanded, None);
            person = person.push(note_said(about, &context));
        }
        // How many they follow: the account's own follows on its own
        // profile, which are the ones it has now.
        let following = state.count_of(self.followed_by(state.public_key));
        person.push(profile_counts(state, following)).push_maybe(self.view_profile_apps(state)).into()
    }

    /// The apps the person of `state` recommends (NIP-89), if they
    /// recommend any that were found: each as a small rounded label with
    /// its picture and its name, on as many lines as they take; and
    /// under them the card of the one that was pressed, if one was.
    fn view_profile_apps<'a>(&'a self, state: &'a ProfileState) -> Option<Element<'a, Message>> {
        if state.apps.is_empty() {
            return None;
        }
        let person = state.public_key;
        let shown = state.app_shown.filter(|shown| shown.which < state.apps.len());
        let chips = state.apps.iter().enumerate().fold(widget::Row::new().spacing(PROFILE_APP_GAP), |chips, (which, app)| {
            let chosen = shown.is_some_and(|shown| shown.which == which);
            chips.push(app_chip(app, &self.images, PROFILE_TEXT_SIZE, chosen, Message::ShowRecommendedApp(person, which)))
        });
        let heading = text(fl!("profile-recommends")).size(PROFILE_SMALL_SIZE).wrapping(Wrapping::None);
        let mut apps = widget::Column::new().push(heading).push(chips.wrap().vertical_spacing(PROFILE_APP_GAP)).spacing(6);
        if let Some((shown, app)) = shown.and_then(|shown| Some((shown, state.apps.get(shown.which)?))) {
            // Drawn as a card in a note of theirs is, with what the list
            // of their notes is drawn with.
            let context = self.row_context(&state.notes.expanded, None);
            let showing = Showing { in_full: shown.in_full, toggle: Message::ToggleRecommendedAppCard(person) };
            apps = apps.push(app_card(AppShown::found(app), showing, &context));
        }
        Some(apps.into())
    }

    /// Render the profile view, of the profile `state`.
    pub fn view_profile<'a>(&'a self, state: &'a ProfileState) -> Element<'a, Message> {
        let nothing = match self.config.feed_mode {
            _ if state.notes.refreshing => fl!("profile-loading"),
            FeedMode::Articles => fl!("profile-no-articles"),
            FeedMode::Notes | FeedMode::Replies => fl!("profile-no-notes"),
        };
        // Which of their notes show is chosen above them, as above the
        // feed: it is one choice, for every list.
        let modes = container(self.view_feed_modes()).width(Length::Fill).align_x(Alignment::Center).padding([8, 0]);
        let content = widget::Column::new()
            .push(self.view_profile_person(state))
            .push(widget::divider::horizontal::default())
            .push(modes)
            .push(widget::divider::horizontal::default())
            // Where the notes start, for stepping through them (see
            // `handle_step_note`).
            .push(PlaceInScroller::new(&state.notes.position, &state.notes_top))
            .push(self.view_notes(&state.notes, nothing));

        let page: Element<'a, Message> = widget::Column::new()
            .push(self.view_profile_header())
            .push(widget::divider::horizontal::default())
            .push(
                self.with_new_notes(list_scroller_holding(&state.notes.position, Some(&state.notes.held), content), &state.notes),
            )
            .into();

        // Their picture enlarged, or their key as a code, if either was
        // asked for: over the page, which is as it was under it.
        let over = match self.enlarged.as_ref().filter(|(person, _)| *person == state.public_key) {
            Some((person, Enlarged::Picture)) => {
                self.profiles.get(person).and_then(|profile| profile.picture.as_deref()).map(|url| {
                    let copied = self.picture_copied.as_deref() == Some(url);
                    enlarged(&self.images, url, copied)
                })
            }
            Some((person, Enlarged::Code(code))) => Some(key_code(*person, code.as_ref(), state.npub_copied)),
            None => None,
        };
        match over {
            Some(over) => Stack::new().push(page).push(over).into(),
            None => page,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ENLARGED_MARGIN, enlarged, enlarged_width};
    use crate::images::{ImageRequest, ImageShape, ImageStore, LoadedImage};
    use crate::messages::Message;
    use cosmic::Element;
    use cosmic::iced::core::renderer::{Headless, Style};
    use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
    use cosmic::iced::widget::Stack;
    use cosmic::iced::{Color, Length, Size, mouse};
    use cosmic::widget::image::Handle;

    const URL: &str = "https://example.com/them.jpg";

    /// A store that has the picture at [`URL`] as it came: `width` by
    /// `height`, and red all over.
    fn images_with((width, height): (u32, u32)) -> ImageStore {
        let mut images = ImageStore::new(64_000_000).0;
        let request = ImageRequest { url: URL.to_string(), shape: ImageShape::Original };
        images.begin(&request);
        let pixels = [255, 0, 0, 255].repeat(width as usize * height as usize);
        images.finish(request, Ok(LoadedImage::still(Handle::from_rgba(width, height, pixels), width, height)));
        images
    }

    /// How many points across and down the picture `size` large is drawn
    /// when it is enlarged over a page `room` large, which is white, and
    /// what is drawn in the page's corner, beside it.
    fn drawn(size: (u32, u32), room: Size<u32>) -> ((usize, usize), [u8; 4]) {
        let images = images_with(size);
        let mut renderer = crate::views::components::testing::renderer();
        let page: Element<'_, Message> = cosmic::widget::Space::new().width(Length::Fill).height(Length::Fill).into();
        let over: Element<'_, Message> = Stack::new().push(page).push(enlarged(&images, URL, false)).into();
        let bounds = Size::new(room.width as f32, room.height as f32);
        let mut interface = UserInterface::build(over, bounds, Cache::default(), &mut renderer);
        let theme = cosmic::Theme::dark();
        let style = Style { icon_color: Color::WHITE, text_color: Color::WHITE, scale_factor: 1.0 };
        interface.draw(&mut renderer, &theme, &style, mouse::Cursor::Unavailable);
        let pixels = renderer.screenshot(room, 1.0, Color::WHITE);
        let at = |x: u32, y: u32| -> [u8; 4] {
            let from = (y * room.width + x) as usize * 4;
            pixels[from..from + 4].try_into().unwrap()
        };
        let red = |pixel: [u8; 4]| pixel[0] > 200 && pixel[1] < 40 && pixel[2] < 40;
        let across = (0..room.width).filter(|x| red(at(*x, room.height / 2))).count();
        let down = (0..room.height).filter(|y| red(at(room.width / 2, *y))).count();
        ((across, down), at(room.width / 2, 4))
    }

    #[test]
    fn an_enlarged_picture_is_as_large_as_it_came_and_no_larger_than_there_is_room_for() {
        let room = Size::new(400.0, 500.0);
        // It fits: as it came.
        assert_eq!(enlarged_width(Size::new(300.0, 200.0), room), 300.0);
        // Too wide, too tall: as wide as leaves it in the room, either way.
        assert_eq!(enlarged_width(Size::new(1000.0, 1000.0), room), 400.0);
        assert_eq!(enlarged_width(Size::new(300.0, 1000.0), room), 150.0);
        // A small one is not blown up; and no size or room is no reason
        // to fail.
        assert_eq!(enlarged_width(Size::new(48.0, 48.0), room), 48.0);
        assert_eq!(enlarged_width(Size::new(0.0, 0.0), room), 1.0);
        assert_eq!(enlarged_width(Size::new(300.0, 200.0), Size::ZERO), 0.0);
    }

    #[test]
    fn it_is_drawn_whole_in_the_middle_of_a_dimmed_page() {
        let room = Size::new(400, 500);
        let margin = 2 * ENLARGED_MARGIN as usize;
        // One that fits is drawn as large as it came.
        let ((across, down), beside) = drawn((300, 200), room);
        assert!(across.abs_diff(300) <= 2 && down.abs_diff(200) <= 2, "{across} by {down}");
        // The page under it is dimmed: white is no longer white there.
        assert!(beside.iter().take(3).all(|channel| *channel < 110), "{beside:?}");
        // One larger than the room is drawn as large as the room has, less
        // the margin, in its own proportions.
        let ((across, down), _) = drawn((1000, 1000), room);
        assert!(across.abs_diff(400 - margin) <= 2 && down.abs_diff(400 - margin) <= 2, "{across} by {down}");
        let ((across, down), _) = drawn((300, 1200), room);
        assert!(down.abs_diff(500 - margin) <= 2 && across.abs_diff((500 - margin) / 4) <= 2, "{across} by {down}");
    }

    /// Who somebody is, and what can be done about them.
    mod who {
        use super::super::{
            IDENTITY_ENDS_CHARS, PROFILE_AVATAR_INSET, PROFILE_AVATAR_SIZE, PROFILE_UNDER_BANNER, ends_of, key_code,
            profile_actions, profile_identity, profile_subtitle, profile_top,
        };
        use crate::messages::Message;
        use crate::nostr::models::Profile;
        use crate::views::components::qr_code;
        use cosmic::Element;
        use cosmic::iced::core::{Event, Point, Size, clipboard, mouse};
        use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
        use nostr_sdk::prelude::Keys;

        /// What comes of pressing the left button at points all over
        /// `shown`, in room `width` by `height`.
        fn pressed(shown: Element<'_, Message>, (width, height): (u16, u16)) -> Vec<Message> {
            let mut renderer = crate::views::components::testing::renderer();
            let room = Size::new(f32::from(width), f32::from(height));
            let mut interface = UserInterface::build(shown, room, Cache::new(), &mut renderer);
            let mut messages = Vec::new();
            for y in (0..height).step_by(4) {
                for x in (0..width).step_by(4) {
                    let point = Point::new(f32::from(x), f32::from(y));
                    for event in [
                        mouse::Event::CursorMoved { position: point },
                        mouse::Event::ButtonPressed(mouse::Button::Left),
                        mouse::Event::ButtonReleased(mouse::Button::Left),
                    ] {
                        let _ = interface.update(
                            &[Event::Mouse(event)],
                            mouse::Cursor::Available(point),
                            &mut renderer,
                            &mut clipboard::Null,
                            &mut messages,
                        );
                    }
                }
            }
            messages
        }

        fn profile(content: &str) -> Profile {
            Profile::from_content(content)
        }

        /// The top of the profile of `person`, whose picture is a
        /// press away from being enlarged, 400 wide: with a picture
        /// across the top `banner` tall, or with none.
        fn top<'a>(person: nostr_sdk::prelude::PublicKey, banner: Option<f32>) -> Element<'a, Message> {
            use cosmic::iced::Length;
            use cosmic::widget;
            let room = |width: Length, height: f32| -> Element<'a, Message> {
                widget::Space::new().width(width).height(Length::Fixed(height)).into()
            };
            let picture = widget::mouse_area(room(Length::Fixed(PROFILE_AVATAR_SIZE), PROFILE_AVATAR_SIZE))
                .on_press(Message::EnlargePicture(person))
                .interaction(mouse::Interaction::Pointer);
            let banner = banner.map(|tall| room(Length::Fill, tall));
            profile_top(banner, picture.into(), profile_actions(person, true, None))
        }

        /// What a press of the left button at `point` on `shown` says.
        fn pressed_at(shown: Element<'_, Message>, point: Point) -> Vec<Message> {
            let mut renderer = crate::views::components::testing::renderer();
            let mut interface = UserInterface::build(shown, Size::new(400.0, 300.0), Cache::new(), &mut renderer);
            let mut messages = Vec::new();
            for event in [
                mouse::Event::CursorMoved { position: point },
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                let _ = interface.update(
                    &[Event::Mouse(event)],
                    mouse::Cursor::Available(point),
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
            }
            messages
        }

        #[test]
        fn their_picture_stands_over_the_foot_of_the_one_across_the_top_and_what_is_under_it_is_still_pressed() {
            use cosmic::iced::core::layout;
            use cosmic::iced::core::widget::Tree;
            let person = Keys::generate().public_key();
            let banner = 133.0;
            let height = |banner: Option<f32>| {
                let renderer = crate::views::components::testing::renderer();
                let mut shown = top(person, banner);
                let mut tree = Tree::new(shown.as_widget());
                let limits = layout::Limits::new(Size::ZERO, Size::new(400.0, f32::INFINITY));
                shown.as_widget_mut().layout(&mut tree, &renderer, &limits).size().height
            };
            // As tall as the picture across the top and the room under
            // it: their own takes none.
            assert_eq!(height(Some(banner)), banner + PROFILE_UNDER_BANNER);
            assert!(PROFILE_AVATAR_SIZE > PROFILE_UNDER_BANNER, "some of it is over the banner");

            let enlarges = |came: &[Message]| came.iter().any(|message| matches!(message, Message::EnlargePicture(_)));
            let middle = PROFILE_AVATAR_INSET + PROFILE_AVATAR_SIZE / 2.0;
            // Their picture is pressed where it is over the banner, and
            // where it is under it; not above it, nor beside it.
            assert!(enlarges(&pressed_at(top(person, Some(banner)), Point::new(middle, banner - 10.0))));
            assert!(enlarges(&pressed_at(top(person, Some(banner)), Point::new(middle, banner + 20.0))));
            assert!(pressed_at(top(person, Some(banner)), Point::new(middle, 20.0)).is_empty());
            assert!(pressed_at(top(person, Some(banner)), Point::new(200.0, banner + 20.0)).is_empty());
            // What can be done about them is under the banner, at the
            // other side, and is pressed though the picture's layer is
            // over all of it.
            let came = pressed(top(person, Some(banner)), (400, 180));
            assert!(came.iter().any(|message| matches!(message, Message::ShowProfileCode(_))), "{came:?}");
            assert!(came.iter().any(|message| matches!(message, Message::ZapPerson(_))), "{came:?}");
            let over_the_banner = pressed(top(person, Some(banner)), (400, banner as u16));
            assert!(over_the_banner.iter().all(|message| matches!(message, Message::EnlargePicture(_))), "{over_the_banner:?}");

            // With no picture across the top the two are on a line, as
            // tall as their picture.
            assert_eq!(height(None), PROFILE_AVATAR_SIZE);
            let came = pressed(top(person, None), (400, 80));
            assert!(enlarges(&came) && came.iter().any(|message| matches!(message, Message::ZapPerson(_))), "{came:?}");
        }

        #[test]
        fn under_a_name_is_the_short_name_beside_it_or_else_the_website() {
            let both = profile(r#"{"name":"fiatjaf","display_name":"Fiat Jaf","website":"https://fiatjaf.com/"}"#);
            assert_eq!(profile_subtitle(&both).as_deref(), Some("@fiatjaf"));
            // One whose short name is the one that shows: their website,
            // as links show.
            let site = profile(r#"{"name":"Reed","display_name":"Reed","website":"https://bitcoinreed.com/"}"#);
            assert_eq!(profile_subtitle(&site).as_deref(), Some("bitcoinreed.com"));
            // And nothing, of one that says neither.
            assert_eq!(profile_subtitle(&profile(r#"{"name":"Reed","about":"hello"}"#)), None);
        }

        #[test]
        fn something_long_shows_by_its_two_ends() {
            assert_eq!(ends_of("reed@getalby.com"), "reed@getalby.com");
            let just = "x".repeat(2 * IDENTITY_ENDS_CHARS + 1);
            assert_eq!(ends_of(&just), just);
            let long = format!("{}middle{}", "a".repeat(IDENTITY_ENDS_CHARS), "z".repeat(IDENTITY_ENDS_CHARS));
            let shown = ends_of(&long);
            assert_eq!(shown, format!("{}\u{2026}{}", "a".repeat(IDENTITY_ENDS_CHARS), "z".repeat(IDENTITY_ENDS_CHARS)));
            // By characters, not bytes.
            assert_eq!(ends_of(&"\u{e9}".repeat(40)).chars().count(), 2 * IDENTITY_ENDS_CHARS + 1);
        }

        #[test]
        fn where_somebody_is_to_be_had_is_a_line_that_opens_their_website_and_is_not_there_for_nothing() {
            let said = profile(r#"{"name":"Reed","website":"https://bitcoinreed.com/","lud16":"reed@getalby.com"}"#);
            let line = |verified: Option<&'static str>| {
                profile_identity(verified, said.website.as_ref(), said.lightning.as_deref()).expect("a line")
            };
            // A press on the website opens it, and nothing else on the
            // line does anything: with a name the domain vouched for,
            // and without.
            for verified in [None, Some("reed@nostrplebs.com")] {
                let came = pressed(line(verified), (400, 60));
                assert!(!came.is_empty(), "{verified:?}");
                assert!(
                    came.iter().all(|message| matches!(message, Message::OpenUrl(url) if url == "https://bitcoinreed.com/")),
                    "{came:?}"
                );
            }
            // Where the popup is narrow the line goes on to the next,
            // and is all there.
            let came = pressed(line(Some("reed@nostrplebs.com")), (160, 120));
            assert!(came.iter().any(|message| matches!(message, Message::OpenUrl(_))), "{came:?}");
            // Each alone is a line; none is none.
            assert!(profile_identity(Some("reed@nostrplebs.com"), None, None).is_some());
            assert!(profile_identity(None, None, Some("reed@getalby.com")).is_some());
            assert!(profile_identity(None, None, None).is_none());
        }

        #[test]
        fn what_can_be_done_about_somebody_shows_their_key_and_zaps_them_if_they_are_one_to_zap() {
            let person = Keys::generate().public_key();
            let is_code = |message: &Message| matches!(message, Message::ShowProfileCode(of) if *of == person);
            let is_zap = |message: &Message| matches!(message, Message::ZapPerson(of) if *of == person);
            let came = pressed(profile_actions(person, true, None), (400, 60));
            assert!(came.iter().any(is_code) && came.iter().any(is_zap), "{came:?}");
            // One who says nowhere to be zapped at has the code alone.
            let came = pressed(profile_actions(person, false, None), (400, 60));
            assert!(came.iter().any(is_code) && !came.iter().any(is_zap), "{came:?}");
        }

        #[test]
        fn the_code_of_a_key_copies_the_key_at_its_button_and_is_put_away_by_a_press_anywhere_else() {
            let person = Keys::generate().public_key();
            let code = qr_code("nostr:npub1example");
            assert!(code.is_some());
            for (code, copied) in [(code.as_ref(), false), (code.as_ref(), true), (None, false)] {
                let came = pressed(key_code(person, code, copied), (400, 500));
                let copies = came.iter().filter(|message| matches!(message, Message::CopyNpub(of) if *of == person)).count();
                let closes = came.iter().filter(|message| matches!(message, Message::CloseEnlarged)).count();
                assert!(copies > 0 && closes > 0, "{copies} copies, {closes} closes");
                assert_eq!(copies + closes, came.len(), "{came:?}");
                // The button takes its press for itself: what copies
                // the key does not put the code away under it.
                assert!(closes < (400 / 4) * (500 / 4), "{closes}");
            }
        }
    }

    /// What is said of how many somebody follows and lists.
    mod counts {
        use super::super::profile_counts;
        use crate::messages::Message;
        use crate::nostr::client::PersonLists;
        use crate::nostr::outbox::ListedRelay;
        use crate::state::{FeedState, ProfileState};
        use cosmic::iced::core::widget::Tree;
        use cosmic::iced::core::{Event, Point, Size, clipboard, layout, mouse};
        use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
        use nostr_sdk::prelude::{Keys, RelayUrl};

        /// How tall the line of counts of `state` lays out, 400 wide.
        fn height(state: &ProfileState, following: Option<usize>) -> f32 {
            let renderer = crate::views::components::testing::renderer();
            let mut line = profile_counts(state, following);
            let mut tree = Tree::new(line.as_widget());
            let limits = layout::Limits::new(Size::ZERO, Size::new(400.0, f32::INFINITY));
            line.as_widget_mut().layout(&mut tree, &renderer, &limits).size().height
        }

        /// What comes of pressing the left button at points all over the
        /// line of counts of `state`.
        fn pressed(state: &ProfileState, following: Option<usize>) -> Vec<Message> {
            let mut renderer = crate::views::components::testing::renderer();
            let mut interface =
                UserInterface::build(profile_counts(state, following), Size::new(400.0, 120.0), Cache::new(), &mut renderer);
            let mut messages = Vec::new();
            for y in (0..120).step_by(4) {
                for x in (0..400).step_by(4) {
                    let point = Point::new(x as f32, y as f32);
                    for event in [
                        mouse::Event::CursorMoved { position: point },
                        mouse::Event::ButtonPressed(mouse::Button::Left),
                        mouse::Event::ButtonReleased(mouse::Button::Left),
                    ] {
                        let _ = interface.update(
                            &[Event::Mouse(event)],
                            mouse::Cursor::Available(point),
                            &mut renderer,
                            &mut clipboard::Null,
                            &mut messages,
                        );
                    }
                }
            }
            messages
        }

        #[test]
        fn how_many_somebody_follows_and_lists_is_a_line_as_tall_known_as_not_and_leads_to_them() {
            let person = Keys::generate().public_key();
            let relay = |name: &str| RelayUrl::parse(name).unwrap();
            let mut state = ProfileState::new(person, FeedState::new(1));
            // Nothing is known yet: the line is there, and leads nowhere.
            let unknown = height(&state, None);
            assert!(unknown > 0.0);
            assert!(pressed(&state, None).is_empty());

            // Known, it is as tall, and each count leads to what it counts.
            state.lists = PersonLists {
                following: Some(vec![Keys::generate().public_key()]),
                relays: Some(vec![
                    ListedRelay { relay: relay("wss://one.example.com"), write: true, read: true },
                    ListedRelay { relay: relay("wss://two.example.com"), write: false, read: true },
                ]),
            };
            state.lists_asked = true;
            assert_eq!(height(&state, Some(706)), unknown);
            let came = pressed(&state, Some(706));
            assert!(came.iter().any(|message| matches!(message, Message::OpenFollowing(of) if *of == person)), "{came:?}");
            assert!(came.iter().any(|message| matches!(message, Message::ToggleProfileRelays(of) if *of == person)), "{came:?}");
            assert!(!came.iter().any(|message| matches!(message, Message::OpenRelay(_))), "the relays are not on show");
            // Somebody who follows nobody: there is nobody to list.
            assert!(!pressed(&state, Some(0)).iter().any(|message| matches!(message, Message::OpenFollowing(_))));

            // The relays on show stand under the line, and each leads to
            // what that relay has.
            state.relays_shown = true;
            assert!(height(&state, Some(706)) > unknown);
            let came = pressed(&state, Some(706));
            for name in ["wss://one.example.com", "wss://two.example.com"] {
                assert!(came.iter().any(|message| matches!(message, Message::OpenRelay(to) if *to == relay(name))), "{name}");
            }
        }
    }
}
