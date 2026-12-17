// SPDX-License-Identifier: MIT

//! An address written without its scheme: `example.com`, where
//! `https://example.com` is meant. A note that names a site by its name
//! means the site, and the name is a link to it.
//!
//! What is one and what is two words with a full stop between them is
//! told by how the name ends: in a top-level domain there is, as the
//! [Public Suffix List](https://publicsuffix.org/) the system has says
//! (`publicsuffix/public_suffix_list.dat` in a data folder of the
//! system's, which is `/usr/share` on most). Without the list nothing
//! written so is a link. With it, a name is one where it stands as a
//! word of its own and:
//!
//! - it ends in a top-level domain of three letters or more, written
//!   small: `primal.net`, `nostr.band`, `GitHub.com`, and not `ASP.NET`
//!   nor the `It.Now` of a full stop without its space. Not `.zip` and
//!   `.mov`, which are what a file is called far more often;
//! - or it ends in one of two letters, a country's, that is in use as
//!   any other is ([`AS_ANY_OTHER`]): `damus.io`, `njump.me`;
//! - or it ends in any other of those and says more than two words do:
//!   it goes on to a path (`youtu.be/abc`), starts with `www.`, or has
//!   three names or more in it (`bbc.co.uk`). `main.rs`, `README.md`
//!   and `this.is` are names of other things.
//!
//! What a name can be is letters of the plain alphabet, figures and
//! hyphens: one written in other letters is not looked for. A name that
//! is part of something else is not one: after an `@` it is where
//! somebody's mail goes, or who they say they are (NIP-05).
//!
//! That tells what may be a site's name, and not that there is such a
//! site. Its page is asked what it says of itself, as that of any link
//! is (see [`crate::previews`]), and where the system then says that no
//! host goes by the name, the name is text again, as it was written.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::LazyLock;

/// Where the list is, under a data folder of the system's.
const LIST: &str = "publicsuffix/public_suffix_list.dat";

/// The lines of the list between these are what the registries say
/// (the rest is what those who run sites under them say).
const REGISTRIES_START: &str = "===BEGIN ICANN DOMAINS===";
const REGISTRIES_END: &str = "===END ICANN DOMAINS===";

/// The top-level domains of a country that are in use as any other is,
/// for what their two letters spell.
pub const AS_ANY_OTHER: [&str; 12] = ["ai", "co", "fm", "gg", "im", "io", "ly", "me", "to", "tv", "vc", "ws"];

/// Top-level domains that end the name of a file far more often than
/// that of a site.
const OF_FILES: [&str; 2] = ["mov", "zip"];

/// The longest a name is, and each name in it (RFC 1035).
const NAME_MAX: usize = 253;
const LABEL_MAX: usize = 63;

/// The top-level domains `list` has, which is a Public Suffix List as
/// it is written: what every rule of the registries' ends in, of those
/// in the plain alphabet.
pub fn top_level(list: &str) -> HashSet<String> {
    list.lines()
        .skip_while(|line| !line.contains(REGISTRIES_START))
        .take_while(|line| !line.contains(REGISTRIES_END))
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        // A rule may be an exception (`!www.ck`), or for every name
        // under one (`*.ck`), and ends where a space does.
        .filter_map(|rule| rule.split_whitespace().next()?.rsplit('.').next())
        .filter(|last| last.len() >= 2 && last.bytes().all(|letter| letter.is_ascii_lowercase()))
        .map(str::to_string)
        .collect()
}

/// The top-level domains the system's list has: none, without one.
static TOP_LEVEL: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let shared = std::env::var("XDG_DATA_DIRS").ok().filter(|dirs| !dirs.is_empty());
    let shared = shared.unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    let read = shared
        .split(':')
        .filter(|dir| !dir.is_empty())
        .find_map(|dir| std::fs::read_to_string(PathBuf::from(dir).join(LIST)).ok());
    let known = read.as_deref().map(top_level).unwrap_or_default();
    if known.is_empty() {
        tracing::warn!("no Public Suffix List was found ({LIST}): an address written without https:// is no link");
    }
    known
});

/// Whether the system's list is there to tell a top-level domain by.
pub fn list_is_there() -> bool {
    !TOP_LEVEL.is_empty()
}

/// The first address in `text` that is written without its scheme, as
/// the system's list tells one: what is before it, the address, and
/// what is after it.
pub fn first(text: &str) -> Option<(&str, &str, &str)> {
    first_known(text, &|last| TOP_LEVEL.contains(last))
}

