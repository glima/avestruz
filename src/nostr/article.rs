// SPDX-License-Identifier: MIT

//! Long-form writing (NIP-23, kind 30023): what an article says of itself
//! in its tags, and how long it takes to read. And classified listings
//! (NIP-99, kind 30402), which are made as articles are and say more.
//!
//! An article is no note. It has a title, a line that sums it up, a
//! picture and topics, all in its tags, and what it says is Markdown
//! proper: a line break in a paragraph is a space, as it is not in a note.
//! It is known by an address (who wrote it and what they called it), under
//! which it is written again when it is changed, so that each version has
//! an id of its own and the address stays. When it was written is so
//! when it was last changed.
//!
//! Where it is listed among notes, an article shows as a card: its
//! picture, its title, and what sums it up. All of it is shown where it
//! is opened, as the note a thread is for (see [`Note::in_full`]).
//!
//! A classified listing is something offered: for sale, for hire, to
//! give away. It is an article in everything above, by NIP-99's own
//! account, and so it is one here: an [`Article`] that is
//! [`Classified`], with what it asks for what it offers, where that is,
//! whether it is gone, and as many pictures as its author gave it. It
//! shows where an article shows, as a card that says so. Avestruz shows
//! a listing and no more: nothing is bought here.
//!
//! A magazine, an issue of one and an ebook (see
//! [`crate::nostr::publication`]) are articles the same way: each an
//! [`Article`] that is a [`Publication`], with where its file is and
//! what that is.
//!
//! [`Note::in_full`]: crate::nostr::models::Note::in_full

use nostr_sdk::prelude::{Event, Kind, Nip19Coordinate, PublicKey, RelayUrl};
use reqwest::Url;

use crate::helpers::truncate_chars;
use crate::nostr::publication::{PUBLICATION_KINDS, Publication};

/// The kind of event an article is.
pub(crate) const ARTICLE_KIND: Kind = Kind::LongFormTextNote;

/// The kind of event a classified listing is (NIP-99). The kind beside
/// it, 30403, is a listing that is not out, or not any more: not read.
pub(crate) const CLASSIFIED_KIND: Kind = Kind::Custom(30402);

/// How many pictures of a listing are kept beside its first, and how
/// much of where it is and of each part of its price.
const MAX_MORE_PICTURES: usize = 12;
const LOCATION_MAX_CHARS: usize = 80;
const AMOUNT_MAX_CHARS: usize = 20;
const CURRENCY_MAX_CHARS: usize = 8;
const PERIOD_MAX_CHARS: usize = 12;

/// Whether events of `kind` are read as an article is: an article, a
/// classified listing, and what is published as a file (a magazine, an
/// issue of one, an ebook).
pub(crate) fn is_article(kind: Kind) -> bool {
    kind == ARTICLE_KIND || kind == CLASSIFIED_KIND || PUBLICATION_KINDS.contains(&kind)
}

/// What a listing asks for what it offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Price {
    /// How much, as it is written: figures, and at most one point.
    pub amount: String,
    /// In what: a currency's code, in capitals, or `sats`.
    pub currency: String,
    /// For each of what, if it is asked more than once: `month`, `hour`.
    pub per: Option<String>,
}

impl Price {
    /// What the fields of a `price` tag after its name say, if they say
    /// a price: an amount that is a number, in something, and for each
    /// of what if that is a word.
    fn of(fields: &[String]) -> Option<Self> {
        let amount = fields.first()?.trim();
        let figures = amount.bytes().filter(u8::is_ascii_digit).count();
        let is_number = figures > 0
            && amount.len() <= AMOUNT_MAX_CHARS
            && amount.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && amount.bytes().filter(|b| *b == b'.').count() <= 1;
        let currency = fields.get(1)?.trim();
        let is_code = !currency.is_empty() && currency.len() <= CURRENCY_MAX_CHARS && currency.chars().all(char::is_alphanumeric);
        if !is_number || !is_code {
            return None;
        }
        // The codes of currencies are written in capitals; the small
        // parts of a bitcoin are written as a word.
        let currency = match currency.to_lowercase().as_str() {
            "sat" | "sats" => "sats".to_string(),
            _ => currency.to_uppercase(),
        };
        let per = fields
            .get(2)
            .map(|per| per.trim().to_lowercase())
            .filter(|per| !per.is_empty() && per.len() <= PERIOD_MAX_CHARS && per.chars().all(char::is_alphabetic));
        Some(Self { amount: amount.to_string(), currency, per })
    }
}

