// SPDX-License-Identifier: MIT

//! Pictures from the web: avatars, the images in notes, and the pictures
//! across profiles.
//!
//! A view asks the [`ImageStore`] for a picture by its address. If it is
//! there, the view gets it; if not, the view gets told it is loading, and the
//! store asks for it (see [`Requests`]): the app hears of it as a
//! [`Message::LoadImage`](crate::messages::Message::LoadImage). Only rows on
//! screen are ever built, so only pictures on screen are ever asked for.
//!
//! An avatar is asked for as a [`ImageShape::Circle`]: cut to its middle
//! square and made round in its own pixels when it is decoded. The renderer
//! could round and crop it at draw time, but iced's CPU renderer does neither
//! reliably for a picture that isn't square. The picture across a profile is
//! asked for as a [`ImageShape::Strip`] and the one beside a link's preview
//! as a [`ImageShape::Thumbnail`], and they are cut the same way for the same
//! reason.
//!
//! A picture is kept at the size it is shown at, in the screen's own
//! pixels, and not as it came (see [`sized`]). What draws a frame is a CPU
//! renderer, and scaling a picture is the dearest thing it does: a
//! photograph of twelve million pixels, scaled into a row on every frame of
//! a scrolling list, costs more than everything else in the frame put
//! together. Scaled once, when it is decoded, it is copied into the frame
//! pixel for pixel (see [`Picture`](crate::views::components::Picture)).
//! Nothing shows a picture larger than its row, so nothing is lost by it.
//!
//! What a picture takes is bounded three ways: by that size, by a limit on
//! how large one may decode before it is made smaller, and by a budget on
//! the bytes kept, with the pictures least recently shown dropped first.
//! A photograph as a phone takes it now, of twenty-four million pixels
//! or fifty, is within that limit; what it takes while it is decoded is
//! a hundred megabytes and more, so such are decoded one at a time, and
//! made smaller before anything else is done with them (see
//! [`shrunk`]). A
//! dropped picture is fetched again if it comes back into view.
//!
//! Avatars are kept on disk as well, as they are shown: round, and at the
//! size they are kept at, with their frames if they move (see
//! [`crate::disk_cache`]). There are many,
//! they are small, and the same ones are on show at every start. One
//! that is there and fresh is shown with nobody asked. One that is stale
//! is asked for again, and written anew; if nobody answers, the stale
//! one shows, and is asked for again another time. One the server says
//! it has no more is forgotten. A new picture at a new address is
//! another picture, asked for as soon as the profile that names it is
//! here. Emoji that notes and people bring with them (NIP-30) are kept
//! there the same way, with their frames if they move and those are not
//! too many: they are small too, and the same few come round again and
//! again. A picture taken of a video to stand for it
//! ([`ImageShape::Still`]) is kept too, in a folder of its own: it costs
//! the start of a video to have. Nothing else is kept on disk: the
//! pictures in notes are large and few are seen twice.
//!
//! A picture that moves (a GIF, an animated WebP or PNG) in a note is
//! kept as its frames, each as long as it says it shows (see
//! [`Animation`]), and [`Picture`](crate::views::components::Picture)
//! shows the one whose turn it is, over and over. Its frames are kept no
//! larger than they came, whatever the screen, and there may be no more
//! of them than [`MAX_ANIMATION_BYTES`] hold. One that has more is kept
//! as the file it came as, which is small, and its frames are read from
//! that while it plays, a few ahead of the one that shows (see
//! [`crate::playing`]): all of them, each for as long as it says. An
//! emoji that has more, which is small and may stand in every line, has
//! every other frame left out instead, and again until they fit, each
//! one kept shown for as long as those left out after it were.
//!
//! An avatar that moves does too, wherever it shows: each of its frames
//! is cut to its middle square, made the size an avatar is kept at and
//! made round, as one that does not move is. There is one in every row,
//! so what its frames may take is less ([`MAX_AVATAR_FRAMES_BYTES`]),
//! and one that has more has frames left out as an emoji has.
//!
//! The picture across a profile moves as well, and so does the one
//! across an app's card and across an opened article: each of its
//! frames is cut to the strip one that does not move is, and kept as
//! the frames of a picture in a note are, in as many bytes. There is
//! one of them on show at a time, so one that has more is played from
//! its file, as such a picture is. The pictures beside links stay
//! still: their first frame.
//!
//! While a picture in a note is on its way, what the note says it looks
//! like from far off stands in its room, if the note says (its blurhash:
//! see [`crate::blurhash`]). That is drawn once, small, and kept (see
//! [`ImageStore::blur`]); the renderer makes it the size of the room,
//! which is all the blur there is to it.
//!
//! Addresses come from whoever wrote a profile or a note. They are fetched
//! as everything is (see [`crate::http`]), and both the download and the
//! decoded picture are capped.
//!
//! ```mermaid
//! flowchart TD
//!     url["An address, and the shape wanted"] --> disk{"An avatar, an emoji or a still, on disk and fresh?"}
//!     disk -->|"yes"| keep
//!     disk -->|"no"| fetch["Fetched: https only, so many bytes at the most (of a video, as far as one picture of it)"]
//!     fetch --> decode["Decoded off the main thread, unless it would decode too large"]
//!     decode --> shape{"The shape wanted"}
//!     shape -->|"Original"| size
//!     shape -->|"Circle"| circle["Cut to its middle square, and made round"]
//!     shape -->|"Strip"| strip["Cut to its middle, three times as wide as tall"]
//!     shape -->|"Thumbnail"| thumb["Cut to its middle, in a thumbnail's proportions"]
//!     circle --> size
//!     strip --> size
//!     thumb --> size["Made the size it is shown at, in the screen's pixels"]
//!     size -->|"an avatar, an emoji or a still is written to disk"| keep["Kept, by address and shape"]
//!     keep --> budget{"Over the budget of decoded bytes?"}
//!     budget -->|"yes"| drop["The ones least recently shown are dropped, until it is met"]
//!     budget -->|"no"| done["Shown"]
//!     drop --> done
//! ```
//!
//! | Limit | Value | Constant |
//! |---|---|---|
//! | One download | 16 MiB | [`MAX_DOWNLOAD_BYTES`] |
//! | Decoding one picture | 256 MiB | [`MAX_DECODED_BYTES`] |
//! | Pictures over 64 MiB decoded, at once | 1 | [`LARGE_DECODED_BYTES`] |
//! | The frames kept of one that moves | 32 MiB | [`MAX_ANIMATION_BYTES`] |
//! | The frames kept of an avatar that moves | 10 MiB | [`MAX_AVATAR_FRAMES_BYTES`] |
//! | The frames read of one | 2000 | [`MAX_FRAMES_READ`] |
//! | All pictures, as kept | 256 MiB | [`DEFAULT_BUDGET_BYTES`] |
//! | Fetches at once | 8 | [`MAX_IN_FLIGHT`] |
//!
//! A picture that failed is remembered as failed, and is not asked for
//! again: dead links are ordinary, and so are files that are no picture.
//! One that failed in a way that may pass (nobody answered, or a server
//! that could not just then: see [`Unfetched`]) is asked for again when
//! its reader takes a new look: the popup opens, or Refresh is pressed
//! (see [`ImageStore::try_again`]). Not by itself, on a timer: a row
//! whose picture turns up is a row that grows, under whoever is reading.
//! The pages notes link to are asked again the same way (see
//! [`crate::previews`]).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::io::Cursor;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use cosmic::widget::image::Handle;
use tokio::sync::mpsc;

use crate::blurhash::Blurhash;
use crate::disk_cache::DiskCache;
use crate::http::{self, Unfetched};
use crate::playing::{self, Played};
use crate::requests::Requests;
use crate::vector;
use crate::views::components::{LIST_MAX_WIDTH, POPUP_MAX_WIDTH};

/// How large a picture may be to download.
const MAX_DOWNLOAD_BYTES: usize = 16 * 1024 * 1024;

/// How much decoding one picture may take: what a camera of some eighty
/// million pixels takes as a JPEG (three bytes a pixel), and one of
/// sixty-four million with see-through pixels (four). Phones take
/// pictures of twenty-four and of fifty million; more than this is not a
/// picture anybody took.
const MAX_DECODED_BYTES: u64 = 256 * 1024 * 1024;

/// How large a picture may decode (at four bytes a pixel) and still be
/// decoded while others are: a larger one waits its turn behind
/// [`ONE_LARGE`], so that what several of them take at once is what one
/// does.
const LARGE_DECODED_BYTES: u64 = 64 * 1024 * 1024;

/// Held while a large picture is decoded (see [`LARGE_DECODED_BYTES`]).
static ONE_LARGE: Mutex<()> = Mutex::new(());

/// How many times as wide as it is kept a picture is first made, where
/// it came larger than that, before it is made the size it is kept at:
/// quickly, by taking the mean of the pixels that fall together. The
/// careful sizing after it then has a picture near its size to work on,
/// and not one of tens of millions of pixels.
const SHRUNK_TIMES: u32 = 2;

/// How many bytes the frames kept of one picture that moves may take:
/// one that has more is played from its file, and those of it that were
/// read to find that out were read for nothing, which is why this is no
/// more than it is.
const MAX_ANIMATION_BYTES: usize = 32 * 1024 * 1024;

/// How many bytes the frames kept of one avatar that moves may take:
/// some hundred and twenty of them on a screen of two pixels to the
/// point, which is more than most such pictures have, and four times
/// that on one of a pixel. An avatar stands in every row, and those of
/// every row that was on show are kept, in memory and on disk: one that
/// has more has frames left out.
const MAX_AVATAR_FRAMES_BYTES: usize = 10 * 1024 * 1024;

/// How many frames of a picture that moves are read at the most: what
/// comes after is left out, and it starts over from there.
const MAX_FRAMES_READ: usize = 2_000;

/// How long a frame that says it shows for no time, or nearly none, is
/// shown, in milliseconds, and what counts as nearly none: what browsers
/// do with such, which is what those who make them see.
const FRAME_DEFAULT_MS: u64 = 100;
const FRAME_SHORTEST_MS: u64 = 20;

/// How many pictures may be on their way at once.
const MAX_IN_FLIGHT: usize = 8;

/// How many requests may wait between a view asking and the app answering.
/// A request that doesn't fit is dropped: a picture still on screen is asked
/// for again the next time the view is built.
const REQUEST_QUEUE: usize = 64;

/// How many decoded bytes the store keeps before dropping pictures.
pub const DEFAULT_BUDGET_BYTES: usize = 256 * 1024 * 1024;

/// The form a picture is wanted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageShape {
    /// As it came.
    Original,
    /// Its middle square, round: an avatar. It moves if it is one that
    /// does.
    Circle,
    /// Its middle, [`STRIP_ASPECT`] times as wide as it is tall: the
    /// picture across a profile. It moves if it is one that does.
    Strip,
    /// Its middle, in the proportions of [`THUMBNAIL_ASPECT`]: the picture
    /// beside the preview of a link.
    Thumbnail,
    /// All of it, small: an emoji a note brings with it (NIP-30), which
    /// stands in a line of text. It moves if it is one that does.
    Emoji,
    /// All of it, small: the icon of a website, beside the preview of a
    /// link whose page has no picture to be shared with.
    Icon,
    /// One picture of the video at the address, which is no picture's:
    /// what stands for a video that brings none to stand for it, until
    /// it plays (see [`crate::video::still`]). Kept as a picture in a
    /// note is.
    Still,
}

/// How many times as wide as it is tall a [`ImageShape::Strip`] is: what
/// such pictures are made for.
pub const STRIP_ASPECT: u32 = 3;

/// How wide a [`ImageShape::Thumbnail`] is for how tall: near what pages
/// make the pictures they are shared with.
pub const THUMBNAIL_ASPECT: (u32, u32) = (16, 9);

/// How wide the largest avatar is shown, in points: the one on a profile.
pub const LARGEST_AVATAR: f32 = 72.0;

/// How wide and how tall an emoji a note brings is shown at the most, in
/// points: a line of the largest text notes are set in is no taller.
pub const LARGEST_EMOJI: f32 = 32.0;

/// How wide and how tall the icon of a website is shown at the most, in
/// points: beside the preview of a link, in a card a few lines tall.
pub const LARGEST_ICON: f32 = 48.0;

/// How wide the picture beside a link's preview is shown at the most, in
/// points. It is as wide as its card is tall allows, which goes by the
/// size text is set in: this is past what any size makes it.
const WIDEST_THUMBNAIL: f32 = 320.0;

/// How many of the screen's pixels a point is taken to be while the
/// screen has not said: more than most are, so that a picture made for it
/// is sharp on any. It is then scaled as it is drawn, which costs what
/// sizing it is there to save, until the screen has answered.
pub const SCALE_UNKNOWN: f32 = 2.0;

impl ImageShape {
    /// How wide a picture of this shape is shown at the most, in points:
    /// no view has more room for one.
    fn widest(self) -> f32 {
        match self {
            Self::Original | Self::Still => LIST_MAX_WIDTH,
            Self::Circle => LARGEST_AVATAR,
            Self::Strip => POPUP_MAX_WIDTH,
            Self::Thumbnail => WIDEST_THUMBNAIL,
            Self::Emoji => LARGEST_EMOJI,
            Self::Icon => LARGEST_ICON,
        }
    }

    /// How many bytes the frames kept of a picture of this shape may
    /// take, if it is one that moves. `None` of a shape that stays
    /// still, whatever the picture.
    fn frames_bytes(self) -> Option<usize> {
        match self {
            Self::Original | Self::Still | Self::Emoji | Self::Strip => Some(MAX_ANIMATION_BYTES),
            Self::Circle => Some(MAX_AVATAR_FRAMES_BYTES),
            Self::Thumbnail | Self::Icon => None,
        }
    }

    /// Whether a picture of this shape that moves in more frames than
    /// are kept has some left out, and is not played from its file: one
    /// that is small, and of which many show at once.
    fn thinned(self) -> bool {
        matches!(self, Self::Emoji | Self::Circle)
    }
}

/// A picture a view wants: where it is, and in what form. The same address
/// in two forms is two pictures.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImageRequest {
    pub url: String,
    pub shape: ImageShape,
}

/// The frames of a picture that moves, in the order they show, over and
/// over: all of them kept, or read from the file it came as while it
/// plays (see [`crate::playing`]).
pub struct Animation {
    /// Each frame kept, and when its turn ends, in milliseconds from when
    /// the first one's starts. None of one that is played from its file.
    frames: Vec<(Handle, u64)>,
    /// What plays it from its file, if its frames are not kept, and how
    /// many bytes that takes: the file, and the few frames read ahead.
    played: Option<(Played, usize)>,
}

impl Animation {
    /// How long all of it takes, once through, in milliseconds.
    fn length(&self) -> u64 {
        self.frames.last().map_or(0, |(_, ends)| *ends).max(1)
    }

