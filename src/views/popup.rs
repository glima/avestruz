// SPDX-License-Identifier: MIT

//! The popup: the view on show, under an error banner when something went
//! wrong.
//!
//! This module renders the popup window: the view [`ViewState`] names, under
//! an error banner when something went wrong.

use cosmic::Element;
use cosmic::iced::core::Renderer as _;
use cosmic::iced::core::renderer::{self, Quad};
use cosmic::iced::core::widget::tree::Tree;
use cosmic::iced::core::{Layout, Rectangle, Size, Widget, layout, mouse};
use cosmic::iced::widget::Stack;
use cosmic::iced::widget::text::Wrapping;
use cosmic::iced::window::Id;
use cosmic::iced::{Alignment, Border, Color, Length, Limits};
use cosmic::widget::{self, button, container, text};
use nostr_sdk::prelude::EventId;

use crate::fl;
use crate::helpers::{truncate_chars, unix_now};
use crate::messages::Message;
use crate::state::{AppModel, BookmarkState, Expanded, Page, PopupKeyboard, ViewState};
use crate::views::components::{Bookmarking, POPUP_MAX_WIDTH, POPUP_MIN_WIDTH, Reacting, RowContext, RowSizes};

/// How thick the outline is that says the popup has the keyboard: as
/// thick as the popup's own, which it is drawn over.
const KEYBOARD_HINT_WIDTH: f32 = 1.0;

/// The outline round the popup that says it has the keyboard, in the
/// colour of the one the desktop draws round the window that has it (see
/// [`hint_color`]). The popup is no window, and gets none from the
/// desktop.
///
/// It follows the popup's own outline, corners and all. It is laid over
/// what the popup shows (see [`under_keyboard_hint`]), and without the
/// keyboard it is there all the same, drawing nothing: nothing in the
/// popup is laid out again when the keyboard comes and goes.
struct KeyboardHint {
    /// Whether the popup has the keyboard.
    has: bool,
    /// How round the popup's corners are.
    radius: [f32; 4],
}

impl KeyboardHint {
    fn new(has: bool) -> Self {
        Self { has, radius: cosmic::theme::active().cosmic().corner_radii.radius_m }
    }
}

impl Widget<Message, cosmic::Theme, cosmic::Renderer> for KeyboardHint {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    /// As large as what it is laid over: that is all the room it is given.
    fn layout(&mut self, _tree: &mut Tree, _renderer: &cosmic::Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut cosmic::Renderer,
        theme: &cosmic::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        if !self.has {
            return;
        }
        let cosmic = theme.cosmic();
        let color = hint_color(cosmic.window_hint.map(Color::from), cosmic.accent_color().into());
        let border = Border { color, width: KEYBOARD_HINT_WIDTH, radius: self.radius.into() };
        renderer.fill_quad(Quad { bounds: layout.bounds(), border, ..Quad::default() }, Color::TRANSPARENT);
    }
}

/// The colour of the outline that says the popup has the keyboard: the
/// one the desktop draws its own in, round the window that has it. That
/// is the colour chosen for the window hint (`chosen`), if one was, and
/// the theme's `accent` otherwise.
fn hint_color(chosen: Option<Color>, accent: Color) -> Color {
    chosen.unwrap_or(accent)
}

/// `content`, which is what the popup shows, with the outline that says
/// whether the popup has the keyboard over its edges (see
/// [`KeyboardHint`]). As large as `content` is and asking for room as it
/// does: the outline is over it, and nothing is where it was not.
fn under_keyboard_hint<'a>(content: Element<'a, Message>, has: bool) -> Element<'a, Message> {
    let size = content.as_widget().size();
    Stack::new().width(size.width).height(size.height).push(content).push(Element::new(KeyboardHint::new(has))).into()
}

/// How much of an error the banner shows. Errors from the network can run
/// long; the whole of it is in the log.
const BANNER_MAX_CHARS: usize = 160;

