// SPDX-License-Identifier: MIT

//! The bolt of lightning that strikes across the screen when the account
//! is zapped: what it looks like, and how long.
//!
//! It is drawn once, as a picture the size of the screen (an SVG, made
//! here as text): a jagged line from where the button is, as near as can
//! be told, to somewhere far into the screen, with a few branches off
//! it. What makes it lightning is in time, not in the picture: it shows
//! at once, goes nearly out, comes back, and fades ([`shown`]). The
//! picture is the same for all of that, so it is drawn once and only how
//! strongly it shows changes. Nothing else is drawn: no light over the
//! screen, which is as it was wherever the bolt is not.
//!
//! Everything here is pure: a size, a place and a number in, text out.
//! Which surface it shows on, and when, is in
//! [`crate::handlers::bolt`].

use std::fmt::Write;
use std::time::Duration;

/// How long a strike lasts, from the first of it to the last.
pub const LASTS: Duration = Duration::from_millis(900);

/// How often it is looked at while it lasts, for how strongly it shows.
pub const LOOKED_AT_EVERY: Duration = Duration::from_millis(16);

/// How much room a button takes along its panel, as far as that can be
/// guessed: the window is told which part of the panel the button is in
/// and how many are there with it, not how wide each is.
const BUTTON_ROOM: f32 = 44.0;

/// The edge of the screen the panel is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// Which part of its panel a button is in, and where among the buttons
/// of that part: the first is `0` of `count`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Start { index: usize },
    Center { index: usize, count: usize },
    End { index: usize, count: usize },
}

/// Where the bolt starts: at an edge of the screen, in the part of the
/// panel the button is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub edge: Edge,
    pub part: Part,
}

/// How far along a panel `length` long the middle of the button at
/// `part` is, as near as can be guessed: every button is taken to be as
/// wide as [`BUTTON_ROOM`], which those with words in them are not.
fn along(part: Part, length: f32) -> f32 {
    let at = match part {
        Part::Start { index } => (index as f32 + 0.5) * BUTTON_ROOM,
        Part::Center { index, count } => length / 2.0 + (index as f32 - (count.max(1) as f32 - 1.0) / 2.0) * BUTTON_ROOM,
        Part::End { index, count } => length - (count.saturating_sub(index) as f32 - 0.5) * BUTTON_ROOM,
    };
    at.clamp(0.0, length)
}

/// Numbers that look like chance and are the same for the same `seed`:
/// a strike looks as it does from its first moment to its last.
struct Chance(u64);

impl Chance {
    /// The next number, from 0 up to 1.
    fn next(&mut self) -> f32 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    /// The next number, from `low` up to `high`.
    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.next()
    }
}

/// A jagged line from `from` to `to`: the straight one, with its middle
/// put aside by chance, and the middles of its halves, `times` over, each
/// time by less.
fn jagged(from: (f32, f32), to: (f32, f32), times: u32, chance: &mut Chance) -> Vec<(f32, f32)> {
    let mut points = vec![from, to];
    let mut aside = 0.16;
    for _ in 0..times {
        let mut finer = Vec::with_capacity(points.len() * 2);
        for (&(ax, ay), &(bx, by)) in points.iter().zip(points.iter().skip(1)) {
            let (dx, dy) = (bx - ax, by - ay);
            let by_how_much = chance.between(-aside, aside);
            // Aside is across the way it goes.
            finer.push((ax, ay));
            finer.push(((ax + bx) / 2.0 - dy * by_how_much, (ay + by) / 2.0 + dx * by_how_much));
        }
        finer.extend(points.last().copied());
        points = finer;
        aside *= 0.82;
    }
    points
}

/// `points` as the path an SVG draws through them.
fn path(points: &[(f32, f32)]) -> String {
    let mut path = String::with_capacity(points.len() * 14);
    for (place, (x, y)) in points.iter().enumerate() {
        let _ = write!(path, "{}{x:.1} {y:.1}", if place == 0 { "M" } else { " L" });
    }
    path
}

