// SPDX-License-Identifier: MIT

//! Video events (NIP-71): a video posted as a thing of its own, and not
//! as a link in a note.
//!
//! Such an event is of a kind of its own: 21 for a video and 22 for a
//! short one, and 34235 and 34236 for the same that can be changed after
//! they are out, each then known by its author and a name (`d`). What it
//! is called is its `title` tag, what it says of itself is its content,
//! and where the video is, in however many sizes and copies, is said in
//! `imeta` tags (NIP-92), each with the picture that stands for it.
//!
//! Here one shows where a note would, in a list of what somebody posted
//! and wherever a note is named: what it is called, in bold, over what it
//! says of itself, and under that the video, played where it is as a
//! video a note links to is (see [`content::parse_video`]). It is
//! answered with a comment (NIP-22), as whatever is no text note is.
//!
//! ```mermaid
//! flowchart TD
//!     event["A video event: kind 21, 22, 34235 or 34236"] --> title["Its title tag: shown in bold"]
//!     event --> summary["Its content: read as what a note says"]
//!     event --> where{"Where is the video?"}
//!     where -->|"imeta tags with a url"| pick["The copy this client plays, no larger than it has to be"]
//!     where -->|"none: a url tag, as these events were first written"| old["That address, with what the m, dim, image and thumb tags say of it"]
//!     pick --> row["Shown under the text, with its picture until it plays"]
//!     old --> row
//! ```
//!
//! Of what such an event may also say, nothing is made here: tracks of
//! sound and of text beside the video, chapters, a warning about what is
//! in it, and who takes part.

use nostr_sdk::prelude::{Event, Kind, Tag};

use crate::nostr::content::{self, Content, Tagged};

/// The kinds of a video event: a video and a short one, and the same of
/// each that can be changed after it is out.
pub(crate) const VIDEO_KINDS: [Kind; 4] = [Kind::Custom(21), Kind::Custom(22), Kind::Custom(34235), Kind::Custom(34236)];

/// Whether `kind` is a video event's.
pub fn is_video(kind: Kind) -> bool {
    VIDEO_KINDS.contains(&kind)
}

/// What the tag of `tags` called `name` says, if there is one that says
/// anything.
fn said<'a>(tags: &[&'a [String]], name: &str) -> Option<&'a str> {
    tags.iter()
        .filter(|tag| tag.first().is_some_and(|first| first == name))
        .find_map(|tag| Some(tag.get(1)?.trim()).filter(|said| !said.is_empty()))
}

/// What the video event `event` shows, cutting what it says of itself at
/// `max_chars` characters (see [`content::parse_video`]).
///
/// Where the video is, is what its `imeta` tags say. One written before
/// those were how it is said has a `url` tag instead, and beside it what
/// kind of file is there, how large, and the picture that stands for it:
/// those are read as one `imeta` would be.
pub fn shown(event: &Event, max_chars: usize) -> Content {
    let tags: Vec<&[String]> = event.tags.iter().map(Tag::as_slice).collect();
    let says_where =
        |tag: &&[String]| tag.first().is_some_and(|name| name == "imeta") && tag.iter().any(|field| field.starts_with("url "));
    let as_first_written: Option<Vec<String>> = match tags.iter().any(says_where) {
        true => None,
        false => said(&tags, "url").map(|url| {
            let mut fields = vec!["imeta".to_string(), format!("url {url}")];
            fields.extend(said(&tags, "m").map(|kind| format!("m {kind}")));
            fields.extend(said(&tags, "dim").map(|size| format!("dim {size}")));
            fields.extend(said(&tags, "image").or_else(|| said(&tags, "thumb")).map(|picture| format!("image {picture}")));
            fields
        }),
    };
    let tagged = Tagged::of(tags.iter().copied().chain(as_first_written.as_deref()));
    content::parse_video(said(&tags, "title").unwrap_or_default(), &event.content, max_chars, &tagged)
}

#[cfg(test)]
mod tests {
    use super::{VIDEO_KINDS, is_video, shown};
    use crate::nostr::content::{FEED_NOTE_MAX_CHARS, Segment};
    use crate::nostr::markdown::Style;
    use nostr_sdk::prelude::{Event, EventBuilder, FinalizeEvent, Keys, Kind, Tag};

    fn event(kind: u16, content: &str, tags: &[&[&str]]) -> Event {
        EventBuilder::new(Kind::from_u16(kind), content)
            .tags(tags.iter().map(|tag| Tag::parse(tag.iter().copied()).unwrap()))
            .finalize(&Keys::generate())
            .unwrap()
    }

    fn bold(text: &str) -> Segment {
        Segment::Styled { text: text.to_string(), style: Style { bold: true, ..Style::default() } }
    }

    #[test]
    fn the_kinds_are_those_of_nip_71_and_no_others() {
        for kind in [21, 22, 34235, 34236] {
            assert!(is_video(Kind::from_u16(kind)), "{kind}");
        }
        for kind in [1, 20, 1313, 30023, 34237] {
            assert!(!is_video(Kind::from_u16(kind)), "{kind}");
        }
        assert_eq!(VIDEO_KINDS.len(), 4);
    }

