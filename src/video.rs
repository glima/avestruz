// SPDX-License-Identifier: MIT

//! Videos notes link to, played where the link was: in the note's row.
//!
//! A video is not played until its reader presses play: the server it
//! is on sees that request, a video is large, and it has sound. Before
//! that, one that brings no picture to stand for it is read as far as
//! its first when it comes into view, and no more of it is fetched
//! than that takes (see [`still`]).
//! Then GStreamer does the work. A `playbin` fetches the address and decodes
//! what it finds, the sound goes to the system's output, and the pictures
//! come here, each scaled to what a row can show and the toolkit draws at
//! once (see [`FRAME_MAX_PIXELS`]) and converted to RGBA, through an
//! `appsink`. The app looks for a new one thirty times a second
//! while a video plays (see [`TICK_PLAYING`]) and shows the latest.
//!
//! ```mermaid
//! flowchart LR
//!     url["An https address"] --> playbin["playbin: fetches, demuxes, decodes"]
//!     playbin -->|"sound"| audio["The system's audio output"]
//!     playbin -->|"pictures"| convert["videoconvert, videoscale: RGBA, no larger than is drawn at once"]
//!     convert --> sink["appsink: keeps the latest frame, drops the rest"]
//!     sink -->|"taken at each tick"| playback["Playback: the frame as an image, where it is, how long it is"]
//!     playback --> row["The row's video box"]
//! ```
//!
//! A video that can't be played says why, where it would have played: as
//! GStreamer says it, unless there is a better reason to give. There is
//! one when what there was to play of it was not all there is, because
//! yt-dlp did not get past YouTube: then that is said, and not what the
//! player made of what was left (see [`crate::youtube`]).
//!
//! One video plays at a time, and it plays while it is on screen. The
//! rows of a list are built anew each time the popup is, and only those in
//! view: so [`Videos`] counts the times the popup is built, a row that
//! shows the video says so as it is built, and a video no row has shown
//! through a few builds of the popup, and for a moment, is held. That is
//! one rule for a row scrolled out of view and for another view shown in
//! the list's place. A closed popup is not built at all, and holds its
//! video as it closes.
//!
//! Whether a video's sound is off, and how loud it is, is asked of what
//! plays it, not kept here (see [`SOUND_EVERY`]): where the system
//! remembers how an app's sound was left, as PipeWire and PulseAudio do, a
//! video starts as the last one ended, muted if that was and as loud as
//! that was, and the mute button and its slider say so.
//!
//! A video that was not played to its end plays on from where it was
//! left, the next time it is played: after another was played in its
//! place, and after the applet was started again. Where that is is said
//! as it plays, every few seconds, and when it is held, sent elsewhere
//! or let go of ([`Videos::take_left`]), and kept beside the event store
//! for as long as notes are (see [`crate::nostr::watched`]). One that is
//! started is told where it was left before it has anything to play
//! ([`Videos::was_left`]), and goes there once it has. Nothing is kept
//! of one left within a few seconds of its start or of its end
//! ([`LEFT_MARGIN_SECONDS`]), or of one with no length, which is live.
//!
//! A video plays at the speed its reader chose (see [`Speed`]), which
//! holds for the next one too until the applet is started again. A speed
//! is a seek: to where the video is, to play on from there at another
//! rate. Its sound keeps its pitch, where GStreamer has the element for
//! that (`scaletempo`).
//!
//! The room a video takes in its row is settled before anything of it is
//! known ([`box_size`]): as wide as the row, in the proportions the note
//! says it has, or those of most videos if it doesn't say. What plays is
//! fitted inside, so a row is the same height before, while and after.
//!
//! Sound alone that a note links to, a song or something said, is played
//! the same way and by the same [`Playback`], as a video with no pictures:
//! one thing plays at a time, whichever it is, and sound too plays while
//! its row is on screen. It has the bar a video has and no room over it
//! (see [`sound_box`](crate::views::components::sound_box)). Where a video is read
//! as it comes, sound is fetched whole, into a file GStreamer keeps while
//! it may be played: a short Ogg file does not play from its start
//! otherwise.
//!
//! A video is read as it comes, from its start on. One that has had
//! nothing to show for a while, and is not still filling up
//! ([`STALLED`]), may be one that can't be played that way: a file with
//! all its pictures first and its sound after them never has the first
//! of both within reach, and GStreamer waits for both, for ever and
//! without saying so. Its reader is then offered to have all of
//! it fetched, as sound is, and played from that
//! ([`Videos::fetch_whole`]). It is an offer and not done unasked: most
//! videos that are slow to start are only slow, and one fetched whole is
//! fetched whole whether it is watched to its end or not.
//!
//! A link to YouTube is to a page, and what there is to play of it has to
//! be found first (see [`crate::youtube`]). Its [`Playback`] is there from
//! the press, saying it is on its way, and gets its player when the
//! stream is found.
//!
//! The address comes from whoever wrote the note. Only `https` is played,
//! and it is GStreamer that fetches it: its decoders read what a stranger
//! sent, which is one more reason nothing plays unasked.

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use cosmic::iced::Size;
use cosmic::widget::image::Handle;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use gstreamer_video::prelude::*;

use crate::http::Unfetched;
use crate::partial::{Partial, Sent};
use crate::youtube;

/// How often a video that plays is looked at for a new frame, and how
/// often one that doesn't, while the popup is open: it may still have a
/// frame to show after a seek, or something to say.
pub const TICK_PLAYING: Duration = Duration::from_millis(33);
pub const TICK_PAUSED: Duration = Duration::from_millis(250);

/// How long a video plays on with no row showing it, and through how
/// many builds of the popup, before it is held. Both, because neither
/// says it alone: a popup that took its time to draw has let a moment go
/// by without being built again, and one that is built several times
/// before it is drawn once has not been long about it.
const UNSEEN: Duration = Duration::from_millis(700);
const UNSEEN_VIEWS: u64 = 3;

/// How long a video that is read as it comes may have nothing to show,
/// while it is not filling up either, before its reader is offered to
/// have all of it fetched: longer than one that is merely slow takes
/// once it has what it needs.
pub(crate) const STALLED: Duration = Duration::from_secs(6);

/// How long a playlist may have nothing to show before it is said not
/// to be starting: a live stream is some pieces in before it shows
/// anything, each of them seconds long, and takes longer than a file
/// does.
pub(crate) const STALLED_PLAYLIST: Duration = Duration::from_secs(20);

/// How far in anything is at the most, in seconds: past that, what a
/// player says of where it is means that it does not know.
const POSITION_MAX_SECONDS: f64 = 1e9;

/// How often a video is asked whether its sound is off, and how loud it
/// is. That is not the mute button's alone to say: the system may start a
/// video's sound as it left this app's last, off included, and a mixer
/// can turn it off, on, up or down at any time. The button and its slider
/// show what is so, a moment later at most.
const SOUND_EVERY: Duration = Duration::from_millis(250);

/// How loud a video is, as its reader is shown it and sets it: from `0.0`
/// to `1.0`, on the scale a system's mixer shows, where half way sounds
/// about half as loud. What plays it counts in amplitude, which is that
/// cubed: half way there is an eighth.
fn shown_volume(amplitude: f64) -> f64 {
    amplitude.clamp(0.0, 1.0).cbrt()
}

/// The amplitude that is shown as `shown` (see [`shown_volume`]).
fn amplitude(shown: f64) -> f64 {
    shown.clamp(0.0, 1.0).powi(3)
}

/// How fast a video plays: `1` is as it was made. One of [`Speed::ALL`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speed(f64);

impl Default for Speed {
    fn default() -> Self {
        Self(1.0)
    }
}

impl Speed {
    /// The speeds there are to choose from, the slowest first.
    pub const ALL: [Self; 6] = [Self(0.5), Self(0.75), Self(1.0), Self(1.25), Self(1.5), Self(2.0)];

    /// As a player says it: `1×`, `1.25×`.
    pub fn label(self) -> String {
        format!("{}\u{d7}", self.0)
    }

    /// Whether this is the speed a video was made to play at.
    pub fn is_usual(self) -> bool {
        self == Self::default()
    }
}

/// How loud a video is, as its button says it at a glance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loudness {
    /// Its sound is off, or turned all the way down.
    Off,
    Low,
    Medium,
    High,
}

/// The most pixels a frame has on either side when it is handed over:
/// more than the popup shows at any scale, and far fewer than a video may
/// have. Frames are copied thirty times a second.
const FRAME_MAX_SIDE: i32 = 960;

/// The most pixels a frame has in all: as many as one of the usual
/// proportions has at [`FRAME_MAX_SIDE`] wide. A squarer one has fewer
/// on its longer side for it.
///
/// It is what the toolkit draws at once. A picture of under two
/// mebibytes ([`DRAWN_AT_ONCE_BYTES`]) it puts on screen in the frame it
/// is first drawn in; a larger one it hands to another thread first, and
/// draws nothing in its place meanwhile. A video's picture is another
/// each time it is looked at, so one that large would be replaced before
/// it was ever ready: the video would flicker between a picture now and
/// then and the black behind it.
const FRAME_MAX_PIXELS: u32 = (FRAME_MAX_SIDE * FRAME_MAX_SIDE * USUAL_ASPECT.1 as i32 / USUAL_ASPECT.0 as i32) as u32;

/// How many bytes of RGBA the toolkit takes for too many to draw in the
/// frame they are first asked for in (`MAX_SYNC_SIZE`, in iced's image
/// cache): what [`FRAME_MAX_PIXELS`] is held under.
const DRAWN_AT_ONCE_BYTES: u32 = 2 * 1024 * 1024;
const _: () = assert!(FRAME_MAX_PIXELS * 4 < DRAWN_AT_ONCE_BYTES);

/// The most bits a second taken of a video that comes in several sizes
/// to choose from, as the playlist of a live one lists them: about what
/// one 720 lines tall takes. Its pictures are shown no larger than
/// [`FRAME_MAX_SIDE`], so the sizes over that would be fetched and
/// decoded to be scaled down.
const STREAM_BITRATE_MAX: u32 = 3_500_000;

/// The proportions a video is given room for when its note doesn't say
/// its own: what most videos have.
const USUAL_ASPECT: (u32, u32) = (16, 9);

/// Whether `url` is the address of a playlist (HLS, `.m3u8`): a list of
/// the pieces something is had in, which is how a live stream is had,
/// and goes on for as long as the stream does. It is played as it
/// comes and can't be fetched whole.
pub fn is_playlist(url: &str) -> bool {
    reqwest::Url::parse(url)
        .is_ok_and(|url| url.path().rsplit_once('.').is_some_and(|(_, ends)| ends.eq_ignore_ascii_case("m3u8")))
}

/// The room a video takes in a row `width` wide, when its note says it is
/// `size` pixels, or doesn't say: the whole width, as tall as its
/// proportions make that, and never taller than it is wide. A video taller
/// than that plays between bars, with its controls still in view.
pub fn box_size(size: Option<(u32, u32)>, width: f32) -> Size {
    let (across, down) = size.filter(|(across, down)| *across > 0 && *down > 0).unwrap_or(USUAL_ASPECT);
    let height = width * down as f32 / across as f32;
    Size::new(width, height.min(width))
}

/// `seconds` as a player says it: `0:07`, `12:34`, `1:02:03`.
pub fn clock(seconds: f64) -> String {
    let seconds = if seconds.is_finite() && seconds > 0.0 { seconds as u64 } else { 0 };
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// One picture of a video: RGBA, row after row, with nothing between the
/// rows.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The picture `sample` carries, copied out row by row: a row may be
/// longer in the buffer than the pixels it holds.
fn frame_of(sample: &gst::Sample) -> Option<Frame> {
    let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;
    let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(sample.buffer()?, &info).ok()?;
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    let stride = usize::try_from(*frame.plane_stride().first()?).ok()?;
    let row = width * 4;
    if row == 0 || stride < row {
        return None;
    }
    let mut rgba = Vec::with_capacity(row * height);
    for line in frame.plane_data(0).ok()?.chunks(stride).take(height) {
        rgba.extend_from_slice(line.get(..row)?);
    }
    (rgba.len() == row * height).then_some(Frame { width: frame.width(), height: frame.height(), rgba })
}

/// GStreamer, started once. What it said if it could not be: there is no
/// second try in one run.
///
/// Before anything is played, what an earlier run left of sound it had
/// fetched is cleared away (see [`clear_left_over`]), by whichever name it
/// ran.
fn ready() -> Result<(), String> {
    static READY: OnceLock<Result<(), String>> = OnceLock::new();
    READY
        .get_or_init(|| {
            gst::init().map_err(|e| e.to_string())?;
            if let Some(program) = gst::glib::prgname() {
                clear_left_over(&gst::glib::user_cache_dir(), &program);
            }
            // And what a version up to 0.1.9 left, which ran by the name
            // the data is still kept under: no run of it clears that now.
            clear_left_over(&gst::glib::user_cache_dir(), crate::config::DATA_NAME);
            Ok(())
        })
        .clone()
}

/// How many characters GStreamer ends the name of a file it fetches into
/// with, to tell it from any other.
const FETCHED_SUFFIX_CHARS: usize = 6;

/// Whether `name` is what GStreamer calls a file it fetches into, for a
/// program called `program`: that, a dash, and six letters and digits.
fn is_fetched_into(name: &str, program: &str) -> bool {
    name.strip_prefix(program)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|suffix| suffix.len() == FETCHED_SUFFIX_CHARS && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric()))
}