/// What a classified listing says beside what an article does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Classified {
    /// What it asks, if it says.
    pub price: Option<Price>,
    /// Where what it offers is, if it says.
    pub location: Option<String>,
    /// Whether it says what it offered is gone.
    pub sold: bool,
    /// The pictures it gives beside its first, which is the article's:
    /// each once, of those that can be fetched.
    pub more_pictures: Vec<String>,
}

/// How much of an article's title and of what sums it up is kept: both
/// are the author's to write, at any length.
const TITLE_MAX_CHARS: usize = 200;
const SUMMARY_MAX_CHARS: usize = 600;

/// How many topics of an article are shown, and how much of each: as
/// many as Jumble shows.
const MAX_TOPICS: usize = 6;
const TOPIC_MAX_CHARS: usize = 32;

/// How many words are read in a minute, and how many characters of what
/// is written without spaces between words: what Jumble takes them to be.
const WORDS_PER_MINUTE: f32 = 220.0;
const UNSPACED_PER_MINUTE: f32 = 300.0;

/// What an article says of itself, beside what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Article {
    /// What it is called. Empty where it doesn't say: it is then called
    /// what the view calls an article without a title.
    pub title: String,
    /// What sums it up, if it says.
    pub summary: Option<String>,
    /// The picture it is shown with, if it names one that can be fetched.
    pub image: Option<String>,
    /// What it is about: its hashtags, in lowercase, each once.
    pub topics: Vec<String>,
    /// What its author called it, which with who they are is its
    /// address.
    pub identifier: String,
    /// How many minutes it takes to read, one at the least.
    pub minutes: u32,
    /// Whether the note this is of has all the article says: the note a
    /// thread is for. Elsewhere it has none of it, and shows as a card.
    pub whole: bool,
    /// What it says as a classified listing, if it is one.
    pub classified: Option<Classified>,
    /// What it says as a magazine, an issue of one or an ebook, if it
    /// is one of those.
    pub publication: Option<Publication>,
}

impl Article {
    /// The kind of event it is: an article's, unless it is a listing
    /// or something published as a file.
    pub(crate) fn kind(&self) -> Kind {
        match (&self.classified, &self.publication) {
            (Some(_), _) => CLASSIFIED_KIND,
            (None, Some(publication)) => publication.kind(),
            (None, None) => ARTICLE_KIND,
        }
    }

    /// What `event` says of itself, if it is an article, a classified
    /// listing, or something published as a file (see [`is_article`]).
    pub fn of(event: &Event) -> Option<Self> {
        if !is_article(event.kind) {
            return None;
        }
        let said = |name: &str| {
            event.tags.iter().map(|tag| tag.as_slice()).find(|tag| tag.first().is_some_and(|first| first == name)).and_then(
                |tag| {
                    let said: String = tag.get(1)?.chars().filter(|c| !c.is_control() || *c == '\n').collect();
                    Some(said.trim().to_string()).filter(|said| !said.is_empty())
                },
            )
        };
        let identifier = event.tags.identifier().unwrap_or_default().to_string();
        // An article without a title is called what its address calls it,
        // as in Jumble, unless that says nothing either.
        let title = said("title").map(|title| title.replace('\n', " ")).unwrap_or_else(|| identifier.clone());
        let mut topics: Vec<String> = Vec::new();
        for topic in event.tags.hashtags() {
            let topic = truncate_chars(&topic.trim().to_lowercase(), TOPIC_MAX_CHARS).into_owned();
            if !topic.is_empty() && !topic.chars().any(char::is_control) && !topics.contains(&topic) && topics.len() < MAX_TOPICS
            {
                topics.push(topic);
            }
        }
        // Nothing but `https` is fetched: the pictures it names that can
        // be, each once, in its order.
        let mut pictures: Vec<String> = Vec::new();
        for tag in event.tags.iter().map(|tag| tag.as_slice()).filter(|tag| tag.first().is_some_and(|first| first == "image")) {
            let picture = tag.get(1).and_then(|image| Url::parse(image.trim()).ok()).filter(|url| url.scheme() == "https");
            if let Some(picture) = picture.map(String::from).filter(|picture| !pictures.contains(picture)) {
                pictures.push(picture);
            }
        }
        let mut pictures = pictures.into_iter();
        let image = pictures.next();
        let classified = (event.kind == CLASSIFIED_KIND).then(|| {
            let fields = |name: &str| {
                event.tags.iter().map(|tag| tag.as_slice()).find(|tag| tag.first().is_some_and(|first| first == name))
            };
            Classified {
                price: fields("price").and_then(|tag| Price::of(tag.get(1..)?)),
                location: said("location")
                    .map(|place| truncate_chars(&place.replace('\n', " "), LOCATION_MAX_CHARS).into_owned()),
                sold: said("status").is_some_and(|status| status.eq_ignore_ascii_case("sold")),
                more_pictures: pictures.take(MAX_MORE_PICTURES).collect(),
            }
        });
        Some(Self {
            title: truncate_chars(title.trim(), TITLE_MAX_CHARS).into_owned(),
            summary: said("summary").map(|summary| truncate_chars(&summary, SUMMARY_MAX_CHARS).into_owned()),
            image,
            topics,
            identifier,
            minutes: reading_minutes(&event.content),
            whole: false,
            classified,
            publication: Publication::of(event),
        })
    }
}