    /// The frame that shows `elapsed` milliseconds after it started, and
    /// for how many more it does: it starts over when it is through.
    /// `None` of one that has no frames, which none that was read has.
    pub fn at(&self, elapsed: u64) -> Option<(&Handle, u64)> {
        let into = elapsed % self.length();
        let turn = self.frames.partition_point(|(_, ends)| *ends <= into).min(self.frames.len().saturating_sub(1));
        self.frames.get(turn).map(|(frame, ends)| (frame, ends.saturating_sub(into).max(1)))
    }

    /// What shows of it `elapsed` milliseconds after it started, and in
    /// how many more to ask again. No frame, of one that is played and
    /// has none read yet: its first shows, which the picture has. And no
    /// asking again, of one that has come to a stop.
    pub fn frame(&self, elapsed: u64) -> (Option<Handle>, Option<u64>) {
        let Some((played, _)) = &self.played else {
            return self.at(elapsed).map_or((None, None), |(frame, more)| (Some(frame.clone()), Some(more)));
        };
        match played.frame(elapsed) {
            Some((frame, u64::MAX)) => (Some(frame), None),
            Some((frame, more)) => (Some(frame), Some(more)),
            None => (None, played.is_starting().then_some(playing::SOON_MS)),
        }
    }

    /// How many frames are kept of it: none, of one that is played from
    /// its file.
    pub fn frames(&self) -> usize {
        self.frames.len()
    }

    /// Whether it is played from its file, and its frames not kept.
    pub fn is_played(&self) -> bool {
        self.played.is_some()
    }

    /// Its frames in the order they show, each with for how many
    /// milliseconds it does.
    fn shown(&self) -> impl Iterator<Item = (&Handle, u64)> {
        let mut began = 0;
        self.frames.iter().map(move |(frame, ends)| {
            let shows = ends.saturating_sub(began);
            began = *ends;
            (frame, shows)
        })
    }

    /// The bytes its frames take; or, of one that is played, its file
    /// and the frames read ahead.
    fn bytes(&self) -> usize {
        let played = self.played.as_ref().map_or(0, |(_, takes)| *takes);
        played + self.frames.iter().map(|(frame, _)| handle_bytes(frame)).sum::<usize>()
    }
}

/// The bytes the pixels of `handle` take, if it holds pixels.
fn handle_bytes(handle: &Handle) -> usize {
    match handle {
        Handle::Rgba { pixels, .. } => pixels.len(),
        _ => 0,
    }
}

/// A picture ready to draw.
#[derive(Clone)]
pub struct LoadedImage {
    /// Its pixels, as many as it takes where it is shown: see [`sized`].
    /// Of a picture that moves, its first frame.
    pub handle: Handle,
    /// Its frames, if it moves and was asked for in a shape that does
    /// (see [`ImageShape::frames_bytes`]).
    pub animation: Option<Arc<Animation>>,
    /// How large the picture itself is, in the shape it was asked for in:
    /// what it is laid out by. A picture is shown no wider than this many
    /// points, and as tall as its proportions make it.
    pub width: u32,
    pub height: u32,
}

impl LoadedImage {
    /// A picture that does not move: `handle`, of a picture `width` by
    /// `height`.
    pub fn still(handle: Handle, width: u32, height: u32) -> Self {
        Self { handle, animation: None, width, height }
    }

    /// A picture that moves, `width` by `height`: `frames`, in the
    /// order they show, each with for how many milliseconds it does.
    /// `None` of fewer than two: that does not move.
    pub fn moving(frames: Vec<(Handle, u64)>, width: u32, height: u32) -> Option<Self> {
        if frames.len() < 2 {
            return None;
        }
        let mut ends = 0;
        let frames: Vec<(Handle, u64)> = frames
            .into_iter()
            .map(|(frame, shows)| {
                ends += shows.max(1);
                (frame, ends)
            })
            .collect();
        let handle = frames.first()?.0.clone();
        Some(Self { handle, animation: Some(Arc::new(Animation { frames, played: None })), width, height })
    }

    /// A picture that moves, `width` by `height`, whose frames are not
    /// kept: `first` shows until `played` has read one, which takes
    /// `takes` bytes while it plays.
    fn played(first: Handle, played: Played, takes: usize, width: u32, height: u32) -> Self {
        let animation = Animation { frames: Vec::new(), played: Some((played, takes)) };
        Self { handle: first, animation: Some(Arc::new(animation)), width, height }
    }

    /// The bytes the pixels kept take: of all its frames, if it moves.
    fn bytes(&self) -> usize {
        match (&self.animation, &self.handle) {
            (Some(animation), _) => animation.bytes(),
            (None, Handle::Rgba { pixels, .. }) => pixels.len(),
            (None, _) => self.width as usize * self.height as usize * 4,
        }
    }
}

impl fmt::Debug for LoadedImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LoadedImage({}x{})", self.width, self.height)
    }
}

/// The middle square of `pixels`, with everything outside the circle that
/// fits it made transparent, and the circle's edge softened over one pixel.
fn circle(pixels: &image::RgbaImage) -> image::RgbaImage {
    let (width, height) = pixels.dimensions();
    let side = width.min(height);
    let mut square = image::imageops::crop_imm(pixels, (width - side) / 2, (height - side) / 2, side, side).to_image();

    let radius = side as f32 / 2.0;
    for (x, y, pixel) in square.enumerate_pixels_mut() {
        // How far the pixel's centre is inside the circle, in pixels: all
        // the way in is opaque, one pixel out is gone.
        let distance = ((x as f32 + 0.5 - radius).powi(2) + (y as f32 + 0.5 - radius).powi(2)).sqrt();
        let coverage = (radius - distance + 0.5).clamp(0.0, 1.0);
        pixel.0[3] = (f32::from(pixel.0[3]) * coverage).round() as u8;
    }
    square
}

/// What is kept of a picture `width` by `height` pixels, all of one
/// colour, that a page is shared with, on a screen of `scale` pixels to
/// the point: what a card's picture is, made as any is.
#[cfg(test)]
pub(crate) fn thumbnail_of(width: u32, height: u32, scale: f32) -> LoadedImage {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(width, height, image::Rgba([255, 0, 0, 255]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("a picture can be written");
    decode(&bytes, ImageShape::Thumbnail, u64::MAX, scale).expect("and read again")
}

/// How large the middle of a picture `width` by `height` pixels is,
/// `across` wide for every `down` tall: the sides cut off a picture
/// that is wider than that, the top and bottom off one that is taller.
/// All of its other side is kept, and of the side that is cut as many
/// pixels as come nearest those proportions: what is left is off them
/// by half a pixel at most, and fills room of those proportions with
/// nothing to spare that can be seen.
fn middle_size((width, height): (u32, u32), (across, down): (u32, u32)) -> (u32, u32) {
    // `side` times `by` over `over`, to the nearest pixel.
    let nearest = |side: u32, by: u32, over: u32| {
        let over = u64::from(over.max(1));
        ((u64::from(side) * u64::from(by) + over / 2) / over).max(1) as u32
    };
    let (wide, tall) = if u64::from(width) * u64::from(down) >= u64::from(height) * u64::from(across) {
        (nearest(height, across, down), height)
    } else {
        (width, nearest(width, down, across))
    };
    (wide.min(width), tall.min(height))
}

/// The middle of `pixels`, in the proportions `cut`, so many wide for
/// so many tall (see [`middle_size`]).
fn middle(pixels: &image::RgbaImage, cut: (u32, u32)) -> image::RgbaImage {
    let (width, height) = pixels.dimensions();
    let (wide, tall) = middle_size((width, height), cut);
    image::imageops::crop_imm(pixels, (width - wide) / 2, (height - tall) / 2, wide, tall).to_image()
}

/// How many pixels a picture of `width` by `height` pixels, of the shape
/// `shape`, is kept at on a screen of `scale` pixels to the point: as many
/// as it takes where it is shown, in its own proportions.
///
/// A picture in a note is shown as wide as its row, and no wider than it
/// is itself, counting a pixel of it as a point: it is kept at that many
/// points' worth of pixels, which makes a narrow picture larger on a
/// screen of more than a pixel to the point, as drawing it there always
/// did. The other shapes are shown at sizes of their views' choosing, and
/// are only ever made smaller: no larger than the largest of those takes,
/// and in exactly the proportions they are cut to, which is what the room
/// kept for them while they load is in.
fn kept_size((width, height): (u32, u32), shape: ImageShape, scale: f32) -> (u32, u32) {
    let in_proportion =
        |across: u32| ((u64::from(height) * u64::from(across) + u64::from(width) / 2) / u64::from(width).max(1)).max(1) as u32;
    let widest = (shape.widest() * scale).round().max(1.0) as u32;
    let cut = match shape {
        ImageShape::Original | ImageShape::Still => {
            let across = ((width as f32).min(shape.widest()) * scale).round().max(1.0) as u32;
            return (across, in_proportion(across));
        }
        // Whole, and in a square that large: its longer side is what
        // is made to fit.
        ImageShape::Emoji | ImageShape::Icon => {
            let (longer, shorter) = (width.max(height), width.min(height));
            if longer <= widest {
                return (width, height);
            }
            let other = ((u64::from(shorter) * u64::from(widest) + u64::from(longer) / 2) / u64::from(longer)).max(1) as u32;
            return if width >= height { (widest, other) } else { (other, widest) };
        }
        ImageShape::Circle => (1, 1),
        ImageShape::Strip => (STRIP_ASPECT, 1),
        ImageShape::Thumbnail => THUMBNAIL_ASPECT,
    };
    if width <= widest {
        return (width, height);
    }
    // Whole times what it is cut to, where there is room for that.
    match widest / cut.0 {
        0 => (widest, in_proportion(widest)),
        times => (times * cut.0, times * cut.1),
    }
}

/// `pixels`, a picture of the shape `shape`, made the size it is shown at
/// on a screen of `scale` pixels to the point (see [`kept_size`]).
///
/// Colours are weighed by how opaque they are while the picture is made
/// another size: what is behind a see-through pixel is no part of the
/// picture, and would otherwise darken the edge of what is in front of it.
fn sized(mut pixels: image::RgbaImage, shape: ImageShape, scale: f32) -> image::RgbaImage {
    let (width, height) = pixels.dimensions();
    if width == 0 || height == 0 {
        return pixels;
    }
    let (across, down) = kept_size((width, height), shape, scale);
    if (across, down) == (width, height) {
        return pixels;
    }

    let see_through = pixels.pixels().any(|pixel| pixel.0[3] != u8::MAX);
    if see_through {
        for pixel in pixels.pixels_mut() {
            let alpha = u16::from(pixel.0[3]);
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
            }
        }
    }
    let mut pixels = image::imageops::resize(&pixels, across, down, image::imageops::FilterType::CatmullRom);
    if see_through {
        for pixel in pixels.pixels_mut() {
            let alpha = u16::from(pixel.0[3]);
            for channel in &mut pixel.0[..3] {
                // Of a pixel that is wholly see-through, no colour is left to tell.
                *channel = (u16::from(*channel) * 255 + alpha / 2).checked_div(alpha).unwrap_or(0).min(255) as u8;
            }
        }
    }
    pixels
}

/// Decode `bytes` into pixels in the form `shape`, at the size they are
/// shown at on a screen of `scale` pixels to the point, refusing a picture
/// that would decode larger than `max_decoded_bytes`. The format is told
/// from the bytes themselves, not from the address or what the server
/// called it.
fn decode(bytes: &[u8], shape: ImageShape, max_decoded_bytes: u64, scale: f32) -> Result<LoadedImage, String> {
    // A drawing is drawn at the size it is shown at, and is pixels from
    // there on.
    if vector::is_svg(bytes) {
        return drawn(bytes, shape, max_decoded_bytes, scale);
    }
    // One that moves, in a note, is its frames, and so are an emoji, an
    // avatar and the picture across a profile. Whatever keeps them from
    // being read leaves the picture to be read as one that does not.
    if let Some(most) = shape.frames_bytes()
        && let Some(moving) = animated(bytes, shape, scale, max_decoded_bytes, most)
    {
        return Ok(moving);
    }
    let read = || image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string());
    // A large one waits for any other large one to be done with: what is
    // held is nothing, and a decoder that panicked left nothing wrong.
    let (width, height) = read()?.into_dimensions().map_err(|e| e.to_string())?;
    let large = u64::from(width) * u64::from(height) * 4 > LARGE_DECODED_BYTES;
    let _turn = large.then(|| ONE_LARGE.lock().unwrap_or_else(PoisonError::into_inner));
    let mut reader = read()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(max_decoded_bytes);
    reader.limits(limits);
    // Made smaller as it came, in whatever its pixels are made of, and
    // only then given four bytes a pixel.
    let smaller = shrunk(reader.decode().map_err(|e| e.to_string())?, shape, scale);
    let shrunk_width = smaller.width();
    let pixels = smaller.into_rgba8();
    // Cut to its shape first, and made round last: the edge of an avatar
    // is softened over one pixel of the picture kept, not of the one that
    // came.
    let pixels = match shape {
        ImageShape::Original | ImageShape::Still | ImageShape::Emoji | ImageShape::Icon => pixels,
        ImageShape::Circle => middle(&pixels, (1, 1)),
        ImageShape::Strip => middle(&pixels, (STRIP_ASPECT, 1)),
        ImageShape::Thumbnail => middle(&pixels, THUMBNAIL_ASPECT),
    };
    // How large it is, in its shape: as it came, where that was not
    // made smaller, and in the same proportions where it was.
    let (cut_width, cut_height) = pixels.dimensions();
    let times = f64::from(width) / f64::from(shrunk_width.max(1));
    let (width, height) = match shape {
        ImageShape::Original | ImageShape::Still | ImageShape::Emoji | ImageShape::Icon => (width, height),
        _ if times > 1.0 => ((f64::from(cut_width) * times).round() as u32, (f64::from(cut_height) * times).round() as u32),
        _ => (cut_width, cut_height),
    };
    let pixels = sized(pixels, shape, scale);
    let pixels = if shape == ImageShape::Circle { circle(&pixels) } else { pixels };
    let (across, down) = pixels.dimensions();
    Ok(LoadedImage::still(Handle::from_rgba(across, down, pixels.into_raw()), width.max(1), height.max(1)))
}

