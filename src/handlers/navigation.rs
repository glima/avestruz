// SPDX-License-Identifier: MIT

//! The popup, which view it shows, the pages opened over the feed, and
//! showing a long note in full where it is.
//!
//! This module handles the popup's lifecycle, how tall it may be, and
//! which view it shows.
//!
//! The popup may be as tall as the screen it opens on has room: all of
//! it, but what the panel keeps for itself and a gap at either end. A
//! view with a long list in it is that tall, and one with little to show
//! is as tall as what it shows. How much room there is is asked when the
//! window starts and again each time the popup opens (see
//! [`crate::screen`]): the popup opens at once with the last answer, and
//! takes the new one when it comes, if it differs.
//!
//! The popup closes when something outside it is clicked, as a popup of
//! the panel's does; or, if the settings say so, stays open over the
//! other windows until it is told to go (see [`keyboard_of`]).
//!
//! Under everything is the feed. Threads and profiles open over it as
//! pages, one from another, and stack up; Back closes the last. Each keeps
//! what it shows and its place, so going back is to where one was. The
//! composer, the zap view and the settings show in place of whatever list
//! was on show, and leave it as it was.

use cosmic::iced::advanced::widget::operation::Scrollable;
use cosmic::iced::advanced::widget::{self, Operation};
use std::time::{Duration, Instant};

use cosmic::applet::cosmic_panel_config::{CosmicPanelConfig, PanelAnchor};
use cosmic::cosmic_config::ConfigGet;
use cosmic::iced::platform_specific::runtime::wayland::layer_surface::{IcedMargin, SctkLayerSurfaceSettings};
use cosmic::iced::platform_specific::shell::commands::blur::blur;
use cosmic::iced::platform_specific::shell::commands::layer_surface::{
    Anchor, KeyboardInteractivity, Layer, destroy_layer_surface, get_layer_surface, set_keyboard_interactivity,
};
use cosmic::iced::widget::scrollable::{AbsoluteOffset, scroll_to};
use cosmic::iced::window::{self, Id};
use cosmic::iced::{Limits, Point, Rectangle, Size, Vector};
use cosmic::prelude::*;
use nostr_sdk::prelude::EventId;

use crate::fl;
use crate::handlers::relays::ALWAYS_READ;
use crate::images::SCALE_UNKNOWN;
use crate::links::{self, OpenError};
use crate::messages::Message;
use crate::screen::{self, Screen};
use crate::state::{
    AppModel, BookmarksPage, Expanded, Page, PasteAs, PopupKeyboard, ProfileState, SearchPage, ThreadState, ViewState,
};
use crate::views::components::{
    LIST_SCROLL_ID, POPUP_MAX_HEIGHT_UNMEASURED, POPUP_MAX_WIDTH, POPUP_MIN_HEIGHT, POPUP_MIN_WIDTH, RowHeights,
};

/// How many pages can be open one over another. Opening one more closes
/// the first: each holds a list of notes, and the applet runs for as long
/// as the session does.
pub(crate) const MAX_OPEN_PAGES: usize = 16;

/// The name the compositor knows the popup's surface by.
const POPUP_NAMESPACE: &str = "avestruz";

/// What the compositor knows the surface that keeps what is copied by.
const KEEPER_NAMESPACE: &str = "avestruz-clipboard";

/// The room between the popup and the edges of the screen, and the panel.
const POPUP_GAP: i32 = 8;

/// How long after the popup closed for a click outside it a press of the
/// panel button is taken to be that click: the button is outside it.
const SAME_PRESS: Duration = Duration::from_millis(400);

/// Which part of the panel an applet sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wing {
    Start,
    Center,
    End,
}

/// Which part of its panel the button is in, as the panel's settings have
/// it: the end, where no panel says (run by hand, there is none).
fn panel_wing() -> Wing {
    let found = || {
        let panel = std::env::var("COSMIC_PANEL_NAME").ok()?;
        let config = CosmicPanelConfig::cosmic_config(&panel).ok()?;
        let wings: Option<(Vec<String>, Vec<String>)> = config.get("plugins_wings").ok()?;
        let center: Option<Vec<String>> = config.get("plugins_center").ok()?;
        wing_of(crate::app::APP_ID, wings.as_ref(), center.as_deref())
    };
    found().unwrap_or(Wing::End)
}

/// Which part of a panel the applet `applet` is in, by the lists of what
/// is at its two ends and in its middle. `None` if it is in none of them.
fn wing_of(applet: &str, wings: Option<&(Vec<String>, Vec<String>)>, center: Option<&[String]>) -> Option<Wing> {
    let among = |applets: &[String]| applets.iter().any(|named| named == applet);
    match wings {
        Some((start, _)) if among(start) => Some(Wing::Start),
        Some((_, end)) if among(end) => Some(Wing::End),
        _ if center.is_some_and(among) => Some(Wing::Center),
        _ => None,
    }
}

/// Where on its screen the popup is put: against the edge the panel is on,
/// and along that edge at the end the button is in, or in the middle if
/// the button is. Under the button, as near as can be told: the window
/// is told which panel and which part of it, not where in it.
fn popup_anchor(panel: PanelAnchor, wing: Wing) -> Anchor {
    let (edge, start, end) = match panel {
        PanelAnchor::Top => (Anchor::TOP, Anchor::LEFT, Anchor::RIGHT),
        PanelAnchor::Bottom => (Anchor::BOTTOM, Anchor::LEFT, Anchor::RIGHT),
        PanelAnchor::Left => (Anchor::LEFT, Anchor::TOP, Anchor::BOTTOM),
        PanelAnchor::Right => (Anchor::RIGHT, Anchor::TOP, Anchor::BOTTOM),
    };
    match wing {
        Wing::Start => edge | start,
        Wing::Center => edge,
        Wing::End => edge | end,
    }
}

