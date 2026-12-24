// SPDX-License-Identifier: MIT

//! What the views share: the virtual list, the note row, the cards under a
//! note.
//!
//! Most of what is on screen is a list of notes, and a note's row is
//! most of these put together:
//!
//! ```mermaid
//! flowchart TB
//!     subgraph scroller["The scroller, with its ScrollPosition first"]
//!         subgraph list["VirtualList: only the rows in view are built"]
//!             subgraph row["note_row: one note"]
//!                 direction TB
//!                 head["avatar, name, when"]
//!                 text["What it says: text, links, mentions"]
//!                 media["media_placeholder: its pictures, their room held"]
//!                 video["video_box: its videos, played where they are"]
//!                 quote["quoted_note: a card, and a card in it"]
//!                 preview["link_preview: a card for the page it links to"]
//!                 actions["Reply, repost (menu), react (emoji), zap, share link, bookmark, relays seen on"]
//!                 head --- text --- media --- video --- quote --- preview --- actions
//!             end
//!         end
//!     end
//! ```

pub mod app_card;
pub mod article;
pub mod avatar;
pub mod badge;
pub mod card;
pub mod chip;
pub mod constants;
pub mod emoji_text;
pub mod folded_reply;
pub mod icons;
pub mod link_preview;
pub mod mark_bar;
pub mod media_placeholder;
pub mod menu;
pub mod note_row;
pub mod notification_row;
pub mod picture;
pub mod qr_code;
pub mod quoted_note;
pub mod reaction_menu;
pub mod scroll_position;
pub mod site_card;
pub mod spelled_editor;
pub mod status_line;
pub mod stream_card;
pub mod table_grid;
pub mod video_box;
pub mod virtual_list;

pub use avatar::{avatar, round_picture};
pub use badge::{count_badge, dot_badge};
pub use card::{CARD_BORDER, CARD_RADIUS, card_style};
pub use chip::{chip, choices};
pub use constants::{
    LIST_MAX_WIDTH, LIST_PADDING_LEFT, LIST_PADDING_RIGHT, LIST_SCROLL_ID, POPUP_MAX_HEIGHT_UNMEASURED, POPUP_MAX_WIDTH,
    POPUP_MIN_HEIGHT, POPUP_MIN_WIDTH,
};
pub use folded_reply::{folded_reply, folded_reply_height};
pub use icons::{
    app_icon, at_icon, bell_icon, bookmark_icon, code_icon, fold_icon, like_icon, link_icon, relays_icon, reply_icon,
    repost_icon, shield_icon, skip_icon, zap_icon,
};
pub use link_preview::{link_preview, link_preview_height};
pub use mark_bar::Marked;
pub use media_placeholder::{MediaPlaceholder, shown_size, spinner, waiting};
pub use menu::{MENU_GAP, MENU_WIDTH, choice_menu, menu, menu_at, menu_height, menu_label_width, menu_of};
pub use note_row::{
    Bookmarking, Reacting, RowContext, RowSizes, estimated_note_height, link_line, marking, note_being_written, note_row,
    note_said, opening_thread, said_copied,
};
pub use notification_row::{Showing, estimated_notification_height, notification_row};
pub use picture::{Picture, strip_picture};
pub use qr_code::{qr_code, qr_picture};
pub use quoted_note::{quote_link, quoted_note, quoted_note_height};
pub use reaction_menu::{emoji_search_id, reaction_menu};
pub use scroll_position::{PlaceInScroller, Restoring, ScrollPosition, list_scroller, list_scroller_holding, page_scroller};
pub use site_card::{own_site_card, site_card, site_card_height};
pub use status_line::status_line;
pub use stream_card::{stream_card, stream_card_height};
pub use table_grid::TableGrid;
pub use video_box::{sound_box, sound_height, video_box, video_height};
pub use virtual_list::{Held, RowHeights, VirtualList, hold};

/// What the tests of the views are run with.
#[cfg(test)]
pub(crate) mod testing {
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use cosmic::iced::core::renderer::Headless;

    /// The renderer rows are laid out by in tests: the CPU one, whichever
    /// the program is built to draw with, and with no window to draw in.
    pub(crate) fn renderer() -> cosmic::Renderer {
        let made = pin!(<cosmic::Renderer as Headless>::new(cosmic::iced::Font::default(), 14.0.into(), Some("tiny-skia")));
        // Making it waits for nothing: it is there at the first asking.
        match made.poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(Some(renderer)) => renderer,
            _ => panic!("the CPU renderer is always to be had"),
        }
    }
}
