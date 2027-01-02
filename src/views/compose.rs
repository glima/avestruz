// SPDX-License-Identifier: MIT

//! The composer view for Avestruz: a note, a reply or a quote being written.
//!
//! A reply shows what it answers above the text, in brief, and a quote what
//! it quotes under the text, set apart as other clients will show it. The
//! text is in
//! an editor whose state is in the app model, so a popup that closes takes
//! nothing with it. Ctrl+Enter publishes, as the button does; Cancel,
//! beside it, leaves and keeps nothing of what was written.
//!
//! Above the text, a control chooses between writing it and looking at how
//! it would show: the note as a row of a list would have it, whole, in a
//! frame that stands where the text does and scrolls when it has more than
//! there is room for (see [`crate::handlers::compose`]).
//!
//! The paperclip under the text attaches a file, which is sent to the
//! account's media servers; while it is on its way it shows under the
//! text with how far it has got, and when it is there its address goes
//! into the text.

use std::collections::HashMap;
use std::sync::LazyLock;

use cosmic::Element;
use cosmic::iced::keyboard::Key;
use cosmic::iced::keyboard::key::Named;
use cosmic::iced::widget::text::{Shaping, Wrapping};
use cosmic::iced::widget::text_editor;
use cosmic::iced::{Alignment, Border, Color, Length, Point};
use cosmic::widget::popover::{Position, popover};
use cosmic::widget::text_editor::{Binding, Catalog, KeyPress, Motion, Status, Style};
use cosmic::widget::{self, button, container, text};
use nostr_sdk::prelude::PublicKey;

use crate::fl;
use crate::helpers::{relative_time, truncate_chars, unix_now};
use crate::images::ImageStore;
use crate::messages::Message;
use crate::nostr::compose::{Highlighted, Target};
use crate::nostr::mentions;
use crate::nostr::models::{Note, Profile, display_name, short_npub};
use crate::nostr::nip05;
use crate::state::{AppModel, Composer, EmojiHint, MentionHint, PasteAs, Pasting, Preview, SpellHint, Step, Upload};
use crate::views::components::emoji_text::{self, Set};
use crate::views::components::spelled_editor::{Marker, misspelt_format, spelled_editor};
use crate::views::components::{LIST_SCROLL_ID, MENU_GAP, avatar, choices, menu_of, note_being_written};

/// The editor the text is written in.
pub static COMPOSE_EDITOR_ID: LazyLock<widget::Id> = LazyLock::new(widget::Id::unique);

/// How tall the editor is with little in it, and how tall it grows before
/// the text scrolls inside it.
const EDITOR_MIN_HEIGHT: f32 = 120.0;
/// How far in from the editor's edges its text is.
const EDITOR_PADDING: f32 = 8.0;
const EDITOR_MAX_HEIGHT: f32 = 300.0;

/// How wide each of the two choices above the text is at least: writing
/// it, and looking at how it would show.
const COMPOSE_TAB_WIDTH: u16 = 76;
/// The room between the frame what is written shows in and what it shows,
/// as the text has in its own.
const PREVIEW_PADDING: f32 = 8.0;
/// The room kept on the right of what the frame shows for the bar it
/// scrolls by.
const PREVIEW_SCROLLBAR: f32 = 8.0;
/// How much of the popup's height is not the frame's: the line above the
/// composer, the note written to, the files on their way, and the line
/// with the way to publish, with the room between them.
const AROUND_THE_PREVIEW: f32 = 280.0;

/// How much of the note replied to or quoted is shown with the text, in
/// characters, and how wide its author's picture is.
const QUOTE_MAX_CHARS: usize = 140;
const QUOTE_AVATAR_SIZE: f32 = 24.0;

/// What a note says as one line of plain text: links by their label, people
/// by their key as a note names them, which is shown as who they are
/// (see [`emoji_text::with_names`]), and line breaks as spaces. Of an
/// article, its title.
fn plain_text(note: &Note) -> String {
    // An article is stood for by what it is called.
    if let Some(title) = note.title() {
        return title.to_string();
    }
    let text: String = note.content.segments.iter().map(|segment| segment.words(&mentions::by_key)).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How the editor looks: the theme's editor, with the thin rounded border
/// its text inputs have rather than a heavy square one.
fn editor_style(theme: &cosmic::Theme, status: Status) -> Style {
    let mut style = theme.style(&<cosmic::Theme as Catalog>::default(), status);
    style.border.width = 1.0;
    style.border.radius = theme.cosmic().corner_radii.radius_s.into();
    style
}

/// How the note a quote quotes is set apart under the text: in a thin
/// rounded border, as the editor is, in the colour of the lines between
/// rows.
fn quoted_style() -> cosmic::theme::Container<'static> {
    cosmic::theme::Container::custom(|theme| {
        let cosmic = theme.cosmic();
        container::Style {
            border: Border { color: cosmic.bg_divider().into(), width: 1.0, radius: cosmic.corner_radii.radius_s.into() },
            ..container::Style::default()
        }
    })
}

/// How the text stands when a key is pressed in it, as far as what the
/// key does goes by that.
#[derive(Debug, Clone, Copy, Default)]
struct Editing {
    /// Nothing is in it: not a blank line or a space, which are
    /// something to rub out.
    empty: bool,
    /// Something is offered under the text: emoji for what is typed
    /// after a colon, people for what is typed after an at sign, or
    /// words for one the dictionary does not have.
    offered: bool,
    /// The cursor is at the start of its line, or at its end.
    line_start: bool,
    line_end: bool,
}

