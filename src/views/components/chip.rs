// SPDX-License-Identifier: MIT

//! A small choice button: one of a few things to choose between. And the
//! choices that stand joined in one control, one of them always made.

use cosmic::Element;
use cosmic::widget::segmented_button::{self, HorizontalSegmentedButton, SingleSelectModel, StyleSheet};
use cosmic::widget::{button, text};

use crate::messages::Message;

/// The choices of `model`, joined in one control, with the one made
/// set apart by what is behind it and the colour of its words.
///
/// It is the toolkit's control for choosing one of several, in every way
/// but one: that one draws a tick before the choice made, which takes
/// room and makes that choice wider than the others, and which what is
/// behind the choice says already. The tick comes with the name of the
/// toolkit's style and not with what the style looks like, so the same
/// look is asked for under another name. So do the thin lines between
/// the choices, which go with it: the one made is told from the others
/// by what is behind it.
pub fn choices(model: &SingleSelectModel) -> HorizontalSegmentedButton<'_, segmented_button::SingleSelect, Message> {
    cosmic::widget::segmented_control::horizontal(model).style(cosmic::theme::SegmentedButton::Custom(Box::new(
        |theme: &cosmic::Theme| theme.horizontal(&cosmic::theme::SegmentedButton::Control),
    )))
}

/// A small choice button, highlighted when it is the choice made.
pub fn chip<'a>(label: String, active: bool, on_press: Message) -> Element<'a, Message> {
    let class = if active { cosmic::theme::Button::Suggested } else { cosmic::theme::Button::Standard };
    button::custom(text(label).size(13)).padding([4, 12]).class(class).on_press(on_press).into()
}

#[cfg(test)]
mod tests {
    use super::choices;
    use crate::messages::Message;
    use cosmic::Element;
    use cosmic::iced::core::layout;
    use cosmic::iced::core::widget::Tree;
    use cosmic::iced::{Length, Size};
    use cosmic::widget::segmented_button::{self, SingleSelectModel};

    /// How wide the control is with the `made`th of three choices made:
    /// with the tick the toolkit draws, if `ticked`.
    fn width(made: usize, ticked: bool) -> f32 {
        let model: SingleSelectModel = ["Notes", "+ Replies", "Articles"]
            .iter()
            .enumerate()
            .fold(segmented_button::Model::builder(), |model, (at, label)| {
                model.insert(|choice| {
                    let choice = choice.text(*label);
                    if at == made { choice.activate() } else { choice }
                })
            })
            .build();
        let control = if ticked { cosmic::widget::segmented_control::horizontal(&model) } else { choices(&model) };
        let mut control: Element<'_, Message> = control.width(Length::Shrink).into();
        let renderer = crate::views::components::testing::renderer();
        let mut tree = Tree::new(control.as_widget());
        let limits = layout::Limits::new(Size::ZERO, Size::new(1_000.0, 100.0));
        control.as_widget_mut().layout(&mut tree, &renderer, &limits).size().width
    }

    #[test]
    fn the_choices_take_no_room_for_a_tick() {
        // The tick is before the choice made: the control is narrower
        // without it, by the tick and the room beside it.
        assert!(width(0, true) - width(0, false) >= 16.0, "{} with, {} without", width(0, true), width(0, false));
        // And nothing is as wide or as narrow as what is chosen makes it.
        assert_eq!(width(0, false), width(1, false));
        assert_eq!(width(1, false), width(2, false));
    }
}
