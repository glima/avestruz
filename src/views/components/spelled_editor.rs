// SPDX-License-Identifier: MIT

//! The text being written, with the words the dictionary does not have
//! marked in it, and a right click on it told with where it was.
//!
//! The editor is the toolkit's, which shows text in one colour unless it
//! is given something that says otherwise for each line: that is
//! [`Marker`], which is told where the words are (see
//! [`crate::spelling`]) and has them shown in the colour of what is
//! wrong. A colour is all an editor can be told: there is no line to
//! draw under a word.
//!
//! [`SpelledEditor`] is around the editor only for the right click. The
//! editor takes one for a menu it does not have here, and keeps where it
//! was: that is taken from it, and told as where in the text it was, for
//! the word there to be asked about (see [`crate::handlers::spelling`]).

use std::ops::Range;

use cosmic::iced::core::layout::{Limits, Node};
use cosmic::iced::core::text::highlighter::{Format, Highlighter};
use cosmic::iced::core::widget::text::HasSelectableText;
use cosmic::iced::core::widget::{Operation, Tree, tree};
use cosmic::iced::core::{Clipboard, Layout, Shell, Widget, overlay, renderer};
use cosmic::iced::widget::TextEditor;
use cosmic::iced::{Event, Font, Length, Point, Rectangle, Size, Vector, mouse};

use crate::spelling::Marks;

/// A word the dictionary does not have.
#[derive(Debug, Clone, Copy)]
pub struct Misspelt;

/// What tells the editor which of each line is such words: `marks`, for
/// each line in turn, from the one that is `line`.
#[derive(Debug)]
pub struct Marker {
    marks: Marks,
    line: usize,
}

impl Highlighter for Marker {
    type Settings = Marks;
    type Highlight = Misspelt;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Misspelt)>;

    fn new(marks: &Marks) -> Self {
        Self { marks: marks.clone(), line: 0 }
    }

    fn update(&mut self, marks: &Marks) {
        self.marks = marks.clone();
        self.line = 0;
    }

    fn change_line(&mut self, line: usize) {
        self.line = self.line.min(line);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        // Only what is a part of this line, as it is now: the marks are
        // of the text as it was when they were made.
        let within = |mark: &&Range<usize>| mark.start < mark.end && line.get((*mark).clone()).is_some();
        let marked: Vec<_> =
            self.marks.get(self.line).into_iter().flatten().filter(within).map(|mark| (mark.clone(), Misspelt)).collect();
        self.line += 1;
        marked.into_iter()
    }

    fn current_line(&self) -> usize {
        self.line
    }
}

/// How a word the dictionary does not have is shown: in the colour the
/// theme has for what is wrong.
pub fn misspelt_format(_misspelt: &Misspelt, theme: &cosmic::Theme) -> Format<Font> {
    Format { color: Some(theme.cosmic().destructive_text_color().into()), font: None }
}

/// The editor that marks words.
type Editor<'a, Message> = TextEditor<'a, Marker, Message, cosmic::Theme, cosmic::Renderer>;

/// An editor, and what a right click on its text says.
pub struct SpelledEditor<'a, Message> {
    editor: Editor<'a, Message>,
    /// How far in from its edges its text is.
    padding: f32,
    /// What a right click says, told where in the text it was: from the
    /// corner the text starts at.
    on_right_press: Option<Box<dyn Fn(Point) -> Message + 'a>>,
}

/// `editor`, whose text is `padding` in from its edges, saying
/// `on_right_press` of where in its text a right click was.
pub fn spelled_editor<'a, Message>(
    editor: Editor<'a, Message>,
    padding: f32,
    on_right_press: Option<impl Fn(Point) -> Message + 'a>,
) -> SpelledEditor<'a, Message> {
    SpelledEditor {
        editor,
        padding,
        on_right_press: on_right_press.map(|said| Box::new(said) as Box<dyn Fn(Point) -> Message + 'a>),
    }
}

impl<'a, Message: Clone + 'a> SpelledEditor<'a, Message> {
    /// The editor, as the widget it is.
    fn widget(&self) -> &dyn Widget<Message, cosmic::Theme, cosmic::Renderer> {
        &self.editor
    }

    /// The editor, as the widget it is, to be changed.
    fn widget_mut(&mut self) -> &mut dyn Widget<Message, cosmic::Theme, cosmic::Renderer> {
        &mut self.editor
    }
}