/// What a key that moves or rubs out as it does where a command line is
/// typed does in the editor, which has no such keys of its own: by the
/// word with Alt (B and F move, Backspace and D rub out), and with Ctrl
/// to an end of the line (E moves there, U and K rub out up to there),
/// the word before (W, Backspace) or the word after (Delete).
///
/// Rubbing out is selecting and then deleting what is selected. At the
/// end of the line there is nothing up to there to rub out, and what
/// the editor would delete instead is the line break: nothing is done.
fn command_line_binding(press: &KeyPress, editing: Editing) -> Option<Binding<Message>> {
    let (alt, ctrl) = (press.modifiers.alt(), press.modifiers.control());
    if press.modifiers.shift() || press.modifiers.logo() || alt == ctrl {
        return None;
    }
    match press.key.as_ref() {
        Key::Named(Named::Backspace) => return Some(rub_out(Motion::WordLeft, true)),
        Key::Named(Named::Delete) if ctrl => return Some(rub_out(Motion::WordRight, false)),
        _ => {}
    }
    // Whatever case it comes in: Caps Lock is no part of these.
    let letter = press.key.to_latin(press.physical_key)?.to_ascii_lowercase();
    if alt { by_the_word(letter) } else { by_the_line(letter, editing) }
}

/// Rubbing out up to where `up_to` would move the cursor, which is before
/// it or, if not `back`, after it: selecting, and deleting what is
/// selected.
fn rub_out(up_to: Motion, back: bool) -> Binding<Message> {
    Binding::Sequence(vec![Binding::Select(up_to), if back { Binding::Backspace } else { Binding::Delete }])
}

/// What a letter does with Alt, on a command line: by the word.
fn by_the_word(letter: char) -> Option<Binding<Message>> {
    match letter {
        'b' => Some(Binding::Move(Motion::WordLeft)),
        'f' => Some(Binding::Move(Motion::WordRight)),
        'd' => Some(rub_out(Motion::WordRight, false)),
        _ => None,
    }
}

/// What a letter does with Ctrl, on a command line: to an end of the
/// line, but for W, which rubs out the word before. At the end it would
/// rub out up to, nothing is done.
fn by_the_line(letter: char, editing: Editing) -> Option<Binding<Message>> {
    let nothing = || Binding::Sequence(Vec::new());
    match letter {
        'w' => Some(rub_out(Motion::WordLeft, true)),
        'e' => Some(Binding::Move(Motion::End)),
        'u' if editing.line_start => Some(nothing()),
        'u' => Some(rub_out(Motion::Home, true)),
        'k' if editing.line_end => Some(nothing()),
        'k' => Some(rub_out(Motion::End, false)),
        _ => None,
    }
}

/// What the keys do in the editor: Ctrl+Enter publishes; pasting asks
/// what is on the clipboard, which may be a file to attach and not text
/// (see [`crate::handlers::media`]); Backspace with nothing in the text
/// for it to rub out leaves the composer (see
/// [`crate::handlers::compose`]); some move and rub out as they do on a
/// command line (see [`command_line_binding`]); and the rest is the
/// editor's own.
///
/// While emoji are offered for what is typed after a colon, or people
/// for what is typed after an at sign,
/// the keys that go through a list are theirs: the arrows up and down
/// mark another, Enter or Tab takes the one marked, and Escape puts
/// them away (see [`crate::handlers::completing`]).
fn key_binding(press: KeyPress, editing: Editing) -> Option<Binding<Message>> {
    if press.key == Key::Named(Named::Enter) && press.modifiers.command() {
        return Some(Binding::Custom(Message::Publish));
    }
    // What the keys are while the keyboard is in the text, before they
    // are the editor's.
    let in_the_text = || {
        offered_binding(&press, editing.offered)
            .or_else(|| composer_binding(&press, editing.empty))
            .or_else(|| command_line_binding(&press, editing))
    };
    if matches!(press.status, Status::Focused { .. })
        && let Some(binding) = in_the_text()
    {
        return Some(binding);
    }
    // Ctrl+P is the composer's, wherever the keyboard is: nothing of the
    // text's.
    if press.modifiers.command() && matches!(press.key.as_ref(), Key::Character("p" | "P")) {
        return None;
    }
    match Binding::from_key_press(press) {
        Some(Binding::Paste) => Some(Binding::Custom(Message::ComposePaste)),
        binding => binding,
    }
}

/// While something is `offered` under the text, what the keys that go
/// through a list do: they are its.
fn offered_binding(press: &KeyPress, offered: bool) -> Option<Binding<Message>> {
    let plain = !press.modifiers.command() && !press.modifiers.alt() && !press.modifiers.shift();
    if !offered || !plain {
        return None;
    }
    let theirs = match press.key {
        Key::Named(Named::ArrowDown) => Message::HintStep(Step::Next),
        Key::Named(Named::ArrowUp) => Message::HintStep(Step::Previous),
        Key::Named(Named::Enter | Named::Tab) => Message::HintChoose(None),
        Key::Named(Named::Escape) => Message::HintClose,
        _ => return None,
    };
    Some(Binding::Custom(theirs))
}

/// The keys the composer has a use of its own for: Ctrl+. asks what the
/// word the cursor is at may have been meant to be (see
/// `handlers::spelling`), and Backspace leaves, where the text is `empty`
/// and has nothing for it to rub out.
fn composer_binding(press: &KeyPress, empty: bool) -> Option<Binding<Message>> {
    let asks = press.modifiers.control() && !press.modifiers.alt() && !press.modifiers.shift();
    if asks && matches!(press.key.as_ref(), Key::Character(".")) {
        return Some(Binding::Custom(Message::SpellSuggest(None)));
    }
    (empty && press.key == Key::Named(Named::Backspace)).then_some(Binding::Custom(Message::ComposerRubbedOut))
}

