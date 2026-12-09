// SPDX-License-Identifier: MIT

//! People named in what is being written: found by name, written by
//! name, and sent by key.
//!
//! A note names somebody by their key: `nostr:npub1…` in its text
//! (NIP-27), which whoever reads it shows as their name. Nobody writes
//! that by hand, or wants it in what they are writing. So an at sign and
//! the start of a name offers the people it may be ([`offered`]), the one
//! taken stands in the text as `@name`, and what is written remembers
//! whose name that is ([`Mentioned`]). As it goes out, to be looked at,
//! published or kept as a draft, each `@name` it remembers is the key it
//! stands for ([`written_out`]); and what comes back from a draft is
//! turned the other way, as far as the names are known ([`shown`]).
//!
//! What is named by its address is named the same way where it goes
//! out. An address pasted as it is copied elsewhere (`naddr1…`,
//! `nevent1…`, `note1…`, `npub1…`, `nprofile1…`) is only letters to
//! whoever reads the note, until `nostr:` stands before it (NIP-21):
//! then it is the note, the article, the person. So one that stands in
//! the text as a word of its own, and is an address, gets that put
//! before it ([`addressed`]): what is looked at before publishing shows
//! what it names, and so does what is published. Not in code, which is
//! shown as it is written; and never a secret key, which is no address.
//!
//! Only what was taken from the list is somebody: `@name` typed by hand
//! is the text it is, since a name is nobody's alone. A name the text
//! already uses for one person is not used for another: the second is
//! written by key.
//!
//! ```mermaid
//! flowchart LR
//!     typed["@fi, typed"] --> offered["Offered: those followed first, by name"]
//!     offered -->|"taken"| name["@fiatjaf in the text, remembered as their key"]
//!     name -->|"looked at, published, kept"| key["nostr:npub1… in what goes out"]
//!     key -->|"a draft is opened"| name
//! ```

use std::collections::HashSet;

use nostr_sdk::prelude::{FromBech32, Nip19, PublicKey, ToBech32};

use crate::nostr::models::Profile;

/// How many people are offered for what is typed after an at sign.
pub const OFFERED_MAX: usize = 8;

/// What a mention is written as where it goes out, before the key.
const SCHEME: &str = "nostr:";

/// How long an `npub` is: its five letters, and what a key comes to.
const NPUB_CHARS: usize = 63;

/// A name in what is being written that stands for somebody.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mentioned {
    /// As it stands in the text: an at sign and their name.
    pub written: String,
    /// Whose name it is.
    pub person: PublicKey,
}

/// The name that is being typed where `before` ends, which is what is on
/// a line before the cursor: what follows the last at sign, if there is
/// something and no blank space in it, and the at sign starts a word. One
/// after a letter or a figure is in an address (`me@example.com`).
pub fn typed_name(before: &str) -> Option<&str> {
    let at = before.rfind('@')?;
    let (lead, name) = (before.get(..at)?, before.get(at + 1..)?);
    let fits = !name.is_empty() && !name.chars().any(char::is_whitespace);
    let opens = lead.chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '@'));
    (fits && opens).then_some(name)
}

/// How well `typed`, in small letters, fits someone called `name` who
/// gives `nip05` as theirs: the less the better, and `None` if not at
/// all. Their name starts with it; a later word of it does; the name they
/// give at a domain does; or it is somewhere in their name.
fn fit(typed: &str, name: &str, nip05: Option<&str>) -> Option<u8> {
    let name = name.to_lowercase();
    if name.starts_with(typed) {
        return Some(0);
    }
    if name.split(|c: char| !c.is_alphanumeric()).any(|word| word.starts_with(typed)) {
        return Some(1);
    }
    if nip05.is_some_and(|nip05| nip05.to_lowercase().starts_with(typed)) {
        return Some(2);
    }
    name.contains(typed).then_some(3)
}