impl<'a, Message: Clone + 'a> Widget<Message, cosmic::Theme, cosmic::Renderer> for SpelledEditor<'a, Message> {
    fn tag(&self) -> tree::Tag {
        self.widget().tag()
    }

    fn state(&self) -> tree::State {
        self.widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.widget().children()
    }

    fn diff(&mut self, tree: &mut Tree) {
        self.widget_mut().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &cosmic::Renderer, limits: &Limits) -> Node {
        self.widget_mut().layout(tree, renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut cosmic::Renderer,
        theme: &cosmic::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &cosmic::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        // Where the editor says a menu was asked for: there is none, and
        // while it says so the next click is the menu's and not the
        // text's.
        if let Some(pressed) = self.editor.context_menu_position(tree) {
            self.editor.set_context_menu_position(tree, None);
            let corner = layout.bounds().position() + Vector::new(self.padding, self.padding);
            if let Some(said) = &self.on_right_press {
                shell.publish(said(Point::new(pressed.x - corner.x, pressed.y - corner.y)));
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &cosmic::Renderer,
    ) -> mouse::Interaction {
        self.widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &cosmic::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, cosmic::Theme, cosmic::Renderer>> {
        self.widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &cosmic::Renderer, operation: &mut dyn Operation) {
        self.widget_mut().operate(tree, layout, renderer, operation);
    }

    fn id(&self) -> Option<cosmic::iced::core::widget::Id> {
        self.widget().id()
    }

    fn set_id(&mut self, id: cosmic::iced::core::widget::Id) {
        self.widget_mut().set_id(id);
    }
}

impl<'a, Message: Clone + 'a> From<SpelledEditor<'a, Message>> for cosmic::Element<'a, Message> {
    fn from(editor: SpelledEditor<'a, Message>) -> Self {
        Self::new(editor)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// What `marker` says of `lines`, each in turn from the one it is at.
    fn said(marker: &mut Marker, lines: &[&str]) -> Vec<Vec<Range<usize>>> {
        lines.iter().map(|line| marker.highlight_line(line).map(|(mark, _)| mark).collect()).collect()
    }

    #[test]
    fn each_line_is_told_its_own_marks_in_turn() {
        let marks: Marks = Arc::new(vec![vec![0..3], vec![], vec![2..4, 6..9]]);
        let mut marker = Marker::new(&marks);
        assert_eq!(marker.current_line(), 0);
        assert_eq!(said(&mut marker, &["abc def", "", "a bc d efg"]), [vec![0..3], vec![], vec![2..4, 6..9]]);
        assert_eq!(marker.current_line(), 3);
        // A line past the last that has marks has none.
        assert_eq!(said(&mut marker, &["more"]), [Vec::<Range<usize>>::new()]);
    }

    #[test]
    fn a_line_that_changed_is_told_again_from_there_and_new_marks_from_the_top() {
        let marks: Marks = Arc::new(vec![vec![0..1], vec![0..2], vec![0..3]]);
        let mut marker = Marker::new(&marks);
        let _ = said(&mut marker, &["abc", "abc", "abc"]);
        marker.change_line(1);
        assert_eq!(marker.current_line(), 1);
        assert_eq!(said(&mut marker, &["abc"]), [vec![0..2]]);
        // A change further down than where it is at moves it nowhere.
        marker.change_line(7);
        assert_eq!(marker.current_line(), 2);
        marker.update(&Arc::new(vec![vec![1..2]]));
        assert_eq!(marker.current_line(), 0);
        assert_eq!(said(&mut marker, &["abc"]), [vec![1..2]]);
    }

    #[test]
    fn a_right_click_is_told_with_where_in_the_text_it_was_and_the_next_click_is_the_texts() {
        use cosmic::iced::core::{Layout, Shell, Widget, clipboard, layout};
        use cosmic::widget::text_editor::{Action, Content};

        /// What the editor says: something done to the text, or a right
        /// click at a point of it.
        #[derive(Debug, Clone)]
        enum Said {
            Done(Action),
            Asked(Point),
        }
        const PADDING: f32 = 8.0;
        let mut content = Content::with_text("a wroooooooooooooooooold\nb");
        let renderer = crate::views::components::testing::renderer();
        let room = Rectangle::new(Point::ORIGIN, Size::new(600.0, 900.0));
        let limits = layout::Limits::new(Size::ZERO, room.size());

        // What a press of `button` at `at` says.
        let pressed = |content: &Content, button: mouse::Button, at: Point| {
            let editor = cosmic::iced::widget::text_editor(content)
                .size(14)
                .padding(PADDING)
                .on_action(Said::Done)
                .highlight_with::<Marker>(Marks::default(), misspelt_format);
            let mut editor = spelled_editor(editor, PADDING, Some(Said::Asked));
            let widget: &mut dyn Widget<Said, cosmic::Theme, cosmic::Renderer> = &mut editor;
            let mut tree = Tree::new(&*widget);
            let node = widget.layout(&mut tree, &renderer, &limits);
            let mut all = Vec::new();
            // A right click first, where one is asked of: what comes
            // after it is what is looked at.
            for button in [mouse::Button::Right, button] {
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
                    &room,
                );
                all.push(said);
            }
            all
        };
        // In the long word of the first line.
        let at = Point::new(PADDING + 60.0, PADDING + 6.0);
        let said = pressed(&content, mouse::Button::Left, at);
        let [right, left] = said.as_slice() else { panic!("two presses") };
        // The right click: where it was, from the corner of the text.
        let [Said::Asked(point)] = right.as_slice() else { panic!("a right click says where: {right:?}") };
        assert_eq!(*point, Point::new(60.0, 6.0));
        // Which is where a click there puts the cursor: in the word.
        content.perform(Action::Click(*point));
        let cursor = content.cursor().position;
        assert_eq!(cursor.line, 0);
        assert!((3..23).contains(&cursor.column), "{cursor:?}");
        // The click after it is the text's: the editor, which kept the
        // right click for a menu, is not left waiting for one.
        assert!(matches!(left.as_slice(), [Said::Done(Action::Click(_))]), "{left:?}");
        // Beside the text, nothing is asked.
        let said = pressed(&content, mouse::Button::Left, Point::new(300.0, 700.0));
        assert!(said.iter().all(|said| said.iter().all(|said| !matches!(said, Said::Asked(_)))), "{said:?}");
    }

    #[test]
    fn marks_that_are_not_of_the_line_as_it_is_are_left_out() {
        // Past its end, inside a character of more than one byte, empty,
        // or the wrong way round.
        let marks: Marks = Arc::new(vec![vec![0..2, 2..9, 4..4], vec![0..1, 1..3], vec![]]);
        let mut marker = Marker::new(&marks);
        #[allow(clippy::reversed_empty_ranges)]
        let wrong_way = 3..1;
        assert_eq!(said(&mut marker, &["abcd", "\u{e9}a\u{e9}"]), [vec![0..2], vec![]]);
        marker.update(&Arc::new(vec![vec![wrong_way, 0..2]]));
        assert_eq!(said(&mut marker, &["\u{e9}a"]), [vec![0..2]]);
    }
}
