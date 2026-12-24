// SPDX-License-Identifier: MIT

//! A picture in a note: as wide as its row and no wider than it is, as
//! tall as its proportions make it, and drawn pixel for pixel where it
//! can be.
//!
//! What draws a frame is a CPU renderer, and of all it does, scaling a
//! picture costs the most. A picture is therefore kept at the size it is
//! shown at (see [`crate::images`]), and this widget draws it as it is
//! kept: where the pixels kept are the pixels its room takes, each is
//! taken as it is, and where they aren't (a row narrower than the widest,
//! a screen that turned out another scale than the picture was made for)
//! it is scaled as any picture is, smoothly, and slower.
//!
//! It is laid out by the size of the picture itself and not by what is
//! kept of it, which is rounded to whole pixels: the room it takes is the
//! room that was kept for it when its note said how large it is.
//!
//! iced's own picture widget asks the renderer how large the picture is
//! when it is laid out, for which the renderer makes its own copy of it
//! there and then; it draws it smoothly whatever its size; and it takes
//! its proportions from the pixels. This one is told its size.
//!
//! A picture that moves shows the frame whose turn it is (see
//! [`Animation`]). Which that is goes by the time alone, counted from
//! one moment for every picture: nothing of it is kept in the model, and
//! a picture that is built again, as its row is whenever anything
//! changes, goes on from where it was. The widget is told the time
//! before every frame the popup draws, notes which frame shows then, and
//! asks for the next frame when its own next one is due; while it is out
//! of view it asks for nothing, and a popup that is closed draws nothing
//! at all. No message is sent for any of it. A long one, whose frames
//! are read from its file as it plays (see [`crate::playing`]), is read
//! only for being asked, so it is not read either while nobody sees it.
//!
//! A picture set in a card takes the room it is given there, whole, and
//! is as large as fits, in the middle of it ([`Picture::set_in`]): the
//! picture at the end of a link's card, the one a video shows. Where it
//! reaches a corner of that room that is against a rounded corner of the
//! card, it is rounded as the card is, and nowhere else: not where it
//! meets what else is in the card, and not where it is narrower or
//! shorter than its room and stands clear of the corner. The two
//! renderers don't agree
//! on which corner is which: told to round the top left one, the GPU
//! renderer rounds the bottom right one, each corner being taken for
//! the one across from it, where the CPU renderer rounds the one it was
//! told. Nothing shows of that while all four are rounded alike, which
//! is all the toolkit does itself. So the widget asks whichever renderer
//! draws it how it has to be told ([`RoundsCorners`]).
//!
//! A picture is also what stands across the top of a profile and of an
//! opened article ([`strip_picture`]): as wide as the room it is given
//! and no wider than it came, in the middle of it.
//!
//! A click on a picture is a click on its row, and the picture takes none
//! of them but one: with the right button, if it was told what that does.
//! The toolkit's own way of hearing a click, an area around a widget,
//! takes every press of the left button for itself, whether it was told
//! what one does or not, and the row would hear of none.

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use cosmic::iced::core::image::{self, FilterMethod};
use cosmic::iced::core::layout;
use cosmic::iced::core::mouse;
use cosmic::iced::core::renderer;
use cosmic::iced::core::widget::tree::{self, Tree};
use cosmic::iced::core::window;
use cosmic::iced::core::{Clipboard, Element, Event, Layout, Length, Point, Radians, Rectangle, Shell, Size, Widget, border};
use cosmic::widget::image::Handle;

use crate::images::{Animation, LoadedImage};

/// The moment the frames of every picture that moves are counted from:
/// the first time any of them was asked what time it is.
static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);

/// The frame of a picture that moves whose turn it was at the last frame
/// the popup drew, if it has one to show yet. Widget state, and no more
/// than what the widget was last told.
#[derive(Default)]
struct Showing(Option<Handle>);

/// How far, in pixels, what is kept of a picture may be from the room it
/// is drawn in and still be drawn pixel for pixel: less than one. A row is
/// seldom a whole number of pixels wide, and the picture kept is.
const SAME_SIZE: f32 = 1.0;

/// A renderer that rounds the corners of the pictures it draws.
pub trait RoundsCorners {
    /// What it has to be told for the corners it rounds to be the ones
    /// `radius` says, which are the top left one, the top right one, the
    /// bottom right one and the bottom left one, in that order.
    fn told(&self, radius: [f32; 4]) -> [f32; 4];
}