/// The people offered for `typed`, the start of a name or some of one,
/// `max` at the most, of `people`, each with what is known of them and
/// whether the account follows them: those it follows first, then by how
/// well what is typed fits (see [`fit`]), then by name. Nobody without a
/// name, and nobody twice.
pub fn offered<'a>(typed: &str, people: impl IntoIterator<Item = (PublicKey, &'a Profile, bool)>, max: usize) -> Vec<PublicKey> {
    let typed = typed.to_lowercase();
    if typed.is_empty() {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut found: Vec<(bool, u8, String, PublicKey)> = people
        .into_iter()
        .filter(|(person, _, _)| seen.insert(*person))
        .filter_map(|(person, profile, followed)| {
            let name = profile.plain_name()?;
            let fit = fit(&typed, &name, profile.nip05.as_deref())?;
            Some((!followed, fit, name.to_lowercase(), person))
        })
        .collect();
    found.sort();
    found.into_iter().take(max).map(|(_, _, _, person)| person).collect()
}

/// `person` as a note names them: `nostr:npub1…`.
pub fn by_key(person: &PublicKey) -> String {
    let Ok(npub) = person.to_bech32();
    format!("{SCHEME}{npub}")
}

/// How somebody called `name` is written in the text: an at sign and
/// their name. `None` of a name that can't stand in a line of text as
/// itself: none, one of several lines, or one with an at sign of its own.
pub fn as_written(name: &str) -> Option<String> {
    let name = name.trim();
    let usable = !name.is_empty() && !name.contains(['\n', '\r', '@']) && !name.contains(SCHEME);
    usable.then(|| format!("@{name}"))
}

/// Whether what follows a name in the text, `after`, ends the name: the
/// end of the text, or anything but a letter or a figure. `@ann` is not
/// in `@anna`.
fn ends_there(after: &str) -> bool {
    after.chars().next().is_none_or(|c| !c.is_alphanumeric())
}

/// `text` as it goes out: each name of `mentions` that stands in it, the
/// key it stands for (see [`by_key`]). The longest name that fits where
/// an at sign is, is the one meant. The rest is as it was.
pub fn written_out(text: &str, mentions: &[Mentioned]) -> String {
    if mentions.is_empty() || !text.contains('@') {
        return text.to_string();
    }
    let mut longest_first: Vec<&Mentioned> = mentions.iter().collect();
    longest_first.sort_by_key(|mention| std::cmp::Reverse(mention.written.len()));
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('@') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // Where a word starts, as where it was typed: not in an address.
        let opens = out.chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let named =
            longest_first.iter().find(|mention| opens && rest.strip_prefix(mention.written.as_str()).is_some_and(ends_there));
        match named {
            Some(mention) => {
                out.push_str(&by_key(&mention.person));
                rest = &rest[mention.written.len()..];
            }
            None => {
                out.push('@');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `text`, which names people by key, as it is written: each
/// `nostr:npub1…` in it whose name `name_of` knows, that name after an at
/// sign, with whose name it is. A key nothing is known of stays as it
/// is, and so does one whose name already stands for somebody else, or
/// already stands in the text as words of its own.
pub fn shown(text: &str, name_of: impl Fn(&PublicKey) -> Option<String>) -> (String, Vec<Mentioned>) {
    let mut mentions: Vec<Mentioned> = Vec::new();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(SCHEME) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let key = rest.get(SCHEME.len()..SCHEME.len() + NPUB_CHARS).and_then(|npub| PublicKey::from_bech32(npub).ok());
        let written = key.and_then(|person| Some((person, as_written(&name_of(&person)?)?))).filter(|(person, written)| {
            let taken = mentions.iter().any(|known| known.written == *written && known.person != *person);
            !taken && ends_there(&rest[SCHEME.len() + NPUB_CHARS..]) && !text.contains(written.as_str())
        });
        match written {
            Some((person, written)) => {
                out.push_str(&written);
                if !mentions.iter().any(|known| known.person == person) {
                    mentions.push(Mentioned { written, person });
                }
                rest = &rest[SCHEME.len() + NPUB_CHARS..];
            }
            None => {
                out.push_str(SCHEME);
                rest = &rest[SCHEME.len()..];
            }
        }
    }
    out.push_str(rest);
    (out, mentions)
}

/// What an address that names something starts with, as it is written
/// (NIP-19): a person, a note, or what is known by who wrote it and what
/// they called it.
const ADDRESS_STARTS: [&str; 5] = ["npub1", "nprofile1", "note1", "nevent1", "naddr1"];

/// The address that starts `rest`, if one does: as far as the letters
/// and figures go, if that is the address of something and not a secret.
fn address_at(rest: &str) -> Option<&str> {
    if !ADDRESS_STARTS.iter().any(|start| rest.starts_with(start)) {
        return None;
    }
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
    let address = rest.get(..end)?;
    matches!(Nip19::from_bech32(address), Ok(named) if !matches!(named, Nip19::Secret(_))).then_some(address)
}

/// `line`, which is outside any block of code, with `nostr:` before each
/// address in it that stands as a word of its own and has none: not one
/// after a letter, a figure, a colon, a slash or an at sign, which is in
/// a web address or has it already; and not one between backticks.
fn addressed_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for (place, part) in line.split('`').enumerate() {
        if place > 0 {
            out.push('`');
        }
        // Every other part is code, when the backticks come in pairs.
        if place % 2 == 1 {
            out.push_str(part);
            continue;
        }
        let mut rest = part;
        while let Some(at) = rest.find('n') {
            let (before, from) = rest.split_at(at);
            out.push_str(before);
            let opens = out.chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || matches!(c, ':' | '/' | '@' | '`')));
            match address_at(from).filter(|_| opens) {
                Some(address) => {
                    out.push_str(SCHEME);
                    out.push_str(address);
                    rest = &from[address.len()..];
                }
                None => {
                    out.push('n');
                    rest = &from[1..];
                }
            }
        }
        out.push_str(rest);
    }
    out
}

