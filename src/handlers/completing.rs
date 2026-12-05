// SPDX-License-Identifier: MIT

//! Handlers for the emoji offered while one is being written: a colon
//! and the start of its short code, typed in the composer.
//!
//! After everything that is done to the text, what is on the cursor's
//! line before the cursor is looked at (see [`emoji::typed_code`]). If
//! it ends in a colon and [`COMPLETED_FROM`] letters or more of a
//! short code, the emoji that may be are offered under the text, the
//! likeliest first (see [`emoji::completing`]), and the keys that would
//! move through the text move through them instead: the arrows up and
//! down, Enter or Tab to take the one marked, Escape to put them away.
//! The one taken stands where the colon and the letters were, with a
//! space after it. Moving the cursor away, or typing what no short code
//! has, puts them away as well.
//!
//! A short code typed whole, with the colon that closes it, is its emoji
//! at once: `:tada:` is what is written wherever emoji are written this
//! way, by those who know the name and need no list.
//!
//! ```mermaid
//! flowchart TD
//!     edit["Something is done to the text"] --> closed{"A colon was typed that closes a short code?"}
//!     closed -->|"yes, and it is one"| swap["The emoji stands in its place"]
//!     closed -->|"no"| typed{"The line ends, at the cursor, in a colon and two letters or more?"}
//!     typed -->|"yes, and emoji are called that"| offer["They are offered under the text"]
//!     typed -->|"no"| away["Nothing is offered"]
//!     offer -->|"Enter, Tab, a click"| swap
//!     offer -->|"Esc"| away
//! ```

use std::sync::Arc;

use cosmic::iced::core::text::editor::{Cursor, Position};
use cosmic::iced::widget::operation::focus;
use cosmic::prelude::*;
use cosmic::widget::text_editor::{Action, Content, Edit};

use crate::emoji::{self, COMPLETED_FROM, COMPLETED_MAX, Used};
use crate::messages::Message;
use crate::state::{AppModel, EmojiHint, Step};
use crate::views::compose::COMPOSE_EDITOR_ID;

/// What is on the cursor's line of `content` before the cursor, where
/// nothing is selected: with something selected, what is typed takes its
/// place, and completes nothing.
fn before_cursor(content: &Content) -> Option<String> {
    let cursor = content.cursor();
    if cursor.selection.is_some() {
        return None;
    }
    let line = content.line(cursor.position.line)?;
    line.text.get(..cursor.position.column).map(str::to_string)
}

/// Put `with` in `content` in place of the `bytes` bytes before the
/// cursor, which are on its line.
fn replace_before_cursor(content: &mut Content, bytes: usize, with: &str) {
    let position = content.cursor().position;
    let Some(start) = position.column.checked_sub(bytes) else {
        return;
    };
    content.move_to(Cursor { position, selection: Some(Position { line: position.line, column: start }) });
    content.perform(Action::Edit(Edit::Paste(Arc::new(with.to_string()))));
}

/// What comes of the text of `content` being as it is now, for the emoji
/// that are written by their short codes: the emoji to offer for the one
/// being typed, if one is, ranked by the ones `used`. And if `closed`,
/// which is whether the last thing done was typing a colon, and that
/// colon closed a short code, the emoji is put in its place.
fn completed(content: &mut Content, closed: bool, used: &[Used]) -> Option<EmojiHint> {
    let before = before_cursor(content)?;
    if closed {
        let whole = before.strip_suffix(':').and_then(emoji::typed_code);
        if let Some((code, emoji)) = whole.and_then(|code| Some((code, emoji::by_code(code)?))) {
            replace_before_cursor(content, code.len() + 2, emoji);
        }
        return None;
    }
    let typed = emoji::typed_code(&before).filter(|typed| typed.len() >= COMPLETED_FROM)?;
    let found = emoji::completing(typed, used, COMPLETED_MAX);
    (!found.is_empty()).then(|| EmojiHint { typed: typed.to_string(), found, at: 0 })
}

impl AppModel {
    /// Something was done to the text in the composer: offer the emoji
    /// for the short code that is being typed in it now, if one is, and
    /// have one typed whole be its emoji. `closed` is whether what was
    /// done was typing a colon.
    pub(crate) fn complete_emoji(&mut self, closed: bool) {
        if let Some(composer) = self.composer.as_mut() {
            composer.emoji = completed(&mut composer.content, closed, &self.config.reaction_emojis);
        }
    }

    /// An arrow was pressed while emoji are offered: mark the next of
    /// them, or the one before, around from the last to the first.
    pub fn handle_emoji_hint_step(&mut self, step: Step) {
        if let Some(hint) = self.composer.as_mut().and_then(|composer| composer.emoji.as_mut()) {
            let offered = hint.found.len().max(1);
            hint.at = match step {
                Step::Next => (hint.at + 1) % offered,
                Step::Previous => (hint.at + offered - 1) % offered,
                Step::Top => 0,
            };
        }
    }