/// How tall the popup may be on a screen that has `room` for it, if that
/// is known: all of it but the gap at either end, in whole points, and
/// what fits any screen if it isn't.
fn max_height_on(room: Option<f32>) -> f32 {
    match room {
        Some(height) => (height - 2.0 * POPUP_GAP as f32).floor().max(POPUP_MIN_HEIGHT),
        None => POPUP_MAX_HEIGHT_UNMEASURED,
    }
}

/// How long the surface that says what the screen is like is given to be
/// laid out, when the window starts, before it is asked.
const LAID_OUT_WITHIN: Duration = Duration::from_millis(500);

/// Ask the surface `keeper`, which reaches from the top of its screen to
/// the bottom, what the screen is like: how tall the compositor made it,
/// and the scale it is drawn at (see [`crate::screen`]).
fn measure(keeper: Id) -> Task<cosmic::Action<Message>> {
    window::size(keeper).then(move |size| {
        window::scale_factor(keeper)
            .map(move |scale| cosmic::Action::App(Message::ScreenMeasured(screen::measured(size.height, scale))))
    })
}

/// Scroll the list of the view on show to `y` from its top.
pub(crate) fn scroll_list_to(y: f32) -> Task<cosmic::Action<Message>> {
    scroll_to(LIST_SCROLL_ID.clone(), AbsoluteOffset { x: None, y: Some(y) })
}

/// Scroll the list of the view on show to `y` from its top, or as far as
/// it goes, if that is less.
///
/// A scroller told to go past its end shows its end and keeps the place
/// it was told, to go there when what it holds has grown that long. That
/// suits a list that is still filling. It does not suit one that just
/// got shorter under its reader, which would move by itself later; this
/// leaves the scroller where it shows.
pub(crate) fn scroll_list_within(y: f32) -> Task<cosmic::Action<Message>> {
    struct Within {
        y: f32,
    }

    impl<T> Operation<T> for Within {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
            operate(self);
        }

        fn scrollable(
            &mut self,
            id: Option<&widget::Id>,
            bounds: Rectangle,
            content_bounds: Rectangle,
            _translation: Vector,
            state: &mut dyn Scrollable,
        ) {
            if id == Some(&*LIST_SCROLL_ID) {
                let furthest = (content_bounds.height - bounds.height).max(0.0);
                state.scroll_to(AbsoluteOffset { x: None, y: Some(self.y.min(furthest)) });
            }
        }
    }

    cosmic::iced::advanced::widget::operate(Within { y })
}

/// How much of what is in view a press of Page Down or Page Up scrolls
/// by: a little less than all of it, so that the line that was last in
/// view is still there, at the other end, to go on from.
const PAGE_SHARE: f32 = 0.9;

/// How far down a scroller `height` tall is scrolled by one page, `down`
/// or up.
fn page_step(height: f32, down: bool) -> f32 {
    let step = (height * PAGE_SHARE).floor();
    if down { step } else { -step }
}

/// What scrolls the scroller the views share by a page, `down` or up:
/// by most of how tall it is, whatever that is, and no further than it
/// goes.
struct Paged {
    down: bool,
}

impl<T> Operation<T> for Paged {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&widget::Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        _translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if id == Some(&*LIST_SCROLL_ID) {
            state.scroll_by(AbsoluteOffset { x: 0.0, y: page_step(bounds.height, self.down) }, bounds, content_bounds);
        }
    }
}

/// Scroll the view on show by a page, `down` or up (see [`Paged`]).
pub(crate) fn scroll_list_by_a_page(down: bool) -> Task<cosmic::Action<Message>> {
    cosmic::iced::advanced::widget::operate(Paged { down })
}

/// How the popup asks for the keyboard, kept open or not.
///
/// One that closes when something else is clicked asks for it outright,
/// as a popup of the panel's does: it has it from the moment it opens,
/// and losing it is what closes it. While a surface asks so, the
/// compositor gives the keyboard to nothing else: no other window could
/// be typed in. So one that is kept open asks for it as a window does:
/// it has it when it opens and when it is clicked, and gives it up to
/// whatever else is clicked.
fn keyboard_of(keep_open: bool) -> KeyboardInteractivity {
    if keep_open { KeyboardInteractivity::OnDemand } else { KeyboardInteractivity::Exclusive }
}

/// How far in from the side a popup with a corner of radius `radius`
/// begins, `depth` down from the edge the corner is at: nothing, under
/// the corner; and on the corner, where its arc is, rounded inwards.
fn corner_inset(radius: f32, depth: f32) -> f32 {
    if depth >= radius {
        return 0.0;
    }
    let up = radius - depth;
    (radius - (radius * radius - up * up).sqrt()).ceil()
}

/// What of a popup `size` large is the popup, for the compositor to blur
/// what is behind: all of it but what is outside its round corners, whose
/// radii are `radius` (top left, top right, bottom right, bottom left, as
/// the theme has them).
///
/// As rectangles, which is all a region can be made of: one for the
/// middle, and one for each line of points down the corners, as wide as
/// the popup is there and no wider, so that nothing outside its outline
/// is blurred.
fn blurred_under(radius: [f32; 4], size: Size) -> Vec<Rectangle> {
    let (width, height) = (size.width.round().max(0.0), size.height.round().max(0.0));
    // No corner is rounder than half the popup.
    let [top_left, top_right, bottom_right, bottom_left] = radius.map(|corner| corner.clamp(0.0, width.min(height) / 2.0));
    // The lines of points the corners at the top are on, and those at the
    // bottom: no line is both.
    let above = top_left.max(top_right).ceil().min(height);
    let below = bottom_left.max(bottom_right).ceil().min(height - above);
    let line = |y: f32, depth: f32, left: f32, right: f32| {
        let (from, to) = (corner_inset(left, depth), width - corner_inset(right, depth));
        Rectangle::new(Point::new(from, y), Size::new((to - from).max(0.0), 1.0))
    };
    let mut region = Vec::new();
    let mut down = 0.0;
    while down < above {
        region.push(line(down, down + 0.5, top_left, top_right));
        down += 1.0;
    }
    region.push(Rectangle::new(Point::new(0.0, above), Size::new(width, (height - above - below).max(0.0))));
    let mut up = 0.0;
    while up < below {
        region.push(line(height - 1.0 - up, up + 0.5, bottom_left, bottom_right));
        up += 1.0;
    }
    region.retain(|part| part.width > 0.0 && part.height > 0.0);
    region
}

