// SPDX-License-Identifier: MIT

//! A small menu that opens under what was pressed: what can be done to
//! pass a note on, what the cog above the feed offers, how fast a video
//! plays.

use cosmic::Element;
use cosmic::iced::Length;
use cosmic::iced::widget::text::Wrapping;
use cosmic::widget::button::Catalog;
use cosmic::widget::menu::menu_button;
use cosmic::widget::{self, container, icon, text};

use crate::messages::Message;

/// How wide a menu of a word or two each is, the room around what a
/// menu offers, and the gap between what was pressed and the menu.
pub const MENU_WIDTH: f32 = 160.0;
const MENU_PADDING: u16 = 4;
pub const MENU_GAP: f32 = 2.0;

/// The size of a menu's pictures and of its text, the gap between the
/// two, and the room a menu's button keeps at either side of what is in
/// it.
const MENU_ICON_SIZE: u16 = 16;
const MENU_TEXT_SIZE: u16 = 14;
const MENU_ICON_GAP: u16 = 8;
const MENU_BUTTON_PADDING: f32 = 16.0;

/// How much room the name of something has in a menu `width` wide,
/// beside its picture: a name is one line, and one longer than this is
/// cut short.
pub fn menu_label_width(width: f32) -> f32 {
    width - 2.0 * (f32::from(MENU_PADDING) + MENU_BUTTON_PADDING) - f32::from(MENU_ICON_SIZE + MENU_ICON_GAP)
}

/// What something in a menu is called, in one line.
fn label<'a>(name: String) -> Element<'a, Message> {
    text(name).size(MENU_TEXT_SIZE).wrapping(Wrapping::None).into()
}

/// How tall one thing a menu offers is, at most.
const MENU_ITEM_HEIGHT: f32 = 36.0;

/// How tall a menu that offers `items` things is, at most: the room it
/// needs under what was pressed to show all of them.
pub fn menu_height(items: usize) -> f32 {
    f32::from(MENU_PADDING) * 2.0 + MENU_ITEM_HEIGHT * items as f32
}

/// A menu of `choices`, one under the other, `width` wide: each what it
/// is called, whether it is the one chosen now, which is ticked, and what
/// choosing it does.
pub fn choice_menu<'a>(choices: impl IntoIterator<Item = (String, bool, Message)>, width: f32) -> Element<'a, Message> {
    let choices = choices.into_iter().fold(widget::Column::new(), |choices, (label, chosen, on_press)| {
        let tick: Element<'a, Message> = if chosen {
            icon::from_name("object-select-symbolic").size(MENU_ICON_SIZE).into()
        } else {
            widget::Space::new().width(MENU_ICON_SIZE).into()
        };
        let choice = menu_button(vec![tick, widget::Space::new().width(MENU_ICON_GAP).into(), self::label(label)]);
        choices.push(choice.on_press(on_press))
    });
    container(choices).padding(MENU_PADDING).width(Length::Fixed(width)).class(cosmic::theme::Container::Dropdown).into()
}

/// A menu of `items`, one under the other, `width` wide: each a picture,
/// what it is called, and what choosing it does. One that does nothing
/// shows, and can't be chosen.
pub fn menu<'a>(items: impl IntoIterator<Item = (icon::Handle, String, Option<Message>)>, width: f32) -> Element<'a, Message> {
    menu_at(items, None, width)
}

/// How an item of a menu looks while the keyboard is at it: as one the
/// pointer is over, wherever the pointer is.
fn at_the_keys() -> cosmic::theme::Button {
    use cosmic::theme::Button::MenuItem;
    cosmic::theme::Button::Custom {
        active: Box::new(|focused, theme| theme.hovered(focused, false, &MenuItem)),
        hovered: Box::new(|focused, theme| theme.hovered(focused, false, &MenuItem)),
        pressed: Box::new(|focused, theme| theme.pressed(focused, false, &MenuItem)),
        disabled: Box::new(|theme| theme.disabled(&MenuItem)),
    }
}

/// As [`menu`], with the keyboard at the item that is `at` in `items`, if
/// it is at one: that item is shown as one the pointer is over.
pub fn menu_at<'a>(
    items: impl IntoIterator<Item = (icon::Handle, String, Option<Message>)>,
    at: Option<usize>,
    width: f32,
) -> Element<'a, Message> {
    let items = items.into_iter().enumerate().fold(widget::Column::new(), |items, (place, (picture, label, on_press))| {
        let item = menu_button(vec![
            icon::icon(picture).size(MENU_ICON_SIZE).into(),
            widget::Space::new().width(MENU_ICON_GAP).into(),
            self::label(label),
        ]);
        let item = if at == Some(place) { item.class(at_the_keys()) } else { item };
        items.push(item.on_press_maybe(on_press))
    });
    container(items).padding(MENU_PADDING).width(Length::Fixed(width)).class(cosmic::theme::Container::Dropdown).into()
}

/// A menu of `rows`, one under the other, `width` wide: each what it
/// shows, set in a line, and what choosing it does. The keyboard is at
/// the one that is `at`, which is shown as one the pointer is over.
pub fn menu_of<'a>(
    rows: impl IntoIterator<Item = (Vec<Element<'a, Message>>, Message)>,
    at: Option<usize>,
    width: f32,
) -> Element<'a, Message> {
    let rows = rows.into_iter().enumerate().fold(widget::Column::new(), |rows, (place, (shown, on_press))| {
        let row = menu_button(shown);
        let row = if at == Some(place) { row.class(at_the_keys()) } else { row };
        rows.push(row.on_press(on_press))
    });
    container(rows).padding(MENU_PADDING).width(Length::Fixed(width)).class(cosmic::theme::Container::Dropdown).into()
}

#[cfg(test)]
pub(crate) mod testing {
    use super::{Message, label};
    use cosmic::Element;
    use cosmic::iced::Size;
    use cosmic::iced::core::layout;
    use cosmic::iced::core::widget::Tree;

    /// How wide `name` is as a menu sets it, in one line.
    pub(crate) fn label_width(name: &str) -> f32 {
        let renderer = crate::views::components::testing::renderer();
        let mut element: Element<'_, Message> = label(name.to_string());
        let mut tree = Tree::new(element.as_widget());
        let limits = layout::Limits::new(Size::ZERO, Size::new(f32::INFINITY, f32::INFINITY));
        element.as_widget_mut().layout(&mut tree, &renderer, &limits).size().width
    }
}