/// `shown`, which is what is being written as it would show, in the frame
/// that stands where the text does: as tall as what it holds, no shorter
/// than the text is at its shortest and no taller than `room`, past which
/// it scrolls.
fn framed<'a>(shown: Element<'a, Message>, room: f32) -> Element<'a, Message> {
    // Beside it, something as tall as the text is at its shortest and no
    // wider than nothing: the frame is never shorter than that.
    let shown = widget::Row::new()
        .push(widget::Space::new().height(Length::Fixed(EDITOR_MIN_HEIGHT - 2.0 * PREVIEW_PADDING)))
        .push(shown);
    // Room on the right for the bar it scrolls by.
    let shown =
        container(shown).padding([PREVIEW_PADDING, PREVIEW_PADDING + PREVIEW_SCROLLBAR, PREVIEW_PADDING, PREVIEW_PADDING]);
    // By the name the views' scrollers share: Page Down and Page Up
    // scroll it, where the keyboard is not in the text.
    container(widget::scrollable(shown.width(Length::Fill)).id(LIST_SCROLL_ID.clone()).height(Length::Shrink))
        .width(Length::Fill)
        .max_height(room)
        .class(quoted_style())
        .into()
}

/// Whether what was written is kept as a draft, asked of whoever pressed
/// Backspace to leave the composer, and the three answers there are, each
/// with the key that gives it.
fn view_leaving<'a>() -> Element<'a, Message> {
    let answers = widget::Row::new()
        .push(button::suggested(fl!("compose-leaving-keep")).on_press(Message::CloseComposer))
        .push(button::destructive(fl!("compose-leaving-discard")).on_press(Message::DiscardDraft))
        .push(button::text(fl!("compose-leaving-stay")).on_press(Message::ResumeComposer))
        .spacing(8)
        .align_y(Alignment::Center);
    widget::Column::new()
        .push(text(fl!("compose-leaving")).size(13).wrapping(Wrapping::WordOrGlyph))
        .push(answers)
        .spacing(8)
        .into()
}

/// How wide the list of the emoji offered for what is typed after a
/// colon is, and how large each is shown in it.
const EMOJI_HINT_WIDTH: f32 = 260.0;
const EMOJI_HINT_SIZE: u16 = 16;

/// The emoji offered for the short code that is being typed, `hint`:
/// each with the short code that names it, the likeliest first, and the
/// one Enter takes marked. A click on one takes that one.
fn view_emoji_hint(hint: &EmojiHint) -> Element<'_, Message> {
    let rows = hint.found.iter().enumerate().map(|(place, offered)| {
        let shown: Vec<Element<'_, Message>> = vec![
            text(offered.emoji).size(EMOJI_HINT_SIZE).shaping(Shaping::Advanced).into(),
            widget::Space::new().width(8).into(),
            container(text(format!(":{}:", offered.code)).size(13).wrapping(Wrapping::None))
                .width(Length::Fill)
                .clip(true)
                .into(),
        ];
        (shown, Message::HintChoose(Some(place)))
    });
    menu_of(rows, Some(hint.at), EMOJI_HINT_WIDTH)
}

/// How wide the list of the people offered for what is typed after an at
/// sign is, and how large the picture of each is in it.
const MENTION_HINT_WIDTH: f32 = 300.0;
const MENTION_HINT_AVATAR: f32 = 22.0;

/// The people offered for the name that is being typed, `hint`: each
/// with their picture, their name, and after it, quietly, what tells two
/// of the same name apart; the likeliest first, and the one Enter takes
/// marked. A click on one takes that one.
///
/// What tells them apart is the name they give at a domain, for those in
/// `follows`, and for anyone else their key cut short: nobody has checked
/// that the name at a domain is theirs, and anyone can give any, so it is
/// only shown of those the account chose to follow.
fn view_mention_hint<'a>(
    hint: &'a MentionHint,
    profiles: &'a HashMap<PublicKey, Profile>,
    follows: &[PublicKey],
    images: &'a ImageStore,
) -> Element<'a, Message> {
    let quiet: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let quiet = Color { a: 0.6, ..quiet };
    let rows = hint.found.iter().enumerate().map(|(place, person)| {
        let profile = profiles.get(person);
        let name = display_name(profiles, person);
        let picture = profile.and_then(|profile| profile.picture.as_deref());
        let claimed = profile.filter(|_| follows.contains(person)).and_then(|profile| profile.nip05.as_deref());
        let told_apart = claimed.map_or_else(|| short_npub(person), nip05::shown);
        let shown: Vec<Element<'a, Message>> = vec![
            avatar(images, picture, person, &name, MENTION_HINT_AVATAR),
            widget::Space::new().width(8).into(),
            container(emoji_text::name(profiles, images, person, 13, cosmic::font::default())).clip(true).into(),
            widget::Space::new().width(8).into(),
            container(text(told_apart).size(11).wrapping(Wrapping::None).class(cosmic::theme::Text::Color(quiet)))
                .width(Length::Fill)
                .clip(true)
                .into(),
        ];
        (shown, Message::HintChoose(Some(place)))
    });
    menu_of(rows, Some(hint.at), MENTION_HINT_WIDTH)
}

/// How wide the list of the words offered for one the dictionary does
/// not have is.
const SPELL_HINT_WIDTH: f32 = 260.0;

/// The words offered for one the dictionary does not have, `hint`: the
/// likeliest first, and the one Enter takes marked. A click on one takes
/// that one. If the dictionary has nothing like the word, the list says
/// so, and a click on that puts it away.
fn view_spell_hint(hint: &SpellHint) -> Element<'_, Message> {
    let line = |shown: String| -> Vec<Element<'_, Message>> {
        vec![container(text(shown).size(13).wrapping(Wrapping::None)).width(Length::Fill).clip(true).into()]
    };
    if hint.found.is_empty() {
        return menu_of(
            [(line(fl!("compose-spelling-none", word = hint.word.as_str())), Message::HintClose)],
            None,
            SPELL_HINT_WIDTH,
        );
    }
    let rows = hint.found.iter().enumerate().map(|(place, word)| (line(word.clone()), Message::HintChoose(Some(place))));
    menu_of(rows, Some(hint.at), SPELL_HINT_WIDTH)
}

