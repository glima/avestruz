// SPDX-License-Identifier: MIT

//! Handlers for what is offered while it is being written in the
//! composer: the emoji, for a colon and the start of a short code; and
//! the people, for an at sign and the start of a name.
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
//! People are offered the same way, under the text, for what follows an
//! at sign: those the account follows first, then anyone else it knows
//! the name of (see [`mentions::offered`]). The one taken stands in the
//! text as an at sign and their name, and what is written remembers whose
//! name that is: it goes out as their key (see [`crate::nostr::mentions`]).
//! Never both at once: what is typed is after a colon or after an at
//! sign.
//!
//! The words offered for one the dictionary does not have are a third
//! list under the text, with the same keys, though it is asked for and
//! not typed towards (see [`crate::handlers::spelling`]).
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

use std::collections::HashSet;
use std::sync::Arc;

use cosmic::iced::core::text::editor::{Cursor, Position};
use cosmic::iced::widget::operation::focus;
use cosmic::prelude::*;
use cosmic::widget::text_editor::{Action, Content, Edit};
use nostr_sdk::prelude::PublicKey;

use crate::emoji::{self, COMPLETED_FROM, COMPLETED_MAX, Used};
use crate::handlers::spelling::corrected;
use crate::messages::Message;
use crate::nostr::mentions::{self, Mentioned};
use crate::state::{AppModel, EmojiHint, MentionHint, Step};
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

/// Which of `offered` things is marked after a step from the one `at`:
/// the next, or the one before, around from the last to the first.
fn stepped(at: usize, offered: usize, step: Step) -> usize {
    let offered = offered.max(1);
    match step {
        Step::Next => (at + 1) % offered,
        Step::Previous => (at + offered - 1) % offered,
        Step::Top => 0,
    }
}

/// How `person`, called `name` if they are called anything, is written
/// in a text that has `mentions`: an at sign and their name, with whose
/// name that is to remember; or their key as a note names them, with
/// nothing to remember, if they have no name that can stand in a line or
/// the name already stands for somebody else.
fn written_for(person: PublicKey, name: Option<&str>, mentions: &[Mentioned]) -> (String, Option<Mentioned>) {
    let written = name.and_then(mentions::as_written);
    let taken = |written: &String| mentions.iter().any(|known| known.written == *written && known.person != person);
    match written.filter(|written| !taken(written)) {
        Some(written) => (written.clone(), Some(Mentioned { written, person })),
        None => (mentions::by_key(&person), None),
    }
}

impl AppModel {
    /// Something was done to the text in the composer: offer the emoji
    /// for the short code that is being typed in it now, if one is, and
    /// have one typed whole be its emoji; or the people for the name
    /// that is being typed, if one is. `closed` is whether what was done
    /// was typing a colon.
    pub(crate) fn complete_what_is_typed(&mut self, closed: bool) {
        let Some(composer) = self.composer.as_mut() else {
            return;
        };
        composer.emoji = completed(&mut composer.content, closed, &self.config.reaction_emojis);
        composer.mention = None;
        if composer.emoji.is_some() {
            return;
        }
        let before = before_cursor(&composer.content);
        let Some(typed) = before.as_deref().and_then(mentions::typed_name) else {
            return;
        };
        // Those the account follows, and whoever else it knows of.
        let follows: HashSet<&PublicKey> = self.follows.iter().flatten().collect();
        let own = self.account.as_ref().map(|account| account.public_key);
        let people = self
            .profiles
            .iter()
            .filter(|(person, _)| Some(**person) != own)
            .map(|(person, profile)| (*person, profile, follows.contains(person)));
        let found = mentions::offered(typed, people, mentions::OFFERED_MAX);
        if !found.is_empty() {
            composer.mention = Some(MentionHint { typed: typed.to_string(), found, at: 0 });
        }
    }

    /// An arrow was pressed while emoji or people are offered: mark the
    /// next of them, or the one before, around from the last to the
    /// first.
    pub fn handle_hint_step(&mut self, step: Step) {
        let Some(composer) = self.composer.as_mut() else {
            return;
        };
        if let Some(hint) = composer.emoji.as_mut() {
            hint.at = stepped(hint.at, hint.found.len(), step);
        } else if let Some(hint) = composer.mention.as_mut() {
            hint.at = stepped(hint.at, hint.found.len(), step);
        } else if let Some(hint) = composer.spell.as_mut() {
            hint.at = stepped(hint.at, hint.found.len(), step);
        }
    }