/// Remove from `cache` the files GStreamer fetched sound into for
/// `program` and did not remove: it does when what plays stops, which it
/// never does if the applet is ended first, and sound that was played
/// stays ready to play again until something else is.
///
/// Only files, and only those named as GStreamer names them (see
/// [`is_fetched_into`]), in the one folder it puts them in. One that is
/// still read from, by another window of the applet, goes on being read:
/// a file that is open outlives its name.
fn clear_left_over(cache: &std::path::Path, program: &str) {
    let Ok(entries) = std::fs::read_dir(cache) else {
        return;
    };
    for entry in entries.flatten() {
        let named = entry.file_name().to_str().is_some_and(|name| is_fetched_into(name, program));
        if named && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// How large the frames of a video `width` by `height` are handed over,
/// its pixels being `pixel` times as wide as they are tall: in its own
/// proportions, no larger than it is, with neither side over
/// [`FRAME_MAX_SIDE`] and no more than [`FRAME_MAX_PIXELS`] in all.
fn frame_size(width: u32, height: u32, pixel: f64) -> (u32, u32) {
    let (wide, tall) = (f64::from(width.max(1)) * pixel.max(f64::MIN_POSITIVE), f64::from(height.max(1)));
    let side = f64::from(FRAME_MAX_SIDE);
    let by = (side / wide).min(side / tall).min((f64::from(FRAME_MAX_PIXELS) / (wide * tall)).sqrt()).min(1.0);
    // Rounded down, so that the two together are never over.
    let scaled = |length: f64| ((length * by).floor() as u32).max(1);
    (scaled(wide), scaled(tall))
}

/// What the pictures of a video are asked for as: RGBA, with square
/// pixels, of this `size`; or, until the video has said what size it
/// is, of any size with neither side over [`FRAME_MAX_SIDE`].
fn frame_caps(size: Option<(u32, u32)>) -> gst::Caps {
    let caps =
        gst_video::VideoCapsBuilder::new().format(gst_video::VideoFormat::Rgba).pixel_aspect_ratio(gst::Fraction::new(1, 1));
    let side = |length: u32| i32::try_from(length).unwrap_or(FRAME_MAX_SIDE);
    match size {
        Some((width, height)) => caps.width(side(width)).height(side(height)).build(),
        None => caps.width_range(1..=FRAME_MAX_SIDE).height_range(1..=FRAME_MAX_SIDE).build(),
    }
}

/// Where a video's pictures go: converted to RGBA with square pixels,
/// scaled down to what [`frame_size`] makes of the size they come in,
/// and the latest kept in `latest` for whoever takes it. A frame nobody
/// took is dropped for the next: what is shown is what is current.
///
/// The size is settled when the video says what size it is, which it
/// does before its first picture, and again if it changes: how many
/// pixels there may be in all can't be said beforehand, as how many
/// there may be on a side can.
fn picture_sink(latest: Arc<Mutex<Option<Frame>>>) -> Result<gst::Element, String> {
    let sink = frame_sink();
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |sink| {
                let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                if let Some(frame) = frame_of(&sample) {
                    *latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(frame);
                }
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
    converted_into(&sink)
}

/// What takes a video's pictures as [`frame_caps`] asks for them, one
/// at a time: the latest, the one before it dropped.
fn frame_sink() -> gst_app::AppSink {
    gst_app::AppSink::builder().caps(&frame_caps(None)).max_buffers(1).drop(true).build()
}

/// Where a video's pictures go to end in `sink`: converted and scaled as
/// [`picture_sink`] says, which is this with what is done with them.
fn converted_into(sink: &gst_app::AppSink) -> Result<gst::Element, String> {
    let said = |e: &dyn std::fmt::Display| format!("the video's pictures have nowhere to go: {e}");
    let make = |name: &str| gst::ElementFactory::make(name).build().map_err(|e| said(&e));
    let (convert, scale) = (make("videoconvert")?, make("videoscale")?);
    // Scaled to the size asked for, to the pixel: a side rounded down is
    // not to be made up for with a line of black.
    scale.set_property("add-borders", false);
    let bin = gst::Bin::new();
    let parts = [&convert, &scale, sink.upcast_ref()];
    bin.add_many(parts).map_err(|e| said(&e))?;
    gst::Element::link_many(parts).map_err(|e| said(&e))?;
    let entry = convert.static_pad("sink").ok_or_else(|| said(&"no way in"))?;
    let entry = gst::GhostPad::with_target(&entry).map_err(|e| said(&e))?;
    // The video says what size it is on its way in: what is asked of the
    // scaler is settled then, before it is.
    let asked = sink.clone();
    let _ = entry.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
        if let Some(gst::PadProbeData::Event(event)) = &info.data
            && let gst::EventView::Caps(caps) = event.view()
            && let Ok(video) = gst_video::VideoInfo::from_caps(caps.caps())
        {
            let pixel = video.par();
            let pixel = f64::from(pixel.numer()) / f64::from(pixel.denom().max(1));
            asked.set_caps(Some(&frame_caps(Some(frame_size(video.width(), video.height(), pixel)))));
        }
        gst::PadProbeReturn::Ok
    });
    bin.add_pad(&entry).map_err(|e| said(&e))?;
    Ok(bin.upcast())
}

/// What a player has to say for itself, when it is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Happened {
    /// It played to its end.
    Ended,
    /// It can't go on: why, as GStreamer says it.
    Failed(String),
}

/// What a player has said since it was last asked.
#[derive(Default)]
struct Heard {
    /// It ended, or failed.
    happened: Option<Happened>,
    /// It is short of what to play, and getting more of it.
    filling: bool,
}

/// What fetches and decodes what is at `uri`, its pictures going to
/// `pictures`: GStreamer's `playbin`, not yet told to do anything. For
/// when GStreamer is [`ready`], as it is by the time there is anywhere
/// for pictures to go.
fn playbin_for(uri: &str, pictures: &gst::Element) -> Result<gst::Element, String> {
    let playbin = gst::ElementFactory::make("playbin3")
        .build()
        .or_else(|_| gst::ElementFactory::make("playbin").build())
        .map_err(|e| e.to_string())?;
    playbin.set_property("uri", uri);
    playbin.set_property("video-sink", pictures);
    // Whatever fetches it says who is asking as everything else
    // fetched here does.
    playbin.connect("source-setup", false, |values| {
        if let Some(source) = values.get(1).and_then(|value| value.get::<gst::Element>().ok())
            && source.has_property("user-agent")
        {
            source.set_property("user-agent", concat!("avestruz/", env!("CARGO_PKG_VERSION")));
        }
        None
    });
    // What comes in several sizes, as a live video does, is taken in
    // one that a row can show: whatever chooses among them is told
    // the most to choose.
    playbin.connect("element-setup", false, |values| {
        if let Some(element) = values.get(1).and_then(|value| value.get::<gst::Element>().ok())
            && element.find_property("max-bitrate").is_some_and(|most| most.value_type() == u32::static_type())
        {
            element.set_property("max-bitrate", STREAM_BITRATE_MAX);
        }
        None
    });
    Ok(playbin)
}

/// How far into a video the picture that stands for it is looked for,
/// in seconds, if its first shows nothing: past the black that many
/// start from; and further in, of one that shows nothing there either.
/// Only as far as half of what a video is long. Each place is more of
/// the video to fetch, and decoded up to: a video whose first picture
/// shows something is stood for by that.
const STILL_AT: [f64; 2] = [1.0, 6.0];

/// How far apart the lightest and the darkest of a picture are at the
/// least, of 255, for it to show something: closer than that it is all
/// one shade, black most often, give or take what encoding it leaves.
/// Light words on a dark ground are as far apart as can be.
const STILL_BLANK: u32 = 32;

/// How long a still may take to be had, all told: a video that is not
/// laid out to be read from its start, on a host that is slow, is
/// given up on.
const STILL_WAIT: Duration = Duration::from_secs(20);

/// How much of a video is fetched for a picture of it, at the most, in
/// bytes: what says how it is laid out, and its first picture, are a
/// few hundred kilobytes of most. One that takes more goes without.
pub(crate) const STILL_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// How much there is to see in `frame`, of 255: how far apart the
/// lightest and the darkest are, of one in so many of its pixels.
fn detail(frame: &Frame) -> u32 {
    const ONE_IN: usize = 7;
    let light = |[red, green, blue, _]: &[u8; 4]| (u32::from(*red) + u32::from(*green) + u32::from(*blue)) / 3;
    let sampled = frame.rgba.as_chunks::<4>().0.iter().step_by(ONE_IN).map(light);
    let (darkest, lightest) = sampled.fold((u32::MAX, 0), |(darkest, lightest), light| (darkest.min(light), lightest.max(light)));
    lightest.saturating_sub(darkest)
}

/// A video held at one of its pictures, to have that taken. Dropping it
/// lets go of it.
struct Held {
    playbin: gst::Element,
    sink: gst_app::AppSink,
    /// When it is given up on.
    until: Instant,
}

impl Held {
    /// Wait until it has the picture it was last sent to, which it says:
    /// that it can't have one, if it says that instead, or says nothing
    /// in the time it has.
    fn settle(&self) -> Result<(), Unfetched> {
        let bus = self.playbin.bus().ok_or_else(|| Unfetched::for_good("it says nothing"))?;
        let waited_for = [gst::MessageType::AsyncDone, gst::MessageType::Error, gst::MessageType::Eos];
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            let said = bus.timed_pop_filtered(gst::ClockTime::from_mseconds(left.as_millis() as u64), &waited_for);
            let Some(said) = said.filter(|_| !left.is_zero()) else {
                return Err(Unfetched { reason: "it took too long".to_string(), passing: true });
            };
            match said.view() {
                gst::MessageView::AsyncDone(_) => return Ok(()),
                gst::MessageView::Eos(_) => return Err(Unfetched::for_good("there is no picture in it")),
                gst::MessageView::Error(error) => {
                    // Whoever has it could not be reached, or could not
                    // just then: that may pass. That it is not there, or
                    // is nothing that can be decoded, will not.
                    let fetching = error.error().kind::<gst::ResourceError>();
                    let refused = matches!(fetching, Some(gst::ResourceError::NotFound | gst::ResourceError::NotAuthorized));
                    return Err(Unfetched { reason: error.error().to_string(), passing: fetching.is_some() && !refused });
                }
                _ => {}
            }
        }
    }

    /// The picture it is held at.
    fn picture(&self) -> Option<Frame> {
        frame_of(&self.sink.try_pull_preroll(gst::ClockTime::from_mseconds(500))?)
    }

    /// Go to `seconds` from its start, and there exactly: the picture
    /// nearest before it that stands on its own may be the first of
    /// all. The picture there, if it could.
    fn picture_at(&self, seconds: f64) -> Option<Frame> {
        let to = gst::ClockTime::from_mseconds((seconds * 1000.0) as u64);
        self.playbin.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, to).ok()?;
        self.settle().ok()?;
        self.picture()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // Where it is: whoever holds one is off the thread the window
        // is drawn on already.
        let _ = self.playbin.set_state(gst::State::Null);
    }
}

/// What GStreamer reads a video through, a part at a time (see
/// [`crate::partial`]): the file, where it is being read, and why a
/// read of it failed, if one did.
struct Reading<S> {
    partial: Partial<S>,
    at: u64,
    failed: Option<Unfetched>,
}

/// What keeps a video from being read before what decodes it can take
/// what is read. GStreamer starts what reads a video (`urisourcebin`)
/// before what decodes it (`decodebin3`), and whatever is read in
/// between is thrown away with nothing said: the picture then never
/// comes, and neither does a reason. It takes a video that is quick
/// to read and a machine with much else to do, which is what a test
/// of this is run on. (Seen with GStreamer 1.28, one time in thirty
/// with a hundred of the test at once.)
///
/// Shut until it is opened, which is once the video has been told to
/// go to its first picture.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    opened: Condvar,
}

impl Gate {
    fn open(&self) {
        *self.open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.opened.notify_all();
    }

    /// Wait for it to be open, and no longer than `until`: whoever was
    /// to open it has given up on the video by then.
    fn wait(&self, until: Instant) {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let left = until.saturating_duration_since(Instant::now());
        drop(self.opened.wait_timeout_while(open, left, |open| !*open));
    }
}

/// Have `source`, which is what GStreamer reads from when it is given
/// an address that says so (`appsrc://`), read from `reading`: wherever
/// in the file it is asked to, and as much as it is asked for, so that
/// nothing is fetched but what is read. A read that fails ends the file
/// there, and is said.
///
/// Nothing is read before `started` is open, or `until` has come (see
/// [`Gate`]).
fn read_through<S>(source: &gst_app::AppSrc, reading: &Arc<Mutex<Reading<S>>>, started: &Arc<Gate>, until: Instant)
where
    S: FnMut(u64, u64) -> Result<Sent, Unfetched> + Send + 'static,
{
    let length = reading.lock().unwrap_or_else(PoisonError::into_inner).partial.length();
    source.set_stream_type(gst_app::AppStreamType::RandomAccess);
    source.set_format(gst::Format::Bytes);
    source.set_size(i64::try_from(length).unwrap_or(-1));
    let (sought, wanted, started) = (reading.clone(), reading.clone(), started.clone());
    source.set_callbacks(
        gst_app::AppSrcCallbacks::builder()
            .seek_data(move |_, to| {
                sought.lock().unwrap_or_else(PoisonError::into_inner).at = to;
                true
            })
            .need_data(move |source, length| {
                started.wait(until);
                let mut reading = wanted.lock().unwrap_or_else(PoisonError::into_inner);
                let at = reading.at;
                match reading.partial.read(at, length as usize) {
                    Ok(bytes) if bytes.is_empty() => {
                        let _ = source.end_of_stream();
                    }
                    Ok(bytes) => {
                        reading.at += bytes.len() as u64;
                        let mut buffer = gst::Buffer::from_mut_slice(bytes);
                        if let Some(buffer) = buffer.get_mut() {
                            buffer.set_offset(at);
                            buffer.set_offset_end(reading.at);
                        }
                        let _ = source.push_buffer(buffer);
                    }
                    Err(why) => {
                        gst::element_error!(source, gst::ResourceError::Read, ["{}", why.reason]);
                        reading.failed.get_or_insert(why);
                        let _ = source.end_of_stream();
                    }
                }
            })
            .build(),
    );
}

/// A picture of the video at `url`, to stand for it where it is not
/// playing: its first, or one a little way in if that shows nothing (see
/// [`STILL_AT`]), with no sound made. `url` has to be an `https`
/// address, as it has to be to be played.
///
/// Only as much of the video is fetched, with `http`, as is read to
/// have the picture, a piece at a time (see [`crate::partial`]), and no
/// more than [`STILL_MAX_BYTES`] in all: one that takes more has none.
///
/// This waits for the video's host, and decodes: it is for a thread
/// that may, of a runtime that `http` can be used in.
pub fn still(http: &reqwest::Client, url: &str) -> Result<Frame, Unfetched> {
    let https = reqwest::Url::parse(url).is_ok_and(|url| url.scheme() == "https");
    if !https {
        return Err(Unfetched::for_good("not an https address"));
    }
    let runtime = tokio::runtime::Handle::try_current().map_err(|e| Unfetched::for_good(e.to_string()))?;
    let until = Instant::now() + STILL_WAIT;
    let (http, url) = (http.clone(), url.to_string());
    // Asked from whichever thread reads: this one, and then GStreamer's.
    let source = move |first: u64, last: u64| {
        let left = until.saturating_duration_since(Instant::now());
        let asked = crate::http::get_range(&http, &url, first, last, STILL_MAX_BYTES);
        runtime
            .block_on(async { tokio::time::timeout(left, asked).await })
            .unwrap_or_else(|_| Err(Unfetched { reason: "it took too long".to_string(), passing: true }))
    };
    still_through(Partial::open(source, STILL_MAX_BYTES)?, until).map(|(frame, _)| frame)
}