/// How much of the address of a page text was copied from the question
/// about it shows: enough to tell which page, of an address of any length.
const PASTING_SOURCE_CHARS: usize = 120;

/// Whether what was pasted is meant as a highlight of the page it was
/// copied from, `pasting`, asked of whoever pasted it, and the three
/// answers there are, each with the key that gives it. The page's
/// address is said as it is: it is what the highlight would name.
fn view_pasting(pasting: &Pasting) -> Element<'_, Message> {
    let answers = widget::Row::new()
        .push(button::suggested(fl!("compose-pasting-highlight")).on_press(Message::PasteAs(PasteAs::Highlight)))
        .push(button::standard(fl!("compose-pasting-text")).on_press(Message::PasteAs(PasteAs::Text)))
        .push(button::text(fl!("compose-pasting-nothing")).on_press(Message::PasteAs(PasteAs::Nothing)))
        .spacing(8)
        .align_y(Alignment::Center);
    let source = truncate_chars(&pasting.source, PASTING_SOURCE_CHARS);
    widget::Column::new()
        .push(text(fl!("compose-pasting", source = source.as_ref())).size(13).wrapping(Wrapping::WordOrGlyph))
        .push(answers)
        .spacing(8)
        .into()
}

/// How much of a passage the composer shows over the text: the look at
/// how it would show has all of it.
const HIGHLIGHT_SHOWN_CHARS: usize = 400;

/// The passage a new note is about, `highlighted`, over the text: what
/// it says, behind a bar as a row shows one; the page it is from; and
/// the way to take it out, which leaves a note of its own. Not while
/// the note is on its way out (`publishing`).
fn view_highlight(highlighted: &Highlighted, publishing: bool) -> Element<'_, Message> {
    let accent: cosmic::iced::Color = cosmic::theme::active().cosmic().accent_text_color().into();
    let passage = truncate_chars(&highlighted.passage, HIGHLIGHT_SHOWN_CHARS);
    // As tall as the passage beside it, whatever that comes to. Of a
    // width that is said, not found: a row gives what fills its height
    // the height of the rest only if it knows how wide it is.
    let bar = container(widget::Space::new())
        .width(Length::Fixed(3.0))
        .height(Length::Fill)
        .style(move |_theme| container::Style { background: Some(accent.into()), ..container::Style::default() });
    let source = truncate_chars(&highlighted.source, PASTING_SOURCE_CHARS);
    let from = fl!("compose-highlight-from", source = source.as_ref());
    let said = widget::Column::new()
        .push(text(passage.into_owned()).size(13).wrapping(Wrapping::WordOrGlyph))
        .push(text(from).size(11).wrapping(Wrapping::WordOrGlyph))
        .spacing(4)
        .width(Length::Fill);
    let drop = button::icon(widget::icon::from_name("window-close-symbolic"))
        .tooltip(fl!("compose-highlight-drop"))
        .on_press_maybe((!publishing).then_some(Message::DropHighlight));
    // The bar is beside what is said alone: the way out is as tall as
    // it is, and not what the bar goes by.
    let marked = widget::Row::new().push(bar).push(said).spacing(8).height(Length::Shrink);
    container(widget::Row::new().push(marked).push(drop).spacing(8).align_y(Alignment::Start))
        .padding(8)
        .width(Length::Fill)
        .class(quoted_style())
        .into()
}

/// A file on its way to a media server: what it is called, how far it has
/// got, and the way to call it off.
fn view_upload(upload: &Upload) -> Element<'_, Message> {
    let how_far = match upload.percent() {
        Some(percent) => fl!("compose-upload-sent", percent = percent),
        None => fl!("compose-upload-preparing"),
    };
    let cancel = button::icon(widget::icon::from_name("window-close-symbolic"))
        .extra_small()
        .tooltip(fl!("compose-upload-cancel"))
        .on_press(Message::CancelUpload(upload.id));
    widget::Row::new()
        .push(widget::icon::from_name("mail-attachment-symbolic").size(14))
        // A long name is cut rather than wrapped.
        .push(container(text(upload.name.as_str()).size(12).wrapping(Wrapping::None)).width(Length::Fill).clip(true))
        .push(text(how_far).size(11).wrapping(Wrapping::None))
        .push(cancel)
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
}