/// How long the popup asks for the keyboard as a popup of the panel's
/// does, to be given it back (see [`AppModel::handle_shortcut_pressed`]):
/// while it asks so no other window can be typed in, so it stops asking
/// whether it was given it or not. The compositor answers within a frame
/// or two when it answers.
const REFOCUS_WITHIN: Duration = Duration::from_millis(500);

/// What a press of the key that opens the popup does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shortcut {
    /// What the button in the panel does: open the popup, or close it.
    Toggle,
    /// Give the popup, which is open, the keyboard back.
    Refocus,
    /// Nothing: the popup is asking for the keyboard already.
    Nothing,
}

/// What a press of the key that opens the popup does, with the popup
/// `open` or not, kept open by the settings or not (`keep_open`), and the
/// keyboard where `keyboard` says.
///
/// A popup that is kept open may be open without the keyboard, behind
/// what is being typed in: the key then brings the keyboard back to it,
/// and only closes it when it has it. One that is not kept open has the
/// keyboard for as long as it is open, and the key closes it.
fn shortcut_does(open: bool, keep_open: bool, keyboard: PopupKeyboard) -> Shortcut {
    match (open && keep_open, keyboard) {
        (true, PopupKeyboard::Without) => Shortcut::Refocus,
        (true, PopupKeyboard::Reclaiming(_)) => Shortcut::Nothing,
        (true, PopupKeyboard::Has) | (false, _) => Shortcut::Toggle,
    }
}

/// Whether the surface `unfocused`, having lost the keyboard, is to be
/// closed for it: if it is the `popup` that is open, and the settings do
/// not say to keep it open (`keep_open`).
fn closes_unfocused(popup: Option<Id>, unfocused: Id, keep_open: bool) -> bool {
    popup == Some(unfocused) && !keep_open
}

impl AppModel {
    /// How tall the popup may be: as tall as its screen has room.
    pub(crate) fn popup_max_height(&self) -> f32 {
        max_height_on(self.screen.map(|screen| screen.height))
    }

    /// How many pixels a point is on the screen the popup opens on: what
    /// pictures are made for. Until the screen has said, more than on
    /// most, so that what is made meanwhile is sharp on any.
    pub(crate) fn screen_scale(&self) -> f32 {
        self.screen.map_or(SCALE_UNKNOWN, |screen| screen.scale)
    }

    /// Ask what the screen is like that the popup opens on.
    pub(crate) fn measure_screen(&self) -> Task<cosmic::Action<Message>> {
        measure(self.keeper)
    }

    /// Ask what the screen is like once the surface that says so has had
    /// the time to be laid out: when the window starts.
    pub(crate) fn measure_screen_soon(&self) -> Task<cosmic::Action<Message>> {
        let keeper = self.keeper;
        Task::future(tokio::time::sleep(LAID_OUT_WITHIN)).then(move |()| measure(keeper))
    }

    /// What the screen is like was found out, or wasn't: the last answer
    /// stands until there is another.
    pub fn handle_screen_measured(&mut self, screen: Option<Screen>) {
        if let Some(screen) = screen {
            if self.screen != Some(screen) {
                tracing::debug!("the screen has {:.0} points for the popup, {} pixels to the point", screen.height, screen.scale);
            }
            self.screen = Some(screen);
        }
    }

    /// Open the surface that keeps what is copied, and says what the
    /// screen is like: a point wide, down the edge of the screen from top
    /// to bottom, under every window, that shows nothing and takes
    /// neither the keyboard nor the pointer.
    ///
    /// What is copied is the copier's to hand over when it is pasted, and
    /// the toolkit keeps it with the first surface it opened, for as long
    /// as that is there. The popup is gone at the next click anywhere
    /// else, which is where something copied is on its way to: copied
    /// from the popup alone, a link was not there to paste. So a surface
    /// is opened before any popup, and stays.
    ///
    /// Being there, it is also what is asked how much room the screen
    /// has for the popup, and at what scale it is drawn (see
    /// [`crate::screen`]): it is as tall as the compositor makes a
    /// surface that reaches from the top of the screen to the bottom.
    pub(crate) fn keep_what_is_copied(&self) -> Task<cosmic::Action<Message>> {
        get_layer_surface(SctkLayerSurfaceSettings {
            id: self.keeper,
            layer: Layer::Background,
            keyboard_interactivity: KeyboardInteractivity::None,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT,
            namespace: KEEPER_NAMESPACE.into(),
            // As tall as the compositor makes it, between the two edges.
            size: Some((Some(1), None)),
            // No part of it takes a click.
            input_zone: Some(Vec::new()),
            exclusive_zone: 0,
            ..SctkLayerSurfaceSettings::default()
        })
    }