/// What the GPU renderer has to be told: it takes each corner for the
/// one across from it.
#[cfg_attr(not(feature = "wgpu"), allow(dead_code))]
fn across([top_left, top_right, bottom_right, bottom_left]: [f32; 4]) -> [f32; 4] {
    [bottom_right, bottom_left, top_left, top_right]
}

impl RoundsCorners for cosmic::Renderer {
    fn told(&self, radius: [f32; 4]) -> [f32; 4] {
        // With the GPU renderer built in, the renderer is one of the two:
        // that one first, and the CPU one where there is no GPU.
        #[cfg(feature = "wgpu")]
        if matches!(self, Self::Primary(_)) {
            return across(radius);
        }
        radius
    }
}

/// What a picture takes of the room it is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Takes {
    /// Its width, and no more of it than the picture is wide; and it is
    /// as tall as that makes it. A picture in a note.
    Width,
    /// As much as the picture fills, as large as fits in it in its own
    /// proportions, whatever its own size: an emoji in a line of text.
    Fit,
    /// All of it, with the picture as large as fits, in the middle: one
    /// set in a card.
    Room,
}

/// How far a picture may be from a corner of its room and still be at
/// it, in points: less than can be seen.
const AT_CORNER: f32 = 0.5;

/// How much of its room, across or down, a picture set in it may leave
/// and still be drawn over all of it: a fiftieth, which nobody sees a
/// picture made wider or taller by.
const NEARLY_ALL: f32 = 0.98;

/// Where a picture `size` large is drawn in `room`, which it is set in:
/// as large as fits, in the middle. One that all but fills the room is
/// drawn over all of it: a picture cut to the room's proportions is off
/// them by part of a pixel of its own, and the room by part of a point,
/// and what that would leave beside it is a line of what is behind, and
/// corners that are not the room's.
fn set(size: Size, room: Rectangle) -> Rectangle {
    let drawn = filled(size, room.size());
    if drawn.width >= room.width * NEARLY_ALL && drawn.height >= room.height * NEARLY_ALL {
        return room;
    }
    Rectangle::new(Point::new(room.x + (room.width - drawn.width) / 2.0, room.y + (room.height - drawn.height) / 2.0), drawn)
}

/// How round the corners of a picture drawn at `drawn` are, which is
/// set in `room`, whose corners are rounded by `radius`: as round as the
/// room's, where it reaches them, and square where it stands clear.
fn reached(radius: [f32; 4], drawn: Rectangle, room: Rectangle) -> [f32; 4] {
    let left = (drawn.x - room.x).abs() < AT_CORNER;
    let top = (drawn.y - room.y).abs() < AT_CORNER;
    let right = (drawn.x + drawn.width - room.x - room.width).abs() < AT_CORNER;
    let bottom = (drawn.y + drawn.height - room.y - room.height).abs() < AT_CORNER;
    let [top_left, top_right, bottom_right, bottom_left] = radius;
    let at = |there: bool, radius: f32| if there { radius } else { 0.0 };
    [at(top && left, top_left), at(top && right, top_right), at(bottom && right, bottom_right), at(bottom && left, bottom_left)]
}

/// A picture in a note. See the [module docs](self).
pub struct Picture<Message> {
    handle: Handle,
    /// Its frames, if it moves.
    animation: Option<Arc<Animation>>,
    /// How large the picture itself is: what it is laid out by.
    size: Size,
    /// How round its corners are: the top left one, the top right one,
    /// the bottom right one and the bottom left one.
    radius: [f32; 4],
    /// What it takes of the room it is given.
    takes: Takes,
    /// What a click on it with the right button does, if anything.
    on_right_press: Option<Message>,
}

impl<Message> Picture<Message> {
    /// `loaded`, with square corners.
    pub fn new(loaded: &LoadedImage) -> Self {
        Self {
            handle: loaded.handle.clone(),
            animation: loaded.animation.clone(),
            size: Size::new(loaded.width.max(1) as f32, loaded.height.max(1) as f32),
            radius: [0.0; 4],
            takes: Takes::Width,
            on_right_press: None,
        }
    }

    /// The picture `handle` is, which is `width` pixels across and
    /// `height` down, and does not move: the latest of a video.
    pub fn of(handle: Handle, width: u32, height: u32) -> Self {
        Self {
            handle,
            animation: None,
            size: Size::new(width.max(1) as f32, height.max(1) as f32),
            radius: [0.0; 4],
            takes: Takes::Width,
            on_right_press: None,
        }
    }