/// The drawing (SVG) `bytes` are, as pixels in the form `shape`, drawn at
/// the size they are shown at on a screen of `scale` pixels to the point
/// (see [`crate::vector`] for what of a drawing is drawn): sharp at that
/// size, whatever size the drawing says it is.
///
/// As a picture in a note it is as large as it says, and no wider than a
/// row. In every other shape it is as large as that shape is shown at
/// the most: an icon drawn sixteen across fills the room an icon has.
fn drawn(bytes: &[u8], shape: ImageShape, max_decoded_bytes: u64, scale: f32) -> Result<LoadedImage, String> {
    let drawing = vector::read(bytes)?;
    let (width, height) = drawing.size();
    let widest = shape.widest();
    // How many points one of its own measure is shown as.
    let points = match shape {
        ImageShape::Original | ImageShape::Still => (widest / width).min(1.0),
        ImageShape::Emoji | ImageShape::Icon => widest / width.max(height),
        ImageShape::Circle => widest / width.min(height),
        ImageShape::Strip => (widest / width).max(widest / STRIP_ASPECT as f32 / height),
        ImageShape::Thumbnail => (widest / width).max(widest * THUMBNAIL_ASPECT.1 as f32 / THUMBNAIL_ASPECT.0 as f32 / height),
    };
    let pixels = |side: f32| (side * points * scale).round().max(1.0);
    let (across, down) = (pixels(width), pixels(height));
    if across > vector::LARGEST_SIDE as f32
        || down > vector::LARGEST_SIDE as f32
        || across * down * 4.0 > max_decoded_bytes as f32
    {
        return Err(format!("a drawing {across} by {down} is larger than is drawn"));
    }
    let pixels = drawing.drawn(across as u32, down as u32).ok_or("it could not be drawn")?;
    let pixels = match shape {
        ImageShape::Original | ImageShape::Still | ImageShape::Emoji | ImageShape::Icon => pixels,
        ImageShape::Circle => circle(&middle(&pixels, (1, 1))),
        ImageShape::Strip => middle(&pixels, (STRIP_ASPECT, 1)),
        ImageShape::Thumbnail => middle(&pixels, THUMBNAIL_ASPECT),
    };
    let (kept_across, kept_down) = pixels.dimensions();
    // How large it is, in its shape: as a picture in a note, in points.
    let (width, height) = match shape {
        ImageShape::Original | ImageShape::Still => {
            ((width * points).round().max(1.0) as u32, (height * points).round().max(1.0) as u32)
        }
        _ => (kept_across, kept_down),
    };
    Ok(LoadedImage::still(Handle::from_rgba(kept_across, kept_down, pixels.into_raw()), width, height))
}

/// `picture`, as it was decoded, made smaller if it is far larger than
/// what is kept of a picture of the shape `shape` on a screen of `scale`
/// pixels to the point: down to [`SHRUNK_TIMES`] as wide as that, in its
/// own proportions, and never larger than it came.
///
/// A photograph of fifty million pixels is two hundred megabytes at four
/// bytes a pixel, to be shown in a row a few hundred points wide. Made
/// smaller while it is still what it was decoded as, the rest of what is
/// done to it is done to a picture a hundredth the size.
fn shrunk(picture: image::DynamicImage, shape: ImageShape, scale: f32) -> image::DynamicImage {
    let (width, height) = (picture.width(), picture.height());
    let wanted = ((shape.widest() * scale).ceil().max(1.0) as u32).saturating_mul(SHRUNK_TIMES);
    // What a picture is cut to is as wide or as tall as it is: one that
    // is cut has that much of both to be cut from.
    let had = match shape {
        ImageShape::Original | ImageShape::Still => width,
        ImageShape::Circle | ImageShape::Strip | ImageShape::Thumbnail => width.min(height),
        // All of one is kept: its longer side is the one made to fit.
        ImageShape::Emoji | ImageShape::Icon => width.max(height),
    };
    if had <= wanted || width == 0 || height == 0 {
        return picture;
    }
    let across = (u64::from(width) * u64::from(wanted) / u64::from(had)).max(1) as u32;
    let down = (u64::from(height) * u64::from(wanted) / u64::from(had)).max(1) as u32;
    picture.thumbnail_exact(across, down)
}

/// How long a frame that says it shows for `numerator / denominator`
/// milliseconds is shown, in milliseconds (see [`FRAME_DEFAULT_MS`]).
fn frame_ms((numerator, denominator): (u32, u32)) -> u64 {
    let said = u64::from(numerator) / u64::from(denominator.max(1));
    if said < FRAME_SHORTEST_MS { FRAME_DEFAULT_MS } else { said }
}

/// What came of reading the frames of a picture that moves, to keep
/// them.
enum Frames {
    /// All of them, or those that were not left out.
    Kept(LoadedImage),
    /// More than are kept: its first, as it is kept, and how large the
    /// picture is.
    More { first: image::RgbaImage, size: (u32, u32) },
}

/// The frame `frame` as it is kept: at the size a picture in a note is on
/// a screen of a pixel to the point, no larger than it came, whatever
/// the screen: there are many of them. An emoji (`shape`) is small on
/// any, and is made for the screen, of `scale`; and so is an avatar,
/// which is cut to its middle square first and made round last, as one
/// that does not move is. The picture across a profile is cut to its
/// strip first, and is then kept as a picture in a note is: no wider
/// than a profile is on a screen of a pixel to the point.
fn frame_kept(frame: image::Frame, shape: ImageShape, scale: f32) -> image::RgbaImage {
    let pixels = frame.into_buffer();
    match shape {
        ImageShape::Circle => circle(&sized(middle(&pixels, (1, 1)), shape, scale)),
        ImageShape::Emoji => sized(pixels, shape, scale),
        ImageShape::Strip => sized(middle(&pixels, (STRIP_ASPECT, 1)), shape, 1.0),
        _ => sized(pixels, shape, 1.0),
    }
}

/// How large a picture that moves, whose frames are `size` pixels, is
/// in the shape `shape`: as its frames are, or the middle of them that
/// is kept, of an avatar and of the picture across a profile.
fn moving_size(size: (u32, u32), shape: ImageShape) -> (u32, u32) {
    match shape {
        ImageShape::Circle => middle_size(size, (1, 1)),
        ImageShape::Strip => middle_size(size, (STRIP_ASPECT, 1)),
        _ => size,
    }
}

/// The frames `read` gives, each for as long as it says and
/// [as it is kept](frame_kept), in no more than `max_bytes`. Of one that
/// has more, some are left out if it is to be `thinned` (see the
/// [module docs](self)), and otherwise reading ends there: it is then
/// played from its file. What could not be read of them ends them where
/// they are. `None` if that leaves fewer than two: it does not move.
fn frames_kept(read: image::Frames<'_>, shape: ImageShape, scale: f32, max_bytes: usize, thinned: bool) -> Option<Frames> {
    // Every `stride`th frame read is kept, and the others add how long
    // they show to the one kept before them.
    let mut stride = 1;
    let mut kept: Vec<(image::RgbaImage, u64)> = Vec::new();
    let mut size = None;
    let mut bytes = 0;
    for (nth, frame) in read.take(MAX_FRAMES_READ).enumerate() {
        let Ok(frame) = frame else {
            break;
        };
        let shows = frame_ms(frame.delay().numer_denom_ms());
        if nth % stride != 0 {
            if let Some((_, last)) = kept.last_mut() {
                *last += shows;
            }
            continue;
        }
        size.get_or_insert(moving_size(frame.buffer().dimensions(), shape));
        let pixels = frame_kept(frame, shape, scale);
        bytes += pixels.as_raw().len();
        kept.push((pixels, shows));
        if bytes > max_bytes && kept.len() > 2 && !thinned {
            let first = kept.swap_remove(0).0;
            return Some(Frames::More { first, size: size? });
        }
        while bytes > max_bytes && kept.len() > 2 {
            stride *= 2;
            let mut thinned: Vec<(image::RgbaImage, u64)> = Vec::with_capacity(kept.len() / 2 + 1);
            for (at, (pixels, shows)) in kept.drain(..).enumerate() {
                match thinned.last_mut() {
                    Some((_, last)) if at % 2 == 1 => *last += shows,
                    _ => thinned.push((pixels, shows)),
                }
            }
            kept = thinned;
            bytes = kept.iter().map(|(pixels, _)| pixels.as_raw().len()).sum();
        }
    }
    let (width, height) = size?;
    if kept.len() < 2 || bytes > max_bytes {
        return None;
    }
    let frames = kept
        .into_iter()
        .map(|(pixels, shows)| {
            let (across, down) = pixels.dimensions();
            (Handle::from_rgba(across, down, pixels.into_raw()), shows)
        })
        .collect();
    LoadedImage::moving(frames, width, height).map(Frames::Kept)
}

/// What `with` makes of the frames of the picture `bytes` are, read in
/// the order they come, if it is one that moves: a GIF, a WebP or a PNG
/// with more than one frame, none of them larger decoded than
/// `max_decoded_bytes`. `None` for anything else, and for one that could
/// not be read as such.
fn frames_of<T>(bytes: &[u8], max_decoded_bytes: u64, with: impl FnOnce(image::Frames<'_>) -> T) -> Option<T> {
    use image::codecs::gif::GifDecoder;
    use image::codecs::png::PngDecoder;
    use image::codecs::webp::WebPDecoder;
    use image::{AnimationDecoder, ImageDecoder, ImageFormat};

    let mut limits = image::Limits::default();
    limits.max_alloc = Some(max_decoded_bytes);
    let fits = |(width, height): (u32, u32)| u64::from(width) * u64::from(height) * 4 <= max_decoded_bytes;
    match image::guess_format(bytes).ok()? {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(Cursor::new(bytes)).ok()?;
            decoder.set_limits(limits).ok()?;
            fits(decoder.dimensions()).then(|| with(decoder.into_frames()))
        }
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(Cursor::new(bytes)).ok()?;
            decoder.set_limits(limits).ok()?;
            (decoder.has_animation() && fits(decoder.dimensions())).then(|| with(decoder.into_frames()))
        }
        ImageFormat::Png => {
            let mut decoder = PngDecoder::new(Cursor::new(bytes)).ok()?;
            decoder.set_limits(limits).ok()?;
            if !decoder.is_apng().ok()? || !fits(decoder.dimensions()) {
                return None;
            }
            Some(with(decoder.apng().ok()?.into_frames()))
        }
        _ => None,
    }
}

/// The picture `bytes` are, if it is one that moves (see [`frames_of`]):
/// its frames, if they take no more than `max_bytes` as they are kept.
/// One that has more is kept as `bytes`, and its frames are read from
/// those while it plays (see [`crate::playing`]); but an emoji or an
/// avatar, which is small and in every line or row, has some of its
/// frames left out instead (see [`ImageShape::thinned`]).
/// `None` for one that does not move, or could not be read as one that
/// does: it is then read as a picture that does not move, which says
/// what is wrong with it.
fn animated(bytes: &[u8], shape: ImageShape, scale: f32, max_decoded_bytes: u64, max_bytes: usize) -> Option<LoadedImage> {
    let (first, (width, height)) =
        match frames_of(bytes, max_decoded_bytes, |frames| frames_kept(frames, shape, scale, max_bytes, shape.thinned()))?? {
            Frames::Kept(loaded) => return Some(loaded),
            Frames::More { first, size } => (first, size),
        };

    // Read over again from the bytes it came as, each time it is played
    // through: what read them here is let go of.
    let file: Arc<[u8]> = Arc::from(bytes);
    let takes = file.len() + Played::kept_at_most() * first.as_raw().len();
    let read: Arc<playing::Read> = Arc::new(move |take| {
        frames_of(&file, max_decoded_bytes, |frames| {
            for frame in frames.take(MAX_FRAMES_READ) {
                let Ok(frame) = frame else {
                    break;
                };
                let shows = frame_ms(frame.delay().numer_denom_ms());
                let pixels = frame_kept(frame, shape, scale);
                let (across, down) = pixels.dimensions();
                if !take((Handle::from_rgba(across, down, pixels.into_raw()), shows)) {
                    break;
                }
            }
        });
    });
    let (across, down) = first.dimensions();
    Some(LoadedImage::played(Handle::from_rgba(across, down, first.into_raw()), Played::new(read), takes, width, height))
}

/// What a file that keeps a picture starts with: what it is, and which
/// way of writing one this is. One for a picture that does not move, and
/// one for a picture that does.
const KEPT_MAGIC: &[u8; 4] = b"AVT1";
const KEPT_MOVING_MAGIC: &[u8; 4] = b"AVM1";

/// How many bytes the frames of a picture that moves may take, all
/// together, for it to be kept on disk: an emoji of a few hundred frames
/// is within that, and what is past it is fetched at every start.
const KEPT_MOVING_MAX_BYTES: usize = 16 * 1024 * 1024;

/// How many pixels across the largest avatar a file may keep is: past
/// what any screen makes one.
const KEPT_LARGEST_SIDE: u32 = 1024;

/// What the picture `request` asks for is kept on disk as, for a screen
/// of `scale` pixels to the point, if such are kept on disk: its address
/// and how many pixels across it is made at the most, since the same
/// picture made for another screen is another file; and, of an emoji,
/// that it is one, since the same address as an avatar is another
/// picture; and of a still, that it is one, since the address is a
/// video's. Only avatars, emoji and stills are.
///
/// An avatar says that it is one as well: the files written before
/// avatars moved went by the size and the address alone, and each is
/// the first frame of its picture. Those are other files, so that an
/// avatar that moves is asked for again, and not shown still for as
/// long as such a file is fresh.
fn kept_as(request: &ImageRequest, scale: f32) -> Option<String> {
    let side = (request.shape.widest() * scale).round().max(1.0) as u32;
    match request.shape {
        ImageShape::Circle => Some(format!("avatar {side} {}", request.url)),
        ImageShape::Emoji => Some(format!("emoji {side} {}", request.url)),
        ImageShape::Still => Some(format!("still {side} {}", request.url)),
        ImageShape::Original | ImageShape::Strip | ImageShape::Thumbnail | ImageShape::Icon => None,
    }
}

/// `loaded`, as the file that keeps it: how large the picture is, and
/// the pixels kept of it as a PNG. Of one that moves, how long each of
/// its frames shows as well, and its frames one under the other in the
/// one PNG. `None` of one whose pixels are not at hand, and of one that
/// moves in more than [`KEPT_MOVING_MAX_BYTES`] or whose frames are not
/// all one size.
fn kept_file(loaded: &LoadedImage) -> Option<Vec<u8>> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};

    let mut file = Vec::new();
    let (across, down, pixels) = match (&loaded.animation, &loaded.handle) {
        (None, Handle::Rgba { width, height, pixels, .. }) => {
            file.extend(KEPT_MAGIC);
            file.extend(loaded.width.to_le_bytes());
            file.extend(loaded.height.to_le_bytes());
            (*width, *height, pixels.to_vec())
        }
        (Some(animation), Handle::Rgba { width, height, .. }) => {
            // One that is played from its file has no frames to keep.
            if animation.is_played() || animation.bytes() > KEPT_MOVING_MAX_BYTES {
                return None;
            }
            file.extend(KEPT_MOVING_MAGIC);
            file.extend(loaded.width.to_le_bytes());
            file.extend(loaded.height.to_le_bytes());
            file.extend(u32::try_from(animation.frames()).ok()?.to_le_bytes());
            let mut sheet = Vec::with_capacity(animation.bytes());
            for (frame, shows) in animation.shown() {
                let Handle::Rgba { width: frame_width, height: frame_height, pixels, .. } = frame else {
                    return None;
                };
                if (frame_width, frame_height) != (width, height) {
                    return None;
                }
                file.extend(u32::try_from(shows).unwrap_or(u32::MAX).to_le_bytes());
                sheet.extend_from_slice(pixels);
            }
            (*width, height.checked_mul(u32::try_from(animation.frames()).ok()?)?, sheet)
        }
        _ => return None,
    };
    let pixels = image::RgbaImage::from_raw(across, down, pixels)?;
    let encoder = PngEncoder::new_with_quality(&mut file, CompressionType::Default, FilterType::Adaptive);
    image::DynamicImage::ImageRgba8(pixels).write_with_encoder(encoder).ok()?;
    Some(file)
}

