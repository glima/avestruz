// SPDX-License-Identifier: MIT

//! The profile view for Avestruz: who someone is and what they say of
//! themselves, following them, and under that their notes, newest first.
//!
//! All of it is in one scroller, so that reading on into the notes leaves
//! the rest behind, as wide as the popup is.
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

use crate::fl;
use crate::images::{ImageShape, ImageState, ImageStore, LARGEST_AVATAR, STRIP_ASPECT};
use crate::messages::Message;
use crate::nostr::feed::FeedMode;
use crate::nostr::models::{display_name, short_npub};
use crate::nostr::nip05;
use crate::nostr::outbox::ListedRelay;
use crate::state::{AppModel, FollowProblem, Nip05State, ProfileState};
use crate::views::components::app_card::{AppShown, Showing, app_card, app_chip};
use crate::views::components::emoji_text::{self, Set};
use crate::views::components::note_row::relay_name;
use crate::views::components::{
    MediaPlaceholder, POPUP_MAX_WIDTH, Picture, PlaceInScroller, avatar, link_line, list_scroller_holding, said_copied, zap_icon,
};

/// How wide the picture on a profile is: the largest an avatar is shown,
/// which is what avatars are kept for.
const PROFILE_AVATAR_SIZE: f32 = LARGEST_AVATAR;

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

/// The picture at `url` enlarged, for over a profile: the picture as it
/// came, in the middle of the profile, which is dimmed. A click anywhere
/// puts it away; one with the right button on the picture copies it, as
/// it does a picture in a note, and it says so if it was `copied`.
///
/// It has the pointer to itself: nothing under it is pressed, scrolled
/// or pointed at while it is there.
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
        ImageState::Loading => {
            container(MediaPlaceholder::new(None, ENLARGED_WAITING).radius(ENLARGED_RADIUS)).max_width(ENLARGED_WAITING).into()
        }
        ImageState::Failed => text(fl!("profile-picture-failed")).size(PROFILE_TEXT_SIZE).into(),
    };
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
        ImageState::Loading => Some(
            MediaPlaceholder::new(Some((STRIP_ASPECT * 1_000, 1_000)), PROFILE_BANNER_MAX_HEIGHT)
                .radius(PROFILE_BANNER_RADIUS)
                .into(),
        ),
        ImageState::Failed => None,
    }
}

/// A line of small print, wrapped.
fn small_print<'a>(message: String) -> Element<'a, Message> {
    text(message).size(PROFILE_SMALL_SIZE).wrapping(Wrapping::WordOrGlyph).width(Length::Fill).into()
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

    /// The key of the profile `state`, short, with a button that copies it
    /// whole.
    fn view_profile_key(&self, state: &ProfileState) -> Element<'_, Message> {
        let copy = button::icon(widget::icon::from_name("edit-copy-symbolic").size(12))
            .tooltip(if state.npub_copied { fl!("profile-npub-copied") } else { fl!("profile-copy-npub") })
            .on_press(Message::CopyNpub(state.public_key))
            .padding(2);
        widget::Row::new()
            .push(text(short_npub(&state.public_key)).size(PROFILE_SMALL_SIZE).wrapping(Wrapping::None))
            .push(copy)
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
    }

    /// The name at a domain the person of `state` gives as theirs, if the
    /// domain said it is: a name nobody vouched for is not shown.
    fn view_profile_nip05(&self, state: &ProfileState) -> Option<Element<'_, Message>> {
        let check = self.nip05.get(&state.public_key).filter(|check| check.state == Nip05State::Verified)?;
        let verified = widget::Row::new()
            .push(widget::icon::from_name("emblem-ok-symbolic").size(PROFILE_SMALL_SIZE + 1))
            .push(
                text(nip05::shown(&check.name))
                    .size(PROFILE_SMALL_SIZE)
                    .class(cosmic::theme::Text::Accent)
                    .wrapping(Wrapping::None),
            )
            .spacing(4)
            .align_y(Alignment::Center);
        Some(widget::tooltip(verified, text(fl!("profile-verified")), widget::tooltip::Position::Bottom).into())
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

    /// Who the profile `state` is of: the picture across its top, their
    /// picture, their name and key, following them, and, as far as they
    /// said, something about themselves, their website and where they can
    /// be zapped.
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

        // The name is cut rather than wrapped when it doesn't fit.
        let mut who = widget::Column::new()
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
            .push(self.view_profile_key(state))
            .spacing(2)
            .width(Length::Fill);
        if let Some(verified) = self.view_profile_nip05(state) {
            who = who.push(verified);
        }
        let mut identity = widget::Row::new().push(picture).push(who).spacing(12).align_y(Alignment::Center);
        if let Some(follow) = self.view_follow_button(state) {
            identity = identity.push(follow);
        }

        let mut person = widget::Column::new().spacing(8).padding([12, 0]).width(Length::Fill);
        if let Some(banner) = profile.and_then(|profile| profile.banner.as_deref()).and_then(|url| banner(&self.images, url)) {
            person = person.push(banner);
        }
        person = person.push(identity);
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

        if let Some(about) = profile.and_then(|profile| profile.about.as_deref()) {
            // With the emoji of their own it is written with, if any.
            let set = Set {
                size: PROFILE_TEXT_SIZE,
                font: cosmic::font::default(),
                color: None,
                wrapping: Wrapping::WordOrGlyph,
                width: Length::Fill,
            };
            let own = profile.map_or(&[][..], |profile| profile.emoji.as_slice());
            person = person.push(emoji_text::with_emoji(about, own, &self.images, set).unwrap_or_else(|| {
                text(about).size(PROFILE_TEXT_SIZE).wrapping(Wrapping::WordOrGlyph).width(Length::Fill).into()
            }));
        }
        if let Some(website) = profile.and_then(|profile| profile.website.as_ref()) {
            let accent = cosmic::theme::active().cosmic().accent_text_color().into();
            person = person.push(link_line(&website.url, &website.label, accent, PROFILE_TEXT_SIZE));
        }
        if let Some(lightning) = profile.and_then(|profile| profile.lightning.as_deref()) {
            let address = widget::Row::new()
                .push(widget::icon::icon(zap_icon()).size(PROFILE_SMALL_SIZE + 1))
                .push(text(lightning).size(PROFILE_SMALL_SIZE).wrapping(Wrapping::WordOrGlyph))
                .spacing(4)
                .align_y(Alignment::Center);
            person = person.push(address);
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

        // Their picture enlarged, if it was clicked: over the page, which
        // is as it was under it.
        let over = self
            .enlarged
            .filter(|person| *person == state.public_key)
            .and_then(|person| self.profiles.get(&person))
            .and_then(|profile| profile.picture.as_deref());
        match over {
            Some(url) => {
                let copied = self.picture_copied.as_deref() == Some(url);
                Stack::new().push(page).push(enlarged(&self.images, url, copied)).into()
            }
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