/// As [`first`], with `is_top_level` saying what a top-level domain is.
pub fn first_known<'a>(text: &'a str, is_top_level: &dyn Fn(&str) -> bool) -> Option<(&'a str, &'a str, &'a str)> {
    // No name without a full stop in it.
    let mut from = 0;
    while let Some(stop) = text.get(from..).and_then(|rest| rest.find('.')) {
        let stop = from + stop;
        // The name the full stop is in starts where the letters before
        // it do, and goes on for as long as names and full stops do.
        let start = text[..stop]
            .rfind(|c: char| !is_of_a_name(c))
            .map_or(0, |before| before + text[before..].chars().next().map_or(1, char::len_utf8));
        let end = name_end(text, start);
        match address(text, start, end, is_top_level) {
            Some(end) => return Some((&text[..start], &text[start..end], &text[end..])),
            // Past this name, whatever it was.
            None => from = end.max(stop + 1),
        }
    }
    None
}

/// Whether a name may have `c` in it.
fn is_of_a_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-'
}

/// Where the name that starts at `start` in `text` ends: after the last
/// of its letters, figures and hyphens, with the full stops between
/// them. One at its end is the end of a sentence.
fn name_end(text: &str, start: usize) -> usize {
    let mut end = start;
    let mut rest = text[start..].char_indices().peekable();
    while let Some((at, c)) = rest.next() {
        let goes_on = is_of_a_name(c) || (c == '.' && rest.peek().is_some_and(|(_, next)| is_of_a_name(*next)));
        if !goes_on {
            break;
        }
        end = start + at + c.len_utf8();
    }
    end
}

/// Where the address ends whose name is `text[start..end]`, if that is
/// the name of a site standing as a word of its own (see the [module
/// docs](self)): after the name, or after the path it goes on to.
fn address(text: &str, start: usize, end: usize, is_top_level: &dyn Fn(&str) -> bool) -> Option<usize> {
    let name = &text[start..end];
    let labels: Vec<&str> = name.split('.').collect();
    let last = *labels.last()?;
    let well_formed = labels.len() >= 2
        && name.len() <= NAME_MAX
        && labels
            .iter()
            .all(|label| !label.is_empty() && label.len() <= LABEL_MAX && !label.starts_with('-') && !label.ends_with('-'));
    // Written small, as the end of a site's name is; and one there is.
    if !well_formed || !last.bytes().all(|letter| letter.is_ascii_lowercase()) || !is_top_level(last) || OF_FILES.contains(&last)
    {
        return None;
    }
    // A word of its own: not the rest of an address of another kind, of
    // a path, or of anything else that runs into it.
    let before = text[..start].chars().next_back();
    if before.is_some_and(|c| c.is_alphanumeric() || "@.-_/:#=&?%+~\\$".contains(c)) {
        return None;
    }
    let after = &text[end..];
    let path = path_len(after);
    let next = after[path..].chars().next();
    if path == 0 && next.is_some_and(|c| c.is_alphanumeric() || "@-_/\\=".contains(c)) {
        return None;
    }
    // A country's, unless it is in use as any other is, has to say
    // more than two words with a full stop between them do.
    let says_more = path > 0 || labels.len() >= 3 || labels.first() == Some(&"www");
    (last.len() > 2 || AS_ANY_OTHER.contains(&last) || says_more).then_some(end + path)
}

/// How much of `after`, which follows the name of a site, is the rest
/// of its address: a port, and a path, what is asked of it or a place
/// in it, as far as that goes before what ends a sentence or closes a
/// bracket that was opened before it. Nothing, if none follows.
fn path_len(after: &str) -> usize {
    // A port, if what follows it is a path or nothing of the address.
    let port = after.strip_prefix(':').map_or(0, |rest| {
        let figures = rest.bytes().take_while(u8::is_ascii_digit).count();
        let then = rest[figures..].chars().next();
        if (1..=5).contains(&figures) && then.is_none_or(|c| c == '/' || !c.is_alphanumeric()) { 1 + figures } else { 0 }
    });
    let rest = &after[port..];
    if !rest.starts_with(['/', '?', '#']) {
        return port;
    }
    let run = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let mut path = &rest[..run];
    while let Some(last) = path.chars().next_back() {
        let closes = match last {
            ')' => Some('('),
            ']' => Some('['),
            '}' => Some('{'),
            _ => None,
        };
        let ends_a_sentence = ".,;:!?'\"\u{2026}\u{201d}\u{2019}>".contains(last);
        // A bracket that closes one the path opened is the path's.
        let closes_another = closes.is_some_and(|opens| path.matches(opens).count() < path.matches(last).count());
        if !(ends_a_sentence || closes_another) {
            break;
        }
        path = &path[..path.len() - last.len_utf8()];
    }
    port + path.len()
}

#[cfg(test)]
mod tests {
    use super::{first_known, top_level};

    /// A few of the top-level domains there are.
    fn known(last: &str) -> bool {
        ["com", "net", "org", "band", "social", "now", "zip", "mov", "io", "me", "uk", "be", "is", "rs", "md", "it"]
            .contains(&last)
    }