/// An article a note names by its address (`nostr:naddr1…`), or a
/// classified listing, or something published as a file. Shown under
/// the note's text, as the card of the article when that is at hand,
/// and as a link to it when it isn't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArticleLink {
    /// Which it is: an article, a classified listing, a magazine, an
    /// issue of one or an ebook.
    pub kind: Kind,
    /// Who wrote it and what they called it: its address.
    pub author: PublicKey,
    pub identifier: String,
    /// A relay that has it, when the address says.
    pub relay: Option<RelayUrl>,
    /// The short form of its address, which stands for it where the
    /// article itself can't.
    pub label: String,
}

impl ArticleLink {
    /// The article `address` is the address of, with `label` to stand for
    /// it. `None` for the address of what is not read as an article
    /// is (see [`is_article`]).
    pub fn at(address: Nip19Coordinate, label: String) -> Option<Self> {
        is_article(address.kind).then(|| Self {
            kind: address.kind,
            author: address.public_key,
            identifier: address.identifier.clone(),
            relay: address.relays.into_iter().next(),
            label,
        })
    }

    /// Whether this is the address of the article `article`, which
    /// `author` wrote.
    pub fn names(&self, author: &PublicKey, article: &Article) -> bool {
        self.author == *author && self.identifier == article.identifier && self.kind == article.kind()
    }
}

/// Whether `c` is of a script written without spaces between words:
/// Japanese, Chinese, Korean.
fn unspaced(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}')
}

/// How many minutes `text` takes to read, near enough: its words, and
/// the characters of what is written without spaces, each at the pace
/// such are read. One minute at the least. The addresses in it are
/// counted as the word or two they come to, which is little either way.
pub fn reading_minutes(text: &str) -> u32 {
    let characters = text.chars().filter(|c| unspaced(*c)).count();
    let words = text.split(|c: char| !c.is_alphanumeric() || unspaced(c)).filter(|word| !word.is_empty()).count();
    let minutes = characters as f32 / UNSPACED_PER_MINUTE + words as f32 / WORDS_PER_MINUTE;
    (minutes.round() as u32).max(1)
}

#[cfg(test)]
mod tests {
    use super::{
        ARTICLE_KIND, Article, ArticleLink, CLASSIFIED_KIND, Classified, MAX_MORE_PICTURES, MAX_TOPICS, Price, reading_minutes,
    };
    use nostr_sdk::prelude::{Event, EventBuilder, FinalizeEvent, Keys, Kind, Tag, Timestamp};

    fn article(tags: Vec<Tag>, body: &str) -> Event {
        EventBuilder::new(ARTICLE_KIND, body)
            .tags(tags)
            .custom_created_at(Timestamp::from_secs(2_000))
            .finalize(&Keys::generate())
            .unwrap()
    }

    fn tag(name: &str, said: &str) -> Tag {
        Tag::custom(name, [said])
    }

    #[test]
    fn an_article_says_what_it_is_in_its_tags() {
        let event = article(
            vec![
                Tag::identifier("on-birds"),
                tag("title", "  On birds\nthat run "),
                tag("summary", "Why some gave up flying."),
                tag("image", "https://example.com/bird.jpg"),
                Tag::hashtag("Birds"),
                Tag::hashtag("birds"),
                Tag::hashtag("running"),
            ],
            "They run.",
        );
        let said = Article::of(&event).unwrap();
        assert_eq!(said.title, "On birds that run");
        assert_eq!(said.summary.as_deref(), Some("Why some gave up flying."));
        assert_eq!(said.image.as_deref(), Some("https://example.com/bird.jpg"));
        assert_eq!(said.topics, ["birds", "running"]);
        assert_eq!(said.identifier, "on-birds");
        assert_eq!(said.minutes, 1);
        assert!(!said.whole);
    }