impl AppModel {
    /// The line above the composer: the way back, and what is being written.
    fn view_compose_header(&self, composer: &Composer) -> Element<'_, Message> {
        let back = button::icon(widget::icon::from_name("go-previous-symbolic"))
            .tooltip(fl!("compose-back"))
            .on_press(Message::CloseComposer);
        let title = match composer.target {
            Target::Note => fl!("compose-title-note"),
            Target::Reply(_) => fl!("compose-title-reply"),
            Target::Quote(_) => fl!("compose-title-quote"),
        };
        // Two choices, one of them always made: writing it, and looking at
        // how it would show.
        let tabs = choices(&self.compose_tabs)
            .on_activate(Message::SelectComposeTab)
            .minimum_button_width(COMPOSE_TAB_WIDTH)
            .width(Length::Shrink);
        widget::Row::new()
            .push(back)
            .push(
                container(text(title).size(16).font(cosmic::font::bold()).wrapping(Wrapping::None))
                    .width(Length::Fill)
                    .clip(true),
            )
            .push(tabs)
            .spacing(8)
            .align_y(Alignment::Center)
            .padding([4, 12])
            .into()
    }

    /// The note a reply answers or a quote quotes, in brief: who wrote it,
    /// when, and how it starts.
    fn view_note_in_brief<'a>(&'a self, note: &'a Note) -> Element<'a, Message> {
        let name = display_name(&self.profiles, &note.author);
        let picture = self.profiles.get(&note.author).and_then(|profile| profile.picture.as_deref());
        let author_picture = avatar(&self.images, picture, &note.author, &name, QUOTE_AVATAR_SIZE);
        let said = plain_text(note);

        let who = widget::Row::new()
            .push(
                container(emoji_text::name(&self.profiles, &self.images, &note.author, 12, cosmic::font::bold()))
                    .width(Length::Fill)
                    .clip(true),
            )
            .push(text(relative_time(unix_now(), note.created_at)).size(11).wrapping(Wrapping::None))
            .spacing(8)
            .align_y(Alignment::Center);
        let body = widget::Column::new()
            .push(who)
            .push({
                // With the emoji of the note's own that it names, and
                // whoever it names each in a pill.
                let said = mentions::cut(&said, QUOTE_MAX_CHARS);
                let set = Set {
                    size: 12,
                    font: cosmic::font::default(),
                    color: None,
                    wrapping: Wrapping::WordOrGlyph,
                    width: Length::Shrink,
                };
                emoji_text::with_names(&said, &note.content.emoji(), &self.profiles, &self.images, set)
                    .unwrap_or_else(|| text(said.into_owned()).size(12).wrapping(Wrapping::WordOrGlyph).into())
            })
            .spacing(2)
            .width(Length::Fill);
        widget::Row::new().push(author_picture).push(body).spacing(8).into()
    }

    /// What is being written as it would show once it is out, where the
    /// text is while it is written: who writes it and all it says, as a
    /// row of a list would have it, in a frame the size of what it holds,
    /// no smaller than the text's and no taller than the popup has room
    /// for, past which it scrolls. With nothing written, it says so.
    fn view_preview<'a>(&'a self, preview: &'a Preview) -> Element<'a, Message> {
        let context = self.row_context(&preview.expanded, None);
        let said = &preview.note.content;
        let nothing = said.segments.is_empty() && said.images.is_empty() && said.videos.is_empty() && said.quotes.is_empty();
        let shown: Element<'a, Message> = if nothing {
            text(fl!("compose-preview-empty")).size(13).into()
        } else {
            note_being_written(&preview.note, &context)
        };
        framed(shown, (self.popup_max_height() - AROUND_THE_PREVIEW).max(EDITOR_MIN_HEIGHT))
    }

    /// The text being written, or in its place how it would show while
    /// that is looked at; and under it, what is offered for what is typed.
    fn view_compose_editor<'a>(&'a self, composer: &'a Composer, placeholder: String) -> Element<'a, Message> {
        // Not a blank line or a space: those are something to rub out.
        let empty = composer.content.text().is_empty();
        // Asked whether it is kept as a draft, or what was pasted is
        // meant as, the text is not written to: the keys are the
        // answer's. Nor is it while how it would show is looked at.
        let asked = composer.leaving || composer.pasting.is_some();
        // The emoji offered for what is typed after a colon, or the
        // people for what is typed after an at sign, while the text is
        // what is written to.
        let written_to = !asked && composer.preview.is_none();
        let hint = composer.emoji.as_ref().filter(|_| written_to);
        let naming = composer.mention.as_ref().filter(|_| written_to);
        let spelling = composer.spell.as_ref().filter(|_| written_to);
        let offered = hint.is_some() || naming.is_some() || spelling.is_some();
        // Where the cursor is on its line, for the keys that rub out up
        // to an end of it.
        let at = composer.content.cursor().position;
        let line_end = composer.content.line(at.line).is_none_or(|line| at.column >= line.text.len());
        let editing = Editing { empty, offered, line_start: at.column == 0, line_end };
        let editor = text_editor(&composer.content)
            .id(COMPOSE_EDITOR_ID.clone())
            .placeholder(placeholder)
            .key_binding(move |press| key_binding(press, editing))
            .style(editor_style)
            .size(14)
            .padding(EDITOR_PADDING)
            .wrapping(Wrapping::WordOrGlyph)
            .min_height(EDITOR_MIN_HEIGHT)
            .max_height(EDITOR_MAX_HEIGHT);
        let editor = if asked { editor } else { editor.on_action(Message::ComposeEdited) };
        // The words the dictionary does not have are marked, and a right
        // click on one asks what it may have been meant to be. The
        // editor's own menu would be a popup of its own, over a popup.
        let marks = composer.spelt.as_ref().map(|spelt| spelt.marks.clone()).unwrap_or_default();
        let editor = editor.highlight_with::<Marker>(marks, misspelt_format);
        let asks = |at| Message::SpellSuggest(Some(at));
        let editor = spelled_editor(editor, EDITOR_PADDING, (!asked).then_some(asks));
        // In its place, how it would show, while that is looked at.
        let editor: Element<'_, Message> = match &composer.preview {
            Some(preview) => self.view_preview(preview),
            None => editor.into(),
        };
        // The emoji offered open under the text, from its left edge,
        // over what is under it: they take no room, so nothing under
        // the text moves as they come and go.
        let under = popover(widget::Space::new().width(Length::Fill)).position(Position::Point(Point::new(0.0, MENU_GAP)));
        let under = match (hint, naming, spelling) {
            (Some(hint), _, _) => under.popup(view_emoji_hint(hint)),
            (None, Some(naming), _) => {
                under.popup(view_mention_hint(naming, &self.profiles, self.follows.as_deref().unwrap_or_default(), &self.images))
            }
            (None, None, Some(spelling)) => under.popup(view_spell_hint(spelling)),
            (None, None, None) => under,
        };
        widget::Column::new().push(editor).push(under).into()
    }

    /// What is under the text: the way to attach a file, how much is
    /// written, the way out that keeps nothing, and the way to publish,
    /// which says `publish` and is there while there is something to
    /// publish and no file is still on its way (`uploading`).
    fn view_compose_footer(&self, composer: &Composer, publish: String, uploading: bool) -> Element<'_, Message> {
        let written = composer.content.text().trim().chars().count();
        // A quote needs nothing said: the note quoted is something to
        // publish. Nor does a passage from a page: it is what is
        // published, with or without anything said of it.
        let said = written > 0 || matches!(composer.target, Target::Quote(_)) || composer.highlight.is_some();
        // Nor does anything go out while a file attached to it is still
        // on its way.
        let can_publish = said && !composer.publishing && self.nostr.is_some() && !uploading;
        let publish_label = if composer.publishing { fl!("compose-publishing") } else { publish };
        let attach = button::icon(widget::icon::from_name("mail-attachment-symbolic"))
            .tooltip(fl!("compose-attach"))
            .on_press_maybe((!composer.publishing && !self.media.picking).then_some(Message::AttachMedia));
        // The way out that keeps nothing: what rubbing out all that was
        // written and then leaving comes to. Not while it is on its way
        // out: there is no calling that back.
        let cancel = button::standard(fl!("compose-cancel"))
            .tooltip(fl!("compose-cancel-tip"))
            .on_press_maybe((!composer.publishing).then_some(Message::DiscardDraft));
        widget::Row::new()
            .push(attach)
            .push(
                container(text(fl!("compose-count", count = written)).size(11).wrapping(Wrapping::None))
                    .width(Length::Fill)
                    .clip(true),
            )
            .push(cancel)
            .push(text(fl!("compose-shortcut")).size(11).wrapping(Wrapping::None))
            .push(button::suggested(publish_label).on_press_maybe(can_publish.then_some(Message::Publish)))
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
    }

    /// Render the composer. With nothing being written there is nothing to
    /// show but what is under it.
    pub fn view_compose(&self) -> Element<'_, Message> {
        let Some(composer) = &self.composer else {
            return self.view_feed();
        };
        let (placeholder, publish) = match composer.target {
            Target::Note if composer.highlight.is_some() => (fl!("compose-placeholder-highlight"), fl!("compose-publish")),
            Target::Note => (fl!("compose-placeholder-note"), fl!("compose-publish")),
            Target::Reply(_) => (fl!("compose-placeholder-reply"), fl!("compose-reply")),
            Target::Quote(_) => (fl!("compose-placeholder-quote"), fl!("compose-publish")),
        };
        let editor = self.view_compose_editor(composer, placeholder);
        let uploads: Vec<&Upload> = self.uploads_for(composer.target).collect();

        let mut body = widget::Column::new().spacing(8).padding([8, 12]).width(Length::Fill);
        match &composer.about {
            Some(quoted) if matches!(composer.target, Target::Quote(_)) => {
                let quoted = container(self.view_note_in_brief(quoted)).padding(8).width(Length::Fill).class(quoted_style());
                body = body.push(editor).push(quoted);
            }
            Some(answered) => body = body.push(self.view_note_in_brief(answered)).push(editor),
            // The passage a new note is about is over what is said of
            // it; where how it would show is looked at, it is in that.
            None => {
                let passage = composer.highlight.as_ref().filter(|_| composer.preview.is_none());
                body = body.push_maybe(passage.map(|passage| view_highlight(passage, composer.publishing))).push(editor);
            }
        }
        // The question is asked where the way to publish was: nothing
        // goes out while leaving is being thought about.
        let under = match &composer.pasting {
            Some(pasting) => view_pasting(pasting),
            None if composer.leaving => view_leaving(),
            None => self.view_compose_footer(composer, publish, !uploads.is_empty()),
        };
        for upload in uploads {
            body = body.push(view_upload(upload));
        }
        if let Some(error) = &composer.error {
            body = body.push(text(error.as_str()).size(12).class(cosmic::theme::Text::Accent).wrapping(Wrapping::WordOrGlyph));
        }
        body = body.push(under);

        widget::Column::new()
            .push(self.view_compose_header(composer))
            .push(widget::divider::horizontal::default())
            .push(body)
            .into()
    }
}

