// SPDX-License-Identifier: MIT

//! Magazines, their issues and ebooks: what the event of one says
//! beside what an article does.
//!
//! Something published to be read as a file, a PDF or an EPUB, says so
//! on Nostr in an event known by an address, as an article is. There
//! are three kinds of them, in a NIP that is still a draft
//! ([NIP-PS](https://github.com/nostr-protocol/nips/pull/2581)), which
//! Ditto reads:
//!
//! | Kind | What it is | What it says beside its title, its picture and what sums it up |
//! |---|---|---|
//! | 34609 | A magazine: what its issues are issues of | Its website (`url`) |
//! | 39731 | An issue of a magazine | Where its file is (`url`), what the file is (`m`) and how large (`size`), which issue it is (`issue`), and which magazine it is of (`a`) |
//! | 33953 | An ebook | Where its file is, what it is and how large, and who wrote it (`author`, as often as there are authors) |
//!
//! Each is an article in everything else, and is one here (see
//! [`crate::nostr::article`]): it shows where an article shows, as a
//! card, and is opened as one is, with what it says under its title,
//! which is what its content is for: a word from its editor, what is in
//! it. What it is besides is a [`Publication`]. Its file is not read
//! here: it is opened in the browser, at its reader's asking.
//!
//! An issue says which magazine it is of by that magazine's address.
//! Anyone may write an issue and say so of any magazine, so only a
//! magazine of the same author's is taken for it: the one name there is
//! then no doubt about. That is the rule Ditto has, from the other end:
//! of the issues that name a magazine, it lists its author's.

use nostr_sdk::prelude::{Event, Kind};
use reqwest::Url;

use crate::helpers::truncate_chars;

/// The kinds of event a magazine, an issue of one and an ebook are.
pub(crate) const MAGAZINE_KIND: Kind = Kind::Custom(34609);
pub(crate) const ISSUE_KIND: Kind = Kind::Custom(39731);
pub(crate) const EBOOK_KIND: Kind = Kind::Custom(33953);

/// All three.
pub(crate) const PUBLICATION_KINDS: [Kind; 3] = [MAGAZINE_KIND, ISSUE_KIND, EBOOK_KIND];

/// How much is kept of which issue one says it is, of each of an
/// ebook's authors, and how many of those: all are the publisher's to
/// write, at any length.
const ISSUE_MAX_CHARS: usize = 40;
const AUTHOR_MAX_CHARS: usize = 60;
const MAX_AUTHORS: usize = 4;

/// Which of the three something published is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Published {
    Magazine,
    Issue,
    Ebook,
}

/// What the file of something published is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Pdf,
    Epub,
}

impl Format {
    /// What it is called, which is the same in every language.
    pub fn name(self) -> &'static str {
        match self {
            Self::Pdf => "PDF",
            Self::Epub => "EPUB",
        }
    }

    /// What a file `said` to be of that media type is, or else one at
    /// `address`, by what that ends in.
    fn of(said: Option<&str>, address: &Url) -> Option<Self> {
        let path = address.path().to_ascii_lowercase();
        match said.map(|said| said.trim().to_ascii_lowercase()).as_deref() {
            Some("application/pdf") => Some(Self::Pdf),
            Some("application/epub+zip") => Some(Self::Epub),
            _ if path.ends_with(".pdf") => Some(Self::Pdf),
            _ if path.ends_with(".epub") => Some(Self::Epub),
            _ => None,
        }
    }
}

/// What a magazine, an issue of one or an ebook says beside what an
/// article does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publication {
    /// Which of the three it is.
    pub what: Published,
    /// Where its file is, if it has one and names it where it can be
    /// fetched from; of a magazine, its website.
    pub file: Option<String>,
    /// What that file is, if it says, or its address does; and how
    /// large, in bytes, if it says.
    pub format: Option<Format>,
    pub size: Option<u64>,
    /// Which issue it is, of an issue that says.
    pub issue: Option<String>,
    /// What its author called the magazine it is an issue of, if it
    /// names one of theirs (see the [module](self)).
    pub magazine: Option<String>,
    /// Who wrote it, as an ebook says: names, and not keys.
    pub authors: Vec<String>,
    /// When it first came out, in seconds since the Unix epoch, if it
    /// says: an ebook may be older than its event by years.
    pub published_at: Option<u64>,
}

impl Publication {
    /// The kind of event one that is `what` is.
    pub(crate) fn kind(&self) -> Kind {
        match self.what {
            Published::Magazine => MAGAZINE_KIND,
            Published::Issue => ISSUE_KIND,
            Published::Ebook => EBOOK_KIND,
        }
    }

