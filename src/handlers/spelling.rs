// SPDX-License-Identifier: MIT

//! Handlers for the spelling of what is being written in the composer:
//! reading the dictionary, marking the words it does not have, and
//! offering what one of them may have been meant to be.
//!
//! The dictionary is read once, when the app starts, away from the
//! interface (see [`crate::spelling`]). Until it is, and if there is
//! none for the system's language, nothing here does anything.
//!
//! After every message, whatever it did, the text in the composer is
//! compared with what was last checked, and checked again if it is not
//! the same: the text is changed in many places, by what is typed, what
//! is pasted, an emoji or a name that is taken, a file that is attached,
//! and none of them need know of this. Checking is asking a table for
//! each word: nothing to wait for.
//!
//! For a word that is marked, what it may have been meant to be is
//! offered under the text, as emoji and people are: with Ctrl+. where
//! the cursor is in the word or at its end, or with a right click on
//! it, which puts the cursor there first. The arrows, Enter, Tab and
//! Escape are the list's, as with the others, and the word taken stands
//! in place of the one that was marked. Anything else done to the text
//! puts the list away.

use std::ops::Range;
use std::sync::Arc;

use cosmic::iced::Point;
use cosmic::iced::core::text::editor::{Cursor, Position};
use cosmic::iced::widget::operation::focus;
use cosmic::prelude::*;
use cosmic::widget::text_editor::{Action, Content, Edit};

use crate::messages::Message;
use crate::spelling::{self, Missing, Speller};
use crate::state::{AppModel, SpellHint, Spelling, Spelt};
use crate::views::compose::COMPOSE_EDITOR_ID;

/// The word of `content` that its cursor is in, or at the end of, if it
/// is one of `marks`, the words the dictionary does not have: the line
/// it is on, where on the line, and the word. None while something is
/// selected: it is not one place then.
fn word_at_cursor(content: &Content, marks: &[Vec<Range<usize>>]) -> Option<(usize, Range<usize>, String)> {
    let cursor = content.cursor();
    if cursor.selection.is_some() {
        return None;
    }
    let Position { line, column } = cursor.position;
    let bytes = spelling::at_cursor(marks.get(line)?, column)?;
    let word = content.line(line)?.text.get(bytes.clone())?.to_string();
    Some((line, bytes, word))
}

/// What is offered for the word of `content` that its cursor is at, if
/// it is one of `marks`: what `speller` says it may have been meant to
/// be.
pub(crate) fn offered(content: &Content, marks: &[Vec<Range<usize>>], speller: &Speller) -> Option<SpellHint> {
    let (line, bytes, word) = word_at_cursor(content, marks)?;
    let found = speller.suggestions(&word);
    Some(SpellHint { word, line, bytes, found, at: 0 })
}

/// Put `with` in `content` in place of the word `hint` is about, with
/// the cursor after it: only while the word is still where it was, the
/// text being written to between its being asked about and this.
/// Whether it was put.
pub(crate) fn corrected(content: &mut Content, hint: &SpellHint, with: &str) -> bool {
    let still = content.line(hint.line).is_some_and(|line| line.text.get(hint.bytes.clone()) == Some(hint.word.as_str()));
    if still {
        let position = Position { line: hint.line, column: hint.bytes.end };
        content.move_to(Cursor { position, selection: Some(Position { line: hint.line, column: hint.bytes.start }) });
        content.perform(Action::Edit(Edit::Paste(Arc::new(with.to_string()))));
    }
    still
}

impl AppModel {
    /// Read the dictionary the system has for its language, away from
    /// the interface, and say what came of it.
    pub(crate) fn read_dictionary() -> Task<cosmic::Action<Message>> {
        Task::perform(
            async {
                let read = tokio::task::spawn_blocking(Speller::of_the_system).await;
                // Reading it came to grief: it is of the language, and no
                // dictionary.
                let unread = || Missing::Unreadable(spelling::language(|name| std::env::var(name).ok()).unwrap_or_default());
                read.unwrap_or_else(|_| Err(unread())).map(Arc::new)
            },
            |read| cosmic::Action::App(Message::DictionaryRead(read)),
        )
    }

    /// The dictionary was read, or there is none: what is being written
    /// is checked against it from now on, what is there already too.
    pub fn handle_dictionary_read(&mut self, read: Result<Arc<Speller>, Missing>) {
        self.spelling = match read {
            Ok(speller) => {
                tracing::debug!("spelling is checked against {}", speller.name());
                Spelling::Ready(speller)
            }
            Err(missing) => {
                tracing::debug!("spelling is not checked: {missing:?}");
                Spelling::Missing(missing)
            }
        };
        if let Some(composer) = self.composer.as_mut() {
            composer.spelt = None;
        }
    }