#[cfg(test)]
mod tests {
    /// What the editor makes of `key`, pressed with `modifiers` while the
    /// keyboard is in it, with emoji `offered` or not: the message it
    /// sends in place of what the key does to the text, if it sends one.
    fn bound(
        key: cosmic::iced::keyboard::Key,
        modifiers: cosmic::iced::keyboard::Modifiers,
        offered: bool,
    ) -> Option<crate::messages::Message> {
        use cosmic::widget::text_editor::{Binding, KeyPress, Status};
        let press = KeyPress {
            key: key.clone(),
            modified_key: key,
            physical_key: cosmic::iced::keyboard::key::Physical::Unidentified(
                cosmic::iced::keyboard::key::NativeCode::Unidentified,
            ),
            modifiers,
            text: None,
            status: Status::Focused { is_hovered: false },
        };
        match super::key_binding(press, super::Editing { offered, ..super::Editing::default() }) {
            Some(Binding::Custom(message)) => Some(message),
            _ => None,
        }
    }

    /// Do to `content` what `binding` says, as the editor would.
    fn apply(binding: cosmic::widget::text_editor::Binding<Message>, content: &mut cosmic::widget::text_editor::Content) {
        use cosmic::widget::text_editor::{Action, Binding, Edit};
        match binding {
            Binding::Sequence(bindings) => bindings.into_iter().for_each(|binding| apply(binding, content)),
            Binding::Move(motion) => content.perform(Action::Move(motion)),
            Binding::Select(motion) => content.perform(Action::Select(motion)),
            Binding::Backspace => content.perform(Action::Edit(Edit::Backspace)),
            Binding::Delete => content.perform(Action::Edit(Edit::Delete)),
            Binding::Insert(c) => content.perform(Action::Edit(Edit::Insert(c))),
            other => panic!("nothing these keys do: {other:?}"),
        }
    }

