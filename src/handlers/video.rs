// SPDX-License-Identifier: MIT

//! Playing a video a note links to, and finding what there is to play of a
//! YouTube one.
//!
//! Most of what a video is told is told to the model at once (see
//! [`crate::video`]). The one thing that takes time is a YouTube video:
//! what there is to play of it has to be found first, by yt-dlp (see
//! [`crate::youtube`]).

use cosmic::prelude::*;
use nostr_sdk::prelude::Timestamp;

use crate::fl;
use crate::messages::Message;
use crate::state::AppModel;
use crate::youtube::{self, FindError, Stream};

/// Why yt-dlp found no stream of a video, or not the one a video is played
/// from, in the user's language.
fn find_error_text(error: FindError) -> String {
    match error {
        FindError::NotInstalled => fl!("video-ytdlp-missing"),
        FindError::TimedOut => fl!("video-ytdlp-slow"),
        FindError::NoRuntime => fl!("video-ytdlp-runtime"),
        FindError::Outdated => fl!("video-ytdlp-outdated"),
        FindError::Failed(why) => fl!("video-ytdlp-failed", error = why),
    }
}

impl AppModel {
    /// The video at `url` was pressed: play it, or hold it if it plays. A
    /// YouTube video is on its way from here, while yt-dlp is asked what
    /// there is to play of it.
    pub fn handle_video_press(&mut self, url: String) -> Task<cosmic::Action<Message>> {
        match self.videos.press(&url) {
            Some(video) => Task::perform(youtube::find_stream(video), move |result| {
                cosmic::Action::App(Message::VideoFound(url.clone(), result))
            }),
            None => Task::none(),
        }
    }

    /// yt-dlp answered for the YouTube video at `url`: with the address of
    /// a stream, which is played, or with why there is none, which is said
    /// where the video would have played.
    ///
    /// A stream found by a yt-dlp that did not get past what YouTube sets
    /// it is one of those that were left, and may not play: if it does
    /// not, that is said, and not what the player made of the stream.
    pub fn handle_video_found(&mut self, url: &str, result: Result<Stream, FindError>) {
        let (stream, excuse) = match result {
            Ok(Stream { address, short_for }) => (Ok(address), short_for.map(find_error_text)),
            Err(e) => {
                tracing::warn!("no stream of a YouTube video was found: {e:?}");
                (Err(find_error_text(e)), None)
            }
        };
        self.videos.found(url, stream, excuse);
    }

    /// Whatever was just done to a video: one that was started is told
    /// where it was left the last time it was played, and where videos
    /// are left by now is kept for the next (see
    /// [`crate::nostr::watched`]). Called after every message, since a
    /// video is started, held, sent elsewhere and let go of from many
    /// places, and plays on between them.
    pub(crate) fn keep_where_videos_were_left(&mut self) -> Task<cosmic::Action<Message>> {
        if let Some(url) = self.videos.asks_where_left() {
            let at = self.nostr.as_ref().and_then(|service| service.left_at(url));
            self.videos.was_left(at);
        }
        let left = self.videos.take_left();
        let Some(service) = self.nostr.clone().filter(|_| !left.is_empty()) else {
            return Task::none();
        };
        // Kept at once, for whichever video is started next; written
        // down when there is time.
        if !service.note_left(&left, Timestamp::now().as_secs()) {
            return Task::none();
        }
        Task::future(async move { service.write_watched().await }).discard()
    }
}
