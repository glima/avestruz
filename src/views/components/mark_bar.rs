// SPDX-License-Identifier: MIT

//! The mark of the row the keyboard is at: a short bar in the accent
//! colour, down the left of the row, in the room the list keeps beside
//! itself.
//!
//! It is drawn outside the row and behind nothing: it touches no text and
//! no picture, and leaves the lines between rows as they are. It takes no
//! room, so a row is the same size marked and not, and a list does not
//! move when its mark does. Every row is wrapped the same way whether it
//! is the marked one or not, so what is in a row keeps its state as the
//! mark comes to it and leaves it.
//!
//! In a thread, where an answer is set in behind a line, the bar stands
//! against that line, on the answer's side.

use cosmic::iced::core::layout;
use cosmic::iced::core::mouse;
use cosmic::iced::core::overlay;
use cosmic::iced::core::renderer::{self, Quad};
use cosmic::iced::core::widget::Operation;
use cosmic::iced::core::widget::tree::Tree;
use cosmic::iced::core::{Border, Clipboard, Color, Element, Event, Layout, Length, Rectangle, Shell, Size, Vector, Widget};

/// How wide the bar is, how far it stands from the row, and how far short
/// of the row's top and of its bottom it stops. With its gap it fits in
/// the room beside a list
/// ([`LIST_PADDING_LEFT`](crate::views::components::LIST_PADDING_LEFT)),
/// and beside an answer in a thread.
const MARK_WIDTH: f32 = 3.0;
const MARK_GAP: f32 = 4.0;
const MARK_INSET: f32 = 6.0;

/// Where the bar of a row at `row` is: to its left, not on it.
fn bar(row: Rectangle) -> Rectangle {
    Rectangle {
        x: row.x - MARK_GAP - MARK_WIDTH,
        y: row.y + MARK_INSET,
        width: MARK_WIDTH,
        height: (row.height - 2.0 * MARK_INSET).max(0.0),
    }
}

/// How far short of the bottom of what is in view the bar stops, when
/// its row goes on past it: as far as the scrollbar does, on the other
/// side. The bottom of a list is the bottom of the popup, whose corners
/// are round, and a bar that ran to the very edge showed outside the
/// corner beside it.
const MARK_CLEAR_OF_END: f32 = 8.0;

/// As much of `bar` as is drawn, with `view` what is in view of the list
/// it is in: all of it that is not within [`MARK_CLEAR_OF_END`] of the
/// bottom of `view`, or under it. `None` if that is none of it.
fn drawn(bar: Rectangle, view: &Rectangle) -> Option<Rectangle> {
    let end = (bar.y + bar.height).min(view.y + view.height - MARK_CLEAR_OF_END);
    (end > bar.y).then_some(Rectangle { height: end - bar.y, ..bar })
}

/// `content`, a row of a list, with the bar beside it in `color` if it is
/// the row the keyboard is at.
pub struct Marked<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    color: Option<Color>,
}

impl<'a, Message, Theme, Renderer> Marked<'a, Message, Theme, Renderer> {
    /// `content`, marked in `color`, or not marked.
    pub fn new(content: impl Into<Element<'a, Message, Theme, Renderer>>, color: Option<Color>) -> Self {
        Self { content: content.into(), color }
    }
}

impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer> for Marked<'_, Message, Theme, Renderer> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        match tree.children.first_mut() {
            Some(child) => self.content.as_widget_mut().layout(child, renderer, limits),
            None => layout::Node::new(Size::ZERO),
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Some(child) = tree.children.first_mut() {
            self.content.as_widget_mut().update(child, event, layout, cursor, renderer, clipboard, shell, viewport);
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if let Some((color, bounds)) = self.color.zip(drawn(bar(layout.bounds()), viewport)) {
            let rounded = Border { radius: (MARK_WIDTH / 2.0).into(), ..Border::default() };
            renderer.fill_quad(Quad { bounds, border: rounded, ..Quad::default() }, color);
        }
        if let Some(child) = tree.children.first() {
            self.content.as_widget().draw(child, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        match tree.children.first() {
            Some(child) => self.content.as_widget().mouse_interaction(child, layout, cursor, viewport, renderer),
            None => mouse::Interaction::None,
        }
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        if let Some(child) = tree.children.first_mut() {
            self.content.as_widget_mut().operate(child, layout, renderer, operation);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let child = tree.children.first_mut()?;
        self.content.as_widget_mut().overlay(child, layout, renderer, viewport, translation)
    }
}

impl<'a, Message: 'a, Theme: 'a, Renderer: renderer::Renderer + 'a> From<Marked<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
{
    fn from(marked: Marked<'a, Message, Theme, Renderer>) -> Self {
        Element::new(marked)
    }
}

#[cfg(test)]
mod tests {
    use super::{MARK_CLEAR_OF_END, MARK_GAP, MARK_WIDTH, Marked, bar, drawn};
    use crate::messages::Message;
    use crate::views::components::LIST_PADDING_LEFT;
    use cosmic::iced::core::widget::Tree;
    use cosmic::iced::core::{Color, Length, Rectangle, Size, layout};

    #[test]
    fn the_bar_stands_beside_the_row_in_the_room_the_list_keeps_and_not_on_it() {
        let row = Rectangle { x: f32::from(LIST_PADDING_LEFT), y: 100.0, width: 600.0, height: 240.0 };
        let bar = bar(row);

        assert!(bar.x + bar.width < row.x, "short of the row: what the row says starts at its edge");
        assert!(bar.x > 0.0, "and inside the room beside the list");
        assert!((row.x - (bar.x + bar.width) - MARK_GAP).abs() < f32::EPSILON && (bar.width - MARK_WIDTH).abs() < f32::EPSILON);
        // Within the row from top to bottom, and short of both: the line
        // under a row is left alone.
        assert!(bar.y > row.y && bar.y + bar.height < row.y + row.height);
        // An answer in a thread is set in by a line and a gap of seven
        // points: the bar is on the answer's side of that line.
        assert!(MARK_GAP + MARK_WIDTH <= 7.0);
        // A row too short for one has a bar of no height, not one upside down.
        assert!(super::bar(Rectangle { height: 4.0, ..row }).height.abs() < f32::EPSILON);
    }

    #[test]
    fn the_bar_of_a_row_that_goes_on_past_what_is_in_view_stops_short_of_the_bottom() {
        // What is in view of a list: 500 points of it, from 1000 down.
        let view = Rectangle { x: 0.0, y: 1000.0, width: 640.0, height: 500.0 };
        let bottom = view.y + view.height;
        let row = |y: f32, height: f32| bar(Rectangle { x: f32::from(LIST_PADDING_LEFT), y, width: 600.0, height });

        // A row that is all in view has all of its bar.
        let whole = row(1100.0, 200.0);
        assert_eq!(drawn(whole, &view), Some(whole));
        // One that goes on under the bottom has it down to short of the
        // bottom, where the popup's corner is: and so has one that is
        // taller than all that is in view, as a video's is.
        for long in [row(1300.0, 400.0), row(900.0, 900.0)] {
            let shown = drawn(long, &view).unwrap();
            assert_eq!((shown.x, shown.y, shown.width), (long.x, long.y, long.width));
            assert!((shown.y + shown.height - (bottom - MARK_CLEAR_OF_END)).abs() < f32::EPSILON);
        }
        // One that ends just short of the bottom has no more of it cut
        // than is in the way.
        let near = drawn(row(1300.0, 199.0), &view).unwrap();
        assert!((near.y + near.height - (bottom - MARK_CLEAR_OF_END)).abs() < f32::EPSILON);
        // And one that only starts at the very bottom, or under it, has none.
        assert_eq!(drawn(row(bottom - 10.0, 300.0), &view), None);
        assert_eq!(drawn(row(bottom + 50.0, 300.0), &view), None);

        // The bar stands far enough in from the side to be clear of a
        // corner of 16 points by then: where the corner's arc is, that
        // far up from the bottom.
        let (radius, up) = (16.0_f32, MARK_CLEAR_OF_END);
        let arc = radius - (radius * radius - (radius - up) * (radius - up)).sqrt();
        assert!(whole.x > arc + 1.0, "the bar is at {}, the corner's arc at {arc}", whole.x);
    }

    #[test]
    fn a_row_is_the_same_size_marked_and_not() {
        let renderer = crate::views::components::testing::renderer();
        let size_of = |color: Option<Color>| {
            let row: cosmic::Element<'_, Message> = cosmic::widget::Space::new().width(Length::Fill).height(80.0).into();
            let mut marked: cosmic::Element<'_, Message> = Marked::new(row, color).into();
            let mut tree = Tree::new(marked.as_widget());
            let limits = layout::Limits::new(Size::ZERO, Size::new(600.0, f32::INFINITY));
            marked.as_widget_mut().layout(&mut tree, &renderer, &limits).size()
        };

        assert_eq!(size_of(None), Size::new(600.0, 80.0));
        assert_eq!(size_of(Some(Color::WHITE)), size_of(None));
    }
}