/// How far a banner is set in from the top and the sides of the popup,
/// and how round its corners are. Nothing is cut to the popup's round
/// outline: a banner that went to its edge would show its corners
/// outside the popup's.
const BANNER_INSET: f32 = 8.0;
const BANNER_RADIUS: f32 = 4.0;

/// `banners`, what the popup has to say over what it shows, set in from
/// its top and its sides.
fn set_in<'a>(banners: impl IntoIterator<Item = Element<'a, Message>>) -> Element<'a, Message> {
    container(widget::Column::with_children(banners).spacing(8)).padding([BANNER_INSET, BANNER_INSET, 0.0, BANNER_INSET]).into()
}

/// A red banner across the top of the content: what went wrong, and a
/// button to dismiss it.
fn error_banner(error: &str) -> Element<'_, Message> {
    let first_line = error.lines().next().unwrap_or_default();
    let row = widget::Row::new()
        .push(
            container(text(truncate_chars(first_line, BANNER_MAX_CHARS)).size(12).wrapping(Wrapping::WordOrGlyph))
                .width(Length::Fill),
        )
        .push(
            button::icon(widget::icon::from_name("window-close-symbolic"))
                .tooltip(fl!("error-dismiss"))
                .on_press(Message::ClearError)
                .padding(2),
        )
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    container(row)
        .padding(8)
        .width(Length::Fill)
        .class(cosmic::theme::Container::custom(|_theme| container::Style {
            background: Some(cosmic::iced::Background::Color(cosmic::iced::Color::from_rgb(0.8, 0.2, 0.2))),
            text_color: Some(cosmic::iced::Color::WHITE),
            border: cosmic::iced::Border { radius: BANNER_RADIUS.into(), ..Default::default() },
            ..Default::default()
        }))
        .into()
}

/// A line across the top of the content that says the release
/// `version` is out, which is newer than the one running: with a link to
/// what is new in it, and a button to dismiss it.
///
/// In the colours of the popup itself, within an outline in the accent
/// colour: it is news, and nothing went wrong.
fn update_banner(version: &str) -> Element<'_, Message> {
    let row = widget::Row::new()
        .push(text(fl!("update-available", version = version)).size(12))
        .push(button::link(fl!("update-whats-new")).font_size(12).padding(0).on_press(Message::OpenReleaseNotes))
        .push(widget::space::horizontal())
        .push(
            button::icon(widget::icon::from_name("window-close-symbolic"))
                .tooltip(fl!("error-dismiss"))
                .on_press(Message::DismissUpdate)
                .padding(2),
        )
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    container(row)
        .padding(8)
        .width(Length::Fill)
        .class(cosmic::theme::Container::custom(|theme| {
            let cosmic = theme.cosmic();
            container::Style {
                background: Some(cosmic::iced::Background::Color(cosmic.primary(false).component.base.into())),
                text_color: Some(cosmic.primary(false).component.on.into()),
                border: cosmic::iced::Border { radius: BANNER_RADIUS.into(), width: 1.0, color: cosmic.accent_color().into() },
                ..Default::default()
            }
        }))
        .into()
}

