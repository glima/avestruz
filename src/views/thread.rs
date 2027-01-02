// SPDX-License-Identifier: MIT

//! The thread view for Avestruz: the conversation one note is part of, in
//! reading order, in a scroller.
//!
//! Every note is under the one it answers, set in from it. The popup is
//! narrow, so only the first few answers deep are set in further; past
//! that a note keeps the place of the one above it. The note the
//! thread was opened for is picked out, and shows in full; a click on any
//! other opens that note's thread over this one.

use cosmic::Element;
use cosmic::iced::{Alignment, Background, Border, Color, Length};
use cosmic::widget::{self, button, container, text};

use crate::fl;
use crate::messages::Message;
use crate::nostr::thread::ShownRow;
use crate::state::{AppModel, ThreadState};
use crate::views::components::{
    RowSizes, VirtualList, estimated_note_height, folded_reply, folded_reply_height, list_scroller, marking, note_row,
    opening_thread, status_line,
};

/// How far an answer is set in from the note it answers, and how many
/// answers deep that goes on.
const THREAD_INDENT: f32 = 14.0;
const THREAD_MAX_INDENTS: usize = 3;

/// The gap between the line that marks an answer and the answer.
const THREAD_GUIDE_GAP: f32 = 7.0;

/// How strongly the accent colour tints the note the thread was opened
/// for, and how much room the tint has around the note. Faintly: the
/// note the keyboard is at has a bar of that colour beside it, and that
/// is this note until a key moves it.
const FOCUSED_TINT: f32 = 0.06;
const FOCUSED_PADDING: u16 = 6;
const FOCUSED_RADIUS: f32 = 6.0;

/// How tall the row `shown` of the thread `state` will be, near enough,
/// before it has been laid out, set in `sizes` in a list `width` wide.
/// A folded answer is as tall as every folded answer. An answer in full
/// that is set in is a little narrower than the estimate assumes, and so
/// sometimes a line taller: the list finds out when the row is in view.
pub fn estimated_row_height(state: &ThreadState, shown: &ShownRow, sizes: RowSizes, width: f32) -> f32 {
    match (shown.folded, state.row(shown)) {
        (Some(_), _) => folded_reply_height(sizes),
        (None, Some(row)) => estimated_note_height(&row.note, sizes, width, state.expanded.has(&row.note.id)),
        (None, None) => 0.0,
    }
}

/// `note`, the row of an answer `depth` deep, set in under what it answers
/// with a line down its left.
fn set_in<'a>(note: Element<'a, Message>, depth: usize) -> Element<'a, Message> {
    let indents = depth.min(THREAD_MAX_INDENTS);
    if indents == 0 {
        return note;
    }
    // The line is a pixel wide: with the room before it and the gap after,
    // it takes the indent.
    let before = indents as f32 * THREAD_INDENT - THREAD_GUIDE_GAP - 1.0;
    widget::Row::new()
        .push(widget::Space::new().width(before))
        .push(widget::divider::vertical::default())
        .push(note)
        .spacing(THREAD_GUIDE_GAP)
        // A row takes after its children, and the line would fill any
        // height: said after it is pushed, so the row is as tall as the note.
        .height(Length::Shrink)
        .into()
}

/// `note`, the row of the note the thread was opened for, picked out from
/// the others by a tint of the accent colour.
fn picked_out<'a>(note: Element<'a, Message>, accent: Color) -> Element<'a, Message> {
    container(note)
        .padding([0, FOCUSED_PADDING])
        .class(cosmic::theme::Container::custom(move |_theme| container::Style {
            background: Some(Background::Color(Color { a: FOCUSED_TINT, ..accent })),
            border: Border { radius: FOCUSED_RADIUS.into(), ..Default::default() },
            ..Default::default()
        }))
        .into()
}

impl AppModel {
    /// The line above the thread: the way back, what this is, and, for an
    /// account that can publish, replying to the note the thread is for.
    fn view_thread_header(&self, state: &ThreadState) -> Element<'_, Message> {
        let back = button::icon(widget::icon::from_name("go-previous-symbolic"))
            .tooltip(fl!("thread-back"))
            .on_press(Message::ClosePage);
        let title = container(text(fl!("thread-title")).size(16).font(cosmic::font::bold())).width(Length::Fill);
        let mut header = widget::Row::new().push(back).push(title);
        if self.can_publish() && state.thread.focused_row().is_some() {
            header = header.push(button::text(fl!("thread-reply")).on_press(Message::ComposeReply(state.thread.focused())));
        }
        header.spacing(8).align_y(Alignment::Center).padding([4, 12]).into()
    }

    /// The notes of `state`, in the scroller.
    fn view_thread_list<'a>(&'a self, state: &'a ThreadState) -> Element<'a, Message> {
        let context = self.row_context(&state.expanded, state.marked);
        let (accent, sizes) = (context.accent, context.sizes);
        let focused = state.thread.focused();
        let list: VirtualList<'_, ShownRow, _, Message, cosmic::Theme, cosmic::Renderer> = VirtualList::new(
            &state.shown,
            &state.heights,
            |shown: &ShownRow| shown.id,
            move |shown, width| estimated_row_height(state, shown, sizes, width),
            move |_index, shown| {
                // What is shown is put together from the thread's rows
                // whenever they change: each is one of them.
                let Some(row) = state.row(shown) else {
                    return widget::Space::new().into();
                };
                let note = match shown.folded {
                    Some(hidden) => folded_reply(&row.note, fl!("thread-folded-replies", count = hidden), &context),
                    None if shown.id == focused => picked_out(note_row(&row.note, &context), accent),
                    None => opening_thread(note_row(&row.note, &context), shown.id, &context),
                };
                set_in(marking(note, shown.id, &context), row.depth)
            },
        );

        // Said only while there are no answers: under a conversation, it
        // would be about what is already there to read.
        let mut content = widget::Column::new().push(list);
        if !state.thread.has_replies() {
            content = content.push(status_line(if state.loading { fl!("thread-loading") } else { fl!("thread-no-replies") }));
        }
        list_scroller(&state.position, content)
    }

    /// Render the thread view, of the thread `state`.
    pub fn view_thread<'a>(&'a self, state: &'a ThreadState) -> Element<'a, Message> {
        let body = if state.thread.rows().is_empty() {
            status_line(if state.loading { fl!("thread-looking") } else { fl!("thread-not-found") })
        } else {
            self.view_thread_list(state)
        };

        widget::Column::new().push(self.view_thread_header(state)).push(widget::divider::horizontal::default()).push(body).into()
    }
}

