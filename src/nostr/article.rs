// SPDX-License-Identifier: MIT

//! Long-form writing (NIP-23, kind 30023): what an article says of itself
//! in its tags, and how long it takes to read.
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
//! [`Note::in_full`]: crate::nostr::models::Note::in_full

use nostr_sdk::prelude::{Event, Kind, Nip19Coordinate, PublicKey, RelayUrl};
use reqwest::Url;

use crate::helpers::truncate_chars;

/// The kind of event an article is.
pub(crate) const ARTICLE_KIND: Kind = Kind::LongFormTextNote;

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
}

impl Article {
    /// What `event` says of itself, if it is an article.
    pub fn of(event: &Event) -> Option<Self> {
        if event.kind != ARTICLE_KIND {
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
        Some(Self {
            title: truncate_chars(title.trim(), TITLE_MAX_CHARS).into_owned(),
            summary: said("summary").map(|summary| truncate_chars(&summary, SUMMARY_MAX_CHARS).into_owned()),
            // Nothing but `https` is fetched.
            image: said("image")
                .and_then(|image| Url::parse(&image).ok())
                .filter(|url| url.scheme() == "https")
                .map(String::from),
            topics,
            identifier,
            minutes: reading_minutes(&event.content),
            whole: false,
        })
    }
}

/// An article a note names by its address (`nostr:naddr1…`). Shown under
/// the note's text, as the card of the article when that is at hand, and
/// as a link to it when it isn't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArticleLink {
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
    /// it. `None` for the address of what is no article.
    pub fn at(address: Nip19Coordinate, label: String) -> Option<Self> {
        (address.kind == ARTICLE_KIND).then(|| Self {
            author: address.public_key,
            identifier: address.identifier.clone(),
            relay: address.relays.into_iter().next(),
            label,
        })
    }

    /// Whether this is the address of the article `article`, which
    /// `author` wrote.
    pub fn names(&self, author: &PublicKey, article: &Article) -> bool {
        self.author == *author && self.identifier == article.identifier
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
    use super::{ARTICLE_KIND, Article, MAX_TOPICS, reading_minutes};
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
}