    /// One of the emoji offered was taken: the one at `which`, or the
    /// one marked. It stands where the colon and what was typed after it
    /// were, with a space after it, and the keyboard is in the text.
    pub fn handle_emoji_hint_choose(&mut self, which: Option<usize>) -> Task<cosmic::Action<Message>> {
        let Some(composer) = self.composer.as_mut().filter(|composer| !composer.publishing) else {
            return Task::none();
        };
        let Some(hint) = composer.emoji.take() else {
            return Task::none();
        };
        // Only while it is still what is before the cursor: the text is
        // written to between its being offered and its being taken.
        let still = before_cursor(&composer.content).is_some_and(|before| before.ends_with(&format!(":{}", hint.typed)));
        if let Some(taken) = hint.found.get(which.unwrap_or(hint.at)).filter(|_| still) {
            replace_before_cursor(&mut composer.content, hint.typed.len() + 1, &format!("{} ", taken.emoji));
            composer.error = None;
        }
        focus(COMPOSE_EDITOR_ID.clone())
    }

    /// The emoji offered are put away, until more is typed.
    pub fn handle_emoji_hint_close(&mut self) {
        if let Some(composer) = self.composer.as_mut() {
            composer.emoji = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{before_cursor, completed, replace_before_cursor};
    use cosmic::widget::text_editor::{Action, Content, Edit, Motion};

    /// What is typed, a character at a time, into nothing: the text it
    /// leaves, and what is offered at the end.
    fn typing(typed: &str) -> (String, Option<Vec<&'static str>>) {
        let mut content = Content::new();
        let mut hint = None;
        for c in typed.chars() {
            match c {
                '\n' => content.perform(Action::Edit(Edit::Enter)),
                c => content.perform(Action::Edit(Edit::Insert(c))),
            }
            hint = completed(&mut content, c == ':', &[]);
        }
        let offered = hint.map(|hint| hint.found.iter().map(|found| found.emoji).collect());
        (content.text().trim_end_matches('\n').to_string(), offered)
    }

    #[test]
    fn a_colon_and_two_letters_offer_emoji_and_one_alone_does_not() {
        assert_eq!(typing("gm :"), ("gm :".to_string(), None));
        assert_eq!(typing("gm :t"), ("gm :t".to_string(), None));
        let (text, offered) = typing("gm :ta");
        assert_eq!(text, "gm :ta");
        assert!(offered.is_some_and(|offered| offered.contains(&"🎉")));
        // On a line of its own under others, and after what is no
        // letter, as after a letter that is not ASCII before it.
        assert!(typing("gm\nédith\n(:tad").1.is_some_and(|offered| offered.first() == Some(&"🎉")));
        // Nothing is called that; and a time, an address, a face.
        for other in ["gm :zzzz", "at 12:30", "https://ex", "gm :-)", "note:tada"] {
            assert_eq!(typing(other), (other.to_string(), None), "{other}");
        }
    }

    #[test]
    fn a_short_code_typed_whole_is_its_emoji_where_it_stood() {
        assert_eq!(typing("gm :tada:"), ("gm 🎉".to_string(), None));
        assert_eq!(typing("gm :TADA: all"), ("gm 🎉 all".to_string(), None));
        assert_eq!(typing("é :+1:\n:v:"), ("é 👍\n✌️".to_string(), None));
        // What is no short code stays as it was typed, and so does one
        // whose colon starts nothing.
        assert_eq!(typing("gm :tad:"), ("gm :tad:".to_string(), None));
        assert_eq!(typing("at 12:30:"), ("at 12:30:".to_string(), None));
        assert_eq!(typing("note:tada:"), ("note:tada:".to_string(), None));
    }

    #[test]
    fn the_emoji_taken_stands_where_what_was_typed_did() {
        let mut content = Content::with_text("é :ta and more");
        // The cursor after ":ta", in the middle of the line.
        content.perform(Action::Move(Motion::DocumentStart));
        for _ in 0.."é :ta".chars().count() {
            content.perform(Action::Move(Motion::Right));
        }
        assert_eq!(before_cursor(&content).as_deref(), Some("é :ta"));
        replace_before_cursor(&mut content, ":ta".len(), "🎉 ");
        assert_eq!(content.text().trim_end_matches('\n'), "é 🎉  and more");
        assert_eq!(before_cursor(&content).as_deref(), Some("é 🎉 "), "the cursor is after it");
        // Nothing is replaced past the start of the line.
        replace_before_cursor(&mut content, 100, "x");
        assert_eq!(content.text().trim_end_matches('\n'), "é 🎉  and more");

        // With something selected there is nothing before the cursor to
        // complete.
        content.perform(Action::Select(Motion::Left));
        assert_eq!(before_cursor(&content), None);
    }
}