    #[test]
    fn what_an_article_leaves_out_is_left_out() {
        let said = Article::of(&article(vec![Tag::identifier("untitled-7")], "")).unwrap();
        assert_eq!(said.title, "untitled-7", "called what its address calls it");
        assert_eq!((said.summary, said.image), (None, None));
        assert!(said.topics.is_empty());

        let nameless = Article::of(&article(vec![], "")).unwrap();
        assert_eq!(nameless.title, "");
        assert_eq!(nameless.identifier, "");
    }

    #[test]
    fn what_is_no_article_is_none() {
        let note = EventBuilder::new(Kind::TextNote, "a note").tags([tag("title", "No")]).finalize(&Keys::generate()).unwrap();
        assert_eq!(Article::of(&note), None);
    }

    #[test]
    fn what_cannot_be_what_it_says_is_left_out() {
        let event = article(vec![tag("image", "http://example.com/plain.jpg"), tag("summary", " \u{7} ")], "");
        let said = Article::of(&event).unwrap();
        assert_eq!((said.image, said.summary), (None, None));
        assert_eq!(Article::of(&article(vec![tag("image", "not an address")], "")).unwrap().image, None);
    }

    #[test]
    fn only_so_many_topics_are_kept() {
        let tags = (0..20).map(|n| Tag::hashtag(format!("topic{n}"))).collect();
        assert_eq!(Article::of(&article(tags, "")).unwrap().topics.len(), MAX_TOPICS);
    }

    #[test]
    fn reading_takes_a_minute_for_so_many_words() {
        assert_eq!(reading_minutes(""), 1);
        assert_eq!(reading_minutes("a few words"), 1);
        assert_eq!(reading_minutes(&"word ".repeat(220)), 1);
        assert_eq!(reading_minutes(&"word ".repeat(1_100)), 5);
        // Written without spaces: counted by the character.
        assert_eq!(reading_minutes(&"\u{9ce5}".repeat(900)), 3);
    }

    fn classified(tags: Vec<Tag>) -> Article {
        let event = EventBuilder::new(CLASSIFIED_KIND, "A bicycle, little used.")
            .tags(tags.into_iter().chain([Tag::identifier("bicycle"), tag("title", "A bicycle")]))
            .finalize(&Keys::generate())
            .unwrap();
        Article::of(&event).unwrap()
    }

    #[test]
    fn a_classified_listing_is_an_article_that_says_what_it_asks_and_where() {
        let said = classified(vec![
            tag("summary", "Three gears, one owner."),
            Tag::custom("image", ["https://example.com/one.jpg", "800x600"]),
            tag("image", "https://example.com/two.jpg"),
            tag("image", "http://example.com/plain.jpg"),
            tag("image", "https://example.com/one.jpg"),
            Tag::custom("price", ["150", "eur"]),
            tag("location", " Lisbon\nPortugal "),
            tag("status", "SOLD"),
            Tag::hashtag("Bikes"),
        ]);
        assert_eq!((said.title.as_str(), said.identifier.as_str()), ("A bicycle", "bicycle"));
        assert_eq!(said.summary.as_deref(), Some("Three gears, one owner."));
        assert_eq!(said.topics, ["bikes"]);
        // The first picture is the article's; the rest that can be
        // fetched are the listing's, each once.
        assert_eq!(said.image.as_deref(), Some("https://example.com/one.jpg"));
        let listing = said.classified.unwrap();
        assert_eq!(listing.more_pictures, ["https://example.com/two.jpg"]);
        assert_eq!(listing.price, Some(Price { amount: "150".into(), currency: "EUR".into(), per: None }));
        assert_eq!(listing.location.as_deref(), Some("Lisbon Portugal"));
        assert!(listing.sold);

        // One that says none of it is a listing all the same; and an
        // article is none.
        assert_eq!(classified(vec![]).classified, Some(Classified::default()));
        assert_eq!(Article::of(&article(vec![Tag::custom("price", ["1", "USD"])], "")).unwrap().classified, None);
        // Only so many pictures are kept.
        let many = (0..40).map(|n| tag("image", &format!("https://example.com/{n}.jpg"))).collect();
        assert_eq!(classified(many).classified.unwrap().more_pictures.len(), MAX_MORE_PICTURES);
    }