    /// Have the words the dictionary does not have marked in what is
    /// being written, as it is now: checked again only if it is not what
    /// was checked last.
    pub(crate) fn spell_what_is_written(&mut self) {
        let (Spelling::Ready(speller), Some(composer)) = (&self.spelling, self.composer.as_mut()) else {
            return;
        };
        let text = composer.content.text();
        if composer.spelt.as_ref().is_none_or(|spelt| spelt.text != text) {
            let marks = Arc::new(speller.misspelt(&text));
            composer.spelt = Some(Spelt { text, marks });
        }
    }

    /// What a word may have been meant to be was asked for: of the one
    /// the cursor is at, or the one that is `at` this point of the text,
    /// where a right click was, which puts the cursor there. If it is one
    /// the dictionary does not have, what it has like it is offered
    /// under the text, in place of anything else that was.
    pub fn handle_spell_suggest(&mut self, at: Option<Point>) -> Task<cosmic::Action<Message>> {
        let Spelling::Ready(speller) = &self.spelling else {
            return Task::none();
        };
        let speller = speller.clone();
        // Not while the text is not what is written to.
        let written_to = |composer: &&mut crate::state::Composer| {
            !composer.publishing && !composer.leaving && composer.pasting.is_none() && composer.preview.is_none()
        };
        let Some(composer) = self.composer.as_mut().filter(written_to) else {
            return Task::none();
        };
        if let Some(at) = at {
            composer.content.perform(Action::Click(at));
        }
        composer.emoji = None;
        composer.mention = None;
        composer.spell = None;
        self.spell_what_is_written();
        if let Some(composer) = self.composer.as_mut() {
            let marks = composer.spelt.as_ref().map(|spelt| spelt.marks.clone()).unwrap_or_default();
            composer.spell = offered(&composer.content, &marks, &speller);
        }
        focus(COMPOSE_EDITOR_ID.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{corrected, offered, word_at_cursor};
    use crate::spelling::testing::speller;
    use cosmic::widget::text_editor::{Action, Content, Edit, Motion};

    /// A text of `text`, with the cursor after its first `at` characters
    /// on its first line.
    fn content(text: &str, at: usize) -> Content {
        let mut content = Content::with_text(text);
        content.perform(Action::Move(Motion::DocumentStart));
        for _ in 0..at {
            content.perform(Action::Move(Motion::Right));
        }
        content
    }

    #[test]
    fn the_word_asked_about_is_the_marked_one_the_cursor_is_at() {
        let speller = speller();
        let text = "the wrold and teh";
        let marks = speller.misspelt(text);
        let at = |cursor: usize| word_at_cursor(&content(text, cursor), &marks).map(|(_, _, word)| word);
        // In it, at its start, and at its end.
        assert_eq!(at(6).as_deref(), Some("wrold"));
        assert_eq!(at(4).as_deref(), Some("wrold"));
        assert_eq!(at(9).as_deref(), Some("wrold"));
        assert_eq!(at(17).as_deref(), Some("teh"));
        // In a word the dictionary has, or between two.
        assert_eq!(at(1), None);
        assert_eq!(at(12), None);
        // Not while something is selected.
        let mut selected = content(text, 6);
        selected.perform(Action::Select(Motion::Right));
        assert_eq!(word_at_cursor(&selected, &marks), None);
    }

    #[test]
    fn a_word_on_a_later_line_is_asked_about_by_its_own_line() {
        let speller = speller();
        let text = "hello\n\nthe wrold";
        let marks = speller.misspelt(text);
        let mut content = Content::with_text(text);
        content.perform(Action::Move(Motion::DocumentEnd));
        let hint = offered(&content, &marks, &speller).unwrap();
        assert_eq!((hint.line, hint.bytes.clone(), hint.word.as_str(), hint.at), (2, 4..9, "wrold", 0));
        assert!(hint.found.contains(&"world".to_string()), "{:?}", hint.found);
    }

    #[test]
    fn the_word_taken_stands_in_place_of_the_marked_one() {
        let speller = speller();
        let text = "the wrold and teh";
        let marks = speller.misspelt(text);
        let mut content = content(text, 6);
        let hint = offered(&content, &marks, &speller).unwrap();
        assert!(corrected(&mut content, &hint, "world"));
        assert_eq!(content.text().trim_end_matches('\n'), "the world and teh");
        // The cursor is after it: what is typed next comes there.
        content.perform(Action::Edit(Edit::Insert('s')));
        assert_eq!(content.text().trim_end_matches('\n'), "the worlds and teh");
    }

    #[test]
    fn nothing_is_put_where_the_word_no_longer_is() {
        let speller = speller();
        let text = "the wrold";
        let marks = speller.misspelt(text);
        let mut content = content(text, 9);
        let hint = offered(&content, &marks, &speller).unwrap();
        // The text was written to since.
        content.perform(Action::Move(Motion::DocumentStart));
        content.perform(Action::Edit(Edit::Insert('x')));
        assert!(!corrected(&mut content, &hint, "world"));
        assert_eq!(content.text().trim_end_matches('\n'), "xthe wrold");
    }
}