/// A picture of the video that is read through `partial`, to be had by
/// `until`, and how much of the video was fetched for it: see [`still`].
fn still_through<S>(partial: Partial<S>, until: Instant) -> Result<(Frame, u64), Unfetched>
where
    S: FnMut(u64, u64) -> Result<Sent, Unfetched> + Send + 'static,
{
    ready().map_err(Unfetched::for_good)?;
    let reading = Arc::new(Mutex::new(Reading { partial, at: 0, failed: None }));
    let sink = frame_sink();
    let playbin = playbin_for("appsrc://", &converted_into(&sink).map_err(Unfetched::for_good)?).map_err(Unfetched::for_good)?;
    let started = Arc::new(Gate::default());
    let (read_from, once) = (reading.clone(), started.clone());
    playbin.connect("source-setup", false, move |values| {
        let source = values.get(1).and_then(|value| value.get::<gst::Element>().ok());
        if let Some(source) = source.and_then(|source| source.downcast::<gst_app::AppSrc>().ok()) {
            read_through(&source, &read_from, &once, until);
        }
        None
    });
    // Nothing is to be heard of it: its sound goes nowhere.
    if let Ok(nowhere) = gst::ElementFactory::make("fakesink").build() {
        playbin.set_property("audio-sink", &nowhere);
    }
    // Whatever decodes it does so on one thread: on several, a decoder
    // hands over its first picture only when it has been given as many
    // more as it has threads, and those would all be fetched for it.
    // (Measured on what notes link to: a megabyte of a video where
    // this takes half of one.)
    playbin.connect("element-setup", false, |values| {
        if let Some(element) = values.get(1).and_then(|value| value.get::<gst::Element>().ok())
            && element.find_property("max-threads").is_some_and(|most| most.value_type() == i32::static_type())
        {
            element.set_property("max-threads", 1_i32);
        }
        None
    });
    let held = Held { playbin, sink, until };
    // Told to go to its first picture and stay there. Only once it has
    // been told, whether or not it will, is it read: what decodes it is
    // there to take what is read by then, and what reads it is not left
    // waiting where it could not be stopped.
    let told = held.playbin.set_state(gst::State::Paused);
    started.open();
    let taken = told.map_err(|e| Unfetched::for_good(e.to_string())).and_then(|_| picture_of(&held));
    // Stopped before what it was read through is looked at: nothing
    // reads from it any more.
    drop(held);
    let mut reading = reading.lock().unwrap_or_else(PoisonError::into_inner);
    // Why a read failed says more than what GStreamer made of the file
    // ending there.
    match (taken, reading.failed.take()) {
        (Ok(frame), _) => Ok((frame, reading.partial.fetched())),
        (Err(_), Some(why)) | (Err(why), None) => Err(why),
    }
}

/// The picture that stands for the video `held` is of, which has been
/// told to go to its first and nothing else: that, or one further in
/// (see [`STILL_AT`]).
fn picture_of(held: &Held) -> Result<Frame, Unfetched> {
    held.settle()?;
    let mut best = held.picture();
    // One that does not say how long it is has no end, or none yet: its
    // first picture is the one there is.
    let length = held.playbin.query_duration::<gst::ClockTime>().map(|all| all.mseconds() as f64 / 1000.0);
    for at in STILL_AT {
        let shows_something = best.as_ref().is_some_and(|best| detail(best) >= STILL_BLANK);
        if shows_something || !length.is_some_and(|length| at * 2.0 <= length) {
            break;
        }
        // The one with the most to see of those looked at, if none
        // shows much.
        let Some(found) = held.picture_at(at) else { break };
        if best.as_ref().is_none_or(|best| detail(&found) > detail(best)) {
            best = Some(found);
        }
    }
    best.ok_or_else(|| Unfetched::for_good("it has no picture"))
}

/// One video, being played by GStreamer. Dropping it stops it.
struct Player {
    playbin: gst::Element,
    latest: Arc<Mutex<Option<Frame>>>,
}

impl Player {
    /// Start playing the video at `url`, which has to be an `https`
    /// address: nothing else is fetched, and no file of this machine is
    /// played because a note names it.
    ///
    /// `whole` is for sound alone: see [`Player::made`].
    fn open(url: &str, whole: bool) -> Result<Self, String> {
        let https = reqwest::Url::parse(url).is_ok_and(|url| url.scheme() == "https");
        if !https {
            return Err("not an https address".to_string());
        }
        let player = Self::made(url, whole)?;
        player.playbin.set_state(gst::State::Playing).map_err(|e| e.to_string())?;
        Ok(player)
    }

    /// Start playing what is at `uri`, whatever it is.
    #[cfg(test)]
    fn start(uri: &str) -> Result<Self, String> {
        let player = Self::made(uri, false)?;
        player.playbin.set_state(gst::State::Playing).map_err(|e| e.to_string())?;
        Ok(player)
    }

    /// What plays what is at `uri`, not yet told to.
    ///
    /// `whole` has it fetched whole, into a file that is gone when it
    /// stops (see [`clear_left_over`] for when it doesn't), and played
    /// from that. It is for sound alone, which is
    /// small, and it is what plays a short Ogg file from its start: read
    /// as it comes, one that is all within the last of it that GStreamer
    /// reads to learn how long it is plays from wherever that was, which
    /// is most of the way through something said in a few seconds. A
    /// video is read as it comes: it may be large, or have no end.
    fn made(uri: &str, whole: bool) -> Result<Self, String> {
        ready()?;
        let latest: Arc<Mutex<Option<Frame>>> = Arc::default();
        let playbin = playbin_for(uri, &picture_sink(latest.clone())?)?;
        // Played faster or slower, its sound keeps its pitch, if there is
        // what does that; and changes it, as a record does, if not.
        if let Ok(tempo) = gst::ElementFactory::make("scaletempo").build() {
            playbin.set_property("audio-filter", &tempo);
        }
        // Its `flags` are left as they come, but for the one added here.
        // Asked for pictures and sound and nothing else, it never gets as
        // far as having either.
        if whole {
            let flags = playbin.property_value("flags");
            let with = gst::glib::FlagsClass::with_type(flags.type_())
                .and_then(|class| class.builder_with_value(flags)?.set_by_nick("download").build());
            if let Some(with) = with {
                playbin.set_property_from_value("flags", &with);
            }
        }
        Ok(Self { playbin, latest })
    }

    fn play(&self) {
        let _ = self.playbin.set_state(gst::State::Playing);
    }

    fn pause(&self) {
        let _ = self.playbin.set_state(gst::State::Paused);
    }

    fn set_muted(&self, muted: bool) {
        self.playbin.set_property("mute", muted);
    }

    /// Whether its sound is off, as whatever plays the sound has it.
    fn muted(&self) -> bool {
        self.playbin.property("mute")
    }

    /// Make it as loud as `amplitude`, of `1.0` at the most.
    fn set_volume(&self, amplitude: f64) {
        self.playbin.set_property("volume", amplitude);
    }

    /// How loud it is, in amplitude, as whatever plays the sound has it.
    fn volume(&self) -> f64 {
        self.playbin.property("volume")
    }

    /// Go to `seconds` from the start, and there exactly, and play on from
    /// there at `speed`. Going to the picture nearest before it that
    /// stands on its own would be quicker, and in a short video that may
    /// be the first one: wherever it was dragged, it would start over.
    /// Returns whether it could.
    fn seek(&self, seconds: f64, speed: Speed) -> bool {
        let to = gst::ClockTime::from_mseconds((seconds.max(0.0) * 1000.0) as u64);
        let flags = gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE;
        self.playbin.seek(speed.0, flags, gst::SeekType::Set, to, gst::SeekType::None, gst::ClockTime::NONE).is_ok()
    }

    /// How far in it is, in seconds, if it knows.
    fn position(&self) -> Option<f64> {
        let at = self.playbin.query_position::<gst::ClockTime>().map(|at| at.mseconds() as f64 / 1000.0);
        at.filter(|at| *at < POSITION_MAX_SECONDS)
    }

    /// How long it is, in seconds, if it knows yet.
    fn duration(&self) -> Option<f64> {
        self.playbin.query_duration::<gst::ClockTime>().map(|all| all.mseconds() as f64 / 1000.0)
    }

    /// The newest picture, if there is one since the last was taken.
    fn take_frame(&self) -> Option<Frame> {
        self.latest.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Hear what it has said since it was last asked: that it ended, or
    /// that it failed; and whether it is filling up. While it is short of
    /// what to play it is held, and let go again, if it is `playing`,
    /// when it has enough.
    fn poll(&self, playing: bool) -> Heard {
        let mut heard = Heard::default();
        let Some(bus) = self.playbin.bus() else {
            return heard;
        };
        while let Some(message) = bus.pop() {
            match message.view() {
                gst::MessageView::Eos(_) => heard.happened = heard.happened.or(Some(Happened::Ended)),
                gst::MessageView::Error(error) => {
                    heard.happened = Some(Happened::Failed(error.error().to_string()));
                    return heard;
                }
                gst::MessageView::Buffering(buffering) if buffering.percent() < 100 => {
                    heard.filling = true;
                    self.pause();
                }
                gst::MessageView::Buffering(_) if playing => self.play(),
                _ => {}
            }
        }
        heard
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let playbin = self.playbin.clone();
        let stop = move || {
            let _ = playbin.set_state(gst::State::Null);
        };
        // Stopping may wait on the network to let go: not on the thread
        // the window is drawn on. A test stops it where it is: its
        // process ends when the test does, and GStreamer still at work
        // on another thread then, loading a plugin as the process's
        // libraries are being put away, aborts it.
        if cfg!(test) {
            stop();
        } else {
            std::thread::spawn(stop);
        }
    }
}

/// How far a press of the buttons that go back and on in a video goes,
/// in seconds: back as far as what was just missed, and on as far as
/// what is worth passing over, which is more.
pub const SKIP_BACK_SECONDS: f64 = 10.0;
pub const SKIP_ON_SECONDS: f64 = 30.0;

/// How near its start or its end a video is left with nothing kept of
/// where: one that was barely begun starts over, and one that was all
/// but played out has been.
pub const LEFT_MARGIN_SECONDS: f64 = 5.0;

/// How often it is said where a video that plays has got to, for that to
/// be kept: what is lost of it if the app is done away with meanwhile.
const LEFT_EVERY: Duration = Duration::from_secs(10);

/// How much further on or back a video has to be for that to be said
/// again.
const LEFT_STEP_SECONDS: f64 = 1.0;

/// What a video is to do about where it was left the last time it was
/// played.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Resume {
    /// Where that was has not been asked yet: it has just been started.
    Unasked,
    /// It was left this far in, in seconds, and goes there once it has
    /// something to play.
    To(f64),
    /// It went there, or was left nowhere: where it is now is where it
    /// is left.
    Settled,
}

/// The video that plays, or did last, as the model keeps it and its row
/// shows it.
pub struct Playback {
    /// Which video it is: its address.
    url: String,
    /// What plays it. `None` once it failed, if it never started, or
    /// while what there is to play of it is looked for.
    player: Option<Player>,
    /// What there is to play of it is being looked for: it is a page
    /// that shows a video, not a file.
    awaited: bool,
    /// It is a file read as it comes, which could be fetched whole
    /// instead (see [`Playback::stalled`]): not sound, which is; not what
    /// was found to play of a page; not one that was already; and not a
    /// playlist, which is a list of files with no end to it while what
    /// it is of is live (see [`is_playlist`]).
    as_it_comes: bool,
    /// It is a playlist: what a live stream is had as.
    playlist: bool,
    /// Since when it has had nothing to show and was not filling up, if
    /// it was meant to play all that time.
    waiting_since: Instant,
    /// Its latest picture, if it has had one.
    pub frame: Option<Handle>,
    /// It is meant to be playing, whether or not it has anything to play
    /// yet.
    pub playing: bool,
    /// It played to its end.
    pub ended: bool,
    /// Its sound is off, as it was when last asked (see [`SOUND_EVERY`]).
    pub muted: bool,
    /// How loud it is, as shown (see [`shown_volume`]), when last asked.
    pub volume: f64,
    /// The pointer is over its mute button, or over the slider beside
    /// it that sets how loud it is.
    sound_over: bool,
    /// That slider is being dragged, wherever the pointer has got to.
    sound_dragged: bool,
    /// When that was.
    sound_asked: Instant,
    /// How fast it is to play, and how fast what plays it was last told
    /// to: it can only be told once it has something to play.
    speed: Speed,
    speed_told: Speed,
    /// How far in it is, in seconds.
    pub position: f64,
    /// How long it is, in seconds, once it is known.
    pub duration: Option<f64>,
    /// Where its reader is dragging it to, while they are.
    pub seeking: Option<f64>,
    /// Why it can't be played, as GStreamer says it, or as
    /// [`Self::excuse`] does.
    pub error: Option<String>,
    /// What is said if it can't be played, in place of what GStreamer
    /// says: what was found to play of it was not all there is, and why
    /// is the better reason.
    excuse: Option<String>,
    /// When a row last showed it, and which build of the popup that was.
    seen: Cell<(Instant, u64)>,
    /// What it is to do about where it was left the last time.
    resume: Resume,
    /// What was last said of where it is left, for that to be kept, and
    /// when: how far in, or that it is left nowhere.
    told: Option<(Option<f64>, Instant)>,
}

impl Playback {
    /// Start playing the video at `url`, or what is `sound` alone. One
    /// that can't be started says why, where it would have played.
    pub fn start(url: &str, sound: bool) -> Self {
        match Player::open(url, sound) {
            Ok(player) => {
                let playlist = is_playlist(url);
                Self { as_it_comes: !sound && !playlist, playlist, ..Self::new(url, Some(player), None) }
            }
            Err(e) => {
                tracing::warn!("a video could not be played: {e}");
                Self::new(url, None, Some(e))
            }
        }
    }

    /// The video at `url`, to play once what there is to play of it has
    /// been found (see [`Playback::found`]): on its way until then.
    fn awaiting(url: &str) -> Self {
        Self { awaited: true, playing: true, ..Self::new(url, None, None) }
    }

    /// The video at `url`, played by `player`, or not played for `error`.
    fn new(url: &str, player: Option<Player>, error: Option<String>) -> Self {
        Self {
            url: url.to_string(),
            playing: player.is_some(),
            player,
            awaited: false,
            as_it_comes: false,
            playlist: false,
            waiting_since: Instant::now(),
            frame: None,
            ended: false,
            muted: false,
            volume: 1.0,
            sound_over: false,
            sound_dragged: false,
            sound_asked: Instant::now(),
            speed: Speed::default(),
            speed_told: Speed::default(),
            position: 0.0,
            duration: None,
            seeking: None,
            error,
            excuse: None,
            seen: Cell::new((Instant::now(), 0)),
            resume: Resume::Unasked,
            told: None,
        }
    }