impl AppModel {
    /// What the rows of a list are built with, as things stand now: the
    /// list whose long notes in full are `expanded`, and in which the
    /// keyboard is at the row `marked`.
    pub(crate) fn row_context<'a>(&'a self, expanded: &'a Expanded, marked: Option<EventId>) -> RowContext<'a> {
        RowContext {
            profiles: &self.profiles,
            images: &self.images,
            previews: &self.previews,
            videos: &self.videos,
            engagement: &self.engagement,
            seen_on: &self.seen_on,
            now: unix_now(),
            // The theme's accent, as text. Read once here rather than for
            // every row.
            accent: cosmic::theme::active().cosmic().accent_text_color().into(),
            can_publish: self.can_publish(),
            repost_menu: self.repost_menu,
            share_menu: self.share_menu,
            who: self.who_menu.as_ref(),
            via: self.via_menu.as_ref(),
            seen: self.seen_menu,
            reacting: Reacting { menu: self.reaction_menu.as_ref(), suggested: &self.reaction_suggestions },
            expanded,
            marked,
            share_copied: self.share_copied,
            site_opening: self.site_opening.as_deref(),
            picture_copied: self.picture_copied.as_deref(),
            menu_open: self.menu_open,
            bookmarking: match &self.bookmarks {
                _ if !self.can_publish() => Bookmarking::Unavailable,
                BookmarkState::Unknown => Bookmarking::Unknown,
                BookmarkState::Known(bookmarks) => Bookmarking::Known { bookmarks, pending: self.bookmark_pending },
                BookmarkState::Unreadable(why) => Bookmarking::Unreadable(why),
            },
            sizes: RowSizes::new(self.config.note_text_size()),
        }
    }