/// `text` as it goes out: each address in it that stands as a word of
/// its own, and is the address of a person, a note or anything else that
/// has one, with `nostr:` before it, which is what makes it that to
/// whoever reads the note (NIP-21). What is in code is left as it is
/// written, and so is everything else.
pub fn addressed(text: &str) -> String {
    if !ADDRESS_STARTS.iter().any(|start| text.contains(start)) {
        return text.to_string();
    }
    let mut fenced = false;
    let lines = text.split('\n').map(|line| {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            return line.to_string();
        }
        if fenced { line.to_string() } else { addressed_line(line) }
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::{Mentioned, OFFERED_MAX, addressed, as_written, by_key, offered, shown, typed_name, written_out};
    use crate::nostr::models::Profile;
    use nostr_sdk::prelude::{Keys, PublicKey};

    fn someone() -> PublicKey {
        Keys::generate().public_key()
    }

    fn called(name: &str) -> Profile {
        Profile { name: Some(name.to_string()), ..Profile::default() }
    }

    #[test]
    fn an_at_sign_and_a_letter_start_a_name_where_a_word_starts() {
        assert_eq!(typed_name("@fiat"), Some("fiat"));
        assert_eq!(typed_name("gm @f"), Some("f"));
        assert_eq!(typed_name("(@Édith"), Some("Édith"));
        assert_eq!(typed_name("one\t@two"), Some("two"));
        // Nothing typed yet, a name left behind, an address, and none.
        for none in ["@", "gm @", "@fiat jaf", "me@example.com", "x@@y", "no sign"] {
            assert_eq!(typed_name(none), None, "{none:?}");
        }
        // The last at sign is the one that counts.
        assert_eq!(typed_name("@one and @tw"), Some("tw"));
    }

    #[test]
    fn those_followed_come_first_then_the_better_fit_then_the_name() {
        let people = [
            (someone(), called("fiatjaf"), true),
            (someone(), called("Fiat Lux"), false),
            (someone(), called("the fiat standard"), true),
            (someone(), called("gigi"), true),
            (someone(), Profile { nip05: Some("fiat@example.com".into()), ..called("someone else") }, true),
            (someone(), called("unfiatable"), true),
            (someone(), Profile::default(), true),
        ];
        let named = |typed: &str| -> Vec<String> {
            offered(typed, people.iter().map(|(person, profile, followed)| (*person, profile, *followed)), OFFERED_MAX)
                .into_iter()
                .map(|found| people.iter().find(|(person, _, _)| *person == found).unwrap().1.name.clone().unwrap())
                .collect()
        };
        // Followed: starts with it, a word of it does, the name at a
        // domain does, it is in the name. Then those not followed.
        assert_eq!(named("FIAT"), ["fiatjaf", "the fiat standard", "someone else", "unfiatable", "Fiat Lux"]);
        assert_eq!(named("gi"), ["gigi"]);
        assert!(named("zzz").is_empty() && named("").is_empty());
        // So many at the most, and nobody twice.
        let many: Vec<(PublicKey, Profile)> = (0..20).map(|n| (someone(), called(&format!("ann {n:02}")))).collect();
        let twice = many.iter().chain(&many).map(|(person, profile)| (*person, profile, true));
        let found = offered("ann", twice, OFFERED_MAX);
        assert_eq!(found.len(), OFFERED_MAX);
        assert_eq!(found[0], many[0].0, "by name, among those that fit as well");
    }

    #[test]
    fn a_name_taken_goes_out_as_the_key_it_stands_for() {
        let (ann, anna, bob) = (someone(), someone(), someone());
        let mentions = [
            Mentioned { written: "@ann".into(), person: ann },
            Mentioned { written: "@anna".into(), person: anna },
            Mentioned { written: "@Bob the Builder".into(), person: bob },
        ];
        let out = written_out("gm @ann, @anna and @Bob the Builder! (@ann)", &mentions);
        assert_eq!(out, format!("gm {}, {} and {}! ({})", by_key(&ann), by_key(&anna), by_key(&bob), by_key(&ann)));
        // What only starts as a name is not it; nor is an address, or
        // an at sign of nobody's.
        for other in ["@annabel", "@Bob the Builders", "me@ann.example", "@ nobody", "@carol", "plain"] {
            assert_eq!(written_out(other, &mentions[..1]), other, "{other:?}");
        }
        assert_eq!(written_out("@ann", &[]), "@ann", "typed by hand, it is the text it is");
        assert!(by_key(&ann).starts_with("nostr:npub1") && by_key(&ann).len() == 6 + 63);
    }

    #[test]
    fn what_comes_back_names_people_again_as_far_as_they_are_known() {
        let (ann, bob, nobody, other_ann) = (someone(), someone(), someone(), someone());
        let name_of = |person: &PublicKey| match person {
            person if *person == ann || *person == other_ann => Some("ann".to_string()),
            person if *person == bob => Some("Bob the Builder".to_string()),
            _ => None,
        };
        let out = format!("gm {} and {}, {}; {} too", by_key(&ann), by_key(&bob), by_key(&nobody), by_key(&ann));
        let (text, mentions) = shown(&out, name_of);
        assert_eq!(text, format!("gm @ann and @Bob the Builder, {}; @ann too", by_key(&nobody)));
        assert_eq!(
            mentions,
            [Mentioned { written: "@ann".into(), person: ann }, Mentioned { written: "@Bob the Builder".into(), person: bob }]
        );
        // And goes out again as it came.
        assert_eq!(written_out(&text, &mentions), out);

        // A name that already stands for somebody is not used for
        // another, who stays a key; nor one that is in the text already.
        let both = format!("{} {}", by_key(&ann), by_key(&other_ann));
        let (text, mentions) = shown(&both, name_of);
        assert_eq!(text, format!("@ann {}", by_key(&other_ann)));
        assert_eq!(written_out(&text, &mentions), both);
        let said = format!("@ann said {}", by_key(&ann));
        assert_eq!(shown(&said, name_of), (said.clone(), vec![]));
        // What is no key is left as it is.
        for other in ["nostr:npub1short", "nostr:note1abc", "see nostr: here", ""] {
            assert_eq!(shown(other, name_of), (other.to_string(), vec![]), "{other:?}");
        }
    }

    #[test]
    fn only_a_name_that_can_stand_in_a_line_is_written() {
        assert_eq!(as_written(" fiatjaf ").as_deref(), Some("@fiatjaf"));
        assert_eq!(as_written("Bob the Builder ⚡").as_deref(), Some("@Bob the Builder ⚡"));
        for not in ["", "  ", "two\nlines", "me@home", "nostr:npub1x"] {
            assert_eq!(as_written(not), None, "{not:?}");
        }
    }

    #[test]
    fn an_address_that_stands_alone_is_named_as_one_where_it_goes_out() {
        use nostr_sdk::prelude::{Coordinate, EventId, Kind, Nip19Coordinate, Nip19Event, Nip19Profile, ToBech32};

        let keys = Keys::generate();
        let person = keys.public_key();
        let npub = person.to_bech32().unwrap();
        let nprofile = Nip19Profile::new(person, []).to_bech32().unwrap();
        let id = EventId::from_byte_array([7; 32]);
        let note = id.to_bech32().unwrap();
        let nevent = Nip19Event::new(id).to_bech32().unwrap();
        let naddr =
            Nip19Coordinate::new(Coordinate::new(Kind::Custom(35128), person).identifier("observer"), []).to_bech32().unwrap();

        // Each kind of address, where a word may stand: alone, at the
        // start of a line, after a bracket, before a full stop.
        for address in [&npub, &nprofile, &note, &nevent, &naddr] {
            assert_eq!(addressed(address), format!("nostr:{address}"));
            assert_eq!(addressed(&format!("look\n{address}")), format!("look\nnostr:{address}"));
            assert_eq!(addressed(&format!("see ({address}).")), format!("see (nostr:{address})."));
        }
        assert_eq!(addressed(&format!("{note} and {note}")), format!("nostr:{note} and nostr:{note}"));

        // What has it already, what is in a web address, and what is
        // after an at sign or in a word, is as it was.
        for kept in [
            format!("nostr:{naddr}"),
            format!("https://njump.me/{naddr}"),
            format!("@{npub}"),
            format!("x{note}"),
            format!("nostr:{npub} and https://example.com/{nevent}"),
        ] {
            assert_eq!(addressed(&kept), kept);
        }
        // Code is shown as it is written, in a line and in a block.
        let in_code = format!("the address `{naddr}` and\n```\n{naddr}\n```\nthen {note}");
        assert_eq!(addressed(&in_code), format!("the address `{naddr}` and\n```\n{naddr}\n```\nthen nostr:{note}"));
        // What only starts as one is no address: cut short, or a word.
        let cut = &naddr[..naddr.len() - 4];
        for other in ["note1", "nevent1qqq", "npub1short", cut, "a note1 of mine", "nothing here", ""] {
            assert_eq!(addressed(other), other, "{other:?}");
        }
        // A secret key is no address, and nothing is made of it.
        let nsec = keys.secret_key().to_bech32().unwrap();
        assert_eq!(addressed(&nsec), nsec);
    }
}