    /// Where it is left, as far as that is known: how far in, in
    /// seconds, or `Some(None)` if nowhere, which is at its start, at its
    /// end, or within [`LEFT_MARGIN_SECONDS`] of either. `None` while
    /// nothing can be said: it has no length that is known, as one that
    /// never started or a live one has none, or it has yet to go where it
    /// was left the last time.
    fn left(&self) -> Option<Option<f64>> {
        let all = self.duration?;
        if self.resume != Resume::Settled {
            return None;
        }
        let at = self.position;
        let some_way = !self.ended && at >= LEFT_MARGIN_SECONDS && all - at >= LEFT_MARGIN_SECONDS;
        Some(some_way.then_some(at))
    }

    /// Where it is left, if that is to be said for it to be kept: it was
    /// not said yet, or it is somewhere else by now. While it plays it is
    /// somewhere else all the time, and that is said every
    /// [`LEFT_EVERY`]; `at_once` says it whatever it does, as when it is
    /// let go of.
    fn left_untold(&mut self, at_once: bool) -> Option<Option<f64>> {
        let left = self.left()?;
        let news = match (self.told, left) {
            (None, _) => true,
            (Some((told, _)), None) => told.is_some(),
            (Some((None, _)), Some(_)) => true,
            (Some((Some(told), when)), Some(at)) => {
                (at - told).abs() >= LEFT_STEP_SECONDS && (at_once || !self.playing || when.elapsed() >= LEFT_EVERY)
            }
        };
        news.then(|| {
            self.told = Some((left, Instant::now()));
            left
        })
    }

    /// A playback of the video at `url` with nothing playing it: what the
    /// model keeps and a row shows, without GStreamer.
    #[cfg(test)]
    pub(crate) fn held(url: &str) -> Self {
        Self { url: url.to_string(), error: None, ..Self::start("not an address", false) }
    }

    /// As [`Playback::held`], of a video that has been on its way for
    /// too long: one to offer fetching whole.
    #[cfg(test)]
    pub(crate) fn held_stalled(url: &str) -> Self {
        let long_ago = Instant::now().checked_sub(STALLED).unwrap();
        Self { as_it_comes: true, playing: true, waiting_since: long_ago, ..Self::held(url) }
    }

    /// A row shows it, in build `view` of the popup.
    fn seen(&self, view: u64) {
        self.seen.set((Instant::now(), view));
    }

    /// Whether no row has shown it for a while, the popup having been
    /// built `views` times so far.
    fn unseen(&self, views: u64) -> bool {
        let (when, view) = self.seen.get();
        when.elapsed() > UNSEEN && views.saturating_sub(view) >= UNSEEN_VIEWS
    }

    /// Whether there is something of it to show or hear: it has had a
    /// picture, or, having none to have, is some way in.
    fn started(&self) -> bool {
        self.frame.is_some() || self.position > 0.0
    }

    /// Whether it is on its way: meant to play, with nothing of it yet.
    pub fn loading(&self) -> bool {
        self.playing && !self.started() && self.error.is_none()
    }

    /// Whether it has been on its way for too long to be merely slow:
    /// a file that could be fetched whole instead (see [`STALLED`]),
    /// which its reader is then offered ([`Self::fetched_whole`]), or a
    /// playlist (see [`STALLED_PLAYLIST`]), of which that is said and
    /// no more.
    pub fn stalled(&self) -> bool {
        let waited = self.waiting_since.elapsed();
        self.loading() && ((self.as_it_comes && waited >= STALLED) || (self.playlist && waited >= STALLED_PLAYLIST))
    }

    /// Whether it is live: a playlist with no length, which goes on for
    /// as long as what it is of does. There is nowhere else in it to
    /// be, and how far in it is says nothing.
    pub fn live(&self) -> bool {
        self.playlist && self.duration.is_none()
    }

    /// Whether it is one that could be fetched whole, and played from
    /// that, in place of being read as it comes.
    pub fn fetched_whole(&self) -> bool {
        self.as_it_comes
    }

    /// Fetch all of it and play it from that, from its start: for one
    /// that would not start read as it comes. Its sound stays off if it
    /// was turned off.
    fn fetch_whole(&mut self) {
        if !self.as_it_comes {
            return;
        }
        let muted = self.player.as_ref().is_some_and(Player::muted);
        // Let go of the one that waits before another asks for the same.
        self.player = None;
        self.as_it_comes = false;
        match Player::open(&self.url, true) {
            Ok(player) => {
                if muted {
                    player.set_muted(true);
                }
                self.player = Some(player);
                self.playing = true;
                self.ended = false;
                self.position = 0.0;
                self.speed_told = Speed::default();
                self.waiting_since = Instant::now();
            }
            Err(e) => {
                tracing::warn!("a video could not be fetched whole: {e}");
                self.fail(e);
            }
        }
    }

    /// How often it is to be looked at, while the popup is `open`: often
    /// while it plays or is on its way to, now and then while it is on
    /// show and doesn't, and not at all once it has failed or is paused
    /// out of sight.
    pub fn tick_every(&self, open: bool) -> Option<Duration> {
        match (self.playing, open && self.player.is_some()) {
            (true, _) => Some(TICK_PLAYING),
            (false, true) => Some(TICK_PAUSED),
            (false, false) => None,
        }
    }

    /// Hold it where it is.
    pub fn pause(&mut self) {
        self.playing = false;
        if let Some(player) = &self.player {
            player.pause();
        }
    }

    /// What there is to play of it was found, at the address `stream`, or
    /// was not, and why: play it, unless it was held meanwhile, or say why
    /// it can't be. If it then can't be played, `excuse` is why, if there
    /// is one: what was found was what was left to find.
    fn found(&mut self, stream: Result<String, String>, excuse: Option<String>) {
        self.awaited = false;
        self.excuse = excuse;
        match stream.and_then(|stream| Player::open(&stream, false)) {
            Ok(player) => {
                if !self.playing {
                    player.pause();
                }
                self.player = Some(player);
            }
            Err(e) => {
                tracing::warn!("a video could not be played: {e}");
                self.fail(e);
            }
        }
    }

    /// Play it if it is held, from the start if it had ended; hold it if
    /// it plays. `view` is the build of the popup it was pressed in.
    fn toggle(&mut self, view: u64) {
        // Still looked for: what is changed is what it does when found.
        if self.awaited {
            self.playing = !self.playing;
            self.seen(view);
            return;
        }
        let Some(player) = &self.player else {
            return;
        };
        if self.playing {
            self.pause();
            return;
        }
        if std::mem::take(&mut self.ended) {
            player.seek(0.0, self.speed);
            self.position = 0.0;
        }
        self.playing = true;
        // Held, it was not waiting.
        self.waiting_since = Instant::now();
        self.seen(view);
        player.play();
    }

    /// Turn its sound off if it is on, and on if it is off: as it is,
    /// not as it was last seen to be.
    pub fn toggle_mute(&mut self) {
        match &self.player {
            Some(player) => {
                self.muted = !player.muted();
                player.set_muted(self.muted);
                self.sound_asked = Instant::now();
            }
            None => self.muted = !self.muted,
        }
    }

    /// Make it as loud as `shown` (see [`shown_volume`]). Turned up from
    /// silence it is no longer muted: whoever moves the slider means to
    /// hear it.
    pub fn set_volume(&mut self, shown: f64) {
        self.volume = shown.clamp(0.0, 1.0);
        let heard = self.volume > 0.0 && self.muted;
        if heard {
            self.muted = false;
        }
        if let Some(player) = &self.player {
            player.set_volume(amplitude(self.volume));
            if heard {
                player.set_muted(false);
            }
            // Not asked again while it is being dragged: what was just
            // set is what is so.
            self.sound_asked = Instant::now();
        }
    }

    /// Whether the slider that sets how loud it is shows: while the
    /// pointer is over it or over the mute button, and until it is let go
    /// of if it is being dragged, which seldom stays on so small a thing.
    pub fn sound_shows(&self) -> bool {
        self.sound_over || self.sound_dragged
    }

    /// How loud it is, at a glance: for the picture on its mute button.
    pub fn loudness(&self) -> Loudness {
        match self.volume {
            _ if self.muted => Loudness::Off,
            volume if volume <= 0.0 => Loudness::Off,
            volume if volume < 0.34 => Loudness::Low,
            volume if volume < 0.67 => Loudness::Medium,
            _ => Loudness::High,
        }
    }

    /// Where it is `by` seconds on from where it is, or back from it if
    /// that is less than nothing: no further back than its start, and no
    /// further on than its end. From where it is being dragged to, if it
    /// is. `None` of one with no length that is known: a live one, which
    /// has nowhere else to be.
    fn skipped(&self, by: f64) -> Option<f64> {
        let all = self.duration?;
        Some((self.seeking.unwrap_or(self.position) + by).clamp(0.0, all.max(0.0)))
    }

    /// Its reader let go of it at `seconds`: go there.
    pub fn seek(&mut self, seconds: f64) {
        self.seeking = None;
        self.ended = false;
        self.position = seconds;
        if let Some(player) = &self.player
            && player.seek(seconds, self.speed)
        {
            self.speed_told = self.speed;
        }
    }

    /// How fast it plays, or is to once it has something to play.
    pub fn speed(&self) -> Speed {
        self.speed
    }

    /// It can't be played, or not any further: `why`, as GStreamer says
    /// it, unless there is a better reason to give.
    fn fail(&mut self, why: String) {
        self.playing = false;
        self.error = Some(self.excuse.take().unwrap_or(why));
        self.player = None;
    }

    /// Look at it: take its newest picture, hear whether it ended or
    /// failed, note how far in it is, and hold it if no row has shown it
    /// for a while, the popup having been built `views` times so far.
    fn tick(&mut self, views: u64) {
        if self.playing && self.unseen(views) {
            self.pause();
        }
        if self.player.is_none() {
            return;
        }
        let at = self.look();
        let at = self.go_where_it_was_left(at);
        self.tell_speed(at);
        self.hear();
    }

    /// Take its newest picture, and note how long it is and how far in
    /// it is: which is returned, if it says.
    fn look(&mut self) -> Option<f64> {
        let player = self.player.as_ref()?;
        if let Some(frame) = player.take_frame() {
            self.frame = Some(Handle::from_rgba(frame.width, frame.height, frame.rgba));
        }
        if self.duration.is_none() {
            self.duration = player.duration().filter(|all| *all > 0.0);
        }
        let at = player.position();
        if let Some(at) = at {
            self.position = at;
        }
        at
    }

    /// Where it was left the last time, once there is something of it
    /// and it is known how long it is: it goes there, if that is still
    /// some way from its end. One that would not go plays from its
    /// start. Returns where it is after that, which is `at` if it went
    /// nowhere.
    fn go_where_it_was_left(&mut self, at: Option<f64>) -> Option<f64> {
        let (Resume::To(left), Some(all), Some(player)) = (self.resume, self.duration, &self.player) else {
            return at;
        };
        if !self.started() {
            return at;
        }
        self.resume = Resume::Settled;
        if all - left >= LEFT_MARGIN_SECONDS && player.seek(left, self.speed) {
            self.speed_told = self.speed;
            self.position = left;
            return Some(left);
        }
        at
    }

    /// Tell it how fast to play once there is something of it, which is
    /// when it can be told anything; and where it is (`at`), so that it
    /// plays on from there. One that can't change its speed stays at the
    /// one it has. One with no length is live, and is not told: played
    /// faster it would run out of what there is of it, and stall there.
    fn tell_speed(&mut self, at: Option<f64>) {
        if self.speed == self.speed_told || !self.started() || self.duration.is_none() {
            return;
        }
        let (Some(at), Some(player)) = (at, &self.player) else {
            return;
        };
        if player.seek(at, self.speed) {
            self.speed_told = self.speed;
        } else {
            tracing::warn!("a video would not play at {}", self.speed.label());
            self.speed = self.speed_told;
        }
    }

    /// Hear how loud it is, now and then, and whether it ended or failed.
    fn hear(&mut self) {
        let Some(player) = &self.player else {
            return;
        };
        if self.sound_asked.elapsed() >= SOUND_EVERY {
            self.muted = player.muted();
            self.volume = shown_volume(player.volume());
            self.sound_asked = Instant::now();
        }
        let heard = player.poll(self.playing);
        // Filling up is not waiting; nor is being held, or having begun.
        if heard.filling || !self.playing || self.frame.is_some() || self.position > 0.0 {
            self.waiting_since = Instant::now();
        }
        match heard.happened {
            Some(Happened::Ended) => {
                self.playing = false;
                self.ended = true;
            }
            Some(Happened::Failed(why)) => {
                tracing::warn!("a video stopped playing ({}): {why}", self.url);
                self.fail(why);
            }
            None => {}
        }
    }
}

/// The videos of the notes on show, as the model keeps them.
#[derive(Default)]
pub struct Videos {
    /// The one that plays, or did last.
    pub playing: Option<Playback>,
    /// The links that turned out to be videos when they were asked what
    /// they are, and were then played: each has the room of a video from
    /// then on, in place of the card it had.
    pub opened: HashSet<String>,
    /// How many times the popup was built to be drawn.
    views: Cell<u64>,
    /// How fast videos play: the one that plays, and those after it.
    speed: Speed,
    /// The menu of speeds is open, on the one that plays.
    speed_menu: bool,
    /// Where videos were left that has not been taken to be kept yet:
    /// each by its address, how far in or nowhere (see
    /// [`Videos::take_left`]).
    left: Vec<(String, Option<f64>)>,
}

impl Videos {
    /// The popup is being built, to be drawn.
    pub fn viewing(&self) {
        self.views.set(self.views.get() + 1);
    }

    /// The playback of the video at `url`, if that is the one that plays,
    /// or did last, for a row that shows it: which keeps it playing.
    pub fn shown(&self, url: &str) -> Option<&Playback> {
        let playback = self.playing.as_ref().filter(|playback| playback.url == url)?;
        playback.seen(self.views.get());
        Some(playback)
    }

    /// The play button of the video at `url` was pressed: hold it or let
    /// it go if it is the one that plays, and start it in place of that
    /// one if not. One that failed is started again.
    ///
    /// A YouTube video can't be started from its link: it is returned,
    /// for what there is to play of it to be found and told to
    /// [`Videos::found`], and is on its way until then.
    pub fn press(&mut self, url: &str) -> Option<youtube::Video> {
        if self.held_or_let_go(url) {
            return None;
        }
        self.opened.insert(url.to_string());
        let page = youtube::video_at(url);
        self.play(if page.is_some() { Playback::awaiting(url) } else { Playback::start(url, false) });
        page
    }