    #[test]
    fn a_clip_with_a_title_and_nothing_said_is_its_title_over_the_video() {
        // As Shosho writes a clip of a stream: no kind of file, no size.
        let url = "https://customer-51tzzrmdygiq19h7.cloudflarestream.com/0704ecfa/clip.mp4?time=13921s&duration=21s";
        let picture = "https://customer-51tzzrmdygiq19h7.cloudflarestream.com/0704ecfa/thumbnails/thumbnail.jpg?time=13921s";
        let clip = event(
            34235,
            "",
            &[
                &["d", "mxij0oc4leqm"],
                &["title", "Finished piece looks amazing"],
                &["imeta", &format!("url {url}"), &format!("image {picture}")],
                &["duration", "21"],
                &["client", "Shosho"],
            ],
        );
        let content = shown(&clip, FEED_NOTE_MAX_CHARS);
        assert_eq!(content.segments, [bold("Finished piece looks amazing"), Segment::Video(0)]);
        assert_eq!(content.videos.len(), 1);
        assert_eq!(content.videos[0].url, url);
        assert_eq!(content.videos[0].posters, [picture]);
        assert!(!content.videos[0].sound && !content.videos[0].page);
        // Nothing of it is a page to preview, and it is not cut.
        assert!(content.previews.is_empty() && content.whole.is_none());
        assert_eq!(content.line_chars, ["Finished piece looks amazing".chars().count()]);
    }

    #[test]
    fn what_it_says_of_itself_stands_between_the_title_and_the_video() {
        let video = event(
            21,
            "Also, upload clips like this one! #shosho",
            &[&["title", "Search on Shosho"], &["imeta", "url https://example.com/a.mp4", "m video/mp4", "dim 1280x720"]],
        );
        let content = shown(&video, FEED_NOTE_MAX_CHARS);
        assert_eq!(content.segments.first(), Some(&bold("Search on Shosho")));
        assert_eq!(content.segments.last(), Some(&Segment::Video(0)));
        assert!(content.segments.contains(&Segment::Hashtag("shosho".into())));
        assert_eq!(content.videos[0].size, Some((1280, 720)));
        // The title is a line of its own, over the first of what is said.
        assert_eq!(content.line_chars[0], "Search on Shosho".chars().count());
        assert!(matches!(&content.segments[1], Segment::Text(text) if text.starts_with('\n')), "{:?}", content.segments);
    }

    #[test]
    fn of_several_copies_the_one_played_is_a_file_no_larger_than_needed() {
        let copies = |sizes: &[(&str, &str, &str)]| {
            let tags: Vec<Vec<String>> = sizes
                .iter()
                .map(|(url, kind, size)| {
                    let mut tag = vec!["imeta".to_string(), format!("url {url}"), format!("m {kind}")];
                    if !size.is_empty() {
                        tag.push(format!("dim {size}"));
                    }
                    tag
                })
                .collect();
            let tags: Vec<Vec<&str>> = tags.iter().map(|tag| tag.iter().map(String::as_str).collect()).collect();
            let tags: Vec<&[&str]> = tags.iter().map(Vec::as_slice).collect();
            let content = shown(&event(21, "", &[&[&["title", "t"][..]], &tags[..]].concat()), FEED_NOTE_MAX_CHARS);
            content.videos.first().map(|video| video.url.clone())
        };
        // As NIP-71 has it: two sizes of the file, a playlist, and sound.
        let all = [
            ("https://v.example/1080.mp4", "video/mp4", "1920x1080"),
            ("https://v.example/720.mp4", "video/mp4", "1280x720"),
            ("https://v.example/360.mp4", "video/mp4", "640x360"),
            ("https://v.example/240.mp4", "video/mp4", "426x240"),
            ("https://v.example/720.m3u8", "application/x-mpegURL", "1280x720"),
            ("https://v.example/en.mp3", "audio/mp3", ""),
        ];
        // The smallest that is as wide as a row.
        assert_eq!(copies(&all).as_deref(), Some("https://v.example/360.mp4"));
        // None that wide: the largest there is.
        assert_eq!(copies(&[all[3], all[4], all[5]]).as_deref(), Some("https://v.example/240.mp4"));
        // None says how large it is: the first.
        let unsized_ = [("https://v.example/b.webm", "video/webm", ""), ("https://v.example/a.mp4", "video/mp4", "")];
        assert_eq!(copies(&unsized_).as_deref(), Some("https://v.example/b.webm"));
        // Nothing that is played here: a link, and no video.
        assert_eq!(copies(&[all[4]]), None);
    }

    #[test]
    fn one_written_the_old_way_is_read_from_its_url_tag() {
        let old = event(
            34236,
            "a short one",
            &[
                &["d", "x"],
                &["title", "Old"],
                &["url", "https://example.com/old.mov"],
                &["m", "video/quicktime"],
                &["dim", "720x1280"],
                &["thumb", "https://example.com/old.jpg"],
            ],
        );
        let content = shown(&old, FEED_NOTE_MAX_CHARS);
        assert_eq!(content.videos.len(), 1);
        assert_eq!(content.videos[0].url, "https://example.com/old.mov");
        assert_eq!(content.videos[0].size, Some((720, 1280)));
        assert_eq!(content.videos[0].posters, ["https://example.com/old.jpg"]);
        // Not when an imeta says where it is: that is the one read.
        let both = event(21, "", &[&["url", "https://example.com/old.mov"], &["imeta", "url https://example.com/new.mp4"]]);
        assert_eq!(shown(&both, FEED_NOTE_MAX_CHARS).videos[0].url, "https://example.com/new.mp4");
    }

    #[test]
    fn one_that_says_nothing_of_itself_shows_nothing_and_does_not_fail() {
        let empty = shown(&event(22, "", &[]), FEED_NOTE_MAX_CHARS);
        assert!(empty.segments.is_empty() && empty.videos.is_empty());
        // A title alone is a line.
        let titled = shown(&event(22, "", &[&["title", "Only this"]]), FEED_NOTE_MAX_CHARS);
        assert_eq!(titled.segments, [bold("Only this")]);
    }
}
