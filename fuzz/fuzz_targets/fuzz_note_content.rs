#![no_main]

use libfuzzer_sys::fuzz_target;

use cosmic_ext_applet_avestruz::nostr::content::{self, FEED_NOTE_MAX_CHARS};

fuzz_target!(|data: &str| {
    // A note's text is whatever its author sent, and anyone can be an
    // author. Its first line here stands for an `imeta` tag, fields apart
    // by tabs: what the note says of what it links to, as untrusted as
    // the text. Neither may make the parser panic.
    let (tag, text) = data.split_once('\n').unwrap_or(("", data));
    let tag: Vec<String> = tag.split('\t').map(str::to_string).collect();
    // What the tag says a picture looks like from far off (its
    // blurhash) is drawn, if it is taken for one that can be.
    if let Some(blur) = content::imeta(&tag).and_then(|said| said.blur) {
        let _ = blur.pixels(8, 8);
    }
    // What it says of what it links to, and an emoji of its own named by
    // some of its words.
    let named: Vec<String> = ["emoji", text.split(':').nth(1).unwrap_or("a"), "https://example.com/a.png"].map(String::from).into();
    let attached = content::Tagged::of([tag.as_slice(), named.as_slice()]);
    let _ = content::parse_tagged(text, FEED_NOTE_MAX_CHARS, &attached);
    // And as an article (NIP-23), which is read as prose, all of it.
    let _ = content::parse_article(text, &attached);
    // And as a highlight (NIP-84), whose text is a passage somebody
    // marked: the same tag stands for every tag such a note may carry,
    // named in turn as each of those that are read.
    for name in ["r", "e", "a", "p", "comment"] {
        let mut named = tag.clone();
        named.insert(0, name.to_string());
        let comment = vec!["comment".to_string(), text.to_string()];
        let _ = content::parse_highlight(text, &[&named, &comment], FEED_NOTE_MAX_CHARS, &attached);
    }
});