    /// As large as the room it is given has, across and down, in its own
    /// proportions: larger than it came, if the room is. What an emoji in
    /// a line of text is, which is as tall as the line whatever it was
    /// drawn at.
    pub fn filling(mut self) -> Self {
        self.takes = Takes::Fit;
        self
    }

    /// Set in the room it is given, all of which it takes: as large as
    /// fits, in its own proportions, in the middle of it. The corners of
    /// that room are rounded by `radius`, the top left one, the top
    /// right one, the bottom right one and the bottom left one, in that
    /// order; and so is the picture where it reaches them. For one in a
    /// card, whose room is against some of the card's corners.
    pub fn set_in(mut self, radius: [f32; 4]) -> Self {
        self.takes = Takes::Room;
        self.radius = radius;
        self
    }

    /// Its corners rounded by `radius`.
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = [radius; 4];
        self
    }

    /// A click on it with the right button says `message`.
    pub fn on_right_press(mut self, message: Message) -> Self {
        self.on_right_press = Some(message);
        self
    }
}

/// How large a picture `size` large is shown in a row `width` wide: as
/// wide as the row and no wider than it is, in its own proportions.
fn shown(size: Size, width: f32) -> Size {
    let across = width.min(size.width);
    Size::new(across, across * size.height / size.width)
}

/// How large a picture `size` large is shown where it fills `room`: as
/// large as fits in it, in its own proportions.
fn filled(size: Size, room: Size) -> Size {
    let times = (room.width / size.width).min(room.height / size.height).max(0.0);
    Size::new(size.width * times, size.height * times)
}

/// How a picture kept at `kept` pixels is drawn in room of `room` pixels:
/// each pixel as it is, if they are the same size, and smoothly if not.
fn filter(kept: Size<u32>, room: Size) -> FilterMethod {
    let same = (kept.width as f32 - room.width).abs() < SAME_SIZE && (kept.height as f32 - room.height).abs() < SAME_SIZE;
    if same { FilterMethod::Nearest } else { FilterMethod::Linear }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for Picture<Message>
where
    Message: Clone,
    Renderer: image::Renderer<Handle = Handle> + RoundsCorners,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Showing>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Showing::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, if self.takes == Takes::Room { Length::Fill } else { Length::Shrink })
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let room = limits.max();
        layout::Node::new(match self.takes {
            Takes::Width => shown(self.size, room.width),
            Takes::Fit => filled(self.size, room),
            // All of it, where there is an end to it.
            Takes::Room if room.width.is_finite() && room.height.is_finite() => room,
            Takes::Room => filled(self.size, room),
        })
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // A frame is about to be drawn: one that moves notes which of
        // its own shows at this time, and asks for another when its next
        // one is due. Not while none of it is in view: one that is
        // played from its file is then not read either.
        if let (Event::Window(window::Event::RedrawRequested(now)), Some(animation)) = (event, &self.animation)
            && viewport.intersects(&layout.bounds())
        {
            let elapsed = now.saturating_duration_since(*STARTED).as_millis() as u64;
            let (frame, more) = animation.frame(elapsed);
            if let tree::State::Some(_) = &tree.state {
                tree.state.downcast_mut::<Showing>().0 = frame;
            }
            if let Some(more) = more {
                shell.request_redraw_at(*now + Duration::from_millis(more));
            }
        }
        let right_press = matches!(event, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
        if let Some(message) = self.on_right_press.as_ref().filter(|_| right_press && cursor.is_over(layout.bounds())) {
            shell.publish(message.clone());
            shell.capture_event();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let room = layout.bounds();
        // Set in its room, it is in the middle of it, and round where it
        // reaches the room's corners.
        let (bounds, radius) = match self.takes {
            Takes::Room => {
                let drawn = set(self.size, room);
                (drawn, reached(self.radius, drawn, room))
            }
            Takes::Width | Takes::Fit => (room, self.radius),
        };
        let scale = style.scale_factor as f32;
        // The frame whose turn it was when the widget was last told the
        // time, of one that moves.
        let moving = match (&self.animation, &tree.state) {
            (Some(_), tree::State::Some(_)) => tree.state.downcast_ref::<Showing>().0.as_ref(),
            _ => None,
        };
        let handle = moving.unwrap_or(&self.handle);
        let filter_method = match handle {
            Handle::Rgba { width, height, .. } => {
                filter(Size::new(*width, *height), Size::new(bounds.width * scale, bounds.height * scale))
            }
            _ => FilterMethod::Linear,
        };
        renderer.draw_image(
            image::Image {
                handle: handle.clone(),
                filter_method,
                rotation: Radians(0.0),
                border_radius: border::Radius::from(renderer.told(radius)),
                opacity: 1.0,
                snap: true,
            },
            bounds,
            bounds,
        );
    }
}