    /// Handle popup toggle: open it by the panel, or close it.
    ///
    /// The popup is a surface of the window's own on the compositor, not
    /// the panel's (see [`crate::button`]), so it is not the panel that
    /// places it under the button: it is put against the edge the panel
    /// is on, at the end of it the button is nearer (see [`popup_anchor`]).
    /// It has the keyboard while it is open, as a popup of the panel's
    /// has, or until something else is clicked if it is kept open (see
    /// [`keyboard_of`]).
    pub fn handle_toggle_popup(&mut self) -> Task<cosmic::Action<Message>> {
        if let Some(p) = self.popup.take() {
            return Task::batch([destroy_layer_surface(p), self.popup_left()]);
        }
        // The press that asks for it now is the click that closed it a
        // moment ago: the popup was open, and the button was pressed to
        // close it.
        if self.popup_unfocused_at.take().is_some_and(|at| at.elapsed() < SAME_PRESS) {
            return Task::none();
        }
        let new_id = Id::unique();
        self.popup.replace(new_id);
        // Until the compositor says it has it.
        self.popup_keyboard = PopupKeyboard::Without;
        // Where the keyboard is shows from the first, where the list is.
        self.mark_where_the_view_is(true);
        let anchor = popup_anchor(self.core.applet.anchor, panel_wing());
        let settings = SctkLayerSurfaceSettings {
            id: new_id,
            layer: Layer::Top,
            keyboard_interactivity: keyboard_of(self.config.keep_open),
            anchor,
            namespace: POPUP_NAMESPACE.into(),
            margin: IcedMargin { top: POPUP_GAP, right: POPUP_GAP, bottom: POPUP_GAP, left: POPUP_GAP },
            // As large as what is in it, within its limits.
            size: None,
            // Beside whatever keeps room for itself at an edge, as the
            // panel does: not over it.
            exclusive_zone: 0,
            size_limits: Limits::NONE
                .min_width(POPUP_MIN_WIDTH)
                .max_width(POPUP_MAX_WIDTH)
                .min_height(POPUP_MIN_HEIGHT)
                .max_height(self.popup_max_height()),
            ..SctkLayerSurfaceSettings::default()
        };
        // A new look: what nobody answered for the last time is asked
        // for again.
        self.look_again_for_what_nobody_answered_for();
        // It opens on what it showed when it closed, at the same place
        // (see `list_scroller`). What is new since is looked for, and
        // waits to be asked for; what was bookmarked elsewhere since is
        // looked for too. The screen may not be the one it was.
        Task::batch([
            get_layer_surface(settings),
            self.check_for_new_notes_if_stale(),
            self.load_bookmarks(),
            self.load_relay_lists(&ALWAYS_READ),
            self.load_media_servers(),
            self.load_drafts(),
            self.measure_screen(),
        ])
    }

    /// The popup lost the keyboard, which it has while it is open:
    /// something outside it was clicked. It closes, as a popup of the
    /// panel's does, with everything in it kept as it is.
    ///
    /// Not if the settings say it is kept open: then it stays where it
    /// is, over the other windows, without the keyboard until it is
    /// clicked again, and goes when it is told to: by Escape, by the
    /// button in the panel, or by the key that opens it.
    pub fn handle_popup_unfocused(&mut self, id: Id) -> Task<cosmic::Action<Message>> {
        // Asking for it back is not undone by being told it is gone.
        if self.popup == Some(id) && self.popup_keyboard == PopupKeyboard::Has {
            self.popup_keyboard = PopupKeyboard::Without;
        }
        if !closes_unfocused(self.popup, id, self.config.keep_open) {
            return Task::none();
        }
        self.popup = None;
        self.popup_unfocused_at = Some(Instant::now());
        Task::batch([destroy_layer_surface(id), self.popup_left()])
    }

    /// The surface `id` is `size` large, from now on. If it is the popup,
    /// the compositor is told what of it to blur what is behind: the
    /// popup, and not the four bits of the surface outside its round
    /// corners (see [`blurred_under`]).
    ///
    /// Where the desktop has what is behind a window show through it
    /// blurred, the toolkit asks for that behind all of a surface, and a
    /// surface is a rectangle. Outside the popup's corners nothing is
    /// drawn, and what was blurred there showed, as a smudge beside each
    /// corner. Said again at every size, after the toolkit has asked.
    ///
    /// Not where nothing is blurred, which the theme knows: there is
    /// nothing to put right, and asking would be asking for it.
    pub fn handle_surface_sized(&mut self, id: Id, size: Size) -> Task<cosmic::Action<Message>> {
        // The bolt's surface is there: the strike begins.
        if let Some(begun) = self.bolt_surface_is_there(id) {
            return begun;
        }
        let theme = cosmic::theme::active();
        if self.popup != Some(id) || !theme.transparent {
            return Task::none();
        }
        blur(id, Some(blurred_under(theme.cosmic().corner_radii.radius_m, size))).discard()
    }

    /// The popup has the keyboard: it opened, it was clicked, or it asked
    /// for it back. If it asked, it stops asking as a popup of the
    /// panel's does, and asks again as the settings say (see
    /// [`keyboard_of`]): it keeps the keyboard it has, and gives it up to
    /// whatever is clicked next.
    pub fn handle_popup_focused(&mut self, id: Id) -> Task<cosmic::Action<Message>> {
        if self.popup != Some(id) {
            return Task::none();
        }
        let asked = matches!(self.popup_keyboard, PopupKeyboard::Reclaiming(_));
        self.popup_keyboard = PopupKeyboard::Has;
        if asked {
            tracing::debug!("the popup was given the keyboard back");
            set_keyboard_interactivity(id, keyboard_of(self.config.keep_open))
        } else {
            Task::none()
        }
    }

    /// The popup `id`, which asked for the keyboard back at `since`, has
    /// had [`REFOCUS_WITHIN`] to be given it. If it was not, it stops
    /// asking all the same: other windows are typed in again, and the
    /// popup is where it was, open and without the keyboard.
    pub fn handle_popup_refocus_over(&mut self, id: Id, since: Instant) -> Task<cosmic::Action<Message>> {
        if self.popup != Some(id) || self.popup_keyboard != PopupKeyboard::Reclaiming(since) {
            return Task::none();
        }
        tracing::warn!("the popup asked for the keyboard back and was not given it within {REFOCUS_WITHIN:?}");
        self.popup_keyboard = PopupKeyboard::Without;
        set_keyboard_interactivity(id, keyboard_of(self.config.keep_open))
    }

