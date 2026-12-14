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
use cosmic::iced::core::{Clipboard, Element, Event, Layout, Length, Radians, Rectangle, Shell, Size, Widget, border};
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

/// A picture in a note. See the [module docs](self).
pub struct Picture<Message> {
    handle: Handle,
    /// Its frames, if it moves.
    animation: Option<Arc<Animation>>,
    /// How large the picture itself is: what it is laid out by.
    size: Size,
    radius: f32,
    /// It is as large as the room it is given has, whatever its own
    /// size: an emoji in a line of text.
    filling: bool,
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
            radius: 0.0,
            filling: false,
            on_right_press: None,
        }
    }

    /// As large as the room it is given has, across and down, in its own
    /// proportions: larger than it came, if the room is. What an emoji in
    /// a line of text is, which is as tall as the line whatever it was
    /// drawn at.
    pub fn filling(mut self) -> Self {
        self.filling = true;
        self
    }

    /// Its corners rounded by `radius`.
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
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
    Renderer: image::Renderer<Handle = Handle>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Showing>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Showing::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let room = limits.max();
        layout::Node::new(if self.filling { filled(self.size, room) } else { shown(self.size, room.width) })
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
        let bounds = layout.bounds();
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
                border_radius: border::Radius::from(self.radius),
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
    Renderer: image::Renderer<Handle = Handle> + 'a,
{
    fn from(picture: Picture<Message>) -> Self {
        Element::new(picture)
    }
}

#[cfg(test)]
mod tests {
    use super::{Picture, filled, filter, shown};
    use crate::images::LoadedImage;
    use cosmic::iced::core::image::FilterMethod;
    use cosmic::iced::core::widget::Tree;
    use cosmic::iced::core::{Event, Layout, Point, Rectangle, Shell, Widget, clipboard, layout, mouse};
    use cosmic::iced::{Length, Size};
    use cosmic::widget::image::Handle;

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