    /// The play button of the sound at `url` was pressed: as
    /// [`Videos::press`], of what is sound alone. It plays in place of
    /// whatever did, a video or other sound.
    pub fn press_sound(&mut self, url: &str) {
        if !self.held_or_let_go(url) {
            self.play(Playback::start(url, true));
        }
    }

    /// Hold what is at `url` or let it go, if it is what plays, or did
    /// last, and has not failed; and say whether it was.
    fn held_or_let_go(&mut self, url: &str) -> bool {
        let views = self.views.get();
        match &mut self.playing {
            Some(playback) if playback.url == url && playback.error.is_none() => {
                playback.toggle(views);
                true
            }
            _ => false,
        }
    }

    /// `playback` is what plays from here on, at the speed chosen, in
    /// place of what did.
    fn play(&mut self, mut playback: Playback) {
        self.let_go();
        playback.speed = self.speed;
        playback.seen(self.views.get());
        self.playing = Some(playback);
    }

    /// Let go of the one that plays, or did last: where it is left is
    /// said one last time.
    fn let_go(&mut self) {
        if let Some(mut playback) = self.playing.take()
            && let Some(left) = playback.left_untold(true)
        {
            self.left.push((playback.url.clone(), left));
        }
    }

    /// The address of the one that was just started, if it has not been
    /// told where it was left the last time it was played: it is told
    /// with [`Videos::was_left`], before it has anything to play.
    pub fn asks_where_left(&self) -> Option<&str> {
        let playback = self.playing.as_ref().filter(|playback| playback.resume == Resume::Unasked)?;
        Some(&playback.url)
    }

    /// The one that was just started was left `at` seconds in the last
    /// time it was played, or nowhere: it goes there once it has
    /// something to play.
    pub fn was_left(&mut self, at: Option<f64>) {
        if let Some(playback) = self.playing.as_mut().filter(|playback| playback.resume == Resume::Unasked) {
            playback.resume = at.map_or(Resume::Settled, Resume::To);
        }
    }

    /// Where videos were left that has not been said yet, for that to be
    /// kept (see [`crate::nostr::watched`]): each by its address, how far
    /// in, in seconds, or `None` of one that is left nowhere any more,
    /// having played out or been taken back to its start. The one that
    /// plays is among them every few seconds, and at once when it is held
    /// or sent elsewhere; one that was let go of, as it was.
    pub fn take_left(&mut self) -> Vec<(String, Option<f64>)> {
        if let Some(playback) = &mut self.playing
            && let Some(left) = playback.left_untold(false)
        {
            self.left.push((playback.url.clone(), left));
        }
        std::mem::take(&mut self.left)
    }

    /// What there is to play of the video at `url` was found, or was not,
    /// and why. Nothing comes of it if that video is no longer the one to
    /// play, or is played already.
    ///
    /// If what was found then can't be played, `excuse` is said in place
    /// of what GStreamer says, if there is one.
    pub fn found(&mut self, url: &str, stream: Result<String, String>, excuse: Option<String>) {
        if let Some(playback) = self.playing.as_mut().filter(|playback| playback.url == url && playback.awaited) {
            playback.found(stream, excuse);
        }
    }

    /// The reader of the video at `url`, which would not start, asked for
    /// all of it to be fetched and played from that (see
    /// [`Playback::stalled`]). Nothing comes of it if that video is no
    /// longer the one to play, or is not one to fetch so.
    pub fn fetch_whole(&mut self, url: &str) {
        if let Some(playback) = self.playing.as_mut().filter(|playback| playback.url == url) {
            playback.fetch_whole();
            playback.seen(self.views.get());
        }
    }

    /// How fast videos play.
    pub fn speed(&self) -> Speed {
        self.speed
    }

    /// Play at `speed` from now on: the one that plays, and those after
    /// it. The menu it was chosen from is put away.
    pub fn set_speed(&mut self, speed: Speed) {
        self.speed = speed;
        self.speed_menu = false;
        if let Some(playback) = &mut self.playing {
            playback.speed = speed;
        }
    }

    /// Whether the menu of speeds is open.
    pub fn speed_menu(&self) -> bool {
        self.speed_menu
    }

    /// Open the menu of speeds if it is closed, and close it if it is
    /// open.
    pub fn toggle_speed_menu(&mut self) {
        self.speed_menu = !self.speed_menu;
    }

    /// Put the menu of speeds away.
    pub fn close_speed_menu(&mut self) {
        self.speed_menu = false;
    }

    /// Hold the one that plays, if one does: the popup closed. The
    /// pointer is over nothing of it any more, and no menu is open.
    pub fn pause(&mut self) {
        self.speed_menu = false;
        if let Some(playback) = &mut self.playing {
            (playback.sound_over, playback.sound_dragged) = (false, false);
            if playback.playing {
                playback.pause();
            }
        }
    }

    /// Stop the one that plays and forget it: whoever was watching left.
    pub fn stop(&mut self) {
        self.speed_menu = false;
        self.let_go();
    }

    /// How often the one that plays is to be looked at, while the popup is
    /// `open`, if at all.
    pub fn tick_every(&self, open: bool) -> Option<Duration> {
        self.playing.as_ref()?.tick_every(open)
    }

    /// Look at the one that plays: for its newest picture, how far in it
    /// is, whether it ended or failed, and whether it is still on screen.
    pub fn tick(&mut self) {
        if let Some(playback) = &mut self.playing {
            playback.tick(self.views.get());
        }
    }

    /// Turn the sound of the one that plays off, or back on.
    pub fn toggle_mute(&mut self) {
        if let Some(playback) = &mut self.playing {
            playback.toggle_mute();
        }
    }

    /// The slider of the one that plays is being dragged to `shown`,
    /// from `0.0` to `1.0`: make it that loud.
    pub fn set_volume(&mut self, shown: f64) {
        if let Some(playback) = &mut self.playing {
            playback.sound_dragged = true;
            playback.set_volume(shown);
        }
    }

    /// That slider was let go.
    pub fn volume_set(&mut self) {
        if let Some(playback) = &mut self.playing {
            playback.sound_dragged = false;
        }
    }

    /// The pointer came over the sound controls of the one that plays, or
    /// left them (see [`Playback::sound_shows`]).
    pub fn sound_over(&mut self, over: bool) {
        if let Some(playback) = &mut self.playing {
            playback.sound_over = over;
        }
    }

    /// The one that plays is being dragged to `seconds` in: show that,
    /// and go nowhere until it is let go.
    pub fn seeking(&mut self, seconds: f64) {
        if let Some(playback) = &mut self.playing {
            playback.seeking = Some(seconds);
        }
    }

    /// It was let go: go where it was dragged to.
    pub fn seek(&mut self) {
        if let Some(playback) = &mut self.playing
            && let Some(seconds) = playback.seeking
        {
            playback.seek(seconds);
        }
    }