    /// What `event` says as something published, if it is the event of
    /// a magazine, an issue or an ebook.
    pub fn of(event: &Event) -> Option<Self> {
        let what = match event.kind {
            kind if kind == MAGAZINE_KIND => Published::Magazine,
            kind if kind == ISSUE_KIND => Published::Issue,
            kind if kind == EBOOK_KIND => Published::Ebook,
            _ => return None,
        };
        let values = |name: &'static str| {
            let named =
                event.tags.iter().map(|tag| tag.as_slice()).filter(move |tag| tag.first().is_some_and(|first| first == name));
            named.filter_map(|tag| tag.get(1))
        };
        let said = |value: &String, most: usize| {
            let said: String = value.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
            Some(truncate_chars(said.trim(), most).into_owned()).filter(|said| !said.is_empty())
        };
        // Nothing but `https` is opened, as nothing else is fetched.
        let address = values("url").find_map(|address| Url::parse(address.trim()).ok().filter(|url| url.scheme() == "https"));
        let has_file = what != Published::Magazine && address.is_some();
        let format = address.as_ref().filter(|_| has_file).and_then(|address| {
            let said = Format::of(values("m").next().map(String::as_str), address);
            // An issue that does not say is a PDF, as the NIP has it.
            said.or((what == Published::Issue).then_some(Format::Pdf))
        });
        let mut authors: Vec<String> = Vec::new();
        for author in values("author").filter_map(|author| said(author, AUTHOR_MAX_CHARS)) {
            if what == Published::Ebook && authors.len() < MAX_AUTHORS && !authors.contains(&author) {
                authors.push(author);
            }
        }
        let own_magazine =
            |address: &nostr_sdk::prelude::Coordinate| address.kind == MAGAZINE_KIND && address.public_key == event.pubkey;
        let magazine = event.tags.coordinates().find(|address| own_magazine(address)).map(|address| address.identifier.clone());
        let number = |name: &'static str| values(name).next().and_then(|number| number.trim().parse::<u64>().ok());
        Some(Self {
            what,
            file: address.map(String::from),
            format,
            size: number("size").filter(|_| has_file),
            issue: values("issue").next().filter(|_| what == Published::Issue).and_then(|issue| said(issue, ISSUE_MAX_CHARS)),
            magazine: magazine.filter(|_| what == Published::Issue),
            authors,
            published_at: number("published_at"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{EBOOK_KIND, Format, ISSUE_KIND, MAGAZINE_KIND, MAX_AUTHORS, Publication, Published};
    use nostr_sdk::prelude::{Event, EventBuilder, FinalizeEvent, Keys, Kind, Tag};

    fn event(keys: &Keys, kind: Kind, tags: &[&[&str]]) -> Event {
        let tags = tags.iter().map(|tag| Tag::parse(tag.iter().copied()).unwrap());
        EventBuilder::new(kind, "").tags(tags).finalize(keys).unwrap()
    }

    #[test]
    fn an_issue_says_where_its_file_is_what_it_is_and_which_magazine_it_is_of() {
        // The tags of an issue as PressStr wrote one, its author aside.
        let keys = Keys::generate();
        let magazine = format!("34609:{}:stl1988-s-personal-mag", keys.public_key().to_hex());
        let file = "https://blossom.dreamith.to/deddbec36142c8275a957d05a9579bec01f938781c3d5b471898f91b08555675.pdf";
        let issue = Publication::of(&event(
            &keys,
            ISSUE_KIND,
            &[
                &["d", "issue-9"],
                &["title", "Issue 9"],
                &["issue", "9"],
                &["url", file],
                &["m", "application/pdf"],
                &["size", "41298211"],
                &["x", "deddbec36142c8275a957d05a9579bec01f938781c3d5b471898f91b08555675"],
                &["alt", "Magazine Issue: Issue 9, Issue 9"],
                &["a", &magazine],
                &["image", "https://blossom.dreamith.to/047b49ec46605aeed67962a0cc9a995e542943b8848a5bdeecbfc4f9f03b5446.jpg"],
                &["summary", "Freedom Is Not a Given"],
                &["published_at", "1798761600"],
                &["client", "pressstr.shakespeare.wtf"],
            ],
        ))
        .expect("an issue");
        assert_eq!(issue.what, Published::Issue);
        assert_eq!(issue.kind(), ISSUE_KIND);
        assert_eq!((issue.file.as_deref(), issue.format, issue.size), (Some(file), Some(Format::Pdf), Some(41_298_211)));
        assert_eq!((issue.issue.as_deref(), issue.magazine.as_deref()), (Some("9"), Some("stl1988-s-personal-mag")));
        assert_eq!(issue.published_at, Some(1_798_761_600));
        assert!(issue.authors.is_empty());

        // One that does not say what its file is has a PDF; and one
        // that names no file has none, of no size.
        let unsaid = Publication::of(&event(&keys, ISSUE_KIND, &[&["url", "https://example.com/get?issue=9"]])).unwrap();
        assert_eq!(unsaid.format, Some(Format::Pdf));
        let bare = Publication::of(&event(&keys, ISSUE_KIND, &[&["size", "12"], &["issue", " \u{7} "]])).unwrap();
        assert_eq!((bare.file, bare.format, bare.size, bare.issue, bare.magazine), (None, None, None, None, None));
    }

    #[test]
    fn an_issue_is_of_a_magazine_of_its_own_author_and_no_other() {
        let (keys, other) = (Keys::generate(), Keys::generate());
        let named = |author: &Keys, kind: u16| format!("{kind}:{}:the-weekly", author.public_key().to_hex());
        let of = |tags: &[&[&str]]| Publication::of(&event(&keys, ISSUE_KIND, tags)).unwrap().magazine;
        assert_eq!(of(&[&["a", &named(&keys, 34609)]]).as_deref(), Some("the-weekly"));
        // Somebody else's magazine is not this one's to be an issue of;
        // and what is no magazine is none. The first that is one is it.
        assert_eq!(of(&[&["a", &named(&other, 34609)]]), None);
        assert_eq!(of(&[&["a", &named(&keys, 30023)]]), None);
        assert_eq!(of(&[&["a", "34609:not a key:the-weekly"]]), None);
        assert_eq!(of(&[&["a", &named(&other, 34609)], &["a", &named(&keys, 34609)]]).as_deref(), Some("the-weekly"));
        // And nothing but an issue is an issue of anything.
        let ebook = Publication::of(&event(&keys, EBOOK_KIND, &[&["a", &named(&keys, 34609)], &["issue", "9"]])).unwrap();
        assert_eq!((ebook.magazine, ebook.issue), (None, None));
    }

    #[test]
    fn an_ebook_says_who_wrote_it_and_a_magazine_where_its_website_is() {
        let keys = Keys::generate();
        let ebook = Publication::of(&event(
            &keys,
            EBOOK_KIND,
            &[
                &["d", "the-bitcoin-standard"],
                &["url", "https://blossom.example.com/bitcoin-standard.epub"],
                &["m", "application/epub+zip"],
                &["author", "  Saifedean\tAmmous "],
                &["author", "Saifedean Ammous"],
                &["author", ""],
                &["published_at", "1525132800"],
                &["isbn", "978-1119473862"],
            ],
        ))
        .expect("an ebook");
        assert_eq!((ebook.what, ebook.kind(), ebook.format), (Published::Ebook, EBOOK_KIND, Some(Format::Epub)));
        assert_eq!(ebook.authors, ["Saifedean Ammous"], "each once, and none that is no name");
        assert_eq!(ebook.published_at, Some(1_525_132_800));
        // What it is goes by what its address ends in, where it does
        // not say, or says something else; and by nothing, failing that.
        let of = |tags: &[&[&str]]| Publication::of(&event(&keys, EBOOK_KIND, tags)).unwrap().format;
        assert_eq!(of(&[&["url", "https://example.com/a/Book.PDF?download=1"]]), Some(Format::Pdf));
        assert_eq!(of(&[&["url", "https://example.com/book.epub"], &["m", "application/octet-stream"]]), Some(Format::Epub));
        assert_eq!(of(&[&["url", "https://example.com/book"]]), None);
        // No more authors than so many.
        let many: Vec<[String; 2]> = (0..9).map(|nth| ["author".to_string(), format!("Author {nth}")]).collect();
        let many: Vec<Vec<&str>> = many.iter().map(|tag| tag.iter().map(String::as_str).collect()).collect();
        let many: Vec<&[&str]> = many.iter().map(Vec::as_slice).collect();
        assert_eq!(Publication::of(&event(&keys, EBOOK_KIND, &many)).unwrap().authors.len(), MAX_AUTHORS);

        let magazine = Publication::of(&event(
            &keys,
            MAGAZINE_KIND,
            &[&["d", "bitcoin-magazine"], &["url", "https://bitcoinmagazine.com"], &["m", "application/pdf"], &["size", "9"]],
        ))
        .expect("a magazine");
        assert_eq!((magazine.what, magazine.kind()), (Published::Magazine, MAGAZINE_KIND));
        assert_eq!(magazine.file.as_deref(), Some("https://bitcoinmagazine.com/"));
        assert_eq!((magazine.format, magazine.size), (None, None), "its website is no file");
    }

    #[test]
    fn only_what_is_fetched_is_opened_and_what_is_no_publication_is_none() {
        let keys = Keys::generate();
        for refused in ["http://example.com/issue.pdf", "file:///etc/passwd", "javascript:alert(1)", "issue.pdf", ""] {
            let issue = Publication::of(&event(&keys, ISSUE_KIND, &[&["url", refused], &["size", "10"]])).unwrap();
            assert_eq!((issue.file, issue.format, issue.size), (None, None, None), "{refused}");
        }
        // Of several, the first that is.
        let several = [&["url", "http://example.com/a.pdf"][..], &["url", "https://example.com/b.pdf"]];
        let issue = Publication::of(&event(&keys, ISSUE_KIND, &several)).unwrap();
        assert_eq!(issue.file.as_deref(), Some("https://example.com/b.pdf"));
        // What is no number is none.
        let odd = Publication::of(&event(&keys, ISSUE_KIND, &[&["url", "https://example.com/b.pdf"], &["size", "large"]]));
        assert_eq!(odd.unwrap().size, None);

        assert_eq!(Publication::of(&event(&keys, Kind::LongFormTextNote, &[&["url", "https://example.com/b.pdf"]])), None);
        assert_eq!(Publication::of(&event(&keys, Kind::TextNote, &[])), None);
    }
}