/// The picture of a strike on a screen `width` by `height`, from `place`:
/// an SVG as large as the screen, with nothing in it but the bolt. The
/// same `seed` draws the same bolt.
///
/// Each line of it is drawn three times over, wide and faint, narrower
/// and stronger, and thin and white: the glow, and the bolt in it.
pub fn svg(width: f32, height: f32, place: Place, seed: u64) -> String {
    let (width, height) = (width.max(1.0), height.max(1.0));
    let mut chance = Chance(seed);
    // From the button, into the screen: nearly all the way across it,
    // and aside towards its middle, where there is room.
    let (start, end) = {
        let deep = chance.between(0.78, 0.97);
        let towards_middle = chance.between(0.25, 0.85);
        let astray = chance.between(-0.12, 0.12);
        let aside = |at: f32, length: f32| (at + (length / 2.0 - at) * towards_middle + astray * length).clamp(0.0, length);
        match place.edge {
            Edge::Top | Edge::Bottom => {
                let at = along(place.part, width);
                let (near, far) = if place.edge == Edge::Top { (0.0, height * deep) } else { (height, height * (1.0 - deep)) };
                ((at, near), (aside(at, width), far))
            }
            Edge::Left | Edge::Right => {
                let at = along(place.part, height);
                let (near, far) = if place.edge == Edge::Left { (0.0, width * deep) } else { (width, width * (1.0 - deep)) };
                ((near, at), (far, aside(at, height)))
            }
        }
    };
    let trunk = jagged(start, end, 6, &mut chance);
    let (way_x, way_y) = (end.0 - start.0, end.1 - start.1);
    // Branches leave it along its first three quarters, each to one
    // side of the way it goes, and shorter than it by far.
    let branches: Vec<Vec<(f32, f32)>> = (0..5)
        .map(|_| {
            let at = (chance.between(0.12, 0.75) * trunk.len().saturating_sub(1) as f32) as usize;
            let leaves = trunk.get(at).copied().unwrap_or(start);
            let turn = chance.between(0.35, 0.9) * if chance.next() < 0.5 { -1.0 } else { 1.0 };
            let long = chance.between(0.15, 0.38);
            let (sin, cos) = turn.sin_cos();
            let reaches = (leaves.0 + (way_x * cos - way_y * sin) * long, leaves.1 + (way_x * sin + way_y * cos) * long);
            jagged(leaves, reaches, 4, &mut chance)
        })
        .collect();

    // As wide as suits the screen: what is a bolt on a small one is a
    // hair on a large one.
    let unit = width.min(height) / 1000.0;
    let mut drawn = String::new();
    let _ = write!(
        drawn,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width:.0}" height="{height:.0}" viewBox="0 0 {width:.0} {height:.0}"><g fill="none" stroke-linecap="round" stroke-linejoin="round">"#
    );
    let mut line = |points: &[(f32, f32)], colour: &str, strength: f32, wide: f32| {
        let _ = write!(
            drawn,
            r#"<path d="{}" stroke="{colour}" stroke-opacity="{strength}" stroke-width="{:.1}"/>"#,
            path(points),
            (wide * unit).max(1.0)
        );
    };
    for branch in &branches {
        line(branch, "#ffd54a", 0.20, 16.0);
        line(branch, "#ffeaa6", 0.55, 6.0);
        line(branch, "#ffffff", 1.0, 2.0);
    }
    line(&trunk, "#ffd54a", 0.22, 34.0);
    line(&trunk, "#ffeaa6", 0.55, 13.0);
    line(&trunk, "#ffffff", 1.0, 4.5);
    drawn.push_str("</g></svg>");
    drawn
}