    /// Dispatch to the appropriate view based on the current [`ViewState`].
    fn view_page_content(&self) -> Element<'_, Message> {
        match self.view_state {
            ViewState::Login => self.view_login(),
            ViewState::Feed => self.view_feed(),
            ViewState::Page => match self.pages.last() {
                Some(Page::Thread(state)) => self.view_thread(state),
                Some(Page::Profile(state)) => self.view_profile(state),
                Some(Page::Bookmarks(page)) => self.view_bookmarks(page),
                Some(Page::Search(page)) => self.view_search(page),
                Some(Page::Notifications(page)) => self.view_notifications(page),
                // Nothing is open over the feed.
                None => self.view_feed(),
            },
            ViewState::Compose => self.view_compose(),
            ViewState::Zap => self.view_zap(),
            ViewState::Settings => self.view_settings(),
            ViewState::Keys => self.view_keys(),
            ViewState::Relays => self.view_relays(),
            ViewState::Media => self.view_media(),
        }
    }

    /// Build the full content tree for the popup: the current view, under
    /// what there is to say, if anything: what went wrong, and that a
    /// newer release is out.
    pub fn view_content(&self) -> Element<'_, Message> {
        let page = self.view_page_content();
        let error = self.error_message.as_deref().map(error_banner);
        let update = self.available_update.as_ref().map(|update| update_banner(&update.version));
        if error.is_none() && update.is_none() {
            return page;
        }
        widget::Column::new().push(set_in(error.into_iter().chain(update))).push(page).spacing(8).into()
    }

    /// Render the main popup window, in the applet popup container, which
    /// sizes the popup to its content: within these limits, in place of the
    /// container's own, which are one width and no other. A list longer
    /// than the popup may be tall takes what room the limit leaves it, and
    /// scrolls.
    pub fn view_popup(&self, _id: Id) -> Element<'_, Message> {
        // A video plays while the rows built for this show it.
        self.videos.viewing();
        // Only a popup that is kept open is ever open without the
        // keyboard: only there is there something to say.
        let has_keyboard = self.config.keep_open && self.popup_keyboard == PopupKeyboard::Has;
        self.core
            .applet
            .popup_container(under_keyboard_hint(self.view_content(), has_keyboard))
            .limits(
                Limits::NONE
                    .min_width(POPUP_MIN_WIDTH)
                    .max_width(POPUP_MAX_WIDTH)
                    .min_height(1.0)
                    .max_height(self.popup_max_height()),
            )
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::{hint_color, under_keyboard_hint};
    use crate::messages::Message;
    use cosmic::Element;
    use cosmic::iced::advanced::layout;
    use cosmic::iced::advanced::widget::Tree;
    use cosmic::iced::{Color, Length, Size};
    use cosmic::widget::{self, container, text};

    /// How large `element` lays out in a popup's room.
    fn laid_out(mut element: Element<'_, Message>) -> Size {
        let renderer = crate::views::components::testing::renderer();
        let mut tree = Tree::new(element.as_widget());
        let limits = layout::Limits::new(Size::ZERO, Size::new(614.0, 900.0));
        element.as_widget_mut().layout(&mut tree, &renderer, &limits).size()
    }

    #[test]
    fn a_banner_is_inside_the_popups_round_corners() {
        use super::{BANNER_INSET, BANNER_RADIUS, error_banner, set_in, update_banner};

        /// Whether a box with corners of `radius`, set in `inset` from
        /// the top and the side of a popup whose own corners are of
        /// `outline`, is all inside the popup's outline: whether every
        /// point along its corner is.
        fn clears_the_corner(inset: f32, radius: f32, outline: f32) -> bool {
            (0..=90).all(|degrees| {
                let turn = (degrees as f32).to_radians();
                let (x, y) = (inset + radius * (1.0 - turn.cos()), inset + radius * (1.0 - turn.sin()));
                // Past where the popup's corner ends, its edge is straight.
                x >= outline || y >= outline || (outline - x).hypot(outline - y) <= outline + 0.001
            })
        }

        // Whatever the desktop's themes round a popup by (square, a
        // little, a lot: 2, 8 and 16), and somewhat more.
        for outline in [0.0, 2.0, 8.0, 10.0, 16.0, 24.0] {
            assert!(clears_the_corner(BANNER_INSET, BANNER_RADIUS, outline), "a popup rounded by {outline}");
        }
        // One that went to the popup's edge would not be: that is what
        // showed its corners outside the outline.
        assert!(!clears_the_corner(0.0, BANNER_RADIUS, 16.0));
        assert!(clears_the_corner(0.0, 16.0, 16.0), "unless it were as round as the popup");

        // The banners are set in by that much from the top and both
        // sides, and by nothing from what is under them.
        let alone = laid_out(error_banner("something went wrong"));
        let both = || set_in([error_banner("something went wrong"), update_banner("9.9.9")]);
        let mut element = both();
        let renderer = crate::views::components::testing::renderer();
        let mut tree = Tree::new(element.as_widget());
        let limits = layout::Limits::new(Size::ZERO, Size::new(614.0, 900.0));
        let node = element.as_widget_mut().layout(&mut tree, &renderer, &limits);
        let column = node.children()[0].bounds();
        assert_eq!((column.x, column.y), (BANNER_INSET, BANNER_INSET));
        assert_eq!(column.width, 614.0 - 2.0 * BANNER_INSET);
        assert_eq!(node.size().height, column.height + BANNER_INSET);
        assert!(column.height > 2.0 * alone.height - 2.0 * BANNER_INSET, "{column:?}, one alone: {alone:?}");
    }

    #[test]
    fn the_outline_is_in_the_colour_chosen_for_the_window_hint_or_the_accent() {
        let (accent, chosen) = (Color::from_rgb(0.2, 0.8, 0.4), Color::from_rgb(0.9, 0.1, 0.5));
        assert_eq!(hint_color(None, accent), accent);
        assert_eq!(hint_color(Some(chosen), accent), chosen);
    }

    #[test]
    fn the_outline_that_says_the_popup_has_the_keyboard_takes_no_room() {
        // A view as tall as what it shows, and one that takes the room
        // there is: a list.
        let short = || -> Element<'_, Message> { widget::Column::new().push(text("a view with little in it")).into() };
        let tall = || -> Element<'_, Message> { container(text("a list")).width(Length::Fill).height(Length::Fill).into() };
        for view in [short as fn() -> Element<'static, Message>, tall] {
            let alone = laid_out(view());
            assert_eq!(view().as_widget().size(), under_keyboard_hint(view(), true).as_widget().size());
            // With the keyboard and without, it is where it was.
            for has in [false, true] {
                assert_eq!(laid_out(under_keyboard_hint(view(), has)), alone, "with the keyboard: {has}");
            }
        }
        assert_eq!(laid_out(tall()), Size::new(614.0, 900.0));
        assert!(laid_out(short()).height < 40.0);
    }
}
