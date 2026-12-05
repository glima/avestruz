// SPDX-License-Identifier: MIT

//! Handlers for text pasted into what is being written that says where
//! it was copied from.
//!
//! A browser that copies text from a page puts the page's address on the
//! clipboard beside it, as a kind of its own that nothing takes unless it
//! asks for it ([`SOURCES`]): the text itself says nothing of where it is
//! from. So when text is pasted (see [`crate::handlers::media`], which is
//! where Ctrl+V in the composer goes), the clipboard is asked for that
//! too, and where there is one, whoever pasted is asked what they meant:
//! the text as what the page says, quoted, with the page's address under
//! it; or the text alone, as it always was pasted. Nothing is written
//! until that is answered.
//!
//! ```mermaid
//! flowchart TD
//!     paste["Ctrl+V, in the composer: text"] --> from{"Does the clipboard say which page it is from?"}
//!     from -->|"no, or the text is an address itself"| plain["Pasted, as it is"]
//!     from -->|"yes"| ask{"Asked: as a quote?"}
//!     ask -->|"Enter"| quote["Each line after a >, then the page's address"]
//!     ask -->|"Backspace"| plain
//!     ask -->|"Esc"| nothing["Nothing is pasted"]
//! ```
//!
//! A quote is what a row shows as one (see [`crate::nostr::markdown`]):
//! each line after a `>`, quiet and behind a bar, and the address on a
//! line of its own under it, where it is a link like any other. It is
//! text like the rest of what is written, to be changed or taken out
//! before it goes out; the address is shown in the question, since it is
//! the address of the page as it was open, with whatever that says.

use std::borrow::Cow;
use std::sync::Arc;

use cosmic::iced::clipboard;
use cosmic::iced::clipboard::mime::AllowedMimeTypes;
use cosmic::iced::widget::operation::focus;
use cosmic::prelude::*;
use cosmic::widget::text_editor::{Action, Edit};
use nostr_sdk::prelude::Url;

use crate::messages::Message;
use crate::state::{AppModel, PasteAs, Pasting};
use crate::views::compose::COMPOSE_EDITOR_ID;

/// The kinds a browser says the address of the page something was copied
/// from as: Firefox's, in UTF-16, and Chromium's.
const SOURCES: [&str; 2] = ["text/x-moz-url-priv", "chromium/x-source-url"];

/// How long the address of a page may be and still be taken for one.
const MAX_SOURCE_CHARS: usize = 2_000;

/// Where what is on the clipboard was copied from, as what copied it
/// says: the address of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedFrom(pub String);

impl AllowedMimeTypes for CopiedFrom {
    fn allowed() -> Cow<'static, [String]> {
        SOURCES.iter().map(|kind| (*kind).to_string()).collect()
    }
}

impl TryFrom<(Vec<u8>, String)> for CopiedFrom {
    type Error = ();

    fn try_from((bytes, _kind): (Vec<u8>, String)) -> Result<Self, Self::Error> {
        copied_from(&bytes).map(Self).ok_or(())
    }
}

/// The address `bytes` say something was copied from, if they say one:
/// of a page on the web, and nothing else. They are text in UTF-16, as
/// Firefox writes it, with or without the mark that says which end
/// first, or in UTF-8; told apart by the zero bytes that an address in
/// UTF-16 is half made of.
fn copied_from(bytes: &[u8]) -> Option<String> {
    let wide = bytes.len().is_multiple_of(2) && matches!(bytes, [0xff, 0xfe, ..] | [_, 0, ..]);
    let said = if wide {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        String::from_utf16(&units).ok()?
    } else {
        String::from_utf8(bytes.to_vec()).ok()?
    };
    let address = said.trim_start_matches('\u{feff}').trim_matches(|c: char| c.is_whitespace() || c == '\0');
    let page = Url::parse(address).ok()?;
    let on_the_web = matches!(page.scheme(), "http" | "https") && page.host_str().is_some();
    let plain = address.chars().count() <= MAX_SOURCE_CHARS && !address.chars().any(char::is_whitespace);
    (on_the_web && plain).then(|| address.to_string())
}

/// Whether `text` is worth asking about: there is something in it, and
/// it is not an address by itself, which quotes nothing.
fn quotes_something(text: &str) -> bool {
    let said = text.trim();
    !said.is_empty() && (said.contains(char::is_whitespace) || Url::parse(said).is_err())
}

/// `text`, copied from the page at `source`, as a quote of it: each of
/// its lines after a `>`, and the page's address on a line of its own
/// under them. On a line of its own, too, where it goes in the middle of
/// one (`mid_line`): what quotes starts a line.
fn as_quote(text: &str, source: &str, mid_line: bool) -> String {
    let lead = if mid_line { "\n" } else { "" };
    let lines = text.trim_matches('\n').lines().map(|line| match line.trim_end() {
        "" => ">".to_string(),
        said => format!("> {said}"),
    });
    format!("{lead}{}\n\n{source}\n", lines.collect::<Vec<_>>().join("\n"))
}

impl AppModel {
    /// Text was pasted into the composer: ask the clipboard which page
    /// it was copied from, if it says, before anything is written.
    pub(crate) fn paste_text(&self, text: String) -> Task<cosmic::Action<Message>> {
        clipboard::read_data::<CopiedFrom>().map(move |from| {
            cosmic::Action::App(Message::ComposePastedText { text: text.clone(), from: from.map(|from| from.0) })
        })
    }