    #[test]
    fn the_keys_of_a_command_line_move_and_rub_out_by_the_word_and_to_the_ends_of_the_line() {
        use cosmic::iced::keyboard::key::Named;
        use cosmic::iced::keyboard::{Key, Modifiers};
        use cosmic::widget::text_editor::{Action, Binding, Content, KeyPress, Motion, Status};

        // What `key`, pressed with `modifiers`, makes of `text` with the
        // cursor after its first `at` characters, on its first line.
        let pressed = |text: &str, at: usize, key: Key, modifiers: Modifiers| -> (String, String) {
            let mut content = Content::with_text(text);
            content.perform(Action::Move(Motion::DocumentStart));
            for _ in 0..at {
                content.perform(Action::Move(Motion::Right));
            }
            let position = content.cursor().position;
            let line_end = content.line(position.line).is_none_or(|line| position.column >= line.text.len());
            let editing = super::Editing { empty: false, offered: false, line_start: position.column == 0, line_end };
            let press = KeyPress {
                key: key.clone(),
                modified_key: key,
                physical_key: cosmic::iced::keyboard::key::Physical::Unidentified(
                    cosmic::iced::keyboard::key::NativeCode::Unidentified,
                ),
                modifiers,
                text: None,
                status: Status::Focused { is_hovered: false },
            };
            match super::key_binding(press, editing) {
                Some(binding @ (Binding::Sequence(_) | Binding::Move(_))) => apply(binding, &mut content),
                other => panic!("not a key of a command line: {other:?}"),
            }
            // What is left, and what a letter typed next comes after.
            content.perform(Action::Edit(cosmic::widget::text_editor::Edit::Insert('|')));
            let text = content.text();
            let (before, after) = text.trim_end_matches('\n').split_once('|').unwrap();
            (before.to_string(), after.to_string())
        };
        let letter = |letter: &str| Key::Character(letter.into());
        let named = Key::Named;
        let whole = |(before, after): (String, String)| format!("{before}{after}");
        let text = "one two three\nfour";
        let end_of_two = "one two".len();

        // By the word: Alt+Backspace, Ctrl+Backspace and Ctrl+W rub out
        // the one before the cursor, Alt+D and Ctrl+Delete the one after.
        for (key, modifiers) in [
            (named(Named::Backspace), Modifiers::ALT),
            (named(Named::Backspace), Modifiers::CTRL),
            (letter("w"), Modifiers::CTRL),
        ] {
            assert_eq!(pressed(text, end_of_two, key, modifiers), ("one ".to_string(), " three\nfour".to_string()));
        }
        for (key, modifiers) in [(letter("d"), Modifiers::ALT), (named(Named::Delete), Modifiers::CTRL)] {
            assert_eq!(whole(pressed(text, "one ".len(), key, modifiers)), "one  three\nfour");
        }
        // Alt+B and Alt+F move by it, whatever case the letter comes in.
        assert_eq!(pressed(text, end_of_two, letter("b"), Modifiers::ALT).0, "one ");
        assert_eq!(pressed(text, end_of_two, letter("B"), Modifiers::ALT).0, "one ");
        assert_eq!(pressed(text, "one ".len(), letter("f"), Modifiers::ALT).0, "one two");
        // To the ends of the line: Ctrl+E goes to its end, Ctrl+U rubs
        // out what is before the cursor on it and Ctrl+K what is after.
        assert_eq!(pressed(text, 2, letter("e"), Modifiers::CTRL), ("one two three".to_string(), "\nfour".to_string()));
        assert_eq!(pressed(text, end_of_two, letter("u"), Modifiers::CTRL), (String::new(), " three\nfour".to_string()));
        assert_eq!(pressed(text, end_of_two, letter("k"), Modifiers::CTRL), ("one two".to_string(), "\nfour".to_string()));
        // At that end of the line there is nothing to rub out, and the
        // line break is not it.
        assert_eq!(whole(pressed(text, "one two three".len(), letter("k"), Modifiers::CTRL)), text);
        assert_eq!(whole(pressed(text, "one two three\n".len(), letter("u"), Modifiers::CTRL)), text);
    }

    #[test]
    fn the_keys_the_text_keeps_are_not_those_of_a_command_line() {
        use cosmic::iced::keyboard::key::Named;
        use cosmic::iced::keyboard::{Key, Modifiers};
        use cosmic::widget::text_editor::{Binding, KeyPress, Status};

        let bound = |key: Key, modifiers: Modifiers, text: Option<&str>, focused: bool| {
            let press = KeyPress {
                key: key.clone(),
                modified_key: key,
                physical_key: cosmic::iced::keyboard::key::Physical::Unidentified(
                    cosmic::iced::keyboard::key::NativeCode::Unidentified,
                ),
                modifiers,
                text: text.map(Into::into),
                status: if focused { Status::Focused { is_hovered: false } } else { Status::Active },
            };
            super::key_binding(press, super::Editing::default())
        };
        let letter = |letter: &str| Key::Character(letter.into());
        // A letter typed, a plain Backspace, and Ctrl+A, which selects
        // everything, are what they were.
        assert!(matches!(bound(letter("b"), Modifiers::empty(), Some("b"), true), Some(Binding::Insert('b'))));
        assert!(matches!(bound(Key::Named(Named::Backspace), Modifiers::empty(), None, true), Some(Binding::Backspace)));
        assert!(matches!(bound(letter("a"), Modifiers::CTRL, None, true), Some(Binding::SelectAll)));
        // With Shift as well, or with both Alt and Ctrl, which is how
        // some keyboards type a third letter on a key, they are no
        // command.
        assert!(!matches!(bound(letter("b"), Modifiers::ALT | Modifiers::SHIFT, None, true), Some(Binding::Move(_))));
        assert!(!matches!(bound(letter("w"), Modifiers::ALT | Modifiers::CTRL, None, true), Some(Binding::Sequence(_))));
        // Nor while the keyboard is not in the text.
        assert!(bound(letter("w"), Modifiers::CTRL, None, false).is_none());
        // Backspace in a text with nothing in it leaves, whatever is
        // held with it.
        let empty = super::Editing { empty: true, ..super::Editing::default() };
        let press = |modifiers: Modifiers| KeyPress {
            key: Key::Named(Named::Backspace),
            modified_key: Key::Named(Named::Backspace),
            physical_key: cosmic::iced::keyboard::key::Physical::Unidentified(
                cosmic::iced::keyboard::key::NativeCode::Unidentified,
            ),
            modifiers,
            text: None,
            status: Status::Focused { is_hovered: false },
        };
        for modifiers in [Modifiers::empty(), Modifiers::ALT, Modifiers::CTRL] {
            assert!(matches!(super::key_binding(press(modifiers), empty), Some(Binding::Custom(Message::ComposerRubbedOut))));
        }
    }