impl<'a, Message, Theme, Renderer> From<Picture<Message>> for Element<'a, Message, Theme, Renderer>
where
    Message: Clone + 'a,
    Renderer: image::Renderer<Handle = Handle> + RoundsCorners + 'a,
{
    fn from(picture: Picture<Message>) -> Self {
        Element::new(picture)
    }
}

/// `loaded`, a picture that was asked for as a strip
/// ([`ImageShape::Strip`](crate::images::ImageShape::Strip)), across the
/// room it is given: as wide as that and no wider than it came, in the
/// middle of it, as tall as its proportions make it, and its corners
/// rounded by `radius`. One that moves shows the frame whose turn it is.
pub fn strip_picture<'a, Message: Clone + 'a>(loaded: &LoadedImage, radius: f32) -> cosmic::Element<'a, Message> {
    cosmic::widget::container(Picture::new(loaded).radius(radius)).center_x(Length::Fill).into()
}

#[cfg(test)]
mod tests {
    use super::{Picture, filled, filter, shown, strip_picture};
    use crate::images::LoadedImage;
    use cosmic::iced::core::image::FilterMethod;
    use cosmic::iced::core::widget::Tree;
    use cosmic::iced::core::{Event, Layout, Point, Rectangle, Shell, Widget, clipboard, layout, mouse, window};
    use cosmic::iced::{Length, Size};
    use cosmic::widget::image::Handle;
    use std::time::{Duration, Instant};