    /// The one that plays goes [`SKIP_ON_SECONDS`] on from where it is,
    /// if `on`, and [`SKIP_BACK_SECONDS`] back otherwise: as far as its
    /// end or its start, and playing or held as it was. Not one whose
    /// length is not known.
    pub fn skip(&mut self, on: bool) {
        let by = if on { SKIP_ON_SECONDS } else { -SKIP_BACK_SECONDS };
        if let Some(playback) = &mut self.playing
            && let Some(seconds) = playback.skipped(by)
        {
            playback.seek(seconds);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DRAWN_AT_ONCE_BYTES, FRAME_MAX_PIXELS, FRAME_MAX_SIDE, Frame, LEFT_EVERY, LEFT_MARGIN_SECONDS, Loudness, Playback,
        Player, Resume, STALLED, Speed, UNSEEN, UNSEEN_VIEWS, Videos, amplitude, box_size, clear_left_over, clock, frame_size,
        picture_sink, ready, shown_volume,
    };
    use cosmic::iced::Size;
    use gstreamer as gst;
    use gstreamer::prelude::*;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    #[test]
    fn a_video_has_the_whole_width_and_is_never_taller_than_wide() {
        assert_eq!(box_size(Some((1920, 1080)), 480.0), Size::new(480.0, 270.0));
        assert_eq!(box_size(None, 480.0), Size::new(480.0, 270.0), "what most videos are, when the note doesn't say");
        assert_eq!(box_size(Some((0, 1080)), 480.0), Size::new(480.0, 270.0));
        // A small one is given the same room: it is scaled up to play.
        assert_eq!(box_size(Some((320, 240)), 480.0), Size::new(480.0, 360.0));
        // One held upright plays between bars.
        assert_eq!(box_size(Some((1080, 1920)), 480.0), Size::new(480.0, 480.0));
    }

    #[test]
    fn time_reads_as_a_player_says_it() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(7.9), "0:07");
        assert_eq!(clock(754.0), "12:34");
        assert_eq!(clock(3723.0), "1:02:03");
        assert_eq!(clock(-3.0), "0:00");
        assert_eq!(clock(f64::NAN), "0:00");
    }

    #[test]
    fn how_loud_is_shown_as_a_mixer_shows_it() {
        // Half way on the slider is an eighth in amplitude, and back.
        assert!((amplitude(0.5) - 0.125).abs() < 1e-9);
        assert!((shown_volume(0.125) - 0.5).abs() < 1e-9);
        for shown in [0.0, 0.01, 0.33, 0.5, 0.8, 1.0] {
            assert!((shown_volume(amplitude(shown)) - shown).abs() < 1e-9, "{shown}");
        }
        // Louder than whole, as a mixer can make it, shows as whole; and
        // nothing is asked for that is not between nothing and whole.
        assert_eq!(shown_volume(1.7), 1.0);
        assert_eq!((amplitude(-1.0), amplitude(3.0)), (0.0, 1.0));
    }

    #[test]
    fn the_mute_button_says_how_loud_and_the_slider_unmutes() {
        let mut playback = Playback::held("https://example.com/a.mp4");
        assert_eq!((playback.volume, playback.loudness()), (1.0, Loudness::High));
        for (shown, loudness) in [(0.0, Loudness::Off), (0.2, Loudness::Low), (0.5, Loudness::Medium), (0.67, Loudness::High)] {
            playback.set_volume(shown);
            assert_eq!((playback.volume, playback.loudness()), (shown, loudness));
        }
        playback.set_volume(7.0);
        assert_eq!(playback.volume, 1.0);

        // Muted, it is off however loud it would be.
        playback.toggle_mute();
        assert!(playback.muted && playback.loudness() == Loudness::Off && playback.volume == 1.0);
        // Turned all the way down it stays muted; turned up, it is heard.
        playback.set_volume(0.0);
        assert!(playback.muted);
        playback.set_volume(0.4);
        assert!(!playback.muted && playback.loudness() == Loudness::Medium);
    }

    #[test]
    fn the_slider_of_the_sound_shows_under_the_pointer_and_while_it_is_dragged() {
        let mut videos = Videos::default();
        // With no video played there is nothing to show it for.
        videos.sound_over(true);
        videos.set_volume(0.5);
        assert!(videos.playing.is_none());

        videos.playing = Some(Playback::held("https://example.com/a.mp4"));
        let shows = |videos: &Videos| videos.playing.as_ref().is_some_and(Playback::sound_shows);
        assert!(!shows(&videos));
        videos.sound_over(true);
        assert!(shows(&videos));
        videos.sound_over(false);
        assert!(!shows(&videos));

        // Dragged, it stays though the pointer wanders off it, until it
        // is let go.
        videos.sound_over(true);
        videos.set_volume(0.5);
        videos.sound_over(false);
        assert!(shows(&videos));
        videos.set_volume(0.3);
        assert!(videos.playing.as_ref().is_some_and(|playback| playback.volume == 0.3));
        videos.volume_set();
        assert!(!shows(&videos));
        // Let go with the pointer still on it, it stays.
        videos.sound_over(true);
        videos.set_volume(0.6);
        videos.volume_set();
        assert!(shows(&videos));

        // The popup closing puts it away, whatever the pointer was doing.
        videos.set_volume(0.7);
        videos.pause();
        assert!(!shows(&videos));
    }

    #[test]
    fn a_youtube_video_is_on_its_way_until_what_there_is_to_play_of_it_is_found() {
        let link = "https://youtu.be/aqz-KE-bpKQ?si=Wh0Sh4redIt";
        let awaited = |videos: &Videos| videos.playing.as_ref().is_some_and(|playback| playback.awaited);
        let mut videos = Videos::default();

        // Pressed, it is the one to play, and what to look for is said.
        let asked = videos.press(link).unwrap();
        assert_eq!(asked.page(), "https://www.youtube.com/watch?v=aqz-KE-bpKQ");
        let playback = videos.shown(link).unwrap();
        assert!(playback.loading() && playback.error.is_none() && awaited(&videos));
        assert_eq!(videos.tick_every(true), Some(super::TICK_PLAYING), "looked at, for whether it is still on show");

        // Pressed again meanwhile, it is not looked for twice: it is held,
        // and let go again.
        assert_eq!(videos.press(link), None);
        assert!(videos.shown(link).is_some_and(|playback| !playback.playing && !playback.loading()));
        assert_eq!(videos.press(link), None);
        assert!(videos.shown(link).is_some_and(Playback::loading));

        // Not found: it says why, where it would have played.
        videos.found(link, Err("yt-dlp says no".to_string()), None);
        let failed = videos.shown(link).unwrap();
        assert!(!failed.playing && !awaited(&videos));
        assert_eq!(failed.error.as_deref(), Some("yt-dlp says no"));
        // Found late, after that, nothing comes of it.
        videos.found(link, Ok("https://example.com/stream".to_string()), None);
        assert_eq!(videos.shown(link).unwrap().error.as_deref(), Some("yt-dlp says no"));

        // Pressed again, it is looked for again. What is found that is not
        // an https address is not played.
        assert!(videos.press(link).is_some());
        videos.found(link, Ok("file:///etc/passwd".to_string()), None);
        assert_eq!(videos.shown(link).unwrap().error.as_deref(), Some("not an https address"));

        // Another video pressed meanwhile is the one to play: the answer
        // for the first is nobody's.
        assert!(videos.press(link).is_some());
        assert_eq!(videos.press("http://example.com/b.mp4"), None);
        videos.found(link, Err("too late".to_string()), None);
        assert!(videos.shown(link).is_none());
        assert_eq!(videos.shown("http://example.com/b.mp4").unwrap().error.as_deref(), Some("not an https address"));
    }

    #[test]
    fn a_speed_is_chosen_from_a_few_and_holds_for_the_next_video() {
        let labels: Vec<String> = Speed::ALL.iter().map(|speed| speed.label()).collect();
        assert_eq!(labels, ["0.5×", "0.75×", "1×", "1.25×", "1.5×", "2×"]);
        assert_eq!(Speed::ALL.iter().filter(|speed| speed.is_usual()).count(), 1);
        assert_eq!(Speed::default().label(), "1×");
        let [.., faster, _] = Speed::ALL;

        let mut videos = Videos::default();
        assert!(videos.speed().is_usual() && !videos.speed_menu());
        videos.playing = Some(Playback::held("https://example.com/a.mp4"));
        videos.toggle_speed_menu();
        assert!(videos.speed_menu());
        // Chosen, it is the speed of the one that plays, and the menu is
        // put away.
        videos.set_speed(faster);
        assert!(!videos.speed_menu());
        assert_eq!((videos.speed(), videos.playing.as_ref().unwrap().speed()), (faster, faster));

        // The next video plays at it too, a YouTube one included.
        assert_eq!(videos.press("http://example.com/b.mp4"), None);
        assert_eq!(videos.playing.as_ref().unwrap().speed(), faster);
        assert!(videos.press("https://youtu.be/aqz-KE-bpKQ").is_some());
        assert_eq!(videos.playing.as_ref().unwrap().speed(), faster);

        // The menu is put away by itself as the popup closes, and when
        // whoever was watching leaves.
        videos.toggle_speed_menu();
        videos.pause();
        assert!(!videos.speed_menu());
        videos.toggle_speed_menu();
        videos.toggle_speed_menu();
        assert!(!videos.speed_menu());
        videos.toggle_speed_menu();
        videos.stop();
        assert!(!videos.speed_menu() && videos.speed() == faster);
    }

    #[test]
    fn only_what_gstreamer_left_of_fetched_sound_is_cleared_away() {
        let program = "cosmic-ext-applet-avestruz";
        let cache = std::env::temp_dir().join(format!("avestruz-test-{}-cache", std::process::id()));
        let _ = std::fs::remove_dir_all(&cache);
        std::fs::create_dir_all(cache.join("cosmic-ext-applet-avestruz-images")).unwrap();
        let left = ["cosmic-ext-applet-avestruz-LTGCZ3", "cosmic-ext-applet-avestruz-a1B2c3"];
        let kept = [
            "cosmic-ext-applet-avestruz",
            "cosmic-ext-applet-avestruz-gpu",
            "cosmic-ext-applet-avestruz-LTGCZ3x",
            "cosmic-ext-applet-avestruz-LTG.Z3",
            "cosmic-ext-applet-avestruzLTGCZ3",
            "cosmic-applet-other-LTGCZ3",
            "other-cosmic-ext-applet-avestruz-LTGCZ3",
        ];
        for name in left.iter().chain(&kept) {
            std::fs::write(cache.join(name), b"fetched").unwrap();
        }

        clear_left_over(&cache, program);
        let mut there: Vec<String> =
            std::fs::read_dir(&cache).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        there.sort();
        // What is named so but is a folder stays too.
        let mut expected: Vec<String> = kept.iter().map(|name| (*name).to_string()).collect();
        expected.push("cosmic-ext-applet-avestruz-images".to_string());
        expected.sort();
        assert_eq!(there, expected);

        // A folder that is not there is nothing to clear.
        std::fs::remove_dir_all(&cache).unwrap();
        clear_left_over(&cache, program);
    }

    #[test]
    fn a_playlist_is_live_while_it_has_no_length_and_is_only_said_not_to_start() {
        use super::{STALLED_PLAYLIST, is_playlist};
        let url = "https://example.com/live/index.m3u8";
        assert!(is_playlist(url) && is_playlist("https://example.com/hls/LIVE.M3U8?vt=1#now"));
        for other in ["https://example.com/a.mp4", "https://example.com/m3u8", "https://example.com/a.m3u8/page", "live.m3u8"] {
            assert!(!is_playlist(other), "{other}");
        }

        // It is not a file to fetch whole, however long it takes; that
        // it is not starting is said later than of a file, a live one
        // being some pieces in before it shows anything.
        let waiting = |since: Duration| {
            let mut playback = Playback::held(url);
            (playback.playing, playback.playlist) = (true, true);
            playback.waiting_since = Instant::now().checked_sub(since).unwrap();
            playback
        };
        assert!(waiting(STALLED).loading() && !waiting(STALLED).stalled());
        let stalled = waiting(STALLED_PLAYLIST);
        assert!(stalled.stalled() && !stalled.fetched_whole());
        // With no length it is live: there is nowhere in it it was left.
        assert!(stalled.live() && stalled.left().is_none());
        let kept = Playback { duration: Some(120.0), ..waiting(Duration::ZERO) };
        assert!(!kept.live(), "what was kept of one has a length");
        assert!(!Playback::held("https://example.com/a.mp4").live());
    }

    #[test]
    fn a_video_on_its_way_for_too_long_is_one_to_fetch_whole_and_only_when_asked() {
        let url = "https://example.com/a.mp4";
        let long_ago = || Instant::now().checked_sub(STALLED).unwrap();
        let stalled = || Playback::held_stalled(url);
        assert!(stalled().stalled());

        // Not yet for too long; and filling up, or held, is not waiting:
        // looked at, it starts counting again.
        let mut fresh = stalled();
        fresh.waiting_since = Instant::now();
        assert!(fresh.loading() && !fresh.stalled());
        // Held, with a picture, some way in or failed, it is not on its way.
        let mut held = stalled();
        held.playing = false;
        assert!(!held.stalled());
        let mut begun = stalled();
        begun.position = 0.5;
        assert!(!begun.stalled());
        let mut failed = stalled();
        failed.error = Some("no".into());
        assert!(!failed.stalled());
        // Sound is fetched whole from the start, and what was found to
        // play of a page is not a file to fetch so: neither is offered.
        let mut sound = stalled();
        sound.as_it_comes = false;
        assert!(sound.loading() && !sound.stalled());
        let mut awaited = Playback::awaiting("https://youtu.be/aqz-KE-bpKQ");
        awaited.waiting_since = long_ago();
        assert!(awaited.loading() && !awaited.stalled());
        // One that could not start has nothing to wait for.
        assert!(!Playback::start("http://example.com/a.mp4", false).as_it_comes);

        // Asked for, by its address: it is fetched whole, once. (This one
        // can't be: nothing but https is, and it says so.)
        let mut videos = Videos::default();
        videos.playing = Some(Playback::held_stalled("http://example.com/a.mp4"));
        videos.fetch_whole("http://example.com/other.mp4");
        assert!(videos.playing.as_ref().is_some_and(Playback::stalled), "another video's is not this one's");
        videos.fetch_whole("http://example.com/a.mp4");
        let playback = videos.playing.as_ref().unwrap();
        assert!(!playback.as_it_comes && !playback.stalled());
        assert_eq!(playback.error.as_deref(), Some("not an https address"));
        // Not one to fetch so: nothing comes of asking.
        let mut videos = Videos::default();
        videos.playing = Some(sound);
        videos.fetch_whole(url);
        assert!(videos.playing.as_ref().is_some_and(|playback| playback.loading() && playback.error.is_none()));
    }

    #[test]
    fn only_an_https_address_is_played() {
        for refused in ["http://example.com/a.mp4", "file:///etc/passwd", "rtsp://example.com/live", "a.mp4", ""] {
            for whole in [false, true] {
                assert_eq!(Player::open(refused, whole).err().as_deref(), Some("not an https address"), "{refused}");
            }
        }
        let refused = Playback::start("file:///etc/passwd", false);
        assert!(!refused.playing && refused.error.is_some() && refused.tick_every(true).is_none());
    }

    /// `videos`, with the one that plays last shown `ago` ago.
    fn shown_ago(videos: &Videos, ago: Duration) {
        let playback = videos.playing.as_ref().unwrap();
        let (_, view) = playback.seen.get();
        playback.seen.set((Instant::now().checked_sub(ago).unwrap(), view));
    }

    #[test]
    fn a_video_no_row_shows_is_held_and_one_that_is_shown_plays_on() {
        let url = "https://example.com/a.mp4";
        let long = UNSEEN + Duration::from_millis(50);
        let mut videos = Videos::default();
        videos.playing = Some(Playback::held(url));
        videos.playing.as_mut().unwrap().playing = true;
        let playing = |videos: &Videos| videos.playing.as_ref().unwrap().playing;

        // Shown in each build of the popup: it plays on, however long each
        // took to draw.
        for _ in 0..10 {
            videos.viewing();
            assert!(videos.shown(url).is_some());
            shown_ago(&videos, long);
            videos.tick();
            assert!(playing(&videos));
        }

        // The popup built again and again in no time, as it is when much
        // happens at once, and the row not yet: it plays on.
        assert!(videos.shown(url).is_some());
        for _ in 0..10 {
            videos.viewing();
        }
        videos.tick();
        assert!(playing(&videos), "not for long");

        // Not shown for a while, through a few builds: it is held. Another
        // video's row is not its own.
        assert!(videos.shown(url).is_some());
        shown_ago(&videos, long);
        for _ in 1..UNSEEN_VIEWS {
            videos.viewing();
            assert!(videos.shown("https://example.com/b.mp4").is_none());
            videos.tick();
            assert!(playing(&videos), "one build is not a while");
        }
        videos.viewing();
        videos.tick();
        assert!(!playing(&videos), "out of sight");

        // And stays so until its reader says otherwise.
        videos.viewing();
        assert!(videos.shown(url).is_some());
        videos.tick();
        assert!(!playing(&videos));
    }

    #[test]
    fn pressing_play_holds_the_video_that_plays_and_starts_any_other() {
        let mut videos = Videos::default();
        videos.playing = Some(Playback::held("https://example.com/a.mp4"));
        assert!(videos.shown("https://example.com/a.mp4").is_some());
        assert!(videos.shown("https://example.com/b.mp4").is_none());

        // Another one takes its place, and has the room of a video from
        // then on. It is a file, not a page: nothing more is asked for
        // before it is started. (This one can't start: there is nothing
        // at it. One that could would be fetched, which no test does.)
        assert_eq!(videos.press("http://example.com/b.mp4"), None);
        assert!(videos.shown("https://example.com/a.mp4").is_none());
        assert!(videos.shown("http://example.com/b.mp4").is_some_and(|playback| playback.error.is_some()));
        assert!(videos.opened.contains("http://example.com/b.mp4"));

        // Sound takes the place of a video as another video does, and a
        // video the place of sound: one thing plays. Sound was never a
        // link that turned out to be a video. (Nor can this start.)
        videos.press_sound("http://example.com/said.mp3");
        assert!(videos.shown("https://example.com/a.mp4").is_none());
        assert!(videos.shown("http://example.com/said.mp3").is_some_and(|playback| playback.error.is_some()));
        assert!(!videos.opened.contains("http://example.com/said.mp3"));
        // Pressed again while it is the one, it is held and let go, not
        // started over.
        videos.playing = Some(Playback::held("https://example.com/said.mp3"));
        videos.playing.as_mut().unwrap().awaited = true;
        videos.press_sound("https://example.com/said.mp3");
        assert!(videos.playing.as_ref().is_some_and(|playback| playback.playing && playback.awaited));
        videos.press("http://example.com/b.mp4");
        assert!(videos.shown("https://example.com/said.mp3").is_none());

        // The popup closing holds the one that plays, and signing out
        // forgets it.
        videos.playing = Some(Playback::held("https://example.com/a.mp4"));
        videos.playing.as_mut().unwrap().playing = true;
        videos.pause();
        assert!(videos.playing.as_ref().is_some_and(|playback| !playback.playing));
        videos.stop();
        assert!(videos.playing.is_none());
    }

    /// A video two minutes long that is `position` seconds in, held, and
    /// was left nowhere the last time: where it is is where it is left.
    fn held_at(url: &str, position: f64) -> Playback {
        Playback { duration: Some(120.0), position, resume: Resume::Settled, ..Playback::held(url) }
    }

    #[test]
    fn a_video_is_left_where_it_is_unless_that_is_near_its_start_or_its_end() {
        const VIDEO: &str = "https://example.com/a.mp4";
        let left = |position: f64| held_at(VIDEO, position).left();
        assert_eq!(left(40.0), Some(Some(40.0)));
        assert_eq!(left(LEFT_MARGIN_SECONDS), Some(Some(LEFT_MARGIN_SECONDS)));
        assert_eq!(left(120.0 - LEFT_MARGIN_SECONDS), Some(Some(120.0 - LEFT_MARGIN_SECONDS)));
        // Barely begun, or all but played out: nowhere.
        assert_eq!(left(0.0), Some(None));
        assert_eq!(left(LEFT_MARGIN_SECONDS - 0.1), Some(None));
        assert_eq!(left(120.0 - LEFT_MARGIN_SECONDS + 0.1), Some(None));
        assert_eq!(left(120.0), Some(None));
        // Played out, and not gone back into.
        assert_eq!(Playback { ended: true, ..held_at(VIDEO, 60.0) }.left(), Some(None));
        // One shorter than the two margins is never left anywhere.
        assert_eq!(Playback { duration: Some(8.0), ..held_at(VIDEO, 4.0) }.left(), Some(None));
        // Nothing is said of one with no length, which never started or
        // is live; nor of one that has yet to go where it was left, or to
        // be told where that was: what is kept of it stays.
        assert_eq!(Playback { duration: None, ..held_at(VIDEO, 40.0) }.left(), None);
        assert_eq!(Playback { resume: Resume::To(90.0), ..held_at(VIDEO, 0.0) }.left(), None);
        assert_eq!(Playback { resume: Resume::Unasked, ..held_at(VIDEO, 40.0) }.left(), None);
    }

    #[test]
    fn where_a_video_is_left_is_said_once_when_it_is_held_and_every_so_often_while_it_plays() {
        const VIDEO: &str = "https://example.com/a.mp4";
        let long_ago = |playback: &mut Playback| {
            let (told, when) = playback.told.unwrap();
            playback.told = Some((told, when.checked_sub(LEFT_EVERY).unwrap()));
        };
        // Held: said once, and not again while it stays there.
        let mut playback = held_at(VIDEO, 40.0);
        assert_eq!(playback.left_untold(false), Some(Some(40.0)));
        assert_eq!(playback.left_untold(false), None);
        long_ago(&mut playback);
        assert_eq!(playback.left_untold(false), None);
        // Sent elsewhere while held: said at once.
        playback.seek(70.0);
        assert_eq!(playback.left_untold(false), Some(Some(70.0)));

        // Playing, it is somewhere else all the time: said every so
        // often, and at once when it is let go of or held.
        playback.playing = true;
        playback.position = 73.0;
        assert_eq!(playback.left_untold(false), None);
        assert_eq!(playback.left_untold(true), Some(Some(73.0)));
        playback.position = 80.0;
        assert_eq!(playback.left_untold(false), None);
        long_ago(&mut playback);
        assert_eq!(playback.left_untold(false), Some(Some(80.0)));
        playback.position = 84.0;
        playback.playing = false;
        assert_eq!(playback.left_untold(false), Some(Some(84.0)));
        // Not for less than a second's difference.
        playback.position = 84.5;
        assert_eq!(playback.left_untold(true), None);

        // Played out, or taken back to its start: that it is left
        // nowhere is said at once, playing or not, and once.
        playback.playing = true;
        playback.position = 118.0;
        assert_eq!(playback.left_untold(false), Some(None));
        assert_eq!(playback.left_untold(false), None);
        playback.seek(50.0);
        assert_eq!(playback.left_untold(false), Some(Some(50.0)));
        playback.seek(0.0);
        assert_eq!(playback.left_untold(false), Some(None));
        // Of one never left anywhere, too: what was kept of it the last
        // time is to go.
        let mut out = Playback { ended: true, ..held_at(VIDEO, 120.0) };
        assert_eq!(out.left_untold(false), Some(None));
    }

    #[test]
    fn a_video_is_asked_where_it_was_left_when_it_starts_and_says_where_it_is_when_let_go() {
        const FIRST: &str = "http://example.com/a.mp4";
        const SECOND: &str = "http://example.com/b.mp4";
        let mut videos = Videos::default();
        assert_eq!(videos.asks_where_left(), None);
        assert!(videos.take_left().is_empty());

        // One that is started asks, once. (Neither of these can start:
        // there is nothing at them.)
        videos.press(FIRST);
        assert_eq!(videos.asks_where_left(), Some(FIRST));
        videos.was_left(Some(90.0));
        assert_eq!(videos.asks_where_left(), None);
        assert!(videos.playing.as_ref().is_some_and(|playback| playback.resume == Resume::To(90.0)));
        // Told again, it is where it was told first.
        videos.was_left(Some(10.0));
        assert!(videos.playing.as_ref().is_some_and(|playback| playback.resume == Resume::To(90.0)));
        // It never started: nothing is said of it, and what is kept of
        // it stays, whatever takes its place.
        videos.press(SECOND);
        assert!(videos.take_left().is_empty());
        assert_eq!(videos.asks_where_left(), Some(SECOND));
        videos.was_left(None);
        assert!(videos.playing.as_ref().is_some_and(|playback| playback.resume == Resume::Settled));

        // One that plays says where it is every so often; let go of for
        // another, or for good, it says so one last time.
        videos.playing = Some(Playback { playing: true, ..held_at(FIRST, 40.0) });
        assert_eq!(videos.take_left(), [(FIRST.to_string(), Some(40.0))]);
        videos.playing.as_mut().unwrap().position = 47.0;
        assert!(videos.take_left().is_empty());
        videos.press_sound(SECOND);
        assert_eq!(videos.take_left(), [(FIRST.to_string(), Some(47.0))]);
        assert!(videos.take_left().is_empty());
        videos.playing = Some(Playback { playing: true, ..held_at(FIRST, 40.0) });
        videos.playing.as_mut().unwrap().told = Some((Some(40.0), Instant::now()));
        videos.playing.as_mut().unwrap().position = 118.0;
        videos.stop();
        assert_eq!(videos.take_left(), [(FIRST.to_string(), None)]);
        // The popup closing holds it: where it is held is said.
        videos.playing = Some(Playback { playing: true, ..held_at(FIRST, 40.0) });
        videos.playing.as_mut().unwrap().told = Some((Some(40.0), Instant::now()));
        videos.playing.as_mut().unwrap().position = 44.0;
        videos.pause();
        assert_eq!(videos.take_left(), [(FIRST.to_string(), Some(44.0))]);
    }

    /// Whether GStreamer is there, with the elements `needed`: without
    /// them a test of it has nothing to stand on, and passes for nothing.
    fn gstreamer_has(needed: &[&str]) -> bool {
        let there = ready().is_ok() && needed.iter().all(|name| gst::ElementFactory::find(name).is_some());
        if !there {
            eprintln!("GStreamer, or one of {needed:?}, is not installed: nothing was tested");
        }
        there
    }

    /// The first frame the picture sink hands over of a test picture
    /// `width` by `height`.
    fn first_frame_of(width: i32, height: i32) -> Frame {
        let latest: Arc<Mutex<Option<Frame>>> = Arc::default();
        let pipeline = gst::Pipeline::new();
        let source = gst::ElementFactory::make("videotestsrc").property("num-buffers", 3).build().unwrap();
        let caps = gst::Caps::builder("video/x-raw").field("width", width).field("height", height).build();
        let filter = gst::ElementFactory::make("capsfilter").property("caps", &caps).build().unwrap();
        let sink = picture_sink(latest.clone()).unwrap();
        pipeline.add_many([&source, &filter, &sink]).unwrap();
        gst::Element::link_many([&source, &filter, &sink]).unwrap();
        pipeline.set_state(gst::State::Playing).unwrap();
        let bus = pipeline.bus().unwrap();
        let ended = bus.timed_pop_filtered(gst::ClockTime::from_seconds(10), &[gst::MessageType::Eos, gst::MessageType::Error]);
        pipeline.set_state(gst::State::Null).unwrap();
        assert!(matches!(ended.unwrap().view(), gst::MessageView::Eos(_)));
        latest.lock().unwrap().take().unwrap()
    }

    #[test]
    fn frames_come_as_rgba_scaled_down_to_fit_and_in_their_own_proportions() {
        if !gstreamer_has(&["videotestsrc", "videoconvert", "videoscale", "capsfilter"]) {
            return;
        }
        let side = FRAME_MAX_SIDE as u32;
        for ((width, height), expected) in [
            ((320, 240), (320, 240)),
            ((1920, 1080), (side, side * 9 / 16)),
            ((1080, 1920), (side * 9 / 16, side)),
            ((1001, 333), (side, 319)),
            // Squarer than the usual, a side over the limit would be too
            // many pixels in all: it has as many as the usual has.
            ((1080, 1080), (720, 720)),
            ((1078, 1014), (742, 698)),
            ((1440, 1080), (831, 623)),
        ] {
            let frame = first_frame_of(width, height);
            assert_eq!((frame.width, frame.height), expected, "{width}x{height}");
            assert_eq!(frame_size(width as u32, height as u32, 1.0), expected, "{width}x{height}");
            assert!(frame.width * frame.height * 4 < DRAWN_AT_ONCE_BYTES, "{width}x{height} is drawn at once");
            assert_eq!(frame.rgba.len(), (frame.width * frame.height * 4) as usize);
            // The test picture is opaque, and not all one colour.
            assert!(frame.rgba.chunks(4).all(|pixel| pixel[3] == 255));
            assert!(frame.rgba.chunks(4).any(|pixel| pixel[..3] != frame.rgba[..3]));
        }
    }

    #[test]
    fn a_frame_is_never_more_than_the_toolkit_draws_at_once() {
        let side = FRAME_MAX_SIDE as u32;
        for width in (1..=4000).step_by(37) {
            for height in (1..=4000).step_by(41) {
                for pixel in [1.0, 4.0 / 3.0, 0.5] {
                    let (wide, tall) = frame_size(width, height, pixel);
                    assert!(wide >= 1 && tall >= 1 && wide <= side && tall <= side, "{width}x{height}: {wide}x{tall}");
                    assert!(wide * tall <= FRAME_MAX_PIXELS, "{width}x{height}: {wide}x{tall}");
                    // No larger than it comes, and in its proportions,
                    // to within the pixel a side is rounded down by.
                    let shown = f64::from(width) * pixel;
                    assert!(f64::from(wide) <= shown.max(1.0) && tall <= height.max(1), "{width}x{height}: {wide}x{tall}");
                    let off = (f64::from(wide) * f64::from(height) - f64::from(tall) * shown).abs();
                    assert!(off <= shown + f64::from(height), "{width}x{height} at {pixel}: {wide}x{tall}");
                }
            }
        }
        // Pixels that are not square: as wide as they show.
        assert_eq!(frame_size(720, 576, 16.0 / 15.0), (768, 576));
        // Nothing to divide by.
        assert_eq!(frame_size(0, 0, 0.0), (1, 1));
    }

    /// What it takes to make a test video and play it.
    const TO_PLAY: [&str; 7] = ["videotestsrc", "jpegenc", "avimux", "filesink", "playbin", "avidemux", "jpegdec"];

    /// `seconds` of a test picture, as a file called after `name`.
    fn test_video(name: &str, seconds: u32) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-{name}.avi", std::process::id()));
        let making = format!(
            "videotestsrc num-buffers={} ! video/x-raw,width=320,height=240,framerate=30/1 ! jpegenc ! avimux ! filesink location={}",
            seconds * 30,
            path.display()
        );
        let made = gst::parse::launch(&making).unwrap();
        made.set_state(gst::State::Playing).unwrap();
        let bus = made.bus().unwrap();
        let done = bus.timed_pop_filtered(gst::ClockTime::from_seconds(20), &[gst::MessageType::Eos, gst::MessageType::Error]);
        made.set_state(gst::State::Null).unwrap();
        assert!(matches!(done.unwrap().view(), gst::MessageView::Eos(_)));
        path
    }

    /// Look at `playback` as the app looks at it, shown each time, until
    /// `until` says so; for ten seconds at the most.
    fn watch(playback: &mut Playback, until: &dyn Fn(&Playback) -> bool) {
        let started = Instant::now();
        while !until(playback) && started.elapsed() < Duration::from_secs(10) {
            playback.seen(0);
            playback.tick(0);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(until(playback), "within ten seconds");
    }

    #[test]
    fn a_video_plays_faster_or_slower_as_it_is_told_and_seeks_at_that_speed() {
        if !gstreamer_has(&TO_PLAY) {
            return;
        }
        let path = test_video("speed", 8);
        let [slower, .., faster] = Speed::ALL;
        let mut playback = Playback::held(&format!("file://{}", path.display()));
        playback.player = Some(Player::start(&playback.url).unwrap());
        playback.playing = true;
        playback.toggle_mute();

        // How far it gets in half a second of watching, for each second
        // that takes.
        let pace = |playback: &mut Playback| {
            let (started, from) = (Instant::now(), playback.position);
            watch(playback, &|_| started.elapsed() >= Duration::from_millis(500));
            (playback.position - from) / started.elapsed().as_secs_f64()
        };

        // Told before it has anything to play, it is told again once it
        // has, and plays on from where it was.
        playback.speed = faster;
        watch(&mut playback, &|playback| playback.speed_told == faster && playback.frame.is_some());
        assert!(playback.error.is_none());
        let fast = pace(&mut playback);
        assert!((1.6..=2.4).contains(&fast), "twice as fast: {fast}");

        // Gone elsewhere in, it plays on as fast from there.
        playback.seek(1.0);
        watch(&mut playback, &|playback| playback.position >= 1.0 && playback.position < 3.0);
        let fast = pace(&mut playback);
        assert!((1.6..=2.4).contains(&fast), "still twice as fast: {fast}");

        playback.speed = slower;
        let before = playback.position;
        watch(&mut playback, &|playback| playback.speed_told == slower);
        let slow = pace(&mut playback);
        assert!((0.3..=0.7).contains(&slow), "half as fast: {slow}");
        assert!(playback.position >= before && playback.position < before + 1.5, "from where it was");
        let _ = std::fs::remove_file(&path);
    }

    /// What it takes to make a file of sound and play it.
    const TO_HEAR: [&str; 6] = ["audiotestsrc", "wavenc", "filesink", "playbin", "wavparse", "fakesink"];

    #[test]
    fn sound_alone_plays_with_no_picture_at_the_speed_it_is_told_and_to_its_end() {
        if !gstreamer_has(&TO_HEAR) {
            return;
        }
        // Three seconds of silence, as a file.
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-sound.wav", std::process::id()));
        let making = format!(
            "audiotestsrc wave=silence num-buffers=300 samplesperbuffer=441 ! audio/x-raw,rate=44100,channels=1 ! wavenc ! filesink location={}",
            path.display()
        );
        let made = gst::parse::launch(&making).unwrap();
        made.set_state(gst::State::Playing).unwrap();
        let done = made
            .bus()
            .unwrap()
            .timed_pop_filtered(gst::ClockTime::from_seconds(20), &[gst::MessageType::Eos, gst::MessageType::Error]);
        made.set_state(gst::State::Null).unwrap();
        assert!(matches!(done.unwrap().view(), gst::MessageView::Eos(_)));

        // Played to nowhere, at the pace it would be heard at: a machine
        // that tests may have nothing to hear it by.
        let mut playback = Playback::held(&format!("file://{}", path.display()));
        let player = Player::made(&playback.url, true).unwrap();
        player.playbin.set_property("audio-sink", gst::ElementFactory::make("fakesink").property("sync", true).build().unwrap());
        player.play();
        playback.player = Some(player);
        playback.playing = true;
        assert!(playback.loading());

        // Some way in it is no longer on its way, though it never has a
        // picture; and it is told how fast to play all the same.
        let [.., faster] = Speed::ALL;
        playback.speed = faster;
        watch(&mut playback, &|playback| playback.speed_told == faster);
        assert!(!playback.loading() && playback.frame.is_none() && playback.error.is_none());
        let length = playback.duration.unwrap();
        assert!((2.9..=3.1).contains(&length), "three seconds: {length}");

        let begun = Instant::now();
        watch(&mut playback, &|playback| playback.ended);
        assert!(begun.elapsed() < Duration::from_millis(2500), "twice as fast: {:?}", begun.elapsed());
        assert!(playback.frame.is_none() && !playback.playing && playback.error.is_none());

        // Played again, it starts over.
        playback.toggle(0);
        assert!(playback.playing && !playback.ended);
        watch(&mut playback, &|playback| playback.position > 0.1 && playback.position < 2.0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_video_plays_to_its_end_and_can_be_played_again() {
        if !gstreamer_has(&TO_PLAY) {
            return;
        }
        // A second of a test picture, as a file.
        let path = test_video("video", 1);

        let mut playback = Playback::held(&format!("file://{}", path.display()));
        playback.player = Some(Player::start(&playback.url).unwrap());
        playback.playing = true;
        playback.toggle_mute();
        assert!(playback.loading() && playback.tick_every(false).is_some());

        watch(&mut playback, &|playback| playback.ended);
        assert!(playback.frame.is_some() && !playback.playing && playback.error.is_none());
        // Its sound is as it was left: asked of what plays it since, more
        // than once, and not only remembered.
        assert!(playback.muted && playback.sound_asked.elapsed() < Duration::from_secs(1));
        playback.toggle_mute();
        assert!(!playback.muted);
        playback.toggle_mute();
        // How loud it is, likewise: set, and then heard back from what
        // plays it.
        playback.set_volume(0.5);
        watch(&mut playback, &|playback| playback.sound_asked.elapsed() < Duration::from_millis(50));
        assert!((playback.volume - 0.5).abs() < 0.01 && !playback.muted, "{}", playback.volume);
        playback.toggle_mute();
        assert!(playback.duration.is_some_and(|all| (0.9..=1.1).contains(&all)), "{:?}", playback.duration);
        assert_eq!(playback.tick_every(false), None, "nothing to look at while it is held out of sight");

        // Played again, it starts over.
        playback.toggle(0);
        assert!(playback.playing && !playback.ended && playback.position == 0.0);
        watch(&mut playback, &|playback| playback.ended);

        // What is not a video says so, where it would have played.
        std::fs::write(&path, "not a video").unwrap();
        let mut broken = Playback::held(&playback.url);
        broken.player = Some(Player::start(&broken.url).unwrap());
        broken.playing = true;
        watch(&mut broken, &|playback| playback.error.is_some());
        assert!(!broken.playing && broken.player.is_none());
        // If there is a better reason than the player's for it not
        // playing, that is the one given.
        let mut broken = Playback::held(&playback.url);
        broken.player = Some(Player::start(&broken.url).unwrap());
        broken.playing = true;
        broken.excuse = Some("yt-dlp is behind".to_string());
        watch(&mut broken, &|playback| playback.error.is_some());
        assert_eq!(broken.error.as_deref(), Some("yt-dlp is behind"));
        assert!(!broken.playing && broken.player.is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_video_goes_a_few_seconds_back_or_on_and_no_further_than_its_ends() {
        use super::{SKIP_BACK_SECONDS, SKIP_ON_SECONDS};
        let mut videos = Videos::default();
        // With no video played there is nowhere to go.
        videos.skip(true);
        assert!(videos.playing.is_none());

        let at = |videos: &Videos| videos.playing.as_ref().map(|playback| playback.position);
        videos.playing = Some(Playback { duration: Some(120.0), position: 40.0, ..Playback::held("https://example.com/a.mp4") });
        // Further on than back: what is passed over is more than what
        // is heard again.
        videos.skip(true);
        assert_eq!(at(&videos), Some(40.0 + SKIP_ON_SECONDS));
        videos.skip(false);
        assert_eq!(at(&videos), Some(40.0 + SKIP_ON_SECONDS - SKIP_BACK_SECONDS));
        assert!(SKIP_ON_SECONDS > SKIP_BACK_SECONDS);
        // No further back than its start, nor on than its end; and one
        // that had ended has not, once it is gone back in.
        for _ in 0..10 {
            videos.skip(false);
        }
        assert_eq!(at(&videos), Some(0.0));
        for _ in 0..20 {
            videos.skip(true);
        }
        assert_eq!(at(&videos), Some(120.0));
        videos.playing.as_mut().unwrap().ended = true;
        videos.skip(false);
        assert_eq!(at(&videos), Some(120.0 - SKIP_BACK_SECONDS));
        assert!(videos.playing.as_ref().is_some_and(|playback| !playback.ended));
        // While it is being dragged, it goes from where it is dragged to,
        // and is let go of there.
        videos.seeking(10.0);
        videos.skip(true);
        assert_eq!(at(&videos), Some(10.0 + SKIP_ON_SECONDS));
        assert!(videos.playing.as_ref().is_some_and(|playback| playback.seeking.is_none()));
        // It plays or is held as it was: going elsewhere does not start it.
        assert!(videos.playing.as_ref().is_some_and(|playback| !playback.playing));

        // One with no length that is known is live: it stays where it is.
        videos.playing = Some(Playback { duration: None, position: 20.0, ..Playback::held("https://example.com/live.m3u8") });
        videos.skip(true);
        videos.skip(false);
        assert_eq!(at(&videos), Some(20.0));
    }

    /// A test video that starts black: `black` frames of that, and then
    /// `shown` of a test picture, thirty to the second, as a file called
    /// after `name`.
    fn dark_start(name: &str, black: u32, shown: u32) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("avestruz-test-{}-{name}.avi", std::process::id()));
        let frames = "video/x-raw,width=320,height=240,framerate=30/1";
        let making = format!(
            "concat name=both ! jpegenc ! avimux ! filesink location={} \
             videotestsrc pattern=black num-buffers={black} ! {frames} ! both. \
             videotestsrc num-buffers={shown} ! {frames} ! both.",
            path.display()
        );
        let made = gst::parse::launch(&making).unwrap();
        made.set_state(gst::State::Playing).unwrap();
        let bus = made.bus().unwrap();
        let done = bus.timed_pop_filtered(gst::ClockTime::from_seconds(20), &[gst::MessageType::Eos, gst::MessageType::Error]);
        made.set_state(gst::State::Null).unwrap();
        assert!(matches!(done.unwrap().view(), gst::MessageView::Eos(_)));
        path
    }

    use crate::http::Unfetched;
    use crate::partial::{Partial, Sent};

    /// The file at `path`, read as one on the web is: through a host
    /// that answers for ranges, and no more than `most` bytes of it.
    fn read_as_on_the_web(path: &std::path::Path, most: u64) -> Partial<impl FnMut(u64, u64) -> Result<Sent, Unfetched> + use<>> {
        let file = std::fs::read(path).unwrap();
        let source = move |first: u64, last: u64| {
            let end = (last + 1).min(file.len() as u64);
            Ok(Sent { bytes: file[first as usize..end as usize].to_vec(), total: Some(file.len() as u64), ranged: true })
        };
        Partial::open(source, most).unwrap()
    }

    /// The still of the video at `path`, and how much of the file was
    /// fetched for it, of `most` at the most.
    fn still_of(path: &std::path::Path, most: u64) -> Result<(Frame, u64), Unfetched> {
        super::still_through(read_as_on_the_web(path, most), Instant::now() + Duration::from_secs(20))
    }

    #[test]
    fn a_still_is_the_first_picture_of_a_video_or_one_further_in_if_that_is_dark() {
        use super::{STILL_BLANK, STILL_MAX_BYTES, detail, still};
        if !gstreamer_has(&TO_PLAY) || !gstreamer_has(&["concat", "fakesink", "appsrc"]) {
            return;
        }
        // One that shows something from its start: that, as the video's
        // pictures are handed over, and nothing of it played.
        let plain = test_video("still", 4);
        let (frame, _) = still_of(&plain, STILL_MAX_BYTES).expect("a picture of it");
        assert_eq!((frame.width, frame.height), (320, 240));
        assert_eq!(frame.rgba.len(), 320 * 240 * 4);
        assert!(detail(&frame) >= STILL_BLANK, "{}", detail(&frame));

        // One that starts black, for half a second: the picture a second
        // in, where it does not.
        let dark = dark_start("dark-start", 15, 120);
        let (frame, _) = still_of(&dark, STILL_MAX_BYTES).expect("a picture of it");
        assert!(detail(&frame) >= STILL_BLANK, "{}", detail(&frame));
        // One that is black all through what is looked at: one of
        // those, all the same, and not nothing.
        let black = dark_start("all-dark", 400, 1);
        let (frame, _) = still_of(&black, STILL_MAX_BYTES).expect("a picture of it");
        assert!(detail(&frame) < STILL_BLANK, "{}", detail(&frame));
        // One too short to look further into: its first.
        let short = dark_start("short-dark", 15, 15);
        assert!(detail(&still_of(&short, STILL_MAX_BYTES).expect("a picture of it").0) < STILL_BLANK);

        // What is no video has none, and will have none.
        let not_one = std::env::temp_dir().join(format!("avestruz-test-{}-not-a-video", std::process::id()));
        std::fs::write(&not_one, b"<html>not found</html>").unwrap();
        assert!(still_of(&not_one, STILL_MAX_BYTES).is_err_and(|why| !why.passing));
        // Only what is fetched over https is looked at: no file of this
        // machine, because a note names it.
        crate::http::name_tls_provider();
        let http = crate::http::client();
        for refused in [format!("file://{}", plain.display()), "http://example.com/a.mp4".to_string(), "a.mp4".to_string()] {
            assert!(still(&http, &refused).is_err_and(|why| !why.passing), "{refused}");
        }
        for made in [plain, dark, black, short, not_one] {
            let _ = std::fs::remove_file(made);
        }
    }

    #[test]
    fn a_still_takes_the_start_of_a_video_and_what_says_how_it_is_laid_out_and_no_more() {
        use super::STILL_MAX_BYTES;
        use crate::partial::PIECE;
        if !gstreamer_has(&TO_PLAY) || !gstreamer_has(&["fakesink", "appsrc"]) {
            return;
        }
        // A long one, whose pictures are listed at its end, as this
        // kind of file has it: its start and its end are fetched, and
        // not what is between them.
        let long = test_video("long-still", 120);
        let length = std::fs::metadata(&long).unwrap().len();
        assert!(length > 40 * PIECE, "a test video of {length} bytes is too short to tell by");
        let (frame, fetched) = still_of(&long, STILL_MAX_BYTES).expect("a picture of it");
        assert_eq!((frame.width, frame.height), (320, 240));
        assert!(fetched <= 8 * PIECE && fetched < length / 5, "{fetched} of {length} fetched");

        // With less to spend than that takes there is no picture, for
        // good, and no more was asked for than there was to spend.
        let spent = still_of(&long, PIECE).map(|(_, fetched)| fetched).unwrap_err();
        assert!(!spent.passing && spent.reason.contains("more than"), "{}", spent.reason);
        let _ = std::fs::remove_file(long);
    }

    #[test]
    fn a_picture_shows_something_if_it_is_not_all_one_shade() {
        use super::{STILL_BLANK, detail};
        let all = |shade: u8| Frame { width: 64, height: 36, rgba: [shade, shade, shade, 255].repeat(64 * 36) };
        // All one shade, whichever: nothing, and so is black as a video
        // that keeps to the shades a television has leaves it, and
        // what encoding makes of either.
        for shade in [0, 16, 128, 255] {
            assert_eq!(detail(&all(shade)), 0);
        }
        let mut noisy = all(16);
        noisy.rgba.iter_mut().step_by(5).for_each(|part| *part = part.saturating_add(6));
        assert!(detail(&noisy) < STILL_BLANK, "{}", detail(&noisy));
        // A line of light words on a dark ground: something.
        let mut words = all(8);
        words.rgba[64 * 4 * 10..64 * 4 * 11].fill(230);
        assert!(detail(&words) >= STILL_BLANK, "{}", detail(&words));
        // Nothing to look at shows nothing.
        assert_eq!(detail(&Frame { width: 0, height: 0, rgba: Vec::new() }), 0);
    }

    #[test]
    fn a_video_goes_to_where_it_was_left_once_it_has_something_to_play() {
        if !gstreamer_has(&TO_PLAY) {
            return;
        }
        let path = test_video("left", 40);
        let url = format!("file://{}", path.display());
        let started = |from: Option<f64>| {
            let mut playback = Playback::held(&url);
            playback.player = Some(Player::start(&playback.url).unwrap());
            playback.playing = true;
            playback.toggle_mute();
            let mut videos = Videos { playing: Some(playback), ..Videos::default() };
            assert_eq!(videos.asks_where_left(), Some(url.as_str()));
            videos.was_left(from);
            videos
        };
        // How far in it is at its least and at its most over a second
        // and a half of being looked at, and all that is said of where
        // it is left meanwhile.
        let looked_at = |videos: &mut Videos| {
            let (mut least, mut most, mut said) = (f64::MAX, f64::MIN, Vec::new());
            let since = Instant::now();
            while since.elapsed() < Duration::from_millis(1500) {
                let playback = videos.playing.as_mut().unwrap();
                playback.seen(0);
                playback.tick(0);
                (least, most) = (least.min(playback.position), most.max(playback.position));
                said.extend(videos.take_left());
                std::thread::sleep(Duration::from_millis(10));
            }
            (least, most, said)
        };

        // Left twenty seconds in: it plays on from there, and is never
        // seen anywhere before it, nor said to be left nowhere, once it
        // has gone there.
        let mut videos = started(Some(20.0));
        watch(videos.playing.as_mut().unwrap(), &|playback| playback.resume == Resume::Settled);
        assert!(videos.playing.as_ref().is_some_and(|playback| playback.position == 20.0 && playback.error.is_none()));
        let (least, most, said) = looked_at(&mut videos);
        assert!(least >= 20.0 && most > 20.5 && most < 23.0, "{least} to {most}");
        assert!(!said.is_empty() && said.iter().all(|(video, at)| *video == url && at.is_some_and(|at| at >= 20.0)), "{said:?}");

        // Left where its end now is, as of one that is shorter than it
        // was: it plays from its start.
        let mut videos = started(Some(38.0));
        watch(videos.playing.as_mut().unwrap(), &|playback| playback.resume == Resume::Settled);
        let (_, most, _) = looked_at(&mut videos);
        assert!(most < 5.0, "{most}");
        // And one left nowhere plays from its start, too.
        let mut videos = started(None);
        watch(videos.playing.as_mut().unwrap(), &|playback| playback.duration.is_some() && playback.frame.is_some());
        let (_, most, said) = looked_at(&mut videos);
        assert!(most < 5.0 && said.iter().all(|(_, at)| at.is_none()), "{most}, {said:?}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_video_that_plays_is_sent_on_and_back_and_plays_on_from_there() {
        use super::{SKIP_BACK_SECONDS, SKIP_ON_SECONDS};
        if !gstreamer_has(&TO_PLAY) {
            return;
        }
        // Longer than what a press goes on.
        let path = test_video("skip", 40);
        let mut playback = Playback::held(&format!("file://{}", path.display()));
        playback.player = Some(Player::start(&playback.url).unwrap());
        playback.playing = true;
        playback.toggle_mute();
        watch(&mut playback, &|playback| playback.duration.is_some() && playback.frame.is_some());
        let mut videos = Videos { playing: Some(playback), ..Videos::default() };

        // On from near its start: it plays from past there, not from
        // where it was.
        videos.skip(true);
        let playback = videos.playing.as_mut().unwrap();
        watch(playback, &|playback| playback.position > SKIP_ON_SECONDS && playback.position < SKIP_ON_SECONDS + 1.5);
        assert!(playback.error.is_none() && playback.playing);
        // And back: from before where it was, and on again.
        videos.skip(false);
        let playback = videos.playing.as_mut().unwrap();
        let sent_to = playback.position;
        let back = SKIP_ON_SECONDS - SKIP_BACK_SECONDS;
        assert!(sent_to > back && sent_to < back + 1.5, "{sent_to}");
        watch(playback, &|playback| playback.position > sent_to && playback.position < sent_to + 1.5);
        let _ = std::fs::remove_file(&path);
    }
}
