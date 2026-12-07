// SPDX-License-Identifier: MIT

//! The bolt of lightning across the screen when the account is zapped:
//! when it strikes, and the surface it strikes on.
//!
//! It strikes when the relays say the account was zapped since it was
//! last asked (see [`crate::handlers::notifications`]): by a zap its own
//! wallet service signed, which is the only kind the account is told of,
//! so that nobody lights up a screen by claiming to have paid. And when
//! the program is started with [`STRIKE_FLAG`](crate::button::STRIKE_FLAG),
//! which says so to the window that is running: to see it without being
//! paid.
//!
//! The button in the panel can draw nothing outside the panel (see
//! [`crate::button`]). The window can: it opens a surface of its own over
//! the whole screen, panel included, above everything, that shows
//! nothing but the bolt, takes no click and no key, and is gone when the
//! strike is over. What is under it is as it was, not blurred as what is
//! behind a popup is where the theme has that, and goes on taking what
//! is clicked.
//!
//! Where the button is, the window is not told: only which edge its
//! panel is on, and which part of the panel it is in, among how many
//! (see [`panel_part`]). The bolt starts from as near as that says.
//!
//! ```mermaid
//! sequenceDiagram
//!     participant relays as Relays
//!     participant model as AppModel
//!     participant compositor as The compositor
//!     relays-->>model: what is new for the account: a zap its wallet service signed
//!     model->>compositor: a surface over the whole screen, above everything, that takes no input
//!     compositor-->>model: it is there, and this large
//!     Note over model: the strike begins: the bolt, drawn once, shown more and less strongly
//!     model->>compositor: the surface is done with, when the strike is over
//! ```

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cosmic::applet::cosmic_panel_config::{CosmicPanelConfig, PanelAnchor};
use cosmic::cosmic_config::ConfigGet;
use cosmic::iced::platform_specific::runtime::wayland::layer_surface::SctkLayerSurfaceSettings;
use cosmic::iced::platform_specific::shell::commands::blur::blur;
use cosmic::iced::platform_specific::shell::commands::layer_surface::{
    Anchor, KeyboardInteractivity, Layer, destroy_layer_surface, get_layer_surface,
};
use cosmic::iced::window::Id;
use cosmic::prelude::*;

use crate::bolt::{self, Edge, Part, Place};
use crate::messages::Message;
use crate::state::{AppModel, Striking};

/// What the bolt's surface is called to the compositor.
const BOLT_NAMESPACE: &str = "avestruz-bolt";

/// For how long after the strike began it is said, at every look, that
/// what is under the surface is not blurred (see
/// [`AppModel::bolt_surface_is_there`]).
const UNBLURRED_FOR: Duration = Duration::from_millis(120);

/// How long the compositor gets to say the surface is there before the
/// strike is given up: one that never shows is not waited for.
const SURFACE_WITHIN: Duration = Duration::from_secs(3);

/// Which part of a panel the applet `applet` is in, and where among the
/// applets of that part, by the lists of what is at its two ends and in
/// its middle. `None` if it is in none of them.
fn part_of(applet: &str, wings: Option<&(Vec<String>, Vec<String>)>, center: Option<&[String]>) -> Option<Part> {
    let place = |applets: &[String]| applets.iter().position(|named| named == applet);
    let (start, end) = wings.map_or((&[][..], &[][..]), |(start, end)| (start.as_slice(), end.as_slice()));
    let center = center.unwrap_or_default();
    place(start)
        .map(|index| Part::Start { index })
        .or_else(|| place(end).map(|index| Part::End { index, count: end.len() }))
        .or_else(|| place(center).map(|index| Part::Center { index, count: center.len() }))
}

/// Which part of its panel the button is in, and where in it, as the
/// panel's settings have it: the last at the end, where no panel says
/// (run by hand, there is none).
fn panel_part() -> Part {
    let found = || {
        let panel = std::env::var("COSMIC_PANEL_NAME").ok()?;
        let config = CosmicPanelConfig::cosmic_config(&panel).ok()?;
        let wings: Option<(Vec<String>, Vec<String>)> = config.get("plugins_wings").ok()?;
        let center: Option<Vec<String>> = config.get("plugins_center").ok()?;
        part_of(crate::app::APP_ID, wings.as_ref(), center.as_deref())
    };
    found().unwrap_or(Part::End { index: 0, count: 1 })
}