    #[test]
    fn while_emoji_are_offered_the_keys_that_go_through_a_list_are_theirs() {
        use crate::messages::Message;
        use crate::state::Step;
        use cosmic::iced::keyboard::key::Named;
        use cosmic::iced::keyboard::{Key, Modifiers};

        let plain = Modifiers::empty();
        let pressed = |named: Named, offered: bool| bound(Key::Named(named), plain, offered);
        assert!(matches!(pressed(Named::ArrowDown, true), Some(Message::HintStep(Step::Next))));
        assert!(matches!(pressed(Named::ArrowUp, true), Some(Message::HintStep(Step::Previous))));
        assert!(matches!(pressed(Named::Enter, true), Some(Message::HintChoose(None))));
        assert!(matches!(pressed(Named::Tab, true), Some(Message::HintChoose(None))));
        assert!(matches!(pressed(Named::Escape, true), Some(Message::HintClose)));
        // With none offered they are the text's, as ever.
        for named in [Named::ArrowDown, Named::ArrowUp, Named::Enter, Named::Tab, Named::Escape] {
            assert!(pressed(named, false).is_none(), "{named:?}");
        }
        // Ctrl+Enter publishes either way, and an arrow held with Shift
        // still selects.
        for offered in [false, true] {
            assert!(matches!(bound(Key::Named(Named::Enter), Modifiers::CTRL, offered), Some(Message::Publish)));
            assert!(bound(Key::Named(Named::ArrowDown), Modifiers::SHIFT, offered).is_none());
        }
        // The other keys go on writing.
        assert!(pressed(Named::ArrowLeft, true).is_none());
        assert!(pressed(Named::Backspace, true).is_none());
    }

    #[test]
    fn ctrl_and_a_full_stop_ask_what_the_word_at_the_cursor_may_have_been_meant_to_be() {
        use crate::messages::Message;
        use cosmic::iced::keyboard::{Key, Modifiers};

        let stop = || Key::Character(".".into());
        for offered in [false, true] {
            assert!(matches!(bound(stop(), Modifiers::CTRL, offered), Some(Message::SpellSuggest(None))));
        }
        // A full stop alone is one, and with anything more held it is
        // nothing of this.
        assert!(bound(stop(), Modifiers::empty(), false).is_none());
        assert!(bound(stop(), Modifiers::CTRL | Modifiers::SHIFT, false).is_none());
        assert!(bound(stop(), Modifiers::CTRL | Modifiers::ALT, false).is_none());
    }

    use super::{EDITOR_MIN_HEIGHT, framed, plain_text};
    use crate::messages::Message;
    use crate::nostr::content::{self, FEED_NOTE_MAX_CHARS};
    use crate::nostr::models::Note;
    use cosmic::iced::core::widget::Tree;
    use cosmic::iced::core::{Length, Size, layout};
    use nostr_sdk::prelude::{EventId, Keys, Kind, ToBech32};

    #[test]
    fn the_frame_of_what_is_written_is_as_tall_as_what_it_holds_within_its_bounds() {
        let renderer = crate::views::components::testing::renderer();
        // How tall the frame is around something `tall`, with `room` to
        // be at most.
        let framing = |tall: f32, room: f32| {
            let held: cosmic::Element<'_, Message> = cosmic::widget::Space::new().width(Length::Fill).height(tall).into();
            let mut frame = framed(held, room);
            let mut tree = Tree::new(frame.as_widget());
            let limits = layout::Limits::new(Size::ZERO, Size::new(600.0, 2_000.0));
            let laid_out = frame.as_widget_mut().layout(&mut tree, &renderer, &limits).size();
            assert_eq!(laid_out.width, 600.0, "as wide as the composer");
            laid_out.height
        };

        // Never shorter than the text is with little in it: the way to
        // publish does not come up under a short note.
        assert_eq!(framing(10.0, 500.0), EDITOR_MIN_HEIGHT);
        // As tall as what it holds, with the room around that.
        assert_eq!(framing(200.0, 500.0), 216.0);
        // And no taller than there is room for: the rest is scrolled to.
        assert_eq!(framing(900.0, 500.0), 500.0);
    }

    #[test]
    fn a_note_in_brief_is_one_line_with_labels_and_those_it_names_by_key() {
        let friend = Keys::generate().public_key();
        let said = format!("gm nostr:{}\n\nsee https://www.example.com/a/page?x=1  #nostr", friend.to_bech32().unwrap());
        let note = Note {
            id: EventId::from_byte_array([7; 32]),
            kind: Kind::TextNote,
            author: Keys::generate().public_key(),
            created_at: 0,
            content: content::parse(&said, FEED_NOTE_MAX_CHARS),
            reply_to: None,
            quoted: Vec::new(),
            repost: None,
            client: None,
            work: None,
            article: None,
            site: None,
            sites: Vec::new(),
            apps: Vec::new(),
            streams: Vec::new(),
        };
        // Whoever it names stays named by key: that is what is shown as
        // their pill, where the line is.
        let named = format!("nostr:{}", friend.to_bech32().unwrap());
        assert_eq!(plain_text(&note), format!("gm {named} see example.com/a/page #nostr"));
    }
}