    /// The addresses in `text`, in the order they stand.
    fn addresses(text: &str) -> Vec<&str> {
        let mut found = Vec::new();
        let mut rest = text;
        while let Some((_, address, after)) = first_known(rest, &known) {
            found.push(address);
            rest = after;
        }
        found
    }

    #[test]
    fn the_name_of_a_site_is_an_address_where_it_stands_as_a_word() {
        assert_eq!(first_known("subscribe to my onlytrains.com", &known), Some(("subscribe to my ", "onlytrains.com", "")));
        assert_eq!(first_known("onlytrains.com.", &known), Some(("", "onlytrains.com", ".")));
        assert_eq!(addresses("see primal.net, nostr.band and (snort.social)!"), ["primal.net", "nostr.band", "snort.social"]);
        assert_eq!(addresses("GitHub.com or relay.Example-site.org:"), ["GitHub.com", "relay.Example-site.org"]);
        assert_eq!(addresses("it's example.com's fault"), ["example.com"]);
        // With what it goes on to: a port, a path, a question, a place.
        assert_eq!(addresses("at example.com/a/b?c=d#e."), ["example.com/a/b?c=d#e"]);
        assert_eq!(
            addresses("(example.com/a_(b)) and example.com:8080/x, example.com/"),
            ["example.com/a_(b)", "example.com:8080/x", "example.com/"]
        );
        assert_eq!(addresses("example.com?q=1 example.com#top"), ["example.com?q=1", "example.com#top"]);
        // Letters of more than one byte around it.
        assert_eq!(
            first_known("ol\u{e1} \u{2014}example.com\u{2026}", &known),
            Some(("ol\u{e1} \u{2014}", "example.com", "\u{2026}"))
        );
    }

    #[test]
    fn words_with_a_full_stop_between_them_are_no_address() {
        for text in [
            "no stop at all",
            "It.Now, done.NOW and ASP.NET",
            "version 1.2.3, at 10.30 or 3.14",
            "e.g. this, i.e. that, a.m. and p.s.",
            "main.rs, README.md, this.is and love.it",
            "archive.zip and clip.mov",
            "end of one.Start of another",
            "trailing. dots.. and ...",
            "-example.com example-.com a..com .com",
            "un\u{e9}xample.com \u{43f}\u{440}\u{438}\u{43c}\u{435}\u{440}.com",
        ] {
            assert_eq!(addresses(text), Vec::<&str>::new(), "{text}");
        }
        // A name there is no such end to.
        assert_eq!(addresses("node.js and file.txt"), Vec::<&str>::new());
    }

    #[test]
    fn a_name_that_is_part_of_something_else_is_no_address() {
        for text in [
            "bob@example.com",
            "_@example.com",
            "@example.com",
            "example.com@relay",
            "https://example.com",
            "wss://relay.example.com",
            "#example.com",
            "path/to/example.com",
            "x=example.com",
            "example.com_tail",
            "example.com-tail",
            "id_ed25519.com",
        ] {
            assert_eq!(addresses(text), Vec::<&str>::new(), "{text}");
        }
    }

    #[test]
    fn a_countrys_name_is_an_address_where_it_says_more_than_two_words_do() {
        // In use as any other is.
        assert_eq!(addresses("damus.io and njump.me"), ["damus.io", "njump.me"]);
        // With a path, with `www.` before it, or with three names in it.
        assert_eq!(addresses("youtu.be/abc, www.spiegel.it and bbc.co.uk"), ["youtu.be/abc", "www.spiegel.it", "bbc.co.uk"]);
        // And not otherwise.
        assert_eq!(addresses("youtu.be spiegel.it"), Vec::<&str>::new());
    }

    #[test]
    fn the_top_level_domains_are_what_the_registries_rules_end_in() {
        let list = "// header\ncom\n\n// ===BEGIN ICANN DOMAINS===\n// ac : http://nic.ac/\nac\ncom.ac\n*.ck\n!www.ck\nband\n\u{516c}\u{53f8}\nxn--55qx5d\nco.uk  // said of it\n// ===END ICANN DOMAINS===\n// ===BEGIN PRIVATE DOMAINS===\nblogspot.com\nexample\n";
        let mut known: Vec<String> = top_level(list).into_iter().collect();
        known.sort();
        assert_eq!(known, ["ac", "band", "ck", "uk"]);
        assert!(top_level("").is_empty());
    }

    #[test]
    fn the_systems_list_has_the_top_level_domains_there_are() {
        // The list is a package the applet is installed with, and what
        // tells an address apart here: without it, this says so.
        assert!(super::list_is_there(), "install the Public Suffix List: publicsuffix-list on Fedora, publicsuffix on Debian");
        assert_eq!(super::first("subscribe to my onlytrains.com"), Some(("subscribe to my ", "onlytrains.com", "")));
        assert_eq!(super::first("main.rs and file.txt"), None);
    }
}