impl AppModel {
    /// Have a bolt strike across the screen, from where the button is.
    /// One at a time: a strike while one shows is that one.
    pub fn handle_strike(&mut self) -> Task<cosmic::Action<Message>> {
        if self.bolt.is_some() {
            return Task::none();
        }
        let edge = match self.core.applet.anchor {
            PanelAnchor::Top => Edge::Top,
            PanelAnchor::Bottom => Edge::Bottom,
            PanelAnchor::Left => Edge::Left,
            PanelAnchor::Right => Edge::Right,
        };
        // No two alike: by when it struck.
        let seed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_nanos() as u64);
        let surface = Id::unique();
        self.bolt =
            Some(Striking { surface, asked: Instant::now(), began: None, seed, place: Place { edge, part: panel_part() } });
        tracing::info!("a bolt strikes");
        get_layer_surface(SctkLayerSurfaceSettings {
            id: surface,
            // Above everything, a window that fills the screen included.
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardInteractivity::None,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            namespace: BOLT_NAMESPACE.into(),
            // As large as the compositor makes it, between all four edges.
            size: Some((None, None)),
            // No part of it takes a click: what is under it does.
            input_zone: Some(Vec::new()),
            // Over the panel as well: that is where it starts.
            exclusive_zone: -1,
            ..SctkLayerSurfaceSettings::default()
        })
    }

    /// The surface `id` is there, or changed its size: if it is the
    /// bolt's, the strike begins, unless it has, and what is under it is
    /// not to be blurred. `None` if it is not the bolt's.
    ///
    /// Where the theme has what is behind a surface blurred, the toolkit
    /// asks that of every surface as it opens, this one included: and
    /// what is behind this one is the whole screen, which is to stay as
    /// it is but for the bolt.
    pub(crate) fn bolt_surface_is_there(&mut self, id: Id) -> Option<Task<cosmic::Action<Message>>> {
        let striking = self.bolt.as_mut().filter(|striking| striking.surface == id)?;
        striking.began.get_or_insert_with(Instant::now);
        Some(blur(id, None).discard())
    }

    /// The strike was looked at: once it is over, or the surface for it
    /// never came, its surface is done with. In its first moments it is
    /// said again that nothing under it is blurred: the toolkit may ask
    /// for that after the surface said it was there, and not before.
    pub fn handle_bolt_tick(&mut self) -> Task<cosmic::Action<Message>> {
        let over = self.bolt.as_ref().is_some_and(|striking| match striking.began {
            Some(began) => began.elapsed() >= bolt::LASTS,
            None => striking.asked.elapsed() >= SURFACE_WITHIN,
        });
        if let Some(striking) = self.bolt.take_if(|_| over) {
            return destroy_layer_surface(striking.surface);
        }
        match &self.bolt {
            Some(Striking { surface, began: Some(began), .. }) if began.elapsed() < UNBLURRED_FOR => {
                blur(*surface, None).discard()
            }
            _ => Task::none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::part_of;
    use crate::bolt::Part;

    #[test]
    fn the_button_is_counted_among_those_of_its_part_of_the_panel() {
        let named = |names: &[&str]| names.iter().map(|name| (*name).to_string()).collect::<Vec<_>>();
        let wings = (named(&["workspaces", "us"]), named(&["them", "clock", "power"]));
        let center = named(&["middle"]);
        let part = |applet| part_of(applet, Some(&wings), Some(&center));
        assert_eq!(part("us"), Some(Part::Start { index: 1 }));
        assert_eq!(part("them"), Some(Part::End { index: 0, count: 3 }));
        assert_eq!(part("power"), Some(Part::End { index: 2, count: 3 }));
        assert_eq!(part("middle"), Some(Part::Center { index: 0, count: 1 }));
        // In none of them, or in a panel that lists nothing.
        assert_eq!(part("nobody"), None);
        assert_eq!(part_of("us", None, None), None);
        assert_eq!(part_of("middle", None, Some(&center)), Some(Part::Center { index: 0, count: 1 }));
    }
}