    /// The key of the desktop's that opens the popup was pressed (see
    /// [`shortcut_does`]): it opens the popup, closes it, or, if the
    /// popup is kept open and is open without the keyboard, gives it the
    /// keyboard back.
    ///
    /// A surface of the panel's layer cannot ask to be given the keyboard.
    /// What it can do is ask for the keyboard as a popup of the panel's
    /// does, which no other window can take from it, and which the
    /// compositor answers by giving it the keyboard. So the popup asks
    /// that, and asks as before the moment it has the keyboard
    /// ([`Self::handle_popup_focused`]), or after [`REFOCUS_WITHIN`] if it
    /// was not given it ([`Self::handle_popup_refocus_over`]).
    pub fn handle_shortcut_pressed(&mut self) -> Task<cosmic::Action<Message>> {
        match (shortcut_does(self.popup.is_some(), self.config.keep_open, self.popup_keyboard), self.popup) {
            (Shortcut::Refocus, Some(popup)) => {
                let since = Instant::now();
                self.popup_keyboard = PopupKeyboard::Reclaiming(since);
                let over = Task::perform(tokio::time::sleep(REFOCUS_WITHIN), move |()| {
                    cosmic::Action::App(Message::PopupRefocusOver(popup, since))
                });
                Task::batch([set_keyboard_interactivity(popup, KeyboardInteractivity::Exclusive), over])
            }
            (Shortcut::Nothing, _) => Task::none(),
            (Shortcut::Toggle | Shortcut::Refocus, _) => self.handle_toggle_popup(),
        }
    }

    /// Whether the popup is kept open was chosen in the settings: keep
    /// that, and have the popup, which is open for it to have been
    /// chosen in, ask for the keyboard as it now should (see
    /// [`keyboard_of`]).
    pub fn handle_set_keep_open(&mut self, keep: bool) -> Task<cosmic::Action<Message>> {
        if keep == self.config.keep_open {
            return Task::none();
        }
        self.config.keep_open = keep;
        self.save_config("whether the popup is kept open");
        // Chosen in the popup, which has the keyboard for that; and if it
        // was asking for it back, this is what it asks from now on.
        if self.popup.is_some() {
            self.popup_keyboard = PopupKeyboard::Has;
        }
        match self.popup {
            Some(popup) => set_keyboard_interactivity(popup, keyboard_of(keep)),
            None => Task::none(),
        }
    }

    /// Escape was pressed: put away what was opened last. A picture shown
    /// enlarged, or a menu open over the list, if one is; the popup
    /// itself otherwise, as a click outside it would, with everything in
    /// it kept as it is.
    pub fn handle_escape(&mut self) -> Task<cosmic::Action<Message>> {
        if self.enlarged.take().is_some() {
            return Task::none();
        }
        let who = self.who_menu.take().is_some() | self.via_menu.take().is_some() | self.seen_menu.take().is_some();
        let row = self.repost_menu.is_some() || self.share_menu.is_some() || self.reaction_menu.is_some();
        if who || row || self.menu_open || self.videos.speed_menu() {
            self.repost_menu = None;
            self.share_menu = None;
            self.reaction_menu = None;
            self.menu_open = false;
            self.videos.close_speed_menu();
            Task::none()
        } else if self.view_state == ViewState::Compose
            && self.composer.as_mut().is_some_and(|composer| composer.emoji.take().is_some() | composer.mention.take().is_some())
        {
            // Emoji were offered for what is typed after a colon, or
            // people for what is typed after an at sign: they are put
            // away.
            Task::none()
        } else if self.pasting_is_asked() {
            // Asked what was pasted is meant as: nothing, it is not
            // pasted after all.
            self.handle_paste_as(PasteAs::Nothing)
        } else if self.view_state == ViewState::Compose && self.composer.as_ref().is_some_and(|composer| composer.leaving) {
            // Asked whether what was written is kept: neither, it is
            // gone on with.
            self.handle_resume_composer()
        } else if self.popup.is_some() {
            self.handle_toggle_popup()
        } else {
            Task::none()
        }
    }

    /// Handle popup closed event. What is in the composer is kept: the
    /// popup closes whenever something else is clicked, and may not be opened
    /// again before the session ends.
    pub fn handle_popup_closed(&mut self, id: Id) -> Task<cosmic::Action<Message>> {
        if self.popup.as_ref() == Some(&id) {
            self.popup = None;
        }
        self.popup_left()
    }

    /// The popup closed, either way. What is in the composer is kept; a
    /// menu left open is not there to be found when the popup opens again;
    /// and a video that played is held where it was.
    fn popup_left(&mut self) -> Task<cosmic::Action<Message>> {
        if self.popup.is_none() {
            self.popup_keyboard = PopupKeyboard::Without;
        }
        self.repost_menu = None;
        self.share_menu = None;
        self.reaction_menu = None;
        self.who_menu = None;
        self.via_menu = None;
        self.seen_menu = None;
        self.menu_open = false;
        self.share_copied = None;
        self.picture_copied = None;
        self.enlarged = None;
        self.videos.pause();
        self.keep_draft()
    }

    /// The thread on show, or under what is: the page opened last, if it
    /// is one.
    pub(crate) fn thread_on_top(&self) -> Option<&ThreadState> {
        match self.pages.last() {
            Some(Page::Thread(state)) => Some(state.as_ref()),
            _ => None,
        }
    }

    /// The profile on show, or under what is: the page opened last, if it
    /// is one.
    pub(crate) fn profile_on_top(&self) -> Option<&ProfileState> {
        match self.pages.last() {
            Some(Page::Profile(state)) => Some(state.as_ref()),
            _ => None,
        }
    }

    /// The bookmarks page on show, or under what is: the page opened
    /// last, if it is one.
    pub(crate) fn bookmarks_on_top(&self) -> Option<&BookmarksPage> {
        match self.pages.last() {
            Some(Page::Bookmarks(page)) => Some(page.as_ref()),
            _ => None,
        }
    }

