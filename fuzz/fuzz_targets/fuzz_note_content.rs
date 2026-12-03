#![no_main]

use libfuzzer_sys::fuzz_target;

use cosmic_applet_avestruz::nostr::content::{self, FEED_NOTE_MAX_CHARS};

fuzz_target!(|data: &str| {
    // A note's text is whatever its author sent, and anyone can be an
    // author. Its first line here stands for an `imeta` tag, fields apart
    // by tabs: what the note says of what it links to, as untrusted as
    // the text. Neither may make the parser panic.
    let (tag, text) = data.split_once('\n').unwrap_or(("", data));
    let tag: Vec<String> = tag.split('\t').map(str::to_string).collect();
    let attached: Vec<_> = content::imeta(&tag).into_iter().collect();
    let _ = content::parse_attached(text, FEED_NOTE_MAX_CHARS, &attached);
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