    /// The clipboard said which page the text `text`, pasted into the
    /// composer, was copied from: `from`; or said nothing. With a page,
    /// it is asked whether the text is meant as a quote of it. With
    /// none, or text that quotes nothing, it is pasted as it is.
    pub fn handle_compose_pasted_text(&mut self, text: String, from: Option<String>) -> Task<cosmic::Action<Message>> {
        let Some(composer) = self.composer.as_mut().filter(|composer| !composer.publishing) else {
            return Task::none();
        };
        match from.filter(|_| quotes_something(&text) && composer.preview.is_none() && !composer.leaving) {
            Some(source) => composer.pasting = Some(Pasting { text, source }),
            None => self.handle_compose_edited(Action::Edit(Edit::Paste(Arc::new(text)))),
        }
        Task::none()
    }

    /// What was pasted is meant as `meant`: write it where the cursor
    /// is, as a quote of the page it is from or as it is, or not at all;
    /// and the keyboard is back in the text.
    pub fn handle_paste_as(&mut self, meant: PasteAs) -> Task<cosmic::Action<Message>> {
        let Some(composer) = self.composer.as_mut() else {
            return Task::none();
        };
        let Some(Pasting { text, source }) = composer.pasting.take() else {
            return Task::none();
        };
        let written = match meant {
            PasteAs::Quote => {
                // Where it goes: where what is selected starts, which
                // it takes the place of, or where the cursor is.
                let cursor = composer.content.cursor();
                let start = cursor.selection.map_or(cursor.position, |selection| {
                    let (here, there) = (cursor.position, selection);
                    if (there.line, there.column) < (here.line, here.column) { there } else { here }
                });
                Some(as_quote(&text, &source, start.column > 0))
            }
            PasteAs::Text => Some(text),
            PasteAs::Nothing => None,
        };
        if let Some(written) = written {
            self.handle_compose_edited(Action::Edit(Edit::Paste(Arc::new(written))));
        }
        focus(COMPOSE_EDITOR_ID.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{CopiedFrom, as_quote, copied_from, quotes_something};
    use cosmic::iced::clipboard::mime::AllowedMimeTypes;

    /// `said`, as Firefox writes text to the clipboard.
    fn wide(said: &str) -> Vec<u8> {
        said.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn the_page_something_was_copied_from_is_read_as_browsers_write_it() {
        assert_eq!(CopiedFrom::allowed().to_vec(), ["text/x-moz-url-priv", "chromium/x-source-url"]);
        let page = "https://example.com/a/page?of=its&own#part";
        // Firefox: UTF-16, with or without the mark, and what ends it.
        assert_eq!(copied_from(&wide(page)).as_deref(), Some(page));
        assert_eq!(copied_from(&wide(&format!("\u{feff}{page}\0"))).as_deref(), Some(page));
        // Chromium: UTF-8.
        assert_eq!(copied_from(page.as_bytes()).as_deref(), Some(page));
        assert_eq!(copied_from(format!("{page}\n").as_bytes()).as_deref(), Some(page));
        // An address that is not all in one alphabet is one all the same.
        let named = "https://exämple.com/straße";
        assert_eq!(copied_from(&wide(named)).as_deref(), Some(named));
        assert_eq!(copied_from(named.as_bytes()).as_deref(), Some(named));
        // As it was written, not as it would be written out in full.
        assert_eq!(copied_from(&wide("https://example.com")).as_deref(), Some("https://example.com"));
    }

    #[test]
    fn only_a_page_on_the_web_is_where_something_was_copied_from() {
        for other in [
            "",
            "about:reader?url=https://example.com",
            "file:///home/ana/notes.html",
            "moz-extension://0a1b/page.html",
            "javascript:alert(1)",
            "example.com/page",
            "https://",
            "https://example.com/a page",
            "https://example.com/a\nhttps://example.com/b",
        ] {
            assert_eq!(copied_from(&wide(other)), None, "{other}");
            assert_eq!(copied_from(other.as_bytes()), None, "{other}");
        }
        let long = format!("https://example.com/{}", "a".repeat(2_000));
        assert_eq!(copied_from(&wide(&long)), None);
        // Bytes that are no text.
        assert_eq!(copied_from(&[0xff, 0xfe, 0x00, 0xd8]), None);
        assert_eq!(copied_from(&[0xc3, 0x28, 0x41]), None);
    }

    #[test]
    fn text_that_is_an_address_by_itself_quotes_nothing() {
        assert!(quotes_something("This must be the place"));
        assert!(quotes_something("place"));
        assert!(quotes_something("see https://example.com/a"));
        assert!(!quotes_something("https://example.com/a"));
        assert!(!quotes_something("  https://example.com/a\n"));
        assert!(!quotes_something(" \n"));
    }

    #[test]
    fn a_quote_is_each_line_after_a_mark_and_the_page_under_them() {
        let page = "https://example.com/a";
        assert_eq!(as_quote("This must be the place", page, false), "> This must be the place\n\nhttps://example.com/a\n");
        // Several lines, with one empty between and space left at their
        // ends: every one is quoted, the empty one too, so that it is
        // one quote.
        assert_eq!(as_quote("\none  \n\n  two\n\n", page, false), "> one\n>\n>   two\n\nhttps://example.com/a\n");
        // In the middle of a line, it starts one of its own.
        assert_eq!(as_quote("one", page, true), "\n> one\n\nhttps://example.com/a\n");
    }

    #[test]
    fn a_quote_reads_as_one_where_notes_are_read() {
        use crate::nostr::content::{self, FEED_NOTE_MAX_CHARS};

        let written = format!("gm\n{}", as_quote("to be,\n\nor not", "https://example.com/hamlet", false));
        let shown = format!("{:?}", content::parse(&written, FEED_NOTE_MAX_CHARS));
        // Behind a bar, line by line, and the page a link after them.
        assert_eq!(shown.matches('\u{258e}').count(), 3, "{shown}");
        assert!(shown.contains("https://example.com/hamlet"), "{shown}");
    }
}