/// The pixels of the PNG `png`, which is no wider than a kept picture
/// may be and takes no more than `max_bytes` decoded.
fn kept_pixels(png: &[u8], max_bytes: u64) -> Option<image::RgbaImage> {
    let mut reader = image::ImageReader::with_format(Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(KEPT_LARGEST_SIDE);
    limits.max_alloc = Some(max_bytes);
    reader.limits(limits);
    Some(reader.decode().ok()?.into_rgba8())
}

/// The picture the file `file` keeps (see [`kept_file`]). `None` of
/// anything else: a file is what whoever can write there made it, and
/// one that is not what is written here was not there.
fn from_kept_file(file: &[u8]) -> Option<LoadedImage> {
    let (magic, rest) = file.split_first_chunk::<4>()?;
    let (width, rest) = rest.split_first_chunk::<4>()?;
    let (height, rest) = rest.split_first_chunk::<4>()?;
    let (width, height) = (u32::from_le_bytes(*width).max(1), u32::from_le_bytes(*height).max(1));
    if magic == KEPT_MAGIC {
        let pixels = kept_pixels(rest, u64::from(KEPT_LARGEST_SIDE) * u64::from(KEPT_LARGEST_SIDE) * 4)?;
        if pixels.height() > KEPT_LARGEST_SIDE {
            return None;
        }
        let (across, down) = pixels.dimensions();
        return Some(LoadedImage::still(Handle::from_rgba(across, down, pixels.into_raw()), width, height));
    }
    if magic != KEPT_MOVING_MAGIC {
        return None;
    }
    // How many frames, how long each shows, and all of them one under
    // the other.
    let (count, mut rest) = rest.split_first_chunk::<4>()?;
    let count = u32::from_le_bytes(*count);
    if !(2..=MAX_FRAMES_READ as u32).contains(&count) {
        return None;
    }
    let mut shows = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let (frame, after) = rest.split_first_chunk::<4>()?;
        shows.push(u64::from(u32::from_le_bytes(*frame)));
        rest = after;
    }
    let sheet = kept_pixels(rest, KEPT_MOVING_MAX_BYTES as u64 + 1024)?;
    let (across, all) = sheet.dimensions();
    let down = all / count;
    if down == 0 || down > KEPT_LARGEST_SIDE || down * count != all {
        return None;
    }
    let frame_bytes = across as usize * down as usize * 4;
    let frames = sheet
        .as_raw()
        .chunks_exact(frame_bytes)
        .zip(shows)
        .map(|(pixels, shows)| (Handle::from_rgba(across, down, pixels.to_vec()), shows))
        .collect();
    LoadedImage::moving(frames, width, height)
}

/// What is shown of a picture that was kept on disk but is stale, `stale`,
/// now that it was asked for again and `fetched` came of it; and whether
/// what is on disk is to be forgotten.
///
/// What came is what shows. If nobody answered, or whoever did could not
/// just then, the stale one shows, and stays to be asked for again
/// another time. If the answer was no, or was no picture, it is gone.
fn settled(stale: Option<LoadedImage>, fetched: Result<LoadedImage, Unfetched>) -> (Result<LoadedImage, Unfetched>, bool) {
    match (fetched, stale) {
        (Ok(fetched), _) => (Ok(fetched), false),
        (Err(why), Some(stale)) if why.passing => (Ok(stale), false),
        (Err(why), _) => {
            let forget = !why.passing;
            (Err(why), forget)
        }
    }
}

/// How many videos a still is taken of at once: each is a video
/// fetched and decoded, as far as its first picture.
const STILLS_AT_ONCE: usize = 2;

/// One picture of the video at `url`, for a screen of `scale` pixels to
/// the point: what stands for it until it plays (see
/// [`crate::video::still`]). Of [`STILLS_AT_ONCE`] at a time: the rest
/// wait their turn.
async fn still_of_video(http: &reqwest::Client, url: &str, scale: f32) -> Result<LoadedImage, Unfetched> {
    static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(STILLS_AT_ONCE);
    let _turn = TURNS.acquire().await.map_err(|e| Unfetched::for_good(e.to_string()))?;
    let (http, url) = (http.clone(), url.to_string());
    let taken = tokio::task::spawn_blocking(move || {
        let frame = crate::video::still(&http, &url)?;
        let pixels = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba)
            .ok_or_else(|| Unfetched::for_good("a picture of it that is not all there"))?;
        let (width, height) = pixels.dimensions();
        let pixels = sized(pixels, ImageShape::Still, scale);
        let (across, down) = pixels.dimensions();
        Ok(LoadedImage::still(Handle::from_rgba(across, down, pixels.into_raw()), width.max(1), height.max(1)))
    });
    taken.await.map_err(|e| Unfetched::for_good(e.to_string()))?
}

/// Fetch and decode what is at `url` as a picture of the shape `shape`,
/// for a screen of `scale` pixels to the point. A still is taken of the
/// video that is there.
async fn fetch_from_web(http: &reqwest::Client, url: &str, shape: ImageShape, scale: f32) -> Result<LoadedImage, Unfetched> {
    if shape == ImageShape::Still {
        return still_of_video(http, url, scale).await;
    }
    let bytes = http::get_or_why(http, url, MAX_DOWNLOAD_BYTES).await?;
    let decoded = tokio::task::spawn_blocking(move || decode(&bytes, shape, MAX_DECODED_BYTES, scale)).await;
    decoded.map_err(|e| e.to_string()).and_then(|decoded| decoded).map_err(Unfetched::for_good)
}

/// The picture `request` asks for, for a screen of `scale` pixels to the
/// point: from `disk`, if it is an avatar that is kept there and fresh;
/// fetched and decoded otherwise, and an avatar then kept there (see the
/// [module](self)).
///
/// What could not be fetched may be there later; what was fetched and is
/// no picture that can be shown will not be one then either.
pub async fn fetch(
    http: reqwest::Client,
    disk: Arc<DiskCache>,
    request: ImageRequest,
    scale: f32,
) -> Result<LoadedImage, Unfetched> {
    let Some(kept_as) = kept_as(&request, scale) else {
        return fetch_from_web(&http, &request.url, request.shape, scale).await;
    };
    // Files are read and written off the main thread, as pictures are
    // decoded: a disk may take its time.
    let read = {
        let (disk, kept_as) = (disk.clone(), kept_as.clone());
        tokio::task::spawn_blocking(move || {
            let kept = disk.read(&kept_as, SystemTime::now())?;
            Some((from_kept_file(&kept.bytes)?, kept.fresh))
        })
    };
    let stale = match read.await.ok().flatten() {
        Some((kept, true)) => return Ok(kept),
        Some((kept, false)) => Some(kept),
        None => None,
    };
    let fetched = fetch_from_web(&http, &request.url, request.shape, scale).await;
    let came = fetched.is_ok();
    let (shown, forget) = settled(stale, fetched);
    let keep = shown.as_ref().ok().filter(|_| came).cloned();
    let _ = tokio::task::spawn_blocking(move || match keep.as_ref().and_then(kept_file) {
        Some(file) => disk.write(&kept_as, &file),
        None if forget => disk.forget(&kept_as),
        None => {}
    })
    .await;
    shown
}

/// `picture` as a PNG, written quickly rather than small: it is on its
/// way to a clipboard, not to a disk.
fn encoded_png(picture: &image::DynamicImage) -> Result<Vec<u8>, String> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};

    let mut png = Vec::new();
    let encoder = PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive);
    picture.write_with_encoder(encoder).map_err(|e| e.to_string())?;
    Ok(png)
}

/// The picture `bytes` are, as a PNG, which is what a picture on a
/// clipboard is taken as everywhere: itself, if it is one already;
/// otherwise decoded, turned the way up it says it is, and encoded. An
/// animated picture is its first frame.
pub fn as_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use image::ImageDecoder;
    use image::metadata::Orientation;

    // A drawing, as large as it says it is, and no larger than one is
    // drawn.
    if vector::is_svg(bytes) {
        let drawing = vector::read(bytes)?;
        let (width, height) = drawing.size();
        let times = (vector::LARGEST_SIDE as f32 / width.max(height)).min(1.0);
        let pixels = |side: f32| (side * times).round().max(1.0) as u32;
        let drawn = drawing.drawn(pixels(width), pixels(height)).ok_or("it could not be drawn")?;
        return encoded_png(&image::DynamicImage::ImageRgba8(drawn));
    }

    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let format = reader.format();
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    if format == Some(image::ImageFormat::Png) && orientation == Orientation::NoTransforms {
        return Ok(bytes.to_vec());
    }
    let mut picture = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    picture.apply_orientation(orientation);
    encoded_png(&picture)
}

/// The picture `loaded` shows, as a PNG: the pixels kept of it, which are
/// as many as it takes where it is shown, and may be fewer than it has.
pub fn shown_as_png(loaded: &LoadedImage) -> Result<Vec<u8>, String> {
    let Handle::Rgba { width, height, pixels, .. } = &loaded.handle else {
        return Err("its pixels are not kept".to_string());
    };
    let pixels = image::RgbaImage::from_raw(*width, *height, pixels.to_vec()).ok_or("its pixels are not all there")?;
    encoded_png(&image::DynamicImage::ImageRgba8(pixels))
}

/// What is at `url`, a picture, as a PNG (see [`as_png`]).
pub async fn fetch_as_png(http: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let bytes = http::get(http, url, MAX_DOWNLOAD_BYTES).await?;
    tokio::task::spawn_blocking(move || as_png(&bytes)).await.map_err(|e| e.to_string())?
}

/// What the store has to say about a picture.
pub enum ImageState<'a> {
    Ready(&'a LoadedImage),
    /// Asked for, or about to be.
    Loading,
    /// It could not be fetched or decoded, and won't be tried again this run.
    Failed,
}

struct Entry {
    image: LoadedImage,
    /// When it was last shown, on the store's clock.
    shown: Cell<u64>,
}

/// The pictures loaded so far, by address and form. See the [module docs](self).
pub struct ImageStore {
    loaded: HashMap<ImageRequest, Entry>,
    /// Those that could not be had, and whether that may pass (see
    /// [`Unfetched::passing`]).
    failed: HashMap<ImageRequest, bool>,
    /// The asking for those that are neither.
    requests: Requests<ImageRequest>,
    /// Ticks each time a picture is shown.
    clock: Cell<u64>,
    /// The decoded bytes held, and how many may be.
    bytes: usize,
    budget: usize,
    /// What stands for pictures that are on their way, as drawn (see
    /// [`Self::blur`]).
    blurs: RefCell<HashMap<Blurhash, Handle>>,
}

/// How many pixels a side what stands for a picture on its way is drawn
/// at: it is a few slow waves of colour, and made the size of its room
/// it looks no different drawn larger.
const BLUR_SIDE: u32 = 32;

/// How many of those are kept at the most, a few kilobytes each. They
/// are all let go of then: the ones in view are drawn again.
const BLURS_KEPT: usize = 256;

impl ImageStore {
    /// An empty store keeping at most `budget` decoded bytes, and the
    /// receiving end of its requests.
    pub fn new(budget: usize) -> (Self, mpsc::Receiver<ImageRequest>) {
        let (requests, receiver) = Requests::new(REQUEST_QUEUE, MAX_IN_FLIGHT);
        let store = Self {
            loaded: HashMap::new(),
            failed: HashMap::new(),
            requests,
            clock: Cell::new(0),
            bytes: 0,
            budget,
            blurs: RefCell::default(),
        };
        (store, receiver)
    }

    /// What `blurhash` says a picture looks like from far off, drawn:
    /// to stand in the picture's room until it is there. Square,
    /// whatever the picture is: it is made the size of that room. Drawn
    /// the first time it is asked for, and the same picture from then
    /// on, so that the renderer keeps one copy of it and not one a
    /// frame.
    pub fn blur(&self, blurhash: &Blurhash) -> Handle {
        let mut blurs = self.blurs.borrow_mut();
        if let Some(drawn) = blurs.get(blurhash) {
            return drawn.clone();
        }
        if blurs.len() >= BLURS_KEPT {
            blurs.clear();
        }
        let drawn = Handle::from_rgba(BLUR_SIDE, BLUR_SIDE, blurhash.pixels(BLUR_SIDE, BLUR_SIDE));
        blurs.insert(blurhash.clone(), drawn.clone());
        drawn
    }