    #[test]
    fn a_strip_is_as_wide_as_its_room_and_no_wider_than_it_came_and_one_that_moves_asks_for_its_next_frame() {
        let frame = || Handle::from_rgba(6, 2, vec![255; 6 * 2 * 4]);
        let renderer = crate::views::components::testing::renderer();
        let room = Rectangle::new(Point::ORIGIN, Size::new(400.0, 400.0));
        // How much room `loaded` takes as a strip, where in it the
        // picture is, and when it asks to be drawn again once it is
        // told a frame is to be, if it is where `viewport` shows.
        let told = |loaded: &LoadedImage, viewport: Rectangle| {
            let mut shown: cosmic::Element<'_, ()> = strip_picture(loaded, 6.0);
            assert_eq!(shown.as_widget().size().width, Length::Fill);
            let mut tree = Tree::new(&shown);
            let node = shown.as_widget_mut().layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, room.size()));
            let now = Instant::now();
            let mut said = Vec::new();
            let mut shell = Shell::new(&mut said);
            shown.as_widget_mut().update(
                &mut tree,
                &Event::Window(window::Event::RedrawRequested(now)),
                Layout::new(&node),
                mouse::Cursor::Unavailable,
                &renderer,
                &mut clipboard::Null,
                &mut shell,
                &viewport,
            );
            let again = match shell.redraw_request() {
                window::RedrawRequest::At(then) => Some(then.saturating_duration_since(now)),
                window::RedrawRequest::NextFrame => Some(Duration::ZERO),
                window::RedrawRequest::Wait => None,
            };
            assert!(said.is_empty(), "no message is sent for it");
            let picture = node.children().first().map(layout::Node::bounds).expect("the picture is in it");
            (node.size(), picture, again)
        };
        let third = 400.0 / 3.0;

        // Wider than its room, and one that moves: all the way across,
        // a third as tall, and it asks for its next frame when that is
        // due, which is within the longest of them.
        let moving = LoadedImage::moving(vec![(frame(), 100), (frame(), 250)], 1_500, 500).unwrap();
        let (size, picture, again) = told(&moving, room);
        assert!(size.width == 400.0 && (size.height - third).abs() < 0.01, "{size:?}");
        assert!(picture.x == 0.0 && picture.width == 400.0 && (picture.height - third).abs() < 0.01, "{picture:?}");
        assert!(again.is_some_and(|again| again > Duration::ZERO && again <= Duration::from_millis(250)), "{again:?}");
        // Not while it is out of view.
        let elsewhere = Rectangle::new(Point::new(0.0, 1_000.0), room.size());
        assert_eq!(told(&moving, elsewhere).2, None);

        // One that does not move is as large, and asks for nothing.
        let still = LoadedImage::still(frame(), 1_500, 500);
        let (size, picture, again) = told(&still, room);
        assert!(size.width == 400.0 && (size.height - third).abs() < 0.01 && picture.width == 400.0, "{size:?}, {picture:?}");
        assert_eq!(again, None);
        // Narrower than its room: as large as it came, in the middle
        // of a room that is as wide as ever.
        let (size, picture, _) = told(&LoadedImage::still(frame(), 300, 100), room);
        assert_eq!(size, Size::new(400.0, 100.0));
        assert_eq!(picture, Rectangle::new(Point::new(50.0, 0.0), Size::new(300.0, 100.0)));
    }

    #[test]
    fn a_picture_takes_a_click_with_the_right_button_and_no_other() {
        let loaded = LoadedImage::still(Handle::from_rgba(2, 1, vec![0; 8]), 200, 100);
        let mut picture: Picture<&str> = Picture::new(&loaded).on_right_press("copy");
        let renderer = crate::views::components::testing::renderer();
        let widget: &mut dyn Widget<&str, cosmic::Theme, cosmic::Renderer> = &mut picture;
        assert_eq!(widget.size().width, Length::Fill);
        let mut tree = Tree::empty();
        let node = widget.layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, Size::new(600.0, 900.0)));
        assert_eq!(node.size(), Size::new(200.0, 100.0));

        // What a press of `button` at `at` says, and whether the picture
        // took it for itself.
        let mut pressed = |button: mouse::Button, at: Point| {
            let mut said = Vec::new();
            let mut shell = Shell::new(&mut said);
            widget.update(
                &mut tree,
                &Event::Mouse(mouse::Event::ButtonPressed(button)),
                Layout::new(&node),
                mouse::Cursor::Available(at),
                &renderer,
                &mut clipboard::Null,
                &mut shell,
                &Rectangle::new(Point::ORIGIN, Size::new(600.0, 900.0)),
            );
            let taken = shell.is_event_captured();
            (said, taken)
        };
        let (on_it, beside_it) = (Point::new(100.0, 50.0), Point::new(300.0, 50.0));
        assert_eq!(pressed(mouse::Button::Right, on_it), (vec!["copy"], true));
        assert_eq!(pressed(mouse::Button::Right, beside_it), (vec![], false), "beside it, in the room it leaves");
        // The left button is the row's: the picture neither answers nor takes it.
        assert_eq!(pressed(mouse::Button::Left, on_it), (vec![], false));
    }

    /// A picture `across` by `down`, all of it red.
    fn red(across: u32, down: u32) -> LoadedImage {
        let pixels = [255, 0, 0, 255].repeat((across * down) as usize);
        LoadedImage::still(Handle::from_rgba(across, down, pixels), across, down)
    }

    #[test]
    fn a_picture_set_in_a_room_takes_all_of_it_and_stands_in_its_middle() {
        use super::set;
        let room = Rectangle::new(Point::new(10.0, 20.0), Size::new(160.0, 90.0));
        // Of the room's proportions: all of it.
        assert_eq!(set(Size::new(320.0, 180.0), room), room);
        // Taller: as tall as the room, and in the middle across.
        assert_eq!(set(Size::new(90.0, 180.0), room), Rectangle::new(Point::new(67.5, 20.0), Size::new(45.0, 90.0)));
        // Wider: as wide, and in the middle down.
        assert_eq!(set(Size::new(320.0, 90.0), room), Rectangle::new(Point::new(10.0, 42.5), Size::new(160.0, 45.0)));

        // The widget is as large as its room whatever the picture is.
        let renderer = crate::views::components::testing::renderer();
        let limits = layout::Limits::new(Size::ZERO, Size::new(160.0, 90.0));
        for loaded in [red(320, 180), red(90, 180), red(320, 90), red(4, 4)] {
            let mut picture: Picture<&str> = Picture::new(&loaded).set_in([5.0, 0.0, 0.0, 5.0]);
            let widget: &mut dyn Widget<&str, cosmic::Theme, cosmic::Renderer> = &mut picture;
            assert_eq!(widget.size(), Size::new(Length::Fill, Length::Fill));
            assert_eq!(widget.layout(&mut Tree::empty(), &renderer, &limits).size(), Size::new(160.0, 90.0));
        }
    }

    #[test]
    fn a_picture_is_round_where_it_reaches_the_corners_of_its_room_and_square_where_it_stands_clear() {
        use super::{reached, set};
        let room = Rectangle::new(Point::new(10.0, 20.0), Size::new(160.0, 90.0));
        let radius = [5.0, 6.0, 7.0, 8.0];
        // All of the room: every corner, each as round as the room's.
        assert_eq!(reached(radius, room, room), radius);
        // Less than can be seen short of it is at it.
        let nearly = Rectangle::new(Point::new(10.2, 20.0), Size::new(159.6, 90.0));
        assert_eq!(reached(radius, nearly, room), radius);
        // Narrower than its room, it stands clear of every corner; and
        // so does one that is shorter.
        assert_eq!(reached(radius, set(Size::new(90.0, 180.0), room), room), [0.0; 4]);
        assert_eq!(reached(radius, set(Size::new(320.0, 90.0), room), room), [0.0; 4]);
        // Against one side of it alone: the corners of that side.
        let at_left = Rectangle::new(room.position(), Size::new(80.0, 90.0));
        assert_eq!(reached(radius, at_left, room), [5.0, 0.0, 0.0, 8.0]);
        let at_top = Rectangle::new(room.position(), Size::new(160.0, 40.0));
        assert_eq!(reached(radius, at_top, room), [5.0, 6.0, 0.0, 0.0]);
    }

    #[test]
    fn each_renderer_is_told_what_it_takes_to_round_the_corner_that_is_meant() {
        use super::across;
        // The one across from each, which told twice is the one meant.
        assert_eq!(across([1.0, 2.0, 3.0, 4.0]), [3.0, 4.0, 1.0, 2.0]);
        assert_eq!(across(across([1.0, 2.0, 3.0, 4.0])), [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(across([5.0; 4]), [5.0; 4]);
    }

    /// What `renderer` draws of a red picture set in a room 40 by 20 whose
    /// top left corner alone is rounded, on black: whether each of the
    /// four corners of the room is red, the top left one first and round
    /// from there as a clock goes, or `None` if it drew no picture.
    fn corners_drawn(renderer: &mut cosmic::Renderer) -> Option<[bool; 4]> {
        use cosmic::iced::core::renderer::{Headless, Style};
        use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
        use cosmic::iced::{Color, Element};

        const ROOM: Size<u32> = Size::new(40, 20);
        let loaded = red(ROOM.width, ROOM.height);
        let is_red = |pixels: &[u8], x: u32, y: u32| {
            let at = ((y * ROOM.width + x) * 4) as usize;
            pixels[at] > 200 && pixels[at + 1] < 50 && pixels[at + 2] < 50
        };
        // A picture may not be there the first time it is drawn.
        for _ in 0..3 {
            let picture: Element<'_, (), cosmic::Theme, cosmic::Renderer> =
                Picture::new(&loaded).set_in([10.0, 0.0, 0.0, 0.0]).into();
            let room = Size::new(ROOM.width as f32, ROOM.height as f32);
            let mut interface = UserInterface::build(picture, room, Cache::default(), renderer);
            let style = Style { icon_color: Color::WHITE, text_color: Color::WHITE, scale_factor: 1.0 };
            interface.draw(renderer, &cosmic::theme::active(), &style, mouse::Cursor::Unavailable);
            let pixels = renderer.screenshot(ROOM, 1.0, Color::BLACK);
            if is_red(&pixels, ROOM.width / 2, ROOM.height / 2) {
                let (right, bottom) = (ROOM.width - 1, ROOM.height - 1);
                return Some([
                    is_red(&pixels, 0, 0),
                    is_red(&pixels, right, 0),
                    is_red(&pixels, right, bottom),
                    is_red(&pixels, 0, bottom),
                ]);
            }
        }
        None
    }

    #[test]
    fn the_corner_that_is_rounded_is_the_one_that_was_meant_whichever_renderer_draws() {
        use cosmic::iced::core::renderer::Headless;

        // The CPU renderer, which is always to be had: the top left
        // corner is cut, and no other.
        let mut renderer = crate::views::components::testing::renderer();
        assert_eq!(corners_drawn(&mut renderer), Some([false, true, true, true]));

        // The GPU one, where there is one to be had: without it this
        // says nothing. If it starts taking the corners as they are
        // told, which it should, this fails, and `across` is to go.
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let made = <cosmic::Renderer as Headless>::new(cosmic::iced::Font::default(), 14.0.into(), Some("wgpu"));
        if let Some(mut renderer) = runtime.block_on(made)
            && let Some(drawn) = corners_drawn(&mut renderer)
        {
            assert_eq!(drawn, [false, true, true, true]);
        }
    }

    /// The sizes pages make the pictures they are shared with, and a few
    /// that are nobody's rule.
    const SHARED: [(u32, u32); 8] =
        [(1_200, 600), (1_200, 630), (1_280, 640), (1_200, 675), (800, 418), (500, 500), (640, 1_136), (97, 61)];

    #[test]
    fn a_picture_that_all_but_fills_its_room_is_drawn_over_all_of_it() {
        use super::{reached, set};
        let room = Rectangle::new(Point::new(10.0, 20.0), Size::new(162.0, 91.0));
        let corners = [5.0, 0.0, 0.0, 5.0];
        // Off the room's proportions by a row or a column of its own
        // pixels, either way: all of the room, and its corners.
        for size in [(1_056, 600), (1_067, 600), (1_080, 600), (16, 9), (320, 183)] {
            let drawn = set(Size::new(size.0 as f32, size.1 as f32), room);
            assert_eq!(drawn, room, "{size:?}");
            assert_eq!(reached(corners, drawn, room), corners, "{size:?}");
        }
        // By more than can be passed off: as it is, in the middle, and
        // clear of the corners.
        for size in [(1_000, 600), (1_200, 600)] {
            let drawn = set(Size::new(size.0 as f32, size.1 as f32), room);
            assert_ne!(drawn, room, "{size:?}");
            assert_eq!(reached(corners, drawn, room), [0.0; 4], "{size:?}");
        }
    }

    #[test]
    fn the_picture_of_a_card_fills_its_room_and_is_round_at_the_cards_corners_whatever_size_it_came() {
        use super::{reached, set};
        use crate::views::components::link_preview::{PICTURE_CORNERS, picture_room};
        use crate::views::components::note_row::RowSizes;
        for (width, height) in SHARED {
            for scale in [1.0, 1.5, 2.0] {
                let loaded = crate::images::thumbnail_of(width, height, scale);
                let size = Size::new(loaded.width as f32, loaded.height as f32);
                // In text of every size there is.
                for text in 9..=28 {
                    let room = Rectangle::new(Point::new(31.0, 17.0), picture_room(RowSizes::new(text)));
                    let drawn = set(size, room);
                    let told = format!("{width} by {height} at {scale}, kept as {size:?}, in {room:?}");
                    assert_eq!(drawn, room, "{told}");
                    assert_eq!(reached(PICTURE_CORNERS, drawn, room), PICTURE_CORNERS, "{told}");
                }
            }
        }
    }

    /// What `renderer` draws of the picture of a card that came `width`
    /// by `height`, all red, in the room a card has for it, on black, at
    /// `scale` pixels to the point: whether the pixel at each of the
    /// room's four corners is red, the top left one first and round from
    /// there as a clock goes, and then whether the one in the middle of
    /// its left edge and the one in the middle of its right edge are.
    /// `None` if it drew no picture.
    fn card_drawn(renderer: &mut cosmic::Renderer, (width, height): (u32, u32), scale: f32) -> Option<[bool; 6]> {
        use crate::views::components::link_preview::{PICTURE_CORNERS, picture_room};
        use crate::views::components::note_row::RowSizes;
        use cosmic::iced::core::renderer::{Headless, Style};
        use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
        use cosmic::iced::{Color, Element};

        let room = picture_room(RowSizes::new(14));
        let pixels_of = Size::new((room.width * scale).round() as u32, (room.height * scale).round() as u32);
        let loaded = crate::images::thumbnail_of(width, height, scale);
        // A picture may not be there the first time it is drawn.
        for _ in 0..3 {
            let picture: Element<'_, (), cosmic::Theme, cosmic::Renderer> = Picture::new(&loaded).set_in(PICTURE_CORNERS).into();
            let mut interface = UserInterface::build(picture, room, Cache::default(), renderer);
            let style = Style { icon_color: Color::WHITE, text_color: Color::WHITE, scale_factor: f64::from(scale) };
            interface.draw(renderer, &cosmic::theme::active(), &style, mouse::Cursor::Unavailable);
            let pixels = renderer.screenshot(pixels_of, scale, Color::BLACK);
            let is_red = |x: u32, y: u32| {
                let at = ((y * pixels_of.width + x) * 4) as usize;
                pixels[at] > 200 && pixels[at + 1] < 50 && pixels[at + 2] < 50
            };
            let (right, bottom) = (pixels_of.width - 1, pixels_of.height - 1);
            if is_red(right / 2, bottom / 2) {
                return Some([
                    is_red(0, 0),
                    is_red(right, 0),
                    is_red(right, bottom),
                    is_red(0, bottom),
                    is_red(0, bottom / 2),
                    is_red(right, bottom / 2),
                ]);
            }
        }
        None
    }

    #[test]
    fn the_picture_of_a_card_is_drawn_to_the_edges_of_its_room_and_cut_at_its_left_corners() {
        use cosmic::iced::core::renderer::Headless;

        // Cut at the two left corners, whole at the two right ones, and
        // there at both edges: no strip of the card shows beside it.
        let as_meant = [false, true, true, false, true, true];
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let made = <cosmic::Renderer as Headless>::new(cosmic::iced::Font::default(), 14.0.into(), Some("wgpu"));
        let mut gpu = runtime.block_on(made);
        let mut cpu = crate::views::components::testing::renderer();
        // As a page shares one, one that is square, and one smaller than
        // its room.
        for (size, small) in [((1_200, 600), false), ((500, 500), false), ((97, 61), true)] {
            for scale in [1.0, 2.0] {
                let drawn = card_drawn(&mut cpu, size, scale).expect("the CPU renderer draws at once");
                // The CPU renderer cuts the corners of the picture's own
                // pixels before it makes them as large as the room, and
                // of a picture smaller than its room leaves the pixel at
                // the very corner: that is its own to put right. The
                // rest holds of it as well.
                let meant = if small { [drawn[0], true, true, drawn[3], true, true] } else { as_meant };
                assert_eq!(drawn, meant, "the CPU renderer, {size:?} at {scale}");
                // The GPU one, where there is one to be had.
                if let Some(drawn) = gpu.as_mut().and_then(|gpu| card_drawn(gpu, size, scale)) {
                    assert_eq!(drawn, as_meant, "the GPU renderer, {size:?} at {scale}");
                }
            }
        }
    }

    #[test]
    fn a_picture_is_as_wide_as_its_row_no_wider_than_itself_and_in_its_own_proportions() {
        // Wider than its row: the row's width.
        assert_eq!(shown(Size::new(4_000.0, 3_000.0), 600.0), Size::new(600.0, 450.0));
        // Narrower: its own size, a point to the pixel.
        assert_eq!(shown(Size::new(300.0, 100.0), 600.0), Size::new(300.0, 100.0));
        // Taller than it is wide: as tall as that makes it.
        assert_eq!(shown(Size::new(1_000.0, 2_000.0), 600.0), Size::new(600.0, 1_200.0));
    }

    #[test]
    fn a_picture_that_fills_its_room_is_whole_in_it_whatever_its_own_size() {
        let room = Size::new(16.0, 16.0);
        // Larger, smaller: as large as the room, a square in a square.
        assert_eq!(filled(Size::new(128.0, 128.0), room), room);
        assert_eq!(filled(Size::new(8.0, 8.0), room), room);
        // Wider than tall, taller than wide: its longer side is the room's.
        assert_eq!(filled(Size::new(300.0, 100.0), room), Size::new(16.0, 16.0 / 3.0));
        assert_eq!(filled(Size::new(100.0, 400.0), room), Size::new(4.0, 16.0));
        assert_eq!(filled(Size::new(100.0, 400.0), Size::ZERO), Size::ZERO);

        // And the widget is laid out so.
        let loaded = LoadedImage::still(Handle::from_rgba(2, 1, vec![0; 8]), 200, 100);
        let mut picture: Picture<&str> = Picture::new(&loaded).filling();
        let renderer = crate::views::components::testing::renderer();
        let widget: &mut dyn Widget<&str, cosmic::Theme, cosmic::Renderer> = &mut picture;
        let node = widget.layout(&mut Tree::empty(), &renderer, &layout::Limits::new(Size::ZERO, room));
        assert_eq!(node.size(), Size::new(16.0, 8.0));
    }

    #[test]
    fn a_picture_kept_at_the_size_of_its_room_is_drawn_pixel_for_pixel() {
        // A row 614 points wide at 170% is 1043.8 pixels: the picture was
        // kept at 1044, and what is kept is what is drawn.
        assert_eq!(filter(Size::new(1_044, 783), Size::new(1_043.8, 782.85)), FilterMethod::Nearest);
        assert_eq!(filter(Size::new(614, 460), Size::new(614.0, 460.5)), FilterMethod::Nearest);
        // In a narrower row, or on a screen of another scale than it was
        // made for, it is scaled, and smoothly.
        assert_eq!(filter(Size::new(1_044, 783), Size::new(900.0, 675.0)), FilterMethod::Linear);
        assert_eq!(filter(Size::new(614, 460), Size::new(1_043.8, 782.9)), FilterMethod::Linear);
        assert_eq!(filter(Size::new(1_044, 783), Size::new(1_043.8, 700.0)), FilterMethod::Linear);
    }
}