    /// The search on show, if a search is the page on top.
    pub(crate) fn search_on_top(&self) -> Option<&SearchPage> {
        match self.pages.last() {
            Some(Page::Search(page)) => Some(page.as_ref()),
            _ => None,
        }
    }

    /// Every open profile, on show or under other pages.
    pub(crate) fn profiles_mut(&mut self) -> impl Iterator<Item = &mut ProfileState> {
        self.pages.iter_mut().filter_map(|page| match page {
            Page::Profile(state) => Some(state.as_mut()),
            Page::Thread(_) | Page::Bookmarks(_) | Page::Search(_) | Page::Notifications(_) => None,
        })
    }

    /// Show `page` over whatever is on show now, from its top: the scroller
    /// has the place of the list it was opened from.
    pub(crate) fn open_page(&mut self, page: Page) -> Task<cosmic::Action<Message>> {
        // Somebody named in what is being written, or a note it quotes, may
        // have been pressed to get here, where the composer shows how it
        // would look: what was written is kept, as the way back keeps it.
        let kept = if self.view_state == ViewState::Compose {
            let kept = self.keep_draft();
            self.composer = None;
            kept
        } else {
            Task::none()
        };
        if self.pages.len() >= MAX_OPEN_PAGES {
            self.pages.remove(0);
        }
        self.pages.push(page);
        self.view_state = ViewState::Page;
        // One of those who left something on a note may have been pressed
        // to get here: the list of them is not there to come back to.
        self.who_menu = None;
        self.via_menu = None;
        self.seen_menu = None;
        Task::batch([kept, scroll_list_to(0.0)])
    }

    /// Close the page on show: back to the page it was opened from, or to
    /// the feed, where that was left.
    pub fn handle_close_page(&mut self) -> Task<cosmic::Action<Message>> {
        self.pages.pop();
        self.show_list_view()
    }

    /// Show the settings, in place of the list on show.
    pub fn handle_open_settings(&mut self) {
        self.menu_open = false;
        self.view_state = ViewState::Settings;
    }

    /// Show what the keys do, in place of the list on show.
    pub fn handle_open_keys(&mut self) {
        self.menu_open = false;
        self.view_state = ViewState::Keys;
    }

    /// What the list of notes on show keeps of its rows: which of its
    /// long notes show in full, how tall each row measured, and how far
    /// it is scrolled. The list of the page opened last, or else the
    /// feed's.
    pub(crate) fn rows_on_show(&mut self) -> (&mut Expanded, &RowHeights<EventId>, f32) {
        let page = match self.view_state {
            ViewState::Page => self.pages.last_mut(),
            _ => None,
        };
        let (expanded, heights, position) = match page {
            Some(Page::Thread(state)) => (&mut state.expanded, &state.heights, &state.position),
            Some(Page::Profile(state)) => (&mut state.notes.expanded, &state.notes.heights, &state.notes.position),
            Some(Page::Bookmarks(page)) => (&mut page.notes.expanded, &page.notes.heights, &page.notes.position),
            Some(Page::Search(page)) => (&mut page.expanded, &page.heights, &page.notes_position),
            Some(Page::Notifications(page)) => (&mut page.expanded, &page.heights, &page.position),
            None => (&mut self.following.expanded, &self.following.heights, &self.following.position),
        };
        (expanded, heights, position.get())
    }

    /// Show all the note `id` says, in its row in the list on show.
    /// Nothing is scrolled: the row grows down from where it is, and
    /// what is under it makes room.
    pub fn handle_expand_note(&mut self, id: EventId) {
        let (expanded, heights, _) = self.rows_on_show();
        expanded.expand(id);
        heights.measure_anew(id);
    }

    /// Show all that the `which`th app the note `note` names says of
    /// itself on its card, in the list on show; or as much as a card
    /// first does, if it shows all. Nothing is scrolled: the card grows
    /// down from where it is, or shrinks up to it.
    ///
    /// The row is measured anew if it is the note's own. A note quoted in
    /// another has no row of its own: that row is found to be another
    /// height when the list is next laid out, which it is at once, since
    /// what was pressed is in view.
    pub fn handle_toggle_app_card(&mut self, note: EventId, which: usize) {
        let (expanded, heights, _) = self.rows_on_show();
        expanded.toggle_app(note, which);
        heights.measure_anew(note);
    }

    /// Show all of the post on X, or of the item on Stacker News, that
    /// is the `which`th page previewed
    /// under the note `note` on its card, in the list on show; or as
    /// much as a card first does, if it shows all. Nothing is scrolled,
    /// and the row is measured anew, as for an app's card (see
    /// [`Self::handle_toggle_app_card`]).
    pub fn handle_toggle_post_card(&mut self, note: EventId, which: usize) {
        let (expanded, heights, _) = self.rows_on_show();
        expanded.toggle_post(note, which);
        heights.measure_anew(note);
    }

    /// Show the note `id` cut again, in the row that showed all of it.
    ///
    /// A row that shrinks leaves what is in view further down the list,
    /// and if its top was above what is in view, the note itself out of
    /// sight: the list is scrolled back to the top of the row, so that
    /// what its reader sees is the note they folded. With its top in
    /// view, nothing moves but what is under it.
    ///
    /// Either way the list is told where it is, within what is left of
    /// it. Its scroller would otherwise keep a place past its new end,
    /// and go there by itself when the list next grew.
    pub fn handle_collapse_note(&mut self, id: EventId) -> Task<cosmic::Action<Message>> {
        let (expanded, heights, position) = self.rows_on_show();
        let Some(above) = expanded.collapse(&id) else {
            return Task::none();
        };
        heights.measure_anew(id);
        scroll_list_within((position - above).max(0.0))
    }