/// How strongly the bolt shows `elapsed` after the strike began, from 0
/// to 1. `None` once it is over.
///
/// It is there at once, nearly gone a moment later, back as strong, and
/// then fades: twice, as lightning does.
pub fn shown(elapsed: Duration) -> Option<f32> {
    if elapsed >= LASTS {
        return None;
    }
    let at = elapsed.as_secs_f32() * 1000.0;
    let fades_from = 260.0;
    Some(match at {
        at if at < 70.0 => 1.0,
        at if at < 130.0 => 0.25,
        at if at < fades_from => 1.0,
        at => {
            let left = 1.0 - (at - fades_from) / (LASTS.as_secs_f32() * 1000.0 - fades_from);
            left * left
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{Edge, LASTS, Part, Place, along, shown, svg};
    use std::time::Duration;

    /// The numbers in the paths of `drawn`, two by two: the points its
    /// lines go through.
    fn points(drawn: &str) -> Vec<(f32, f32)> {
        drawn
            .split("d=\"")
            .skip(1)
            .flat_map(|rest| {
                let path = rest.split('"').next().unwrap_or_default();
                let numbers: Vec<f32> =
                    path.split(|c: char| c == 'M' || c == 'L' || c == ' ').filter_map(|number| number.parse().ok()).collect();
                numbers.chunks_exact(2).map(|pair| (pair[0], pair[1])).collect::<Vec<_>>()
            })
            .collect()
    }

    #[test]
    fn a_button_is_looked_for_where_its_part_of_the_panel_is() {
        // At the start, counted from it; at the end, from the end; in
        // the middle, about the middle.
        assert_eq!(along(Part::Start { index: 0 }, 1000.0), 22.0);
        assert_eq!(along(Part::Start { index: 2 }, 1000.0), 110.0);
        assert_eq!(along(Part::End { index: 3, count: 4 }, 1000.0), 978.0);
        assert_eq!(along(Part::End { index: 0, count: 4 }, 1000.0), 846.0);
        assert_eq!(along(Part::Center { index: 0, count: 1 }, 1000.0), 500.0);
        assert_eq!(along(Part::Center { index: 0, count: 2 }, 1000.0), 478.0);
        // Never off the panel, however many are said to be on it.
        assert_eq!(along(Part::Start { index: 99 }, 1000.0), 1000.0);
        assert_eq!(along(Part::End { index: 0, count: 99 }, 1000.0), 0.0);
    }

    #[test]
    fn a_bolt_starts_at_the_button_and_goes_far_into_the_screen() {
        let (width, height) = (1920.0, 1080.0);
        let reach = |edge: Edge, seed: u64| {
            let drawn = svg(width, height, Place { edge, part: Part::End { index: 1, count: 3 } }, seed);
            assert!(drawn.starts_with("<svg ") && drawn.ends_with("</svg>"), "{drawn}");
            assert!(drawn.contains(r#"width="1920" height="1080""#), "{drawn}");
            let points = points(&drawn);
            assert!(points.len() > 100, "a jagged line, and branches: {}", points.len());
            // The trunk is drawn last: its first point is where it starts.
            let trunk = drawn.rsplit("d=\"").next().unwrap();
            let start = super::tests::points(&format!("d=\"{trunk}"))[0];
            let xs = points.iter().map(|point| point.0);
            let ys = points.iter().map(|point| point.1);
            (
                start,
                (xs.clone().fold(f32::MAX, f32::min), xs.fold(f32::MIN, f32::max)),
                (ys.clone().fold(f32::MAX, f32::min), ys.fold(f32::MIN, f32::max)),
            )
        };
        for seed in [1, 2, 3, 77, u64::MAX] {
            // From the top, at the button, down most of the screen.
            let (start, _, (_, lowest)) = reach(Edge::Top, seed);
            assert_eq!(start, (1920.0 - 1.5 * 44.0, 0.0));
            assert!(lowest > 0.7 * height, "{lowest}");
            // From the bottom, up; from the sides, across.
            let (start, _, (highest, _)) = reach(Edge::Bottom, seed);
            assert_eq!(start.1, height);
            assert!(highest < 0.3 * height, "{highest}");
            let (start, (_, rightmost), _) = reach(Edge::Left, seed);
            assert_eq!(start, (0.0, 1080.0 - 1.5 * 44.0));
            assert!(rightmost > 0.7 * width, "{rightmost}");
            let (start, (leftmost, _), _) = reach(Edge::Right, seed);
            assert_eq!(start.0, width);
            assert!(leftmost < 0.3 * width, "{leftmost}");
        }
    }

    #[test]
    fn a_strike_is_the_same_bolt_from_its_first_moment_to_its_last() {
        let place = Place { edge: Edge::Top, part: Part::Center { index: 0, count: 1 } };
        assert_eq!(svg(800.0, 600.0, place, 42), svg(800.0, 600.0, place, 42));
        assert_ne!(svg(800.0, 600.0, place, 42), svg(800.0, 600.0, place, 43));
        // A screen of no size is no reason to fail.
        assert!(svg(0.0, 0.0, place, 1).contains("<path"));
    }

    #[test]
    fn it_flashes_twice_and_fades_and_is_over() {
        let at = |millis: u64| shown(Duration::from_millis(millis));
        // There at once; nearly gone; back.
        assert_eq!(at(0), Some(1.0));
        assert!(at(100).is_some_and(|bolt| bolt < 0.5));
        assert_eq!(at(200), Some(1.0));
        // Then less and less of it.
        let fading: Vec<f32> = (3..9).filter_map(|tenth| at(tenth * 100)).collect();
        assert_eq!(fading.len(), 6);
        assert!(fading.windows(2).all(|pair| pair[1] < pair[0]), "{fading:?}");
        assert!(fading.iter().all(|bolt| (0.0..=1.0).contains(bolt)));
        // And over.
        assert_eq!(shown(LASTS), None);
        assert_eq!(at(5_000), None);
    }
}