    #[test]
    fn a_price_is_an_amount_in_something_and_for_each_of_what() {
        let price = |fields: &[&str]| Price::of(&fields.iter().map(|field| (*field).to_string()).collect::<Vec<_>>());
        let asked = |amount: &str, currency: &str, per: Option<&str>| {
            Some(Price { amount: amount.into(), currency: currency.into(), per: per.map(String::from) })
        };
        assert_eq!(price(&["50", "USD"]), asked("50", "USD", None));
        assert_eq!(price(&["15", "eur", "Month"]), asked("15", "EUR", Some("month")));
        assert_eq!(price(&[" 0.0005 ", "btc", ""]), asked("0.0005", "BTC", None));
        assert_eq!(price(&["21000", "SATS"]), asked("21000", "sats", None));
        assert_eq!(price(&["0", "USD"]), asked("0", "USD", None));
        // For each of what is a word, or is left out.
        assert_eq!(price(&["5", "USD", "per 2 weeks"]), asked("5", "USD", None));
        // No number, two points, no figures, nothing it is in, or
        // something that is no code.
        for bad in
            [&["cheap", "USD"][..], &["1.2.3", "USD"], &[".", "USD"], &["-5", "USD"], &["5"], &["5", ""], &["5", "US D"], &[]]
        {
            assert_eq!(price(bad), None, "{bad:?}");
        }
        assert_eq!(price(&[&"9".repeat(30), "USD"]), None);
    }

    #[test]
    fn an_address_names_an_article_or_a_listing_and_not_one_for_the_other() {
        use nostr_sdk::prelude::{Coordinate, Nip19Coordinate};

        let keys = Keys::generate();
        let at = |kind: Kind| {
            ArticleLink::at(
                Nip19Coordinate::new(Coordinate::new(kind, keys.public_key()).identifier("bicycle"), []),
                String::new(),
            )
        };
        let (written, offered) = (at(ARTICLE_KIND).unwrap(), at(CLASSIFIED_KIND).unwrap());
        assert_eq!((written.kind, offered.kind), (ARTICLE_KIND, CLASSIFIED_KIND));
        assert_eq!(at(Kind::Custom(30403)), None, "one that is not out is not read");

        let listing = EventBuilder::new(CLASSIFIED_KIND, "").tags([Tag::identifier("bicycle")]).finalize(&keys).unwrap();
        let listing = Article::of(&listing).unwrap();
        assert!(offered.names(&keys.public_key(), &listing));
        assert!(!written.names(&keys.public_key(), &listing), "an article of the same name is another thing");
    }

    #[test]
    fn a_magazine_an_issue_and_an_ebook_are_articles_that_say_what_else_they_are() {
        use crate::nostr::publication::{EBOOK_KIND, ISSUE_KIND, MAGAZINE_KIND, Published};
        use nostr_sdk::prelude::{Coordinate, Nip19Coordinate};

        let keys = Keys::generate();
        let event = |kind: Kind| {
            EventBuilder::new(kind, "What is in it.")
                .tags([
                    Tag::identifier("bicycle"),
                    tag("title", "On bicycles"),
                    tag("summary", "All of them."),
                    tag("image", "https://example.com/cover.jpg"),
                    tag("url", "https://example.com/bicycles.pdf"),
                    Tag::hashtag("Bikes"),
                ])
                .finalize(&keys)
                .unwrap()
        };
        let at = |kind: Kind| {
            let address = Nip19Coordinate::new(Coordinate::new(kind, keys.public_key()).identifier("bicycle"), []);
            ArticleLink::at(address, String::new()).unwrap()
        };
        let kinds = [(MAGAZINE_KIND, Published::Magazine), (ISSUE_KIND, Published::Issue), (EBOOK_KIND, Published::Ebook)];
        for (kind, what) in kinds {
            // What an article says, it says as one does.
            let said = Article::of(&event(kind)).unwrap();
            assert_eq!((said.title.as_str(), said.summary.as_deref()), ("On bicycles", Some("All of them.")));
            assert_eq!((said.image.as_deref(), said.identifier.as_str()), (Some("https://example.com/cover.jpg"), "bicycle"));
            assert_eq!(said.topics, ["bikes"]);
            assert!(said.classified.is_none() && !said.whole);
            // And what else it is beside.
            assert_eq!(said.publication.as_ref().map(|publication| publication.what), Some(what));
            assert_eq!(said.kind(), kind);
            // Its address names it, and neither an article of the same
            // name nor another of the three.
            assert!(at(kind).names(&keys.public_key(), &said));
            for (other, _) in kinds.iter().filter(|(other, _)| *other != kind) {
                assert!(!at(*other).names(&keys.public_key(), &said), "{other} for {kind}");
            }
            assert!(!at(ARTICLE_KIND).names(&keys.public_key(), &said));
        }
        // An article and a listing are neither.
        let written = Article::of(&article(vec![Tag::identifier("bicycle")], "")).unwrap();
        assert!(written.publication.is_none());
        assert_eq!(written.kind(), ARTICLE_KIND);
    }
}