    /// The picture at `url`, in the form `shape`, if it is loaded; otherwise
    /// ask for it.
    pub fn get(&self, url: &str, shape: ImageShape) -> ImageState<'_> {
        let request = ImageRequest { url: url.to_string(), shape };
        if let Some(entry) = self.loaded.get(&request) {
            let now = self.clock.get() + 1;
            self.clock.set(now);
            entry.shown.set(now);
            return ImageState::Ready(&entry.image);
        }
        if self.failed.contains_key(&request) {
            return ImageState::Failed;
        }
        self.requests.ask(&request);
        ImageState::Loading
    }

    /// A request reached the app. Returns whether to start loading the
    /// picture: not if it is loaded, failed or on its way already, and not
    /// while [`MAX_IN_FLIGHT`] others are. A request turned away for that
    /// last reason is simply asked again by the next view that needs it.
    pub fn begin(&mut self, request: &ImageRequest) -> bool {
        let wanted = !self.loaded.contains_key(request) && !self.failed.contains_key(request);
        self.requests.begin(request, wanted)
    }

    /// The load `request` started ended. A picture is kept, dropping the
    /// ones least recently shown if the budget is exceeded; a failure is
    /// remembered.
    pub fn finish(&mut self, request: ImageRequest, result: Result<LoadedImage, Unfetched>) {
        self.requests.end(&request);
        match result {
            Ok(image) => {
                self.bytes += image.bytes();
                let now = self.clock.get() + 1;
                self.clock.set(now);
                if let Some(replaced) = self.loaded.insert(request.clone(), Entry { image, shown: Cell::new(now) }) {
                    self.bytes -= replaced.image.bytes();
                }
                self.evict(&request);
            }
            Err(why) => {
                self.failed.insert(request, why.passing);
            }
        }
    }

    /// Have the pictures that failed in a way that may pass asked for
    /// again, by the next view that needs them. Returns how many there
    /// were. For when their reader takes a new look, and not otherwise:
    /// a picture that turns up makes its row taller.
    pub fn try_again(&mut self) -> usize {
        let before = self.failed.len();
        self.failed.retain(|_, passing| !*passing);
        before - self.failed.len()
    }

    /// Drop the pictures least recently shown until the budget is met,
    /// sparing `keep`, which has just arrived.
    fn evict(&mut self, keep: &ImageRequest) {
        while self.bytes > self.budget {
            let oldest = self
                .loaded
                .iter()
                .filter(|(request, _)| *request != keep)
                .min_by_key(|(_, entry)| entry.shown.get())
                .map(|(request, _)| request.clone());
            let Some(request) = oldest else {
                break;
            };
            if let Some(entry) = self.loaded.remove(&request) {
                self.bytes -= entry.image.bytes();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ImageRequest, ImageShape, ImageState, ImageStore, LARGEST_AVATAR, LoadedImage, MAX_DECODED_BYTES, MAX_IN_FLIGHT,
        STRIP_ASPECT, THUMBNAIL_ASPECT, animated, as_png, circle, decode, middle, shown_as_png, shrunk, sized,
    };
    use super::{KEPT_LARGEST_SIDE, fetch, from_kept_file, kept_as, kept_file, settled};
    use crate::http::Unfetched;
    use crate::playing::Played;
    use crate::views::components::{LIST_MAX_WIDTH, POPUP_MAX_WIDTH};
    use cosmic::widget::image::Handle;

    /// A picture of `side`×`side` pixels: `side * side * 4` bytes.
    fn picture(side: u32) -> LoadedImage {
        LoadedImage::still(Handle::from_rgba(side, side, vec![0; (side * side * 4) as usize]), side, side)
    }

    fn original(url: &str) -> ImageRequest {
        ImageRequest { url: url.to_string(), shape: ImageShape::Original }
    }

    fn is_ready(store: &ImageStore, url: &str) -> bool {
        matches!(store.get(url, ImageShape::Original), ImageState::Ready(_))
    }

    fn is_loading(store: &ImageStore, url: &str) -> bool {
        matches!(store.get(url, ImageShape::Original), ImageState::Loading)
    }

    /// Load `url` into `store`: begun, and finished with a `side`×`side` picture.
    fn load(store: &mut ImageStore, url: &str, side: u32) {
        store.begin(&original(url));
        store.finish(original(url), Ok(picture(side)));
    }

    /// A PNG of `width`×`height` pixels of one colour.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba([200, 30, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn a_picture_not_there_is_asked_for_once() {
        let (mut store, mut requests) = ImageStore::new(1_000);

        // A view is built several times before the app gets to the request.
        for _ in 0..3 {
            assert!(is_loading(&store, "https://a"));
        }
        assert_eq!(requests.try_recv().ok(), Some(original("https://a")));
        assert!(requests.try_recv().is_err(), "asked once");

        // On its way: still loading, and not asked for again.
        assert!(store.begin(&original("https://a")));
        assert!(is_loading(&store, "https://a"));
        assert!(requests.try_recv().is_err());
        assert!(!store.begin(&original("https://a")), "a second request for it starts nothing");

        store.finish(original("https://a"), Ok(picture(4)));
        assert!(is_ready(&store, "https://a"));
    }

    #[test]
    fn the_same_address_in_another_form_is_another_picture() {
        let (mut store, mut requests) = ImageStore::new(1_000);
        load(&mut store, "https://a", 4);

        // Loaded as it came; wanted round, it is asked for again.
        assert!(matches!(store.get("https://a", ImageShape::Circle), ImageState::Loading));
        assert_eq!(requests.try_recv().ok(), Some(ImageRequest { url: "https://a".into(), shape: ImageShape::Circle }));
        assert!(is_ready(&store, "https://a"));
    }

    #[test]
    fn what_stands_for_a_picture_on_its_way_is_drawn_once_and_small() {
        use crate::blurhash::Blurhash;
        let (store, mut requests) = ImageStore::new(1_000);
        let (one, other) = (Blurhash::parse("LEHV6nWB2yk8pyo0adR*.7kCMdnj").unwrap(), Blurhash::parse("00OZZy").unwrap());
        let drawn = store.blur(&one);
        let Handle::Rgba { width, height, pixels, .. } = &drawn else {
            unreachable!("it is drawn as pixels");
        };
        assert_eq!((*width, *height, pixels.len()), (32, 32, 32 * 32 * 4));
        // The same picture the next time, and another for another.
        assert_eq!(store.blur(&one).id(), drawn.id());
        assert_ne!(store.blur(&other).id(), drawn.id());
        // Nothing is fetched for it, and it is no part of what is kept
        // of the pictures themselves.
        assert!(requests.try_recv().is_err());
        assert_eq!(store.bytes, 0);

        // No more of them are kept than so many: one more, and those
        // there were are let go of, to be drawn again when asked for.
        for nth in 0..super::BLURS_KEPT {
            let figure = char::from(b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"[nth % 62]);
            store.blur(&Blurhash::parse(&format!("00{figure}{:03}", nth / 62)).unwrap());
        }
        assert!(store.blurs.borrow().len() <= super::BLURS_KEPT);
        assert_ne!(store.blur(&one).id(), drawn.id());
    }

    #[test]
    fn a_picture_that_failed_is_not_tried_again() {
        let (mut store, mut requests) = ImageStore::new(1_000);
        assert!(store.begin(&original("https://broken")));
        store.finish(original("https://broken"), Err(Unfetched::for_good("404")));

        assert!(matches!(store.get("https://broken", ImageShape::Original), ImageState::Failed));
        assert!(requests.try_recv().is_err());
        assert!(!store.begin(&original("https://broken")));
        // Not when its reader takes a new look either: the answer was no.
        assert_eq!(store.try_again(), 0);
        assert!(matches!(store.get("https://broken", ImageShape::Original), ImageState::Failed));
    }

    #[test]
    fn a_picture_nobody_answered_for_is_asked_for_again_at_a_new_look() {
        let (mut store, mut requests) = ImageStore::new(1_000);
        let unreached = || Err(Unfetched { reason: "timed out".into(), passing: true });
        assert!(store.begin(&original("https://slow")));
        store.finish(original("https://slow"), unreached());

        // Until then it is a picture that failed, and stays one: nothing
        // changes under whoever is reading.
        assert!(matches!(store.get("https://slow", ImageShape::Original), ImageState::Failed));
        assert!(requests.try_recv().is_err());
        assert!(!store.begin(&original("https://slow")));

        // A new look: the next view that needs it asks, and it is fetched.
        assert_eq!(store.try_again(), 1);
        assert!(is_loading(&store, "https://slow"));
        assert_eq!(requests.try_recv().ok(), Some(original("https://slow")));
        assert!(store.begin(&original("https://slow")));
        store.finish(original("https://slow"), Ok(picture(10)));
        assert!(is_ready(&store, "https://slow"));
        assert_eq!(store.try_again(), 0);
    }

    #[test]
    fn only_so_many_load_at_once_and_the_rest_ask_again() {
        let (mut store, mut requests) = ImageStore::new(1_000);
        for n in 0..MAX_IN_FLIGHT {
            assert!(store.begin(&original(&format!("https://{n}"))));
        }

        // One more is asked for and turned away...
        assert!(is_loading(&store, "https://late"));
        assert_eq!(requests.try_recv().ok(), Some(original("https://late")));
        assert!(!store.begin(&original("https://late")));

        // ...so the next view that needs it asks again, and once there is
        // room it starts.
        assert!(is_loading(&store, "https://late"));
        assert_eq!(requests.try_recv().ok(), Some(original("https://late")));
        store.finish(original("https://0"), Ok(picture(1)));
        assert!(store.begin(&original("https://late")));
    }

    #[test]
    fn over_budget_the_pictures_least_recently_shown_go_first() {
        // Room for two 4×4 pictures (64 bytes each), not three.
        let (mut store, _requests) = ImageStore::new(150);
        load(&mut store, "https://a", 4);
        load(&mut store, "https://b", 4);
        // `a` is on screen again; `b` hasn't been shown since it arrived.
        assert!(is_ready(&store, "https://a"));

        load(&mut store, "https://c", 4);

        assert!(is_ready(&store, "https://a"));
        assert!(is_ready(&store, "https://c"));
        assert!(is_loading(&store, "https://b"), "dropped, and asked for again when shown");
    }

    #[test]
    fn a_picture_larger_than_the_budget_is_still_shown() {
        let (mut store, _requests) = ImageStore::new(10);
        load(&mut store, "https://big", 4);
        assert!(is_ready(&store, "https://big"));
    }

    #[test]
    fn a_picture_is_decoded_from_its_bytes() {
        let decoded = decode(&png(3, 2), ImageShape::Original, 1_000, 1.0).unwrap();
        assert_eq!((decoded.width, decoded.height), (3, 2));
    }

    /// How many pixels a decoded picture is kept at.
    fn kept(loaded: &LoadedImage) -> (u32, u32) {
        match &loaded.handle {
            Handle::Rgba { width, height, .. } => (*width, *height),
            _ => panic!("pixels are what is kept"),
        }
    }

    #[test]
    fn a_picture_is_kept_at_the_size_it_is_shown_at_and_laid_out_by_its_own() {
        let row = LIST_MAX_WIDTH as u32;
        let decoded = |width, height, scale| decode(&png(width, height), ImageShape::Original, 1 << 26, scale).unwrap();

        // Wider than its row: as many pixels as the row is across on the
        // screen, and as many down as its proportions make that.
        let wide = decoded(row * 4, row * 2, 1.0);
        assert_eq!(kept(&wide), (row, row / 2));
        assert_eq!(
            kept(&decoded(row * 4, row * 2, 1.7)),
            ((row as f32 * 1.7).round() as u32, (row as f32 * 1.7 / 2.0).round() as u32)
        );
        // What it is laid out by is its own size, whatever is kept of it:
        // its row is as tall as it was when its note said how large it is.
        assert_eq!((wide.width, wide.height), (row * 4, row * 2));

        // Narrower: shown a point to the pixel, so kept as it came where a
        // point is a pixel, and as large as it is drawn where it is more.
        assert_eq!(kept(&decoded(200, 100, 1.0)), (200, 100));
        let narrow = decoded(200, 100, 1.5);
        assert_eq!(kept(&narrow), (300, 150));
        assert_eq!((narrow.width, narrow.height), (200, 100));
        // Exactly its row's width, a pixel to the point: nothing to do.
        assert_eq!(kept(&decoded(row, 10, 1.0)), (row, 10));
        // However thin, something is kept of it.
        assert_eq!(kept(&decoded(row * 100, 1, 1.0)), (row, 1));
    }

    #[test]
    fn the_other_shapes_are_made_no_larger_than_they_are_ever_shown() {
        let largest = LARGEST_AVATAR as u32;
        let avatar = |side, scale| kept(&decode(&png(side, side), ImageShape::Circle, 1 << 26, scale).unwrap());
        assert_eq!(avatar(1_000, 1.0), (largest, largest));
        assert_eq!(avatar(1_000, 2.0), (largest * 2, largest * 2));
        // Smaller than that already: kept as it came, on any screen.
        assert_eq!(avatar(40, 1.0), (40, 40));
        assert_eq!(avatar(40, 2.0), (40, 40));

        // A strip and a thumbnail stay exactly the shape they are cut to,
        // which the room kept for them while they load is in, whatever
        // the screen: nothing moves when they arrive.
        for scale in [1.0, 1.25, 1.7, 2.0] {
            let (across, down) = kept(&decode(&png(3_000, 3_000), ImageShape::Strip, 1 << 26, scale).unwrap());
            assert_eq!(across, down * STRIP_ASPECT, "at {scale}");
            assert!(
                across as f32 <= 640.0 * scale && across as f32 > 640.0 * scale - STRIP_ASPECT as f32 - 1.0,
                "at {scale}: {across}"
            );
            let (across, down) = kept(&decode(&png(3_000, 3_000), ImageShape::Thumbnail, 1 << 26, scale).unwrap());
            assert_eq!(across * THUMBNAIL_ASPECT.1, down * THUMBNAIL_ASPECT.0, "at {scale}");
        }

        // Made round after it is made small: the corners are see-through,
        // and the edge is one pixel of what is kept.
        let round = decode(&png(1_000, 1_000), ImageShape::Circle, 1 << 26, 1.0).unwrap();
        let Handle::Rgba { pixels, .. } = &round.handle else { panic!("pixels are what is kept") };
        let alpha = |x: u32, y: u32| pixels[((y * largest + x) * 4 + 3) as usize];
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(largest / 2, largest / 2), 255);
        assert_eq!(alpha(1, largest / 2), 255, "one pixel in from the edge is inside the circle");
    }

    #[test]
    fn what_is_behind_a_see_through_pixel_does_not_darken_what_is_made_smaller() {
        // White, opaque on the left half; black, and wholly see-through, on
        // the right: what a logo on no ground looks like in a file.
        let logo = image::RgbaImage::from_fn(LIST_MAX_WIDTH as u32 * 4, 8, |x, _| {
            if x < LIST_MAX_WIDTH as u32 * 2 { image::Rgba([255, 255, 255, 255]) } else { image::Rgba([0, 0, 0, 0]) }
        });
        let small = sized(logo, ImageShape::Original, 1.0);
        assert_eq!(small.width(), LIST_MAX_WIDTH as u32);
        // Wherever anything of the picture is left, it is as white as it was.
        for pixel in small.pixels().filter(|pixel| pixel.0[3] > 8) {
            assert!(pixel.0[..3].iter().all(|&channel| channel >= 250), "{:?}", pixel.0);
        }
        assert!(small.pixels().any(|pixel| pixel.0[3] == 255) && small.pixels().any(|pixel| pixel.0[3] == 0));
    }

    #[test]
    fn the_budget_counts_the_pixels_kept_not_the_pictures_own() {
        // Sixteen times the row's pixels as it came; one row's worth kept.
        let row = LIST_MAX_WIDTH as u32;
        let big = decode(&png(row * 4, row * 4), ImageShape::Original, 1 << 28, 1.0).unwrap();
        assert_eq!(big.bytes(), (row * row * 4) as usize);
    }

    #[test]
    fn a_picture_far_larger_than_it_is_kept_is_made_smaller_as_it_came() {
        use image::{DynamicImage, RgbImage};

        let picture = |width: u32, height: u32| DynamicImage::ImageRgb8(RgbImage::new(width, height));
        let size = |picture: DynamicImage| (picture.width(), picture.height());
        // In a note, twice as wide as its row at the most, in its own
        // proportions, and still three bytes a pixel.
        let row = LIST_MAX_WIDTH as u32;
        let smaller = shrunk(picture(4 * row, 6 * row), ImageShape::Original, 1.0);
        assert!(matches!(smaller, DynamicImage::ImageRgb8(_)));
        assert_eq!(size(smaller), (2 * row, 3 * row));
        // On a screen of two pixels to the point it is kept twice as large.
        assert_eq!(size(shrunk(picture(8 * row, 4 * row), ImageShape::Original, 2.0)), (4 * row, 2 * row));
        // One that is not that large is left as it is, however tall.
        assert_eq!(size(shrunk(picture(2 * row, 50 * row), ImageShape::Original, 1.0)), (2 * row, 50 * row));
        assert_eq!(size(shrunk(picture(10, 10), ImageShape::Original, 1.0)), (10, 10));
        // One that is cut keeps enough of both to be cut from.
        let avatar = 2 * LARGEST_AVATAR as u32;
        assert_eq!(size(shrunk(picture(3_000, 2_000), ImageShape::Circle, 1.0)), (avatar * 3 / 2, avatar));
        assert_eq!(size(shrunk(picture(2_000, 3_000), ImageShape::Circle, 1.0)), (avatar, avatar * 3 / 2));
    }

    #[test]
    fn a_picture_that_was_made_smaller_is_still_as_large_as_it_came() {
        // Far wider than a row: laid out by its own size, kept at the row's.
        let row = LIST_MAX_WIDTH as u32;
        let wide = decode(&png(3_000, 1_500), ImageShape::Original, MAX_DECODED_BYTES, 1.0).unwrap();
        assert_eq!((wide.width, wide.height), (3_000, 1_500));
        assert_eq!(wide.bytes(), (row * (row / 2) * 4) as usize);
        // Cut to a shape, it is as large as what was cut out of it.
        let round = decode(&png(3_000, 1_500), ImageShape::Circle, MAX_DECODED_BYTES, 1.0).unwrap();
        assert_eq!((round.width, round.height), (1_500, 1_500));
        assert_eq!(round.bytes(), (LARGEST_AVATAR as usize).pow(2) * 4);
        // And one that is larger than a picture could be decoded at all
        // before is one now: a phone's photograph.
        assert!(u64::from(3_000_u32) * 1_500 * 4 < super::LARGE_DECODED_BYTES);
        assert!(4_284 * 5_712 * 4 > super::LARGE_DECODED_BYTES && 4_284 * 5_712 * 4 < MAX_DECODED_BYTES);
    }

    #[test]
    fn a_picture_that_would_decode_too_large_is_refused() {
        // 100×100 pixels are 40,000 bytes decoded, however small the file.
        let file = png(100, 100);
        assert!(file.len() < 1_000, "one colour compresses to almost nothing");
        assert!(decode(&file, ImageShape::Original, 39_999, 1.0).is_err());
        assert!(decode(&file, ImageShape::Original, 40_000, 1.0).is_ok());
    }

    #[test]
    fn bytes_that_are_not_a_picture_are_refused() {
        assert!(decode(b"<html>not found</html>", ImageShape::Original, 1_000, 1.0).is_err());
        assert!(decode(&[], ImageShape::Original, 1_000, 1.0).is_err());
    }

    #[test]
    fn an_avatar_is_the_middle_square_made_round() {
        // Wide: red on the left third, green in the middle, blue on the right.
        let wide = image::RgbaImage::from_fn(300, 100, |x, _| match x / 100 {
            0 => image::Rgba([255, 0, 0, 255]),
            1 => image::Rgba([0, 255, 0, 255]),
            _ => image::Rgba([0, 0, 255, 255]),
        });

        let round = circle(&wide);

        assert_eq!(round.dimensions(), (100, 100), "the middle square");
        assert_eq!(round.get_pixel(50, 50).0, [0, 255, 0, 255], "the middle of the picture, opaque");
        assert_eq!(round.get_pixel(2, 50).0, [0, 255, 0, 255], "the circle reaches the edge of the square");
        for corner in [(0, 0), (99, 0), (0, 99), (99, 99)] {
            assert_eq!(round.get_pixel(corner.0, corner.1).0[3], 0, "corner {corner:?} is outside the circle");
        }

        // Decoding as an avatar does the same.
        let decoded = decode(&png(40, 90), ImageShape::Circle, 1_000_000, 1.0).unwrap();
        assert_eq!((decoded.width, decoded.height), (40, 40));
    }

    #[test]
    fn a_strip_is_the_middle_of_the_picture_three_times_as_wide_as_tall() {
        // Tall: red on top, green in the middle, blue at the bottom.
        let tall = image::RgbaImage::from_fn(300, 900, |_, y| match y / 300 {
            0 => image::Rgba([255, 0, 0, 255]),
            1 => image::Rgba([0, 255, 0, 255]),
            _ => image::Rgba([0, 0, 255, 255]),
        });
        let strip = |pixels: &image::RgbaImage| middle(pixels, (STRIP_ASPECT, 1));
        let cut = strip(&tall);
        assert_eq!(cut.dimensions(), (300, 100), "top and bottom cut off");
        assert_eq!(cut.get_pixel(150, 0).0, [0, 255, 0, 255], "the middle of the picture");
        assert_eq!(cut.get_pixel(150, 99).0, [0, 255, 0, 255]);

        // Wider than a strip: the sides go. Already a strip: nothing does.
        assert_eq!(strip(&image::RgbaImage::new(1_000, 100)).dimensions(), (300, 100));
        assert_eq!(strip(&image::RgbaImage::new(1_500, 500)).dimensions(), (1_500, 500));
        // Too small to cut anything from.
        assert_eq!(strip(&image::RgbaImage::new(2, 5)).dimensions(), (2, 1));

        // Decoding as a strip does the same.
        let decoded = decode(&png(90, 90), ImageShape::Strip, 1_000_000, 1.0).unwrap();
        assert_eq!((decoded.width, decoded.height), (90, 30));
    }

    #[test]
    fn a_thumbnail_is_the_middle_of_the_picture_in_its_own_proportions() {
        let thumbnail = |width, height| middle(&image::RgbaImage::new(width, height), THUMBNAIL_ASPECT).dimensions();
        // As pages make the pictures they are shared with: a little wide.
        assert_eq!(thumbnail(1_200, 630), (1_120, 630));
        // One whose height the proportions don't go into: as near them
        // as its pixels come, and not short of them by a row's worth.
        assert_eq!(thumbnail(1_200, 600), (1_067, 600));
        assert_eq!(thumbnail(600, 1_200), (600, 338));
        for (width, height) in [(1_200, 600), (1_280, 640), (800, 418), (97, 61), (61, 97), (2_400, 1_256)] {
            let (wide, tall) = thumbnail(width, height);
            let off = (f64::from(wide) * 9.0 - f64::from(tall) * 16.0).abs();
            assert!(off <= 8.0, "{width} by {height} is cut to {wide} by {tall}");
            assert!(wide == width || tall == height);
        }
        // Square, and tall: the top and bottom go.
        assert_eq!(thumbnail(400, 400), (400, 225));
        assert_eq!(thumbnail(320, 1_000), (320, 180));
        // Already so: nothing goes. Too small to cut anything from: nothing can.
        assert_eq!(thumbnail(1_280, 720), (1_280, 720));
        assert_eq!(thumbnail(3, 2), (3, 2));

        let decoded = decode(&png(160, 160), ImageShape::Thumbnail, 1_000_000, 1.0).unwrap();
        assert_eq!((decoded.width, decoded.height), (160, 90));
    }

    #[test]
    fn a_picture_for_the_clipboard_is_a_png_the_way_up_it_says_it_is() {
        use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
        use std::io::Cursor;

        // Three wide and two tall, each pixel a colour of its own.
        let picture = DynamicImage::ImageRgb8(RgbImage::from_fn(3, 2, |x, y| Rgb([(x * 80) as u8, (y * 120) as u8, 200])));
        let encoded = |format: ImageFormat| {
            let mut bytes = Vec::new();
            picture.write_to(&mut Cursor::new(&mut bytes), format).unwrap();
            bytes
        };
        let read = |png: &[u8]| image::load_from_memory_with_format(png, ImageFormat::Png).unwrap();

        // A PNG is itself.
        let png = encoded(ImageFormat::Png);
        assert_eq!(as_png(&png).unwrap(), png);
        // What is no PNG is made one, with the same pixels.
        let from_webp = read(&as_png(&encoded(ImageFormat::WebP)).unwrap());
        assert_eq!(from_webp.to_rgb8(), picture.to_rgb8());

        // A JPEG that says it lies on its side is turned upright: after
        // its JFIF header, an EXIF block that says so and nothing else.
        let jpeg = encoded(ImageFormat::Jpeg);
        let exif =
            [&[0xFF, 0xE1, 0, 34][..], b"Exif\0\0MM\0\x2A\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0"].concat();
        let sideways = [&jpeg[..20], &exif, &jpeg[20..]].concat();
        let upright = read(&as_png(&sideways).unwrap());
        assert_eq!((upright.width(), upright.height()), (2, 3));
        let as_it_is = read(&as_png(&jpeg).unwrap());
        assert_eq!((as_it_is.width(), as_it_is.height()), (3, 2));

        assert!(as_png(b"not a picture").is_err());
    }

    #[test]
    fn what_is_shown_of_a_picture_is_a_png_of_the_pixels_kept() {
        let pixels: Vec<u8> = (0..2 * 3 * 4).map(|nth| nth as u8 * 10).collect();
        let loaded = LoadedImage::still(Handle::from_rgba(2, 3, pixels.clone()), 20, 30);
        let png = shown_as_png(&loaded).unwrap();
        let read = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap();
        assert_eq!((read.width(), read.height()), (2, 3));
        assert_eq!(read.into_rgba8().into_raw(), pixels);
    }

    /// A GIF `side` pixels a side, whose frames are each all of one of
    /// `colours` and show for as many milliseconds as is said with it.
    fn gif(side: u32, colours: &[([u8; 3], u32)]) -> Vec<u8> {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::{Delay, Frame};

        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            encoder.set_repeat(Repeat::Infinite).unwrap();
            for ([red, green, blue], shows) in colours {
                let pixels = image::RgbaImage::from_pixel(side, side, image::Rgba([*red, *green, *blue, 255]));
                encoder.encode_frame(Frame::from_parts(pixels, 0, 0, Delay::from_numer_denom_ms(*shows, 1))).unwrap();
            }
        }
        bytes
    }

    /// The colour of the first pixel of `frame`.
    fn colour(frame: &Handle) -> [u8; 3] {
        let Handle::Rgba { pixels, .. } = frame else {
            panic!("a frame is kept as its pixels");
        };
        [pixels[0], pixels[1], pixels[2]]
    }

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];

    #[test]
    fn a_picture_that_moves_is_kept_as_its_frames_each_for_as_long_as_it_says() {
        // The second shows for no time it says: for as long as such do.
        let moving = gif(4, &[(RED, 200), (GREEN, 0), (BLUE, 300)]);
        let loaded = decode(&moving, ImageShape::Original, MAX_DECODED_BYTES, 2.0).unwrap();
        assert_eq!((loaded.width, loaded.height), (4, 4));
        let animation = loaded.animation.as_ref().expect("it moves");
        assert_eq!(animation.frames(), 3);
        // No larger than it came, whatever the screen; and all of it is
        // counted against what is kept.
        assert_eq!(loaded.bytes(), 3 * 4 * 4 * 4);
        assert_eq!(colour(&loaded.handle), RED, "its first frame stands for it");

        let at = |elapsed: u64| animation.at(elapsed).map(|(frame, more)| (colour(frame), more)).unwrap();
        assert_eq!(at(0), (RED, 200));
        assert_eq!(at(199), (RED, 1));
        assert_eq!(at(200), (GREEN, 100));
        assert_eq!(at(300), (BLUE, 300));
        assert_eq!(at(599), (BLUE, 1));
        // And over again.
        assert_eq!(at(600), (RED, 200));
        assert_eq!(at(600 * 1_000 + 250), (GREEN, 50));
    }

    #[test]
    fn a_picture_beside_a_link_stays_still_and_so_does_one_of_a_single_frame() {
        let moving = gif(8, &[(RED, 100), (GREEN, 100)]);
        for shape in [ImageShape::Thumbnail, ImageShape::Icon] {
            let still = decode(&moving, shape, MAX_DECODED_BYTES, 1.0).unwrap();
            assert!(still.animation.is_none(), "{shape:?}");
        }
        let one = decode(&gif(8, &[(RED, 100)]), ImageShape::Original, MAX_DECODED_BYTES, 1.0).unwrap();
        assert!(one.animation.is_none());
        assert_eq!(one.bytes(), 8 * 8 * 4);
        // One whose frames would decode too large is refused, as any
        // picture is.
        assert!(decode(&moving, ImageShape::Original, 8 * 8 * 4 - 1, 1.0).is_err());
    }

    /// A drawing `width` by `height`, by what it says: its left half red
    /// and its right half blue.
    fn drawing(width: u32, height: u32) -> Vec<u8> {
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 2 1" preserveAspectRatio="none">
            <rect width="1" height="1" fill="#ff0000"/><rect x="1" width="1" height="1" fill="#0000ff"/></svg>"##
        )
        .into_bytes()
    }

    #[test]
    fn a_drawing_is_drawn_at_the_size_it_is_shown_at_whatever_size_it_says_it_is() {
        let kept = |loaded: &LoadedImage| match &loaded.handle {
            Handle::Rgba { width, height, .. } => (*width, *height),
            _ => panic!("pixels are kept"),
        };
        let read = |width, height, shape, scale| decode(&drawing(width, height), shape, MAX_DECODED_BYTES, scale).unwrap();

        // In a note it is as large as it says, in points, and drawn for
        // the screen: sharp on one of two pixels to the point.
        let small = read(100, 50, ImageShape::Original, 2.0);
        assert_eq!(((small.width, small.height), kept(&small)), ((100, 50), (200, 100)));
        assert!(small.animation.is_none());
        assert_eq!((colour(&small.handle), small.bytes()), (RED, 200 * 100 * 4));
        // And no wider than a row.
        let wide = read(4_000, 1_000, ImageShape::Original, 1.0);
        let row = LIST_MAX_WIDTH as u32;
        let down = (row as f32 / 4.0).round() as u32;
        assert_eq!(((wide.width, wide.height), kept(&wide)), ((row, down), (row, down)));

        // An icon made sixteen across fills the room an icon has, all of
        // it, and so does one made a thousand across.
        for across in [16, 1_000] {
            let icon = read(across, across / 2, ImageShape::Icon, 2.0);
            assert_eq!(kept(&icon), (96, 48), "{across}");
            assert_eq!((icon.width, icon.height), (96, 48));
        }
        let emoji = read(10, 10, ImageShape::Emoji, 1.0);
        assert_eq!(kept(&emoji), (32, 32));

        // What is cut is its middle, as of any picture: an avatar is
        // round, with nothing at its corners.
        let avatar = read(300, 100, ImageShape::Circle, 1.0);
        assert_eq!(kept(&avatar), (LARGEST_AVATAR as u32, LARGEST_AVATAR as u32));
        let Handle::Rgba { pixels, .. } = &avatar.handle else { panic!("pixels are kept") };
        assert_eq!(pixels[3], 0, "the corner is cut away");
        let thumbnail = read(100, 100, ImageShape::Thumbnail, 1.0);
        assert_eq!(kept(&thumbnail), (320, 180));
        let strip = read(100, 100, ImageShape::Strip, 1.0);
        assert_eq!(kept(&strip).1, kept(&strip).0 / 3);

        // One that would be drawn too large is refused, and so is one
        // that is no drawing after all.
        assert!(decode(&drawing(100, 100), ImageShape::Original, 100 * 100 * 4 - 1, 1.0).is_err());
        assert!(decode(b"<svg", ImageShape::Original, MAX_DECODED_BYTES, 1.0).is_err());
        // As a PNG for the clipboard it is as large as it says.
        let png = as_png(&drawing(100, 50)).unwrap();
        let copied = image::load_from_memory(&png).unwrap();
        assert_eq!((copied.width(), copied.height()), (100, 50));
    }

    #[test]
    fn the_icon_of_a_site_is_kept_whole_and_small_whatever_it_came_as() {
        let kept = |loaded: &LoadedImage| match &loaded.handle {
            Handle::Rgba { width, height, .. } => (*width, *height),
            _ => panic!("pixels are kept"),
        };
        // A large one is made the size an icon is on the screen; a small
        // one is left as it came.
        let large = decode(&png(180, 180), ImageShape::Icon, MAX_DECODED_BYTES, 2.0).unwrap();
        assert_eq!((kept(&large), (large.width, large.height)), ((96, 96), (180, 180)));
        let small = decode(&png(16, 16), ImageShape::Icon, MAX_DECODED_BYTES, 2.0).unwrap();
        assert_eq!((kept(&small), (small.width, small.height)), ((16, 16), (16, 16)));

        // An `.ico`, which is what most sites have, is read: the largest
        // picture in it.
        let mut ico = Vec::new();
        {
            use image::codecs::ico::{IcoEncoder, IcoFrame};
            let frame = |side: u32| {
                let pixels = image::RgbaImage::from_pixel(side, side, image::Rgba([0, 255, 0, 255]));
                IcoFrame::as_png(pixels.as_raw(), side, side, image::ExtendedColorType::Rgba8).unwrap()
            };
            IcoEncoder::new(&mut ico).encode_images(&[frame(16), frame(32)]).unwrap();
        }
        let read = decode(&ico, ImageShape::Icon, MAX_DECODED_BYTES, 1.0).unwrap();
        assert_eq!((kept(&read), colour(&read.handle)), ((32, 32), GREEN));
        // It is not kept on disk.
        let asked = ImageRequest { url: "https://example.com/favicon.ico".to_string(), shape: ImageShape::Icon };
        assert_eq!(kept_as(&asked, 1.0), None);
    }

    #[test]
    fn an_emoji_of_more_frames_than_are_kept_moves_at_its_pace_in_fewer_steps() {
        // Ten frames of 100 ms, in room for four: every fourth is kept,
        // each for as long as those left out after it showed.
        let colours: Vec<([u8; 3], u32)> = (0..10).map(|nth| ([nth * 20, 0, 0], 100)).collect();
        let frame = 4 * 4 * 4;
        let thinned = animated(&gif(4, &colours), ImageShape::Emoji, 1.0, MAX_DECODED_BYTES, 4 * frame).expect("it still moves");
        let animation = thinned.animation.as_ref().unwrap();
        assert_eq!((animation.frames(), animation.is_played()), (3, false));
        assert!(thinned.bytes() <= 4 * frame);
        let at = |elapsed: u64| animation.at(elapsed).map(|(frame, more)| (colour(frame)[0], more)).unwrap();
        assert_eq!([at(0), at(400), at(800)], [(0, 400), (80, 400), (160, 200)]);
        assert_eq!(at(1_000), (0, 400), "as long as it was, once through");

        // In room for all of them, all are kept.
        let whole = animated(&gif(4, &colours), ImageShape::Emoji, 1.0, MAX_DECODED_BYTES, 10 * frame).unwrap();
        assert_eq!(whole.animation.as_ref().unwrap().frames(), 10);
        // And what is no picture that moves is none.
        assert!(animated(b"not a picture", ImageShape::Emoji, 1.0, MAX_DECODED_BYTES, 10 * frame).is_none());
        assert!(LoadedImage::moving(vec![(Handle::from_rgba(1, 1, vec![0; 4]), 100)], 1, 1).is_none());
    }

    #[test]
    fn a_picture_of_more_frames_than_are_kept_is_played_from_its_file_every_frame_in_turn() {
        // Ten frames of 100 ms, in room for four: none is left out, and
        // none is kept but the first, which shows until one is read.
        let colours: Vec<([u8; 3], u32)> = (0..10).map(|nth| ([nth * 20, 0, 0], 100)).collect();
        let (frame, file) = (4 * 4 * 4, gif(4, &colours));
        let played = animated(&file, ImageShape::Original, 1.0, MAX_DECODED_BYTES, 4 * frame).expect("it moves");
        let animation = played.animation.as_ref().unwrap();
        assert_eq!((animation.frames(), animation.is_played()), (0, true));
        assert_eq!(colour(&played.handle)[0], 0);
        assert_eq!((played.width, played.height), (4, 4));
        // What it takes is its file and the few frames read ahead,
        // however many frames it has.
        assert_eq!(played.bytes(), file.len() + Played::kept_at_most() * frame);
        // It is no picture to keep on disk: there are no frames to keep.
        assert!(kept_file(&played).is_none());

        // Asked at the time each frame is due, from when the first was
        // shown, it shows each in turn, and the first again after the last.
        let shows = |elapsed: u64| {
            let started = std::time::Instant::now();
            loop {
                match animation.frame(elapsed) {
                    (Some(frame), Some(more)) => return (colour(&frame)[0], more),
                    (_, more) => assert!(more.is_some() && started.elapsed().as_secs() < 5, "it never came"),
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        assert_eq!(shows(5_000), (0, 100));
        for nth in 1..=10_u8 {
            let at = 5_000 + 100 * u64::from(nth);
            let wanted = (nth % 10) * 20;
            let started = std::time::Instant::now();
            // The reader is a thread of its own: it has the frame soon.
            while shows(at).0 != wanted && started.elapsed().as_secs() < 5 {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert_eq!(shows(at), (wanted, 100), "the frame at {at}");
        }

        // In room for all of them, all are kept, as ever.
        let whole = animated(&file, ImageShape::Original, 1.0, MAX_DECODED_BYTES, 10 * frame).unwrap();
        assert_eq!((whole.animation.as_ref().unwrap().frames(), whole.animation.as_ref().unwrap().is_played()), (10, false));
    }

    /// The pixels kept of `loaded`.
    fn pixels(loaded: &LoadedImage) -> Vec<u8> {
        match &loaded.handle {
            Handle::Rgba { pixels, .. } => pixels.to_vec(),
            _ => panic!("its pixels are kept"),
        }
    }

    #[test]
    fn an_avatar_is_read_back_from_its_file_as_it_was_shown() {
        // Larger than it is kept, and not square: cut, made round and
        // made smaller, which is what the file is to save doing again.
        let avatar = decode(&png(300, 200), ImageShape::Circle, MAX_DECODED_BYTES, 1.0).unwrap();
        assert_eq!(kept(&avatar), (LARGEST_AVATAR as u32, LARGEST_AVATAR as u32));
        let file = kept_file(&avatar).unwrap();
        let read = from_kept_file(&file).unwrap();
        assert_eq!((read.width, read.height), (avatar.width, avatar.height));
        assert_eq!(kept(&read), kept(&avatar));
        assert_eq!(pixels(&read), pixels(&avatar));
        assert!(read.animation.is_none());
        assert!(file.len() < pixels(&avatar).len(), "smaller on disk than in memory: {}", file.len());

        // A file that is anything else was not there: another's, cut
        // short, with something else in it, or a picture far too large.
        assert!(from_kept_file(b"").is_none());
        assert!(from_kept_file(&png(4, 4)).is_none());
        assert!(from_kept_file(&file[..file.len() / 2]).is_none());
        assert!(from_kept_file(&[&file[..12], b"no picture"].concat()).is_none());
        let huge = [&file[..12], &png(KEPT_LARGEST_SIDE + 1, 2)[..]].concat();
        assert!(from_kept_file(&huge).is_none());

        // One that moves is kept another way, and a file says which it
        // is: the one read as the other is not there.
        let moving =
            animated(&gif(4, &[([255, 0, 0], 100), ([0, 255, 0], 100)]), ImageShape::Original, 1.0, MAX_DECODED_BYTES, 1_000_000)
                .unwrap();
        let mut as_still = kept_file(&moving).unwrap();
        assert!(from_kept_file(&as_still).is_some_and(|read| read.animation.is_some()));
        as_still[..4].copy_from_slice(super::KEPT_MAGIC);
        assert!(from_kept_file(&as_still).is_none());
        // And a still one taller than any is kept is not there either.
        let tall = [&file[..12], &png(2, KEPT_LARGEST_SIDE + 1)[..]].concat();
        assert!(from_kept_file(&tall).is_none());
    }

    #[test]
    fn only_avatars_and_emoji_are_kept_on_disk_and_one_made_for_another_screen_is_another_file() {
        let asked = |shape: ImageShape| ImageRequest { url: "https://example.com/a.jpg".to_string(), shape };
        assert_eq!(kept_as(&asked(ImageShape::Circle), 1.0).as_deref(), Some("avatar 72 https://example.com/a.jpg"));
        assert_eq!(kept_as(&asked(ImageShape::Circle), 2.0).as_deref(), Some("avatar 144 https://example.com/a.jpg"));
        // An emoji at the address of an avatar is another picture.
        assert_eq!(kept_as(&asked(ImageShape::Emoji), 1.0).as_deref(), Some("emoji 32 https://example.com/a.jpg"));
        assert_eq!(kept_as(&asked(ImageShape::Emoji), 2.0).as_deref(), Some("emoji 64 https://example.com/a.jpg"));
        for other in [ImageShape::Original, ImageShape::Strip, ImageShape::Thumbnail] {
            assert_eq!(kept_as(&asked(other), 1.0), None);
        }
    }

    #[test]
    fn a_stale_avatar_shows_when_nobody_answers_and_goes_when_the_answer_is_no() {
        let failed = |passing: bool| Err(Unfetched { reason: "why".into(), passing });
        let side = |settled: &(Result<LoadedImage, Unfetched>, bool)| settled.0.as_ref().map(|shown| shown.width).ok();

        // What came is what shows, whatever was kept.
        let came = settled(Some(picture(1)), Ok(picture(2)));
        assert_eq!((side(&came), came.1), (Some(2), false));
        // Nobody answered: the stale one, which stays for another time.
        let unreached = settled(Some(picture(1)), failed(true));
        assert_eq!((side(&unreached), unreached.1), (Some(1), false));
        // The answer was no: nothing shows, and what was kept goes.
        let gone = settled(Some(picture(1)), failed(false));
        assert_eq!((side(&gone), gone.1), (None, true));
        // With nothing kept, a failure is the failure it was.
        let nothing = settled(None, failed(true));
        assert!(matches!(&nothing, (Err(why), false) if why.passing));
    }

    #[test]
    fn an_avatar_on_disk_is_shown_with_nobody_asked_and_asked_for_again_once_stale() {
        use crate::disk_cache::DiskCache;
        use std::sync::Arc;
        use std::time::{Duration, SystemTime};

        crate::http::name_tls_provider();
        let directory = std::env::temp_dir().join(format!("avestruz-test-{}-avatars", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let day = Duration::from_secs(24 * 60 * 60);
        let disk = Arc::new(DiskCache::at(directory.clone(), 7 * day, 30 * day, 1_000_000));
        // Nothing listens there, so whatever shows came from the disk.
        let unreached = |shape: ImageShape| ImageRequest { url: "https://127.0.0.1:9/avatar.jpg".to_string(), shape };
        let avatar = unreached(ImageShape::Circle);
        let kept_as = kept_as(&avatar, 1.0).unwrap();
        let file = kept_file(&decode(&png(300, 200), ImageShape::Circle, MAX_DECODED_BYTES, 1.0).unwrap()).unwrap();
        let aged = |days: u32| {
            disk.write(&kept_as, &file);
            let path = std::fs::read_dir(&directory).unwrap().next().unwrap().unwrap().path();
            std::fs::File::options().write(true).open(path).unwrap().set_modified(SystemTime::now() - days * day).unwrap();
        };

        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let http = crate::http::client();
            let fetch = |request: ImageRequest, scale: f32| fetch(http.clone(), disk.clone(), request, scale);

            // Not there: it is asked for, and nobody answers.
            assert!(fetch(avatar.clone(), 1.0).await.is_err_and(|why| why.passing));
            // There and fresh: shown, with nobody asked.
            aged(1);
            let largest = LARGEST_AVATAR as u32;
            assert_eq!(fetch(avatar.clone(), 1.0).await.map(|shown| kept(&shown)).ok(), Some((largest, largest)));
            // A still of a video is kept likewise, as a still: shown
            // with the video not looked at, and it is no avatar.
            let still = unreached(ImageShape::Still);
            assert!(fetch(still.clone(), 1.0).await.is_err());
            let taken = LoadedImage::still(Handle::from_rgba(96, 54, vec![9; 96 * 54 * 4]), 96, 54);
            let still_as = super::kept_as(&still, 1.0).unwrap();
            assert_ne!(still_as, kept_as);
            disk.write(&still_as, &kept_file(&taken).unwrap());
            assert_eq!(fetch(still.clone(), 1.0).await.map(|shown| kept(&shown)).ok(), Some((96, 54)));
            disk.forget(&still_as);
            // Made for another screen, or wanted in another shape, it is
            // not what is there.
            assert!(fetch(avatar.clone(), 2.0).await.is_err());
            assert!(fetch(unreached(ImageShape::Original), 1.0).await.is_err());
            // Stale: asked for again. Nobody answers, so it shows all the
            // same, and stays there.
            aged(10);
            assert!(fetch(avatar.clone(), 1.0).await.is_ok());
            assert!(disk.read(&kept_as, SystemTime::now()).is_some_and(|kept| !kept.fresh));
            // What is in a file that is not one of these was not there.
            disk.write(&kept_as, b"something else");
            assert!(fetch(avatar.clone(), 1.0).await.is_err());

            // The answer is no (an address that is not fetched): what
            // was kept of it, stale, goes.
            let refused = ImageRequest { url: "http://127.0.0.1:9/avatar.jpg".to_string(), shape: ImageShape::Circle };
            let refused_as = super::kept_as(&refused, 1.0).unwrap();
            disk.write(&refused_as, &file);
            for kept in std::fs::read_dir(&directory).unwrap() {
                let old = SystemTime::now() - 10 * day;
                std::fs::File::options().write(true).open(kept.unwrap().path()).unwrap().set_modified(old).unwrap();
            }
            assert!(fetch(refused, 1.0).await.is_err_and(|why| !why.passing));
            assert!(disk.read(&refused_as, SystemTime::now()).is_none());
        });
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn an_emoji_is_kept_whole_and_small_and_moves_if_it_does() {
        let side = super::LARGEST_EMOJI as u32;
        let emoji = |width, height, scale| decode(&png(width, height), ImageShape::Emoji, MAX_DECODED_BYTES, scale).unwrap();
        // Large, it is made as small as the largest one shows, on the
        // screen it is for, and is laid out by its own size.
        let large = emoji(512, 512, 1.0);
        assert_eq!((kept(&large), (large.width, large.height)), ((side, side), (512, 512)));
        assert_eq!(kept(&emoji(512, 512, 2.0)), (2 * side, 2 * side));
        // None of it is cut away: its longer side is the one that fits.
        assert_eq!(kept(&emoji(600, 200, 1.0)), (side, side / 3 + 1));
        assert_eq!(kept(&emoji(200, 600, 1.0)), (side / 3 + 1, side));
        let wide = emoji(600, 200, 1.0);
        assert_eq!((wide.width, wide.height), (600, 200));
        // Small, it is as it came.
        assert_eq!(kept(&emoji(20, 16, 2.0)), (20, 16));

        // One that moves keeps its frames, each as small.
        let frames = [([255, 0, 0], 100), ([0, 255, 0], 100), ([0, 0, 255], 100)];
        let moving = decode(&gif(200, &frames), ImageShape::Emoji, MAX_DECODED_BYTES, 1.0).unwrap();
        let animation = moving.animation.as_ref().expect("it moves");
        assert_eq!(animation.frames(), 3);
        assert_eq!(kept(&moving), (side, side));
        let Some((Handle::Rgba { width, height, .. }, _)) = animation.at(150) else { panic!("a frame of pixels") };
        assert_eq!((*width, *height), (side, side));
    }

    /// A GIF `width` by `height`, of two frames of 100 ms: the first
    /// red on its left third, green in the middle and blue on the
    /// right, and the second all white.
    fn striped_gif(width: u32, height: u32) -> Vec<u8> {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::{Delay, Frame};

        let striped = image::RgbaImage::from_fn(width, height, |x, _| match x * 3 / width {
            0 => image::Rgba([255, 0, 0, 255]),
            1 => image::Rgba([0, 255, 0, 255]),
            _ => image::Rgba([0, 0, 255, 255]),
        });
        let white = image::RgbaImage::from_pixel(width, height, image::Rgba([255, 255, 255, 255]));
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            encoder.set_repeat(Repeat::Infinite).unwrap();
            for pixels in [striped, white] {
                encoder.encode_frame(Frame::from_parts(pixels, 0, 0, Delay::from_numer_denom_ms(100, 1))).unwrap();
            }
        }
        bytes
    }

    #[test]
    fn an_avatar_that_moves_keeps_its_frames_each_the_middle_square_made_round() {
        let side = super::LARGEST_AVATAR as u32;
        let frame_pixels = |frame: &Handle| match frame {
            Handle::Rgba { width, height, pixels, .. } => image::RgbaImage::from_raw(*width, *height, pixels.to_vec()).unwrap(),
            _ => panic!("a frame is kept as its pixels"),
        };
        // Wide, and larger than an avatar is kept: each frame is cut to
        // its middle, made as small as an avatar is on the screen it is
        // for, and made round.
        for scale in [1.0, 2.0] {
            let across = (side as f32 * scale) as u32;
            let moving = decode(&striped_gif(600, 200), ImageShape::Circle, MAX_DECODED_BYTES, scale).unwrap();
            assert_eq!(((moving.width, moving.height), kept(&moving)), ((200, 200), (across, across)));
            let animation = moving.animation.as_ref().expect("it moves");
            assert_eq!((animation.frames(), animation.is_played()), (2, false));
            let frames: Vec<image::RgbaImage> = animation.shown().map(|(frame, _)| frame_pixels(frame)).collect();
            for (frame, middle) in frames.iter().zip([[0, 255, 0, 255], [255, 255, 255, 255]]) {
                assert_eq!(frame.dimensions(), (across, across));
                assert_eq!(frame.get_pixel(across / 2, across / 2).0, middle, "the middle of the picture, opaque");
                assert_eq!(frame.get_pixel(2, across / 2).0, middle, "the circle reaches the edge of the square");
                for corner in [(0, 0), (across - 1, 0), (0, across - 1), (across - 1, across - 1)] {
                    assert_eq!(frame.get_pixel(corner.0, corner.1).0[3], 0, "corner {corner:?} is outside the circle");
                }
            }
            assert_eq!(frame_pixels(&moving.handle), frames[0], "its first frame stands for it");
        }
        // Small, its frames are as large as they came.
        let small = decode(&striped_gif(40, 90), ImageShape::Circle, MAX_DECODED_BYTES, 2.0).unwrap();
        assert_eq!(((small.width, small.height), kept(&small)), ((40, 40), (40, 40)));
        assert_eq!(small.animation.as_ref().map(|animation| animation.frames()), Some(2));
        // One of a single frame does not move, and is the avatar it
        // always was.
        let one = decode(&gif(8, &[(RED, 100)]), ImageShape::Circle, MAX_DECODED_BYTES, 1.0).unwrap();
        assert!(one.animation.is_none());
    }

    #[test]
    fn a_picture_across_a_profile_that_moves_keeps_its_frames_each_cut_to_the_strip() {
        const WHITE: [u8; 3] = [255, 255, 255];
        let colours = |animation: &super::Animation| animation.shown().map(|(frame, _)| colour(frame)).collect::<Vec<_>>();
        // Wider than a strip: the sides of each frame go, which leaves
        // the green in the middle of the first. Small, its frames are
        // as large as they came, on any screen.
        let moving = decode(&striped_gif(900, 100), ImageShape::Strip, MAX_DECODED_BYTES, 2.0).unwrap();
        assert_eq!(((moving.width, moving.height), kept(&moving)), ((300, 100), (300, 100)));
        let animation = moving.animation.as_ref().expect("it moves");
        assert_eq!((animation.frames(), animation.is_played()), (2, false));
        assert_eq!(colours(animation), [GREEN, WHITE]);
        assert_eq!(colour(&moving.handle), GREEN, "its first frame stands for it");
        assert_eq!(moving.bytes(), 2 * 300 * 100 * 4);

        // Wider than a profile is: it is as large as what was cut out
        // of it, and its frames are kept as wide as a profile is where
        // a point is a pixel, whatever the screen, as those of a
        // picture in a note are, and exactly the shape of a strip.
        let down = POPUP_MAX_WIDTH as u32 / STRIP_ASPECT;
        for scale in [1.0, 2.0] {
            let wide = decode(&striped_gif(1_500, 250), ImageShape::Strip, MAX_DECODED_BYTES, scale).unwrap();
            assert_eq!(((wide.width, wide.height), kept(&wide)), ((750, 250), (down * STRIP_ASPECT, down)), "at {scale}");
            let animation = wide.animation.as_ref().expect("it moves");
            for (frame, _) in animation.shown() {
                let Handle::Rgba { width, height, .. } = frame else { panic!("a frame is kept as its pixels") };
                assert_eq!((*width, *height), (down * STRIP_ASPECT, down), "at {scale}");
            }
        }

        // One of more frames than are kept is played from its file, as
        // a picture in a note is: none of them is left out. Ten frames
        // four across and one down, in room for four.
        let many: Vec<([u8; 3], u32)> = (0..10).map(|nth| ([nth * 20, 0, 0], 100)).collect();
        let played = animated(&gif(4, &many), ImageShape::Strip, 1.0, MAX_DECODED_BYTES, 4 * 4 * 4).expect("it moves");
        let animation = played.animation.as_ref().unwrap();
        assert_eq!((animation.frames(), animation.is_played()), (0, true));
        assert_eq!(((played.width, played.height), kept(&played)), ((4, 1), (4, 1)));
        assert_eq!(ImageShape::Strip.frames_bytes(), Some(super::MAX_ANIMATION_BYTES));
        // It is not kept on disk, as one that does not move is not.
        let asked = ImageRequest { url: "https://example.com/wide.gif".to_string(), shape: ImageShape::Strip };
        assert_eq!(kept_as(&asked, 1.0), None);
        // One of a single frame does not move, and is the strip it
        // always was.
        let one = decode(&gif(9, &[(RED, 100)]), ImageShape::Strip, MAX_DECODED_BYTES, 1.0).unwrap();
        assert!(one.animation.is_none());
        assert_eq!((one.width, one.height), (9, 3));
    }

    #[test]
    fn an_avatar_of_more_frames_than_are_kept_has_some_left_out_and_is_not_played_from_its_file() {
        // Ten frames of 100 ms, in room for four: as an emoji.
        let colours: Vec<([u8; 3], u32)> = (0..10).map(|nth| ([nth * 20, 0, 0], 100)).collect();
        let frame = 4 * 4 * 4;
        let thinned = animated(&gif(4, &colours), ImageShape::Circle, 1.0, MAX_DECODED_BYTES, 4 * frame).expect("it still moves");
        let animation = thinned.animation.as_ref().unwrap();
        assert_eq!((animation.frames(), animation.is_played()), (3, false));
        assert!(thinned.bytes() <= 4 * frame);
        let ends: Vec<u64> = [0, 400, 800].map(|at| animation.at(at).unwrap().1).to_vec();
        assert_eq!(ends, [400, 400, 200], "as long as it was, once through");
        // What an avatar's frames may take is less than a picture's in
        // a note, and holds a good many of the largest all the same.
        let largest = (super::LARGEST_AVATAR * super::SCALE_UNKNOWN) as usize;
        let held = super::MAX_AVATAR_FRAMES_BYTES / (largest * largest * 4);
        assert!(super::MAX_AVATAR_FRAMES_BYTES < super::MAX_ANIMATION_BYTES && held >= 100, "{held}");
        assert_eq!(ImageShape::Circle.frames_bytes(), Some(super::MAX_AVATAR_FRAMES_BYTES));
    }

    #[test]
    fn an_avatar_that_moves_is_read_back_from_its_file_with_its_frames() {
        let pixels = |handle: &Handle| match handle {
            Handle::Rgba { pixels, .. } => pixels.to_vec(),
            _ => panic!("pixels are what is kept"),
        };
        let moving = decode(&striped_gif(300, 200), ImageShape::Circle, MAX_DECODED_BYTES, 2.0).unwrap();
        let read = from_kept_file(&kept_file(&moving).unwrap()).unwrap();
        let largest = 2 * LARGEST_AVATAR as u32;
        assert_eq!(((read.width, read.height), kept(&read)), ((200, 200), (largest, largest)));
        let shown =
            |animation: &super::Animation| animation.shown().map(|(frame, shows)| (pixels(frame), shows)).collect::<Vec<_>>();
        let (was, is) = (moving.animation.as_ref().unwrap(), read.animation.as_ref().unwrap());
        assert_eq!(is.frames(), 2);
        assert_eq!(shown(is), shown(was));
        assert_eq!(pixels(&read.handle), pixels(&moving.handle));
        // As many frames as an avatar may keep are no more than a file
        // may: one that moves is always kept on disk.
        assert!(super::MAX_AVATAR_FRAMES_BYTES <= super::KEPT_MOVING_MAX_BYTES);
    }

    #[test]
    fn an_emoji_is_read_back_from_its_file_as_it_was_shown_with_its_frames_if_it_moves() {
        let pixels = |handle: &Handle| match handle {
            Handle::Rgba { pixels, .. } => pixels.to_vec(),
            _ => panic!("pixels are what is kept"),
        };
        // One that does not move, wider than tall.
        let still = decode(&png(300, 100), ImageShape::Emoji, MAX_DECODED_BYTES, 2.0).unwrap();
        let read = from_kept_file(&kept_file(&still).unwrap()).unwrap();
        assert!(read.animation.is_none());
        assert_eq!(((read.width, read.height), kept(&read)), ((300, 100), kept(&still)));
        assert_eq!(pixels(&read.handle), pixels(&still.handle));

        // One that moves: every frame, for as long as it showed.
        let frames = [([255, 0, 0], 100), ([0, 255, 0], 250), ([0, 0, 255], 40)];
        let moving = decode(&gif(200, &frames), ImageShape::Emoji, MAX_DECODED_BYTES, 1.0).unwrap();
        let file = kept_file(&moving).unwrap();
        let read = from_kept_file(&file).unwrap();
        assert_eq!((read.width, read.height), (200, 200));
        let (was, is) = (moving.animation.as_ref().unwrap(), read.animation.as_ref().unwrap());
        assert_eq!(is.frames(), 3);
        let shown =
            |animation: &super::Animation| animation.shown().map(|(frame, shows)| (pixels(frame), shows)).collect::<Vec<_>>();
        assert_eq!(shown(is), shown(was));
        assert_eq!(shown(is).iter().map(|(_, shows)| *shows).collect::<Vec<_>>(), [100, 250, 40]);
        assert_eq!(pixels(&read.handle), pixels(&moving.handle), "what shows before it moves is its first frame");

        // A file that is not what was written is not there: cut short,
        // saying more frames than it has, or fewer than move.
        assert!(from_kept_file(&file[..file.len() / 2]).is_none());
        for count in [0u32, 1, 4, 5_000] {
            let mut wrong = file.clone();
            wrong[12..16].copy_from_slice(&count.to_le_bytes());
            assert!(from_kept_file(&wrong).is_none(), "{count} frames");
        }
        // And one that moves in more than is kept is not written.
        let many: Vec<(Handle, u64)> = (0..5).map(|_| (Handle::from_rgba(1024, 1024, vec![0; 1024 * 1024 * 4]), 100)).collect();
        assert!(kept_file(&LoadedImage::moving(many, 1024, 1024).unwrap()).is_none());
    }
}