#[cfg(test)]
mod tests {
    use super::{THREAD_MAX_INDENTS, picked_out, set_in};
    use crate::images::ImageStore;
    use crate::messages::Message;
    use crate::nostr::content::{self, FEED_NOTE_MAX_CHARS};
    use crate::nostr::models::Note;
    use crate::previews::PreviewStore;
    use crate::state::Expanded;
    use crate::video::Videos;
    use crate::views::components::{Bookmarking, Reacting, RowContext, RowSizes, folded_reply, folded_reply_height, note_row};
    use cosmic::Element;
    use cosmic::iced::core::layout;
    use cosmic::iced::core::widget::Tree;
    use cosmic::iced::{Color, Size};
    use nostr_sdk::prelude::{EventId, Keys, Kind};
    use std::collections::HashMap;

    /// How tall `dress` makes the row of a note of a few lines, in a list
    /// as wide as the popup's.
    fn height(dress: impl for<'a> Fn(Element<'a, Message>) -> Element<'a, Message>) -> f32 {
        height_of(13, |note, context| dress(note_row(note, context)))
    }

    /// How tall the row `build` makes of a note of a few lines is, with
    /// notes set at `text_size`, in a list as wide as the popup's.
    fn height_of(text_size: u16, build: impl for<'a> Fn(&'a Note, &RowContext<'a>) -> Element<'a, Message>) -> f32 {
        let note = Note {
            id: EventId::from_byte_array([7; 32]),
            kind: Kind::TextNote,
            author: Keys::generate().public_key(),
            created_at: 0,
            content: content::parse("one\ntwo\nthree", FEED_NOTE_MAX_CHARS),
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
        let renderer = crate::views::components::testing::renderer();
        let (profiles, images) = (HashMap::new(), ImageStore::new(1_000_000).0);
        let previews = PreviewStore::new().0;
        let engagement = HashMap::new();
        let seen_on = HashMap::new();
        let videos = Videos::default();
        let expanded = Expanded::default();
        let context = RowContext {
            profiles: &profiles,
            images: &images,
            previews: &previews,
            videos: &videos,
            engagement: &engagement,
            seen_on: &seen_on,
            now: 0,
            accent: Color::WHITE,
            can_publish: true,
            repost_menu: None,
            share_menu: None,
            who: None,
            via: None,
            seen: None,
            reacting: Reacting::NONE,
            expanded: &expanded,
            marked: None,
            share_copied: None,
            site_opening: None,
            picture_copied: None,
            bookmarking: Bookmarking::Unavailable,
            menu_open: false,
            sizes: RowSizes::new(text_size),
        };
        let mut element = build(&note, &context);
        let mut tree = Tree::new(element.as_widget());
        let limits = layout::Limits::new(Size::ZERO, Size::new(374.0, f32::INFINITY));
        element.as_widget_mut().layout(&mut tree, &renderer, &limits).size().height
    }

    #[test]
    fn a_folded_answer_is_as_tall_as_it_is_said_to_be_whatever_is_under_it() {
        // At every size notes can be set at: the list counts on the
        // height before the row is laid out, and is never wrong.
        for text_size in [10, 13, 16, 20, 24] {
            let said = folded_reply_height(RowSizes::new(text_size));
            for hidden in [0, 1, 250] {
                let beside = || format!("+{hidden} replies");
                let measured = height_of(text_size, |note, context| folded_reply(note, beside(), context));
                assert_eq!(measured, said, "text at {text_size}, {hidden} under it");
                // Set in under what it answers, it is no taller.
                let set_in = height_of(text_size, |note, context| set_in(folded_reply(note, beside(), context), 2));
                assert_eq!(set_in, said);
            }
        }
        // And much shorter than the answer in full, which is the point.
        assert!(folded_reply_height(RowSizes::new(13)) < height(|note| note) / 2.0);
    }

    #[test]
    fn a_row_is_as_tall_set_in_or_picked_out_as_it_is_plain() {
        // The line down an answer's left is as tall as the answer, not as
        // tall as it is allowed to be.
        let plain = height(|note| note);
        assert!(plain > 50.0 && plain < 200.0, "{plain}");
        assert_eq!(height(|note| set_in(note, 1)), plain);
        assert_eq!(height(|note| set_in(note, THREAD_MAX_INDENTS + 5)), plain);
        assert_eq!(height(|note| picked_out(note, Color::WHITE)), plain);
    }
}