    /// One of the people offered was taken: the one at `which`, or the
    /// one marked. Their name stands where the at sign and what was typed
    /// after it were, with a space after it, and is remembered as theirs.
    fn choose_mention(&mut self, hint: &MentionHint, which: Option<usize>) {
        let Some(person) = hint.found.get(which.unwrap_or(hint.at)).copied() else {
            return;
        };
        let name = self.profiles.get(&person).and_then(|profile| profile.plain_name()).map(|name| name.into_owned());
        let Some(composer) = self.composer.as_mut() else {
            return;
        };
        // Only while it is still what is before the cursor: the text is
        // written to between its being offered and its being taken.
        let typed = format!("@{}", hint.typed);
        if !before_cursor(&composer.content).is_some_and(|before| before.ends_with(&typed)) {
            return;
        }
        let (written, mentioned) = written_for(person, name.as_deref(), &composer.mentions);
        replace_before_cursor(&mut composer.content, typed.len(), &format!("{written} "));
        if let Some(mentioned) = mentioned.filter(|mentioned| !composer.mentions.contains(mentioned)) {
            composer.mentions.push(mentioned);
        }
        composer.error = None;
    }

    /// One of the emoji offered was taken: the one at `which`, or the
    /// one marked. It stands where the colon and what was typed after it
    /// were, with a space after it, and the keyboard is in the text. Or
    /// one of the people offered was (see [`Self::choose_mention`]).
    pub fn handle_hint_choose(&mut self, which: Option<usize>) -> Task<cosmic::Action<Message>> {
        let Some(composer) = self.composer.as_mut().filter(|composer| !composer.publishing) else {
            return Task::none();
        };
        if let Some(hint) = composer.mention.take() {
            self.choose_mention(&hint, which);
            return focus(COMPOSE_EDITOR_ID.clone());
        }
        // Or one of the words offered for one the dictionary does not
        // have (see `handlers::spelling`).
        if let Some(hint) = composer.spell.take() {
            let taken = hint.found.get(which.unwrap_or(hint.at));
            if taken.is_some_and(|taken| corrected(&mut composer.content, &hint, taken)) {
                composer.error = None;
            }
            return focus(COMPOSE_EDITOR_ID.clone());
        }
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

    /// What is offered is put away, until more is typed.
    pub fn handle_hint_close(&mut self) {
        if let Some(composer) = self.composer.as_mut() {
            composer.emoji = None;
            composer.mention = None;
            composer.spell = None;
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

    #[test]
    fn somebody_taken_is_written_by_name_unless_the_name_wont_do() {
        use super::written_for;
        use crate::nostr::mentions::{self, Mentioned};
        use nostr_sdk::prelude::Keys;

        let (ann, other_ann, nameless) =
            (Keys::generate().public_key(), Keys::generate().public_key(), Keys::generate().public_key());
        // By name, remembered as theirs.
        let named = Mentioned { written: "@ann".into(), person: ann };
        assert_eq!(written_for(ann, Some("ann"), &[]), ("@ann".to_string(), Some(named.clone())));
        // Again, the same; and what the text makes of it going out.
        let known = [named.clone()];
        assert_eq!(written_for(ann, Some("ann"), &known), ("@ann".to_string(), Some(named)));
        assert_eq!(mentions::written_out("gm @ann", &known), format!("gm {}", mentions::by_key(&ann)));
        // Another of the same name, one with none, and one whose name
        // can't stand in a line: by key, with nothing to remember.
        for (person, name) in [(other_ann, Some("ann")), (nameless, None), (nameless, Some("two\nlines"))] {
            assert_eq!(written_for(person, name, &known), (mentions::by_key(&person), None));
        }
    }

    #[test]
    fn a_name_is_offered_for_while_it_is_typed_and_the_one_taken_stands_in_its_place() {
        use crate::nostr::mentions::typed_name;

        // Typed a letter at a time: what is before the cursor names
        // someone from the first letter after the at sign.
        let mut content = Content::new();
        let mut names = Vec::new();
        for c in "gm @fia".chars() {
            content.perform(Action::Edit(Edit::Insert(c)));
            names.push(before_cursor(&content).as_deref().and_then(typed_name).map(str::to_string));
        }
        let expected =
            [None, None, None, None, Some("f"), Some("fi"), Some("fia")].map(|name: Option<&str>| name.map(str::to_string));
        assert_eq!(names, expected);
        // Taken: the name, and a space, where the at sign and the
        // letters were.
        replace_before_cursor(&mut content, "@fia".len(), "@fiatjaf ");
        assert_eq!(content.text().trim_end_matches('\n'), "gm @fiatjaf ");
        assert_eq!(before_cursor(&content).as_deref().and_then(typed_name), None, "nothing is offered after it");
    }
}