    /// Show the list that is under whatever was opened over it: the page
    /// opened last, or else the feed, each where it was left.
    pub(crate) fn show_list_view(&mut self) -> Task<cosmic::Action<Message>> {
        match self.pages.last() {
            Some(page) => {
                self.view_state = ViewState::Page;
                scroll_list_to(page.position())
            }
            None => {
                self.view_state = ViewState::Feed;
                self.restore_feed_position()
            }
        }
    }

    /// Open a link from a note in the system's browser, if it is a web
    /// link (see [`crate::links`]).
    pub fn handle_open_url(&mut self, url: &str) {
        match links::open_in_browser(url) {
            Ok(()) => {}
            Err(OpenError::NotWeb) => tracing::warn!("refused to open a link that is not a web address"),
            Err(OpenError::Failed(e)) => {
                tracing::error!("the link could not be opened: {e}");
                self.error_message = Some(fl!("error-open-link", error = e));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Paged, Shortcut, Wing, blurred_under, closes_unfocused, corner_inset, keyboard_of, max_height_on, page_step,
        popup_anchor, shortcut_does, wing_of,
    };
    use crate::config::Config;
    use crate::messages::Message;
    use crate::state::PopupKeyboard;
    use crate::views::components::{LIST_SCROLL_ID, list_scroller, page_scroller};
    use cosmic::applet::cosmic_panel_config::PanelAnchor;
    use cosmic::iced::advanced::widget::operation::Scrollable;
    use cosmic::iced::advanced::widget::{self, Operation};
    use cosmic::iced::platform_specific::shell::commands::layer_surface::{Anchor, KeyboardInteractivity};
    use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
    use cosmic::iced::window::Id;
    use cosmic::iced::{Length, Vector};
    use cosmic::iced::{Point, Rectangle, Size};
    use std::cell::Cell;

    #[test]
    fn what_is_blurred_behind_the_popup_is_the_popup_and_not_its_corners() {
        let (radius, size) = (16.0, Size::new(640.0, 308.0));
        let region = blurred_under([radius; 4], size);
        let covered = |x: f32, y: f32| region.iter().any(|part| part.contains(Point::new(x, y)));
        // Whether a point is in the popup: in its rectangle, and not out
        // past the arc of the corner it is nearest.
        let in_popup = |x: f32, y: f32| {
            let (from_side, from_end) = (x.min(size.width - x), y.min(size.height - y));
            let (across, along) = ((radius - from_side).max(0.0), (radius - from_end).max(0.0));
            across * across + along * along <= radius * radius
        };

        // Nothing outside the popup's outline is blurred, anywhere; and
        // all of it is but a point or so along the arcs.
        let (mut outside, mut missed, mut inside) = (0_u32, 0_u32, 0_u32);
        for (x, y) in (0..640).flat_map(|x| (0..308).map(move |y| (x as f32 + 0.5, y as f32 + 0.5))) {
            match (in_popup(x, y), covered(x, y)) {
                (false, true) => outside += 1,
                (true, false) => missed += 1,
                (true, true) => inside += 1,
                (false, false) => {}
            }
        }
        assert_eq!(outside, 0, "blurred outside the corners");
        assert!(missed <= 4 * 16, "{missed} points of the popup are not blurred behind");
        assert!(inside > 640 * 308 - 4 * 16 * 16);
        // The very corners are not, and the middle of every edge is.
        for (x, y) in [(0.5, 0.5), (639.5, 0.5), (0.5, 307.5), (639.5, 307.5), (3.5, 3.5)] {
            assert!(!covered(x, y), "({x}, {y})");
        }
        for (x, y) in [(320.0, 0.5), (320.0, 307.5), (0.5, 154.0), (639.5, 154.0)] {
            assert!(covered(x, y), "({x}, {y})");
        }
        // No part of it reaches outside the surface, or over another.
        let whole = Rectangle::with_size(size);
        assert!(region.iter().all(|part| whole.is_within(part) || whole.intersection(part) == Some(*part)));
        let area: f32 = region.iter().map(|part| part.width * part.height).sum();
        assert!((area - inside as f32).abs() < 1.0, "{area} in its parts, {inside} covered");

        // Square corners: all of it, in one piece. And a surface that is
        // not laid out yet, a point across, has no corners to speak of.
        assert_eq!(blurred_under([0.0; 4], size), [whole]);
        assert_eq!(blurred_under([radius; 4], Size::new(1.2, 1.2)), [Rectangle::with_size(Size::new(1.0, 1.0))]);
        assert!(blurred_under([radius; 4], Size::ZERO).is_empty());
        // Under a corner, the side is the side.
        assert_eq!(corner_inset(radius, radius), 0.0);
        assert_eq!(corner_inset(radius, 0.0), radius);
    }

    #[test]
    fn the_key_gives_a_popup_that_is_kept_open_the_keyboard_back_before_it_closes_it() {
        let asking = PopupKeyboard::Reclaiming(std::time::Instant::now());
        // Kept open, and open behind what is being typed in: the key
        // brings the keyboard back, and closes it only once it has it.
        assert_eq!(shortcut_does(true, true, PopupKeyboard::Without), Shortcut::Refocus);
        assert_eq!(shortcut_does(true, true, PopupKeyboard::Has), Shortcut::Toggle);
        // Asked already: a second press before the answer asks nothing more.
        assert_eq!(shortcut_does(true, true, asking), Shortcut::Nothing);
        // Not kept open, it has the keyboard for as long as it is open,
        // whatever was heard of that: the key closes it, as it did.
        for keyboard in [PopupKeyboard::Without, PopupKeyboard::Has, asking] {
            assert_eq!(shortcut_does(true, false, keyboard), Shortcut::Toggle);
            // And closed, the key opens it, either way.
            for keep_open in [false, true] {
                assert_eq!(shortcut_does(false, keep_open, keyboard), Shortcut::Toggle);
            }
        }
        // A popup that has just opened is without it until told otherwise.
        assert_eq!(PopupKeyboard::default(), PopupKeyboard::Without);
    }

    #[test]
    fn a_popup_that_is_kept_open_stays_when_something_else_is_clicked() {
        // Off until it is turned on: the popup closes as a popup does.
        assert!(!Config::default().keep_open);
        let (popup, other) = (Id::unique(), Id::unique());
        assert!(closes_unfocused(Some(popup), popup, false));
        // Kept open, it stays; and it asks for the keyboard as a window
        // does, so that what was clicked can have it. Asking for it
        // outright would keep it from every other window.
        assert!(!closes_unfocused(Some(popup), popup, true));
        assert_eq!(keyboard_of(true), KeyboardInteractivity::OnDemand);
        assert_eq!(keyboard_of(false), KeyboardInteractivity::Exclusive);
        // Another surface losing the keyboard, or none being open, closes
        // nothing either way.
        for keep_open in [false, true] {
            assert!(!closes_unfocused(Some(popup), other, keep_open));
            assert!(!closes_unfocused(None, popup, keep_open));
        }
    }

    #[test]
    fn the_popup_is_put_by_the_panels_edge_at_the_end_the_button_is_in() {
        // A panel along the top: under it, at the left, in the middle or
        // at the right, as the button is.
        assert_eq!(popup_anchor(PanelAnchor::Top, Wing::End), Anchor::TOP | Anchor::RIGHT);
        assert_eq!(popup_anchor(PanelAnchor::Top, Wing::Start), Anchor::TOP | Anchor::LEFT);
        assert_eq!(popup_anchor(PanelAnchor::Top, Wing::Center), Anchor::TOP);
        assert_eq!(popup_anchor(PanelAnchor::Bottom, Wing::Start), Anchor::BOTTOM | Anchor::LEFT);
        // A panel down a side: beside it, at its top, middle or bottom.
        assert_eq!(popup_anchor(PanelAnchor::Left, Wing::Start), Anchor::LEFT | Anchor::TOP);
        assert_eq!(popup_anchor(PanelAnchor::Right, Wing::End), Anchor::RIGHT | Anchor::BOTTOM);
        assert_eq!(popup_anchor(PanelAnchor::Right, Wing::Center), Anchor::RIGHT);
    }

    #[test]
    fn the_button_is_in_the_part_of_the_panel_that_lists_it() {
        let named = |names: &[&str]| names.iter().map(|name| (*name).to_string()).collect::<Vec<_>>();
        let wings = (named(&["workspaces", "us"]), named(&["clock", "them"]));
        let center = named(&["middle"]);
        let wing = |applet| wing_of(applet, Some(&wings), Some(&center));
        assert_eq!(wing("us"), Some(Wing::Start));
        assert_eq!(wing("them"), Some(Wing::End));
        assert_eq!(wing("middle"), Some(Wing::Center));
        // In none of them, or in a panel that lists nothing.
        assert_eq!(wing("nobody"), None);
        assert_eq!(wing_of("us", None, None), None);
    }

    #[test]
    fn the_popup_may_be_as_tall_as_its_screen_has_room_less_a_gap_at_either_end() {
        // 2160 pixels at 170% under a panel of 40 points, at 100%, and a
        // small laptop's 1080 at 125%.
        assert_eq!(max_height_on(Some(2160.0 / 1.7 - 40.0)), 1_214.0);
        assert_eq!(max_height_on(Some(2120.0)), 2_104.0);
        assert_eq!(max_height_on(Some(824.0)), 808.0);
    }

    #[test]
    fn a_screen_not_measured_yet_gets_a_popup_that_fits_any() {
        assert_eq!(max_height_on(None), 600.0);
    }

    #[test]
    fn a_very_short_screen_still_gets_the_least_a_popup_asks_for() {
        assert_eq!(max_height_on(Some(310.0)), 300.0);
        assert_eq!(max_height_on(Some(120.0)), 300.0);
    }

    /// How far the scroller the views share is scrolled, in `interface`.
    fn scrolled(interface: &mut UserInterface<'_, Message, cosmic::Theme, cosmic::Renderer>, renderer: &cosmic::Renderer) -> f32 {
        struct Asked(f32);
        impl Operation for Asked {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }

            fn scrollable(
                &mut self,
                id: Option<&widget::Id>,
                _bounds: Rectangle,
                _content_bounds: Rectangle,
                translation: Vector,
                _state: &mut dyn Scrollable,
            ) {
                if id == Some(&*LIST_SCROLL_ID) {
                    self.0 = translation.y;
                }
            }
        }
        let mut asked = Asked(f32::NAN);
        interface.operate(renderer, &mut asked);
        asked.0
    }

    #[test]
    fn a_page_is_most_of_what_is_in_view_and_no_further_than_there_is() {
        assert_eq!(page_step(500.0, true), 450.0);
        assert_eq!(page_step(500.0, false), -450.0);

        // A view that is no list, 2000 tall in room for 500 of it, and a
        // list, likewise: both go by the same pages.
        let position = Cell::new(0.0);
        let tall = || cosmic::widget::Space::new().width(Length::Fill).height(Length::Fixed(2_000.0));
        let views: [cosmic::Element<'_, Message>; 2] = [page_scroller(tall()), list_scroller(&position, tall())];
        for view in views {
            let mut renderer = crate::views::components::testing::renderer();
            let room = Size::new(300.0, 500.0);
            let mut interface = UserInterface::build(view, room, Cache::default(), &mut renderer);
            let mut page = |down: bool| {
                interface.operate(&renderer, &mut Paged { down });
                scrolled(&mut interface, &renderer)
            };
            assert_eq!(page(false), 0.0, "at its top, it stays");
            assert_eq!(page(true), 450.0);
            assert_eq!(page(true), 900.0);
            assert_eq!(page(false), 450.0);
            assert_eq!([page(true), page(true), page(true), page(true)], [900.0, 1_350.0, 1_500.0, 1_500.0], "to its end");
            assert_eq!(page(false), 1_050.0);
        }
    }
}
