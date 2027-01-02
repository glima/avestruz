// SPDX-License-Identifier: MIT

//! Notes and profiles, reduced to what the views show.

use std::borrow::Cow;
use std::collections::HashMap;

use nostr_sdk::prelude::{
    CommentTarget, Event, EventId, Filter, Kind, Metadata, PublicKey, RelayUrl, Tag, Tags, ToBech32, Url, nip22,
};

use crate::helpers::truncate_chars;
use crate::nostr::app::{App, AppLink};
use crate::nostr::article::{self, Article, ArticleLink};
use crate::nostr::compose::Highlighted;
use crate::nostr::content::{
    self, Content, CustomEmoji, FEED_NOTE_MAX_CHARS, MAX_NOTE_QUOTES, Quote, Source, Tagged, link_label,
};
use crate::nostr::site::{Site, SiteLink};
use crate::nostr::stream::{Stream, StreamLink};
use crate::nostr::video_event;

/// How much of what someone says about themselves is kept. It is theirs to
/// write, at any length.
const ABOUT_MAX_CHARS: usize = 1_000;

/// How many emoji of their own a profile is taken at its word for.
const MAX_PROFILE_EMOJI: usize = 50;

/// Where a note stands in a conversation, when it is a reply (NIP-10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplyTo {
    /// The note the conversation started with.
    pub root: EventId,
    /// The note this one answers: the root itself, for a reply straight to it.
    pub parent: EventId,
}

/// The most of a client's name that is shown, in characters: the names
/// there are run to a dozen or so, and the line they show in has a name
/// before them and a time after.
const CLIENT_NAME_MAX_CHARS: usize = 32;

/// The kind of the event in which a client says what it is (NIP-89).
pub(crate) const HANDLER_KIND: Kind = Kind::Custom(31990);

/// What a note says it was written with (NIP-89).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    /// What it is called, made fit to show (see [`client_of`]).
    pub name: String,
    /// Where it says what it is, if the note says where.
    pub handler: Option<HandlerAddress>,
}

/// Where a client says what it is: the address of its handler event
/// (NIP-89, kind 31990), which reads as a profile does, with a name, a
/// picture, a line about it and a website.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandlerAddress {
    /// Who signed it: whoever speaks for the client.
    pub author: PublicKey,
    /// What they called it.
    pub identifier: String,
    /// A relay it is said to be on, if one was named.
    pub relay: Option<RelayUrl>,
}

impl HandlerAddress {
    /// The address in the `address` and `relay` a `client` tag has after
    /// the name. `None` for what is not the address of a handler event:
    /// another kind, a key that is none, no name. A relay that is no relay
    /// is left out.
    pub(crate) fn parse(address: &str, relay: Option<&str>) -> Option<Self> {
        let mut parts = address.trim().splitn(3, ':');
        let (kind, author, identifier) = (parts.next()?, parts.next()?, parts.next()?);
        if kind != HANDLER_KIND.as_u16().to_string() || identifier.is_empty() || identifier.chars().any(char::is_control) {
            return None;
        }
        let author = PublicKey::from_hex(author).ok()?;
        let relay = relay.and_then(|relay| RelayUrl::parse(relay.trim()).ok());
        Some(Self { author, identifier: identifier.to_string(), relay })
    }

    /// Whether `event` is the one at this address: of that kind, signed
    /// by that key, and called that.
    pub fn is_of(&self, event: &Event) -> bool {
        event.kind == HANDLER_KIND
            && event.pubkey == self.author
            && event.tags.identifier().is_some_and(|called| called == self.identifier.as_str())
    }

    /// What asks a relay, or the store, for the event at this address.
    pub fn filter(&self) -> Filter {
        Filter::new().kind(HANDLER_KIND).author(self.author).identifier(&self.identifier)
    }
}

/// What the event with `tags` says it was written with: the name in the
/// first `client` tag (NIP-89), and, if the address of a handler event
/// follows it, that, with the relay named after it.
///
/// The name is whatever whoever signed the event put there, so it is
/// made fit for one line: without what does not print or turns the
/// writing around, the space within it single, and cut where it is long.
/// `None` when there is no such tag or nothing is left of its name.
pub(crate) fn client_of<'a>(tags: impl IntoIterator<Item = &'a [String]>) -> Option<Client> {
    let (name, after) = tags.into_iter().find_map(|tag| match tag {
        [kind, name, after @ ..] if kind == "client" => Some((name, after)),
        _ => None,
    })?;
    // The marks that set the direction of writing, and those of no width.
    let unseen = |c: char| matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    let printed: String = name.chars().filter(|c| !unseen(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let words: Vec<&str> = printed.split_whitespace().collect();
    let name = words.join(" ");
    if name.is_empty() {
        return None;
    }
    let handler = after.first().and_then(|address| HandlerAddress::parse(address, after.get(1).map(String::as_str)));
    Some(Client { name: truncate_chars(&name, CLIENT_NAME_MAX_CHARS).into_owned(), handler })
}

/// The work that was done for `event` (NIP-13): how many of the first
/// bits of its id were to be nothing, as its `nonce` tag says, if they
/// are. Work is trying one id after another until one starts with that
/// many; what it proves is that a note cost something to send.
///
/// It is the number the event commits to, not the number of such bits
/// its id happens to have: half of all ids start with one by chance, and
/// one aimed at a little may come by a lot. `None` for an event that
/// commits to nothing, or to more than its id has.
pub(crate) fn work_of(event: &Event) -> Option<u8> {
    let nonce = event.tags.iter().map(Tag::as_slice).find(|tag| tag.first().is_some_and(|kind| kind == "nonce"))?;
    let aimed = nonce.get(2).filter(|aimed| aimed.bytes().all(|byte| byte.is_ascii_digit()))?.parse::<u8>().ok()?;
    (aimed > 0 && event.id.check_pow(aimed)).then_some(aimed)
}

/// What `event` says it replies to, if to anything that can be named as a
/// note is: a text note by its `e` tags (NIP-10), a comment by the tags of
/// the comment it answers and of what the comments are about (NIP-22). An
/// event of another kind replies to nothing, whatever it cites.
pub(crate) fn reply_to(event: &Event) -> Option<ReplyTo> {
    match event.kind {
        Kind::TextNote => note_reply_to(&event.tags),
        Kind::Comment => comment_reply_to(event),
        _ => None,
    }
}

/// What a comment (kind 1111) answers: the event it names as its parent,
/// under the event the comments are about. Comments on something that is
/// no event (an article by its address, a web page) have no such root; the
/// first comment then stands for it, and answers nothing.
fn comment_reply_to(comment: &Event) -> Option<ReplyTo> {
    let event = |target: Option<CommentTarget<'_>>| match target {
        Some(CommentTarget::Event { id, .. }) => Some(id),
        _ => None,
    };
    let (root, parent) = (event(nip22::extract_root(comment)), event(nip22::extract_parent(comment)));
    let parent = parent.or(root)?;
    Some(ReplyTo { root: root.unwrap_or(parent), parent })
}

/// What the `e` tags of a text note say it replies to, if to anything.
///
/// Tags marked `reply` and `root` say so themselves. Without markers it is
/// the older convention, by position: the first tag is the root and the last
/// the parent. A tag marked `mention` only cites a note, and is no part of
/// this.
fn note_reply_to(tags: &Tags) -> Option<ReplyTo> {
    let tagged: Vec<(EventId, Option<&str>)> = tags
        .iter()
        .filter_map(|tag| {
            let fields = tag.as_slice();
            if fields.first().map(String::as_str) != Some("e") {
                return None;
            }
            let id = EventId::from_hex(fields.get(1)?).ok()?;
            Some((id, fields.get(3).map(String::as_str).filter(|marker| !marker.is_empty())))
        })
        .filter(|(_, marker)| *marker != Some("mention"))
        .collect();
    let (first, last) = (tagged.first()?.0, tagged.last()?.0);
    let marked = |marker: &str| tagged.iter().find(|(_, found)| *found == Some(marker)).map(|(id, _)| *id);

    let root = marked("root");
    let parent = marked("reply")
        // A root marker and no reply marker: a reply straight to the root,
        // unless tags without the root marker follow the older convention.
        .or_else(|| root.map(|root| tagged.iter().rev().find(|(_, marker)| *marker != Some("root")).map_or(root, |(id, _)| *id)))
        .unwrap_or(last);
    Some(ReplyTo { root: root.unwrap_or(first), parent })
}

/// Something someone wrote, as a row shows it: a short text note (kind 1),
/// a comment (kind 1111), a highlight (kind 9802, NIP-84), or, at the top
/// of a thread of comments, whatever they are about, as far as it is text. With the notes it quotes, as far
/// as they were at hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: EventId,
    /// What kind of event it is.
    pub kind: Kind,
    pub author: PublicKey,
    /// When the author says it was written, in seconds since the Unix epoch.
    pub created_at: u64,
    /// What it says, parsed, and cut to what its row shows.
    pub content: Content,
    /// What it replies to. `None` for a note that starts a conversation.
    pub reply_to: Option<ReplyTo>,
    /// The notes it quotes, of those its row shows, that were at hand when
    /// it was put together: each as a row shows it, with the notes it
    /// quotes in turn, down to [`QUOTE_DEPTH`](content::QUOTE_DEPTH) notes
    /// from the note of a row. The rest of what it
    /// [quotes](Content::quotes) shows as links.
    pub quoted: Vec<Note>,
    /// Who passed it on as it is, and when, where it is listed for that:
    /// in a list of what some people posted, a note they reposted
    /// (NIP-18). `None` where it is listed for itself.
    pub repost: Option<Repost>,
    /// What it says it was written with, if it says: what its `client`
    /// tag names (NIP-89, see [`client_of`]).
    pub client: Option<Client>,
    /// The work that was done for it, if it says how much and that much
    /// was done: a number of bits (NIP-13, see [`work_of`]).
    pub work: Option<u8>,
    /// What it says of itself, if it is an article (NIP-23). What such a
    /// one says is then in [`content`](Self::content) only where
    /// [all of it](Article::whole) is; elsewhere it shows as a card, and
    /// says nothing.
    pub article: Option<Article>,
    /// What it says of itself, if it is a website kept on Nostr or a
    /// snapshot of one (NIP-5A): it shows as a card, and says nothing.
    pub site: Option<Site>,
    /// The websites it names, of those its row shows, whose manifests
    /// were at hand when it was put together (NIP-5A, see [`Site`]). The
    /// rest of the [sites it names](Content::sites) show by their address
    /// alone.
    pub sites: Vec<Site>,
    /// The apps it names, of those its row shows, that were at hand
    /// when it was put together (NIP-89, see [`App`]). The rest of the
    /// [apps it names](Content::apps) show by what their address calls
    /// them.
    pub apps: Vec<App>,
    /// The live streams it names, of those its row shows, as their
    /// events said when it was put together (NIP-53, see [`Stream`]).
    /// One that was not at hand shows as a card that says so.
    pub streams: Vec<Stream>,
}

/// A repost: who passed a note on as it is, and when. It is what a note
/// is listed for, and where: the first repost of it to come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repost {
    pub by: PublicKey,
    /// In seconds since the Unix epoch.
    pub at: u64,
    /// Who else reposted it, of those whose posts the list is of, in the
    /// order their reposts came: each once, and never [`by`](Self::by).
    /// They are named with whoever it is listed for, and change nothing
    /// of where it stands.
    pub also: Vec<PublicKey>,
}

impl Repost {
    /// Everyone who reposted it: whoever it is listed for first.
    pub fn everyone(&self) -> impl Iterator<Item = PublicKey> + '_ {
        std::iter::once(self.by).chain(self.also.iter().copied())
    }

    /// Have those of `others` who are not among them yet be among those
    /// who reposted it. Returns those: who is named with it from now on.
    pub fn joined_by(&mut self, others: impl IntoIterator<Item = PublicKey>) -> Vec<PublicKey> {
        let mut joined = Vec::new();
        for other in others {
            if other != self.by && !self.also.contains(&other) {
                self.also.push(other);
                joined.push(other);
            }
        }
        joined
    }
}

/// A note as a feed row shows it: a long one is cut.
impl From<Event> for Note {
    fn from(event: Event) -> Self {
        Self::new(&event, FEED_NOTE_MAX_CHARS)
    }
}

impl Note {
    /// `event` as a note, showing at most `max_chars` characters of what it
    /// says.
    fn new(event: &Event, max_chars: usize) -> Self {
        // What the note says of what it links to: how large its pictures
        // are, and which of its links are videos.
        let tagged = Tagged::of(event.tags.iter().map(Tag::as_slice));
        let content = match event.kind {
            // What a highlight says is in its tags; its content is the
            // passage it marks.
            Kind::Highlight => {
                let tags: Vec<&[String]> = event.tags.iter().map(Tag::as_slice).collect();
                content::parse_highlight(&event.content, &tags, max_chars, &tagged)
            }
            // An article shows as a card where it is not opened: its
            // title and what sums it up, and none of what it says. And
            // so does a classified listing, and what is published as
            // a file.
            kind if article::is_article(kind) => Content::default(),
            // A video posted as a thing of its own: what it is called,
            // what it says of itself, and the video (NIP-71).
            kind if video_event::is_video(kind) => video_event::shown(event, max_chars),
            _ => content::parse_tagged(&event.content, max_chars, &tagged),
        };
        Self {
            id: event.id,
            kind: event.kind,
            author: event.pubkey,
            created_at: event.created_at.as_secs(),
            content,
            reply_to: reply_to(event),
            quoted: Vec::new(),
            repost: None,
            client: client_of(event.tags.iter().map(Tag::as_slice)),
            work: work_of(event),
            article: Article::of(event),
            site: Site::of(event),
            sites: Vec::new(),
            apps: Vec::new(),
            streams: Vec::new(),
        }
    }

    /// This, as `by` reposted it at `at`.
    #[must_use]
    pub fn reposted(mut self, by: PublicKey, at: u64) -> Self {
        self.repost = Some(Repost { by, at, also: Vec::new() });
        self
    }

    /// This, for itself: not as anybody reposted it.
    #[must_use]
    pub fn itself(mut self) -> Self {
        self.repost = None;
        self
    }

    /// When it came to be in a list of what somebody posted, which is
    /// where it stands in one: when it was reposted, if it is there for
    /// that, and when it was written otherwise.
    pub fn listed_at(&self) -> u64 {
        self.repost.as_ref().map_or(self.created_at, |repost| repost.at)
    }

    /// The notes it quotes that its row shows, by id: the first few.
    pub fn quotes_shown(&self) -> impl Iterator<Item = &Quote> + '_ {
        self.content.quotes.iter().take(MAX_NOTE_QUOTES)
    }

    /// This, with those of the notes its row shows it quoting that are
    /// among `found`.
    #[must_use]
    pub fn with_quoted(mut self, found: &HashMap<EventId, Note>) -> Self {
        self.quoted = self.quotes_shown().filter_map(|quote| found.get(&quote.id)).cloned().collect();
        self
    }

    /// The note `id`, if it is one this quotes and it was at hand.
    pub fn quoted(&self, id: EventId) -> Option<&Note> {
        self.quoted.iter().find(|quoted| quoted.id == id)
    }

    /// How many quoted notes it is shown with, the ones in those counted:
    /// more of them is more of the same note at hand.
    pub fn quoted_count(&self) -> usize {
        self.quoted.iter().map(|quoted| 1 + quoted.quoted_count()).sum()
    }

    /// A note with all it says: how the note a thread was opened for
    /// shows. An article is then all the article, read as one is (see
    /// [`content::parse_article`]); and a classified listing has under
    /// what it says the pictures it gives beside its first, which is
    /// over it, each as a picture what it says would link to.
    pub fn in_full(event: &Event) -> Self {
        let mut note = Self::new(event, usize::MAX);
        if let Some(article) = &mut note.article {
            let tagged = Tagged::of(event.tags.iter().map(Tag::as_slice));
            let more = article.classified.iter().flat_map(|listing| &listing.more_pictures);
            // Not one what it says shows already, and none whose address
            // would end the link to it early.
            let more: String = more
                .filter(|picture| !event.content.contains(picture.as_str()) && !picture.contains([')', ' ']))
                .map(|picture| format!("\n\n![]({picture})"))
                .collect();
            note.content = content::parse_article(&format!("{}{more}", event.content), &tagged);
            article.whole = true;
        }
        note
    }

    /// What an article is called, if this is one that says: what stands
    /// for it where a note is stood for by the start of what it says.
    pub fn title(&self) -> Option<&str> {
        self.article.as_ref().map(|article| article.title.as_str()).filter(|title| !title.is_empty())
    }

    /// The articles it names that its row shows, by their addresses: the
    /// first few.
    pub fn articles_shown(&self) -> impl Iterator<Item = &ArticleLink> + '_ {
        self.content.articles.iter().take(MAX_NOTE_QUOTES)
    }

    /// This, with those of the articles its row shows it naming that are
    /// among `found`, beside the notes it quotes.
    #[must_use]
    pub fn with_articles(mut self, found: &[Note]) -> Self {
        let named: Vec<Note> = self
            .articles_shown()
            .filter(|link| self.article_named(link).is_none())
            .filter_map(|link| found.iter().find(|note| note.is_article_at(link)))
            .cloned()
            .collect();
        self.quoted.extend(named);
        self
    }

    /// Whether this is the article `link` is the address of.
    pub fn is_article_at(&self, link: &ArticleLink) -> bool {
        self.article.as_ref().is_some_and(|article| link.names(&self.author, article))
    }

    /// The websites it names that its row shows, by their addresses: the
    /// first few.
    pub fn sites_shown(&self) -> impl Iterator<Item = &SiteLink> + '_ {
        self.content.sites.iter().take(MAX_NOTE_QUOTES)
    }

    /// This, with those of the websites its row shows it naming that are
    /// among `found`.
    #[must_use]
    pub fn with_sites(mut self, found: &[Site]) -> Self {
        let named: Vec<Site> = self
            .sites_shown()
            .filter(|link| self.site_named(link).is_none())
            .filter_map(|link| found.iter().find(|site| link.names(site)))
            .cloned()
            .collect();
        self.sites.extend(named);
        self
    }

    /// The apps it names that its row shows, by their addresses: the
    /// first few, which are all that are kept.
    pub fn apps_shown(&self) -> impl Iterator<Item = &AppLink> + '_ {
        self.content.apps.iter()
    }

    /// This, with those of the apps its row shows it naming that are
    /// among `found`.
    #[must_use]
    pub fn with_apps(mut self, found: &[App]) -> Self {
        let named: Vec<App> = self
            .apps_shown()
            .filter(|link| self.app_named(link).is_none())
            .filter_map(|link| found.iter().find(|app| link.names(app)))
            .cloned()
            .collect();
        self.apps.extend(named);
        self
    }

    /// The live streams it names that its row shows, by their
    /// addresses: the first few.
    pub fn streams_shown(&self) -> impl Iterator<Item = &StreamLink> + '_ {
        self.content.streams.iter().take(MAX_NOTE_QUOTES)
    }

    /// This, with those of the live streams its row shows it naming
    /// that are among `found`.
    #[must_use]
    pub fn with_streams(mut self, found: &[Stream]) -> Self {
        let named: Vec<Stream> = self
            .streams_shown()
            .filter(|link| self.stream_named(link).is_none())
            .filter_map(|link| found.iter().find(|stream| link.names(stream)))
            .cloned()
            .collect();
        self.streams.extend(named);
        self
    }

    /// The live stream `link` names, if it is one this names and its
    /// event was at hand.
    pub fn stream_named(&self, link: &StreamLink) -> Option<&Stream> {
        self.streams.iter().find(|stream| link.names(stream))
    }

    /// The app `link` names, if it is one this names and it was at
    /// hand.
    pub fn app_named(&self, link: &AppLink) -> Option<&App> {
        self.apps.iter().find(|app| link.names(app))
    }

    /// The website `link` names, if it is one this names and its
    /// manifest was at hand.
    pub fn site_named(&self, link: &SiteLink) -> Option<&Site> {
        self.sites.iter().find(|site| link.names(site))
    }

    /// The article `link` names, if it is one this names and it was at
    /// hand.
    pub fn article_named(&self, link: &ArticleLink) -> Option<&Note> {
        self.quoted.iter().find(|quoted| quoted.is_article_at(link))
    }

    /// What `author` is writing, as a row would show it in full if it went
    /// out now as it is, with `said` for what it says of the files it
    /// links to. It is no note yet, and has no id of its own; the notes it
    /// quotes are for whoever has them to add.
    pub fn being_written(text: &str, said: &[Tag], author: PublicKey, now: u64) -> Self {
        let tagged = Tagged::of(said.iter().map(Tag::as_slice));
        Self {
            id: EventId::from_byte_array([0; 32]),
            kind: Kind::TextNote,
            author,
            created_at: now,
            content: content::parse_tagged(text, usize::MAX, &tagged),
            reply_to: None,
            quoted: Vec::new(),
            repost: None,
            client: client_of(said.iter().map(Tag::as_slice)),
            // Nothing is worked for until it goes out.
            work: None,
            article: None,
            site: None,
            sites: Vec::new(),
            apps: Vec::new(),
            streams: Vec::new(),
        }
    }

    /// What `person` says about themselves, `about`, read as what a note
    /// says is: whoever it names is named, a note it quotes is a card,
    /// and so is an article, a website or an app it gives the address
    /// of, once whoever has them added them (see [`Self::being_written`]).
    /// With the emoji of their own it is written with, `emoji` (NIP-30).
    ///
    /// It is no note: it is known by who says it, so that no two that
    /// are open are taken for each other, and it was written at no
    /// time. A page it links to has no preview under it: a profile has
    /// a line of its own for their website.
    pub fn about(about: &str, emoji: &[CustomEmoji], person: PublicKey) -> Self {
        let said: Vec<Tag> =
            emoji.iter().filter_map(|emoji| Tag::parse(["emoji", emoji.shortcode.as_str(), emoji.url.as_str()]).ok()).collect();
        let mut note = Self::being_written(about.trim(), &said, person, 0);
        note.id = EventId::from_byte_array(person.to_bytes());
        note.content.without_previews();
        note
    }

    /// Whether this names anything that is shown as more than its
    /// address once it is found: a note it quotes, an article, a
    /// website, a live stream or an app.
    pub fn names_something(&self) -> bool {
        let said = &self.content;
        let named = [said.quotes.is_empty(), said.articles.is_empty(), said.sites.is_empty(), said.streams.is_empty()];
        named.contains(&false) || !said.apps.is_empty()
    }

    /// As [`Self::being_written`], of a highlight: `highlighted`, the
    /// passage and the page it is from, with `comment` for what `author`
    /// says of it.
    pub fn highlight_being_written(highlighted: &Highlighted, comment: &str, said: &[Tag], author: PublicKey, now: u64) -> Self {
        let mut tags = vec![vec!["r".to_string(), highlighted.source.clone(), "source".to_string()]];
        if !comment.trim().is_empty() {
            tags.push(vec!["comment".to_string(), comment.trim().to_string()]);
        }
        let fields: Vec<&[String]> = tags.iter().map(Vec::as_slice).chain(said.iter().map(Tag::as_slice)).collect();
        let tagged = Tagged::of(said.iter().map(Tag::as_slice));
        Self {
            kind: Kind::Highlight,
            content: content::parse_highlight(highlighted.passage.trim(), &fields, usize::MAX, &tagged),
            ..Self::being_written("", said, author, now)
        }
    }

    /// Whether it answers something, rather than starting a conversation.
    /// A comment always does, whatever it is about.
    pub fn is_reply(&self) -> bool {
        self.reply_to.is_some() || self.kind == Kind::Comment
    }

    /// Everyone whose profile showing this note needs: its author, who
    /// reposted it, the people it mentions, those whose websites,
    /// live streams and apps it is shown naming, and those of the notes
    /// it is shown quoting, as deep as they go.
    pub fn people(&self) -> impl Iterator<Item = PublicKey> + '_ {
        let reposters = self.repost.iter().flat_map(Repost::everyone);
        // Whoever wrote the article a highlight is from is named under it.
        let read = match self.content.highlight.as_ref().and_then(|highlight| highlight.source.as_ref()) {
            Some(Source::Article { author }) => Some(*author),
            _ => None,
        };
        let sites = self.sites_shown().map(|site| site.author);
        let apps = self.apps_shown().map(|app| app.address.author);
        // Whose stream it is, which is not always who published it.
        let hosts = self.streams.iter().map(|stream| stream.host);
        let mut people: Vec<PublicKey> = std::iter::once(self.author)
            .chain(reposters)
            .chain(self.content.mentions())
            .chain(read)
            .chain(sites)
            .chain(apps)
            .chain(hosts)
            .collect();
        for quoted in &self.quoted {
            people.extend(quoted.people());
        }
        people.into_iter()
    }
}

/// What an author published about themselves (kind 0), as far as it is shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    /// The name to show: `display_name`, or else `name`. `None` when both are
    /// missing or blank.
    pub name: Option<String>,
    /// The short name they go by beside the one that shows: `name`, of
    /// one whose `display_name` is another. Without the `@` some write
    /// before it.
    pub handle: Option<String>,
    /// Where their picture is, if it is somewhere it can be fetched from: an
    /// `https` address.
    pub picture: Option<String>,
    /// Where the picture across the top of their profile is, likewise.
    pub banner: Option<String>,
    /// The name at a domain they say is theirs (NIP-05). Theirs to say:
    /// whether the domain agrees is another matter (see
    /// [`crate::nostr::nip05`]).
    pub nip05: Option<String>,
    /// Their Lightning address (`lud16`): where they can be zapped.
    pub lightning: Option<String>,
    /// What they say about themselves, cut if it runs long.
    pub about: Option<String>,
    /// Their website, if what they gave is a web address.
    pub website: Option<Website>,
    /// The emoji of their own (NIP-30) that their name or what they say
    /// about themselves is written with.
    pub emoji: Vec<CustomEmoji>,
}

/// How long a short name is at the most, in characters: it is theirs to
/// write, at any length, and stands on a line of its own.
const HANDLE_MAX_CHARS: usize = 40;

/// The short name `given` is, as it is kept: on one line, without the
/// `@` before it, and no longer than a short name is. `None` if that
/// leaves nothing.
fn handle_of(given: &str) -> Option<String> {
    let plain: String = given.trim_start_matches('@').chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    Some(truncate_chars(plain.trim(), HANDLE_MAX_CHARS).into_owned()).filter(|handle| !handle.is_empty())
}

/// A web address someone gives as theirs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Website {
    /// Where it is.
    pub url: String,
    /// How it shows: as links in notes do.
    pub label: String,
}

impl Website {
    /// The web address in `given`, which people write with a scheme or
    /// without one. `None` for anything that is not a web address.
    fn parse(given: &str) -> Option<Self> {
        let given = given.trim();
        let url = if given.contains("://") { Url::parse(given) } else { Url::parse(&format!("https://{given}")) }.ok()?;
        let on_the_web = matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(|host| host.contains('.'));
        on_the_web.then(|| Self { label: link_label(&url), url: url.to_string() })
    }
}

impl Profile {
    /// The profile in a kind-0 event's content. Content that isn't profile
    /// JSON gives an empty profile: the author exists, and said nothing usable.
    pub fn from_content(content: &str) -> Self {
        let Ok(metadata) = Metadata::from_json(content) else {
            return Self::default();
        };
        let said = |name: Option<String>| name.map(|name| name.trim().to_string()).filter(|name| !name.is_empty());
        let (shown, short) = (said(metadata.display_name), said(metadata.name));
        // A short name that is the one shown over again says nothing.
        let handle = short
            .as_deref()
            .filter(|short| shown.as_deref().is_some_and(|shown| shown.to_lowercase() != short.to_lowercase()))
            .and_then(handle_of);
        let name = shown.or(short);
        let fetchable = |address: Option<String>| {
            address
                .and_then(|address| Url::parse(address.trim()).ok())
                .filter(|url| url.scheme() == "https")
                .map(|url| url.to_string())
        };
        let (picture, banner) = (fetchable(metadata.picture), fetchable(metadata.banner));
        let nip05 = metadata.nip05.map(|name| name.trim().to_string()).filter(|name| !name.is_empty());
        let lightning = metadata.lud16.map(|address| address.trim().to_string()).filter(|address| !address.is_empty());
        let about = metadata
            .about
            .map(|about| truncate_chars(about.trim(), ABOUT_MAX_CHARS).into_owned())
            .filter(|about| !about.is_empty());
        let website = metadata.website.as_deref().and_then(Website::parse);
        Self { name, handle, picture, banner, nip05, lightning, about, website, emoji: Vec::new() }
    }

    /// The profile in the kind-0 event `event`: what its content says
    /// (see [`Self::from_content`]), and of the emoji its tags name
    /// (NIP-30) those its name or what it says about itself is written
    /// with.
    pub fn of(event: &Event) -> Self {
        let mut profile = Self::from_content(&event.content);
        let named = Tagged::of(event.tags.iter().map(Tag::as_slice)).emoji;
        let written = [profile.name.as_deref(), profile.about.as_deref()];
        profile.emoji = named
            .into_iter()
            .filter(|emoji| written.iter().flatten().any(|text| text.contains(&emoji.written())))
            .take(MAX_PROFILE_EMOJI)
            .collect();
        profile
    }

    /// The name, without the emoji of their own it is written with: what
    /// stands for it where there is no room for a picture.
    pub fn plain_name(&self) -> Option<Cow<'_, str>> {
        self.name.as_deref().map(|name| CustomEmoji::left_out(name, &self.emoji))
    }
}

/// A public key short enough to stand in for a name: `npub1abcd…wxyz`.
pub fn short_npub(public_key: &PublicKey) -> String {
    let Ok(npub) = public_key.to_bech32();
    match (npub.get(..9), npub.get(npub.len().saturating_sub(4)..)) {
        (Some(head), Some(tail)) => format!("{head}\u{2026}{tail}"),
        _ => npub,
    }
}

/// The name someone goes by, as plain words: the one in their profile,
/// without the emoji of their own it is written with (see
/// [`Profile::plain_name`]), or a short form of their public key until
/// (and unless) they have one.
pub fn display_name<'a>(profiles: &'a HashMap<PublicKey, Profile>, public_key: &PublicKey) -> Cow<'a, str> {
    match profiles.get(public_key).and_then(Profile::plain_name) {
        Some(name) => name,
        None => Cow::Owned(short_npub(public_key)),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ABOUT_MAX_CHARS, CLIENT_NAME_MAX_CHARS, Client, HANDLER_KIND, HandlerAddress, Note, Profile, ReplyTo, client_of,
        display_name, note_reply_to, reply_to, short_npub, work_of,
    };
    use crate::nostr::article::ArticleLink;
    use crate::nostr::content::{self, Content, FEED_NOTE_MAX_CHARS, Tagged};
    use nostr_sdk::prelude::{Event, EventBuilder, EventId, FinalizeEvent, Keys, Kind, PublicKey, Tag, Tags, ToBech32};
    use std::collections::HashMap;

    fn id(byte: u8) -> EventId {
        EventId::from_byte_array([byte; 32])
    }

    /// The reply the `e` tags `(id, marker)` make a note, an empty marker
    /// being none.
    fn reply(tags: &[(u8, &str)]) -> Option<(EventId, EventId)> {
        let tags = Tags::from_list(
            tags.iter()
                .map(|(byte, marker)| {
                    let mut fields = vec!["e".to_string(), id(*byte).to_hex()];
                    if !marker.is_empty() {
                        fields.extend([String::new(), (*marker).to_string()]);
                    }
                    Tag::parse(fields).unwrap()
                })
                .collect(),
        );
        note_reply_to(&tags).map(|ReplyTo { root, parent }| (root, parent))
    }

    #[test]
    fn a_highlight_being_written_shows_the_passage_the_page_and_what_is_said() {
        use crate::nostr::compose::Highlighted;
        use crate::nostr::content::Source;

        let me = Keys::generate().public_key();
        let highlighted =
            Highlighted { passage: " to be, or not \n".to_string(), source: "https://example.com/hamlet".to_string() };
        let shown = Note::highlight_being_written(&highlighted, " that is the question ", &[], me, 100);
        assert_eq!((shown.kind, shown.author, shown.created_at), (Kind::Highlight, me, 100));
        let marked = shown.content.highlight.as_ref().unwrap();
        assert_eq!(marked.text, "to be, or not");
        assert!(matches!(&marked.source, Some(Source::Web { url, .. }) if url.starts_with("https://example.com/hamlet")));
        assert!(format!("{:?}", shown.content.segments).contains("that is the question"));

        // With nothing said of it, the passage and the page are all.
        let alone = Note::highlight_being_written(&highlighted, "  ", &[], me, 100);
        assert!(alone.content.segments.is_empty(), "{:?}", alone.content.segments);
        assert!(alone.content.highlight.is_some());
    }

    #[test]
    fn the_work_done_for_a_note_is_what_it_says_was_to_be_done_if_it_was() {
        // The note NIP-13 gives for one: it says twenty bits, and its id
        // starts with twenty-one that are nothing.
        let shown = Event::from_json(
            r#"{"id":"000006d8c378af1779d2feebc7603a125d99eca0ccf1085959b307f64e5dd358",
                "pubkey":"a48380f4cfcc1ad5378294fcac36439770f9c878dd880ffa94bb74ea54a6f243",
                "created_at":1651794653,"kind":1,"tags":[["nonce","776797","20"]],
                "content":"It's just me mining my own business",
                "sig":"284622fc0a3f4f1303455d5175f7ba962a3300d136085b9566801bc2e0699de0c7e31e44c81fb40ad9049173742e904713c3594a1da0fc5d2382a25c11aba977"}"#,
        )
        .unwrap();
        assert!(shown.id.check_pow(21) && !shown.id.check_pow(22));
        assert_eq!(work_of(&shown), Some(20), "what it says, not what it came by");
        assert_eq!(Note::from(shown).work, Some(20));

        // Others, worked for here: the first of each whose id starts with
        // `bits` that are nothing, which a few tries find for a few bits.
        let keys = Keys::generate();
        let worked = |bits: u8, nonce: &dyn Fn(u32) -> Vec<String>| -> Event {
            let tried = |tries: u32| {
                let said = EventBuilder::new(Kind::TextNote, format!("gm {tries}"));
                let tags = nonce(tries);
                let said = if tags.is_empty() { said } else { said.tag(Tag::parse(tags).unwrap()) };
                said.finalize(&keys).unwrap()
            };
            (0..).map(tried).find(|event| event.id.check_pow(bits)).unwrap()
        };
        let says = |said: &'static str| move |tries: u32| vec!["nonce".to_string(), tries.to_string(), said.to_string()];
        assert_eq!(work_of(&worked(6, &says("6"))), Some(6));
        // Bits that are nothing and were not said to be worked for are
        // chance: half of all ids start with one.
        assert_eq!(work_of(&worked(6, &|_| Vec::new())), None);
        assert_eq!(work_of(&worked(6, &|tries| vec!["nonce".to_string(), tries.to_string()])), None);
        // Nor is it work that was said and not done.
        let undone = worked(0, &says("200"));
        assert_eq!(work_of(&undone), None);
        // And what is said is a number of bits an id can start with.
        for said in ["", "0", "+6", "six", "6.0", " 6", "256", "-1"] {
            assert_eq!(work_of(&worked(6, &says(said))), None, "{said:?}");
        }
    }

    #[test]
    fn what_a_note_was_written_with_is_the_name_in_its_client_tag() {
        fn client(tags: &[&[&str]]) -> Option<Client> {
            let tags: Vec<Vec<String>> = tags.iter().map(|tag| tag.iter().map(|field| (*field).to_string()).collect()).collect();
            client_of(tags.iter().map(Vec::as_slice))
        }
        let named = |tags: &[&[&str]]| client(tags).map(|client| client.name);
        assert_eq!(named(&[&["t", "nostr"], &["client", "jumble"]]).as_deref(), Some("jumble"));
        // With something after the name that is no address, or without.
        assert_eq!(named(&[&["client", "Coracle", "31990:abc:1", "wss://relay.example.com"]]).as_deref(), Some("Coracle"));
        // The first one, if there are several.
        assert_eq!(named(&[&["client", "one"], &["client", "two"]]).as_deref(), Some("one"));

        // None, or none with a name.
        assert_eq!(named(&[&["t", "client"], &["p", "client"]]), None);
        assert_eq!(named(&[&["client"]]), None);
        assert_eq!(named(&[&["client", ""]]), None);
        assert_eq!(named(&[&["client", " \n\t\u{200B}\u{202E} "]]), None);

        // It is a stranger's to write: one line of it, the right way
        // round, and not at any length.
        assert_eq!(named(&[&["client", "  my\n\nclient\t app\u{7} "]]).as_deref(), Some("my client app"));
        assert_eq!(named(&[&["client", "\u{202E}elbmuj\u{202C}"]]).as_deref(), Some("elbmuj"));
        let long = named(&[&["client", &"x".repeat(500)]]).unwrap();
        assert_eq!(long.chars().count(), CLIENT_NAME_MAX_CHARS + 1);
        assert!(long.ends_with('\u{2026}'));
    }

    #[test]
    fn where_a_client_says_what_it_is_is_the_address_after_its_name() {
        fn handler(after: &[&str]) -> Option<HandlerAddress> {
            let tag: Vec<String> = ["client", "Avestruz"].iter().chain(after).map(|field| (*field).to_string()).collect();
            client_of([tag.as_slice()]).unwrap().handler
        }
        let author = Keys::generate().public_key();
        let address = format!("31990:{}:avestruz", author.to_hex());

        // The address alone, and with the relay it is said to be on.
        let alone = handler(&[&address]).unwrap();
        assert_eq!((alone.author, alone.identifier.as_str(), &alone.relay), (author, "avestruz", &None));
        let hinted = handler(&[&address, " wss://relay.example.com "]).unwrap();
        assert_eq!(hinted.relay.as_ref().map(ToString::to_string).as_deref(), Some("wss://relay.example.com"));
        // What it is called may have colons in it.
        assert_eq!(handler(&[&format!("{address}:2")]).unwrap().identifier, "avestruz:2");
        // A relay that is none is left out, and the address stands.
        assert_eq!(handler(&[&address, "https://example.com"]), Some(alone.clone()));
        assert_eq!(handler(&[&address, ""]), Some(alone.clone()));
        // It asks for that event of theirs, and no other.
        let asked = alone.filter();
        assert_eq!(asked.kinds, Some([HANDLER_KIND].into()));
        assert_eq!(asked.authors, Some([author].into()));

        // The name stands with no address, or with what is none: another
        // kind, a key that is none, nothing it is called.
        assert_eq!(handler(&[]), None);
        assert_eq!(handler(&[""]), None);
        assert_eq!(handler(&[&format!("30023:{}:avestruz", author.to_hex())]), None);
        assert_eq!(handler(&["31990:abc:avestruz"]), None);
        assert_eq!(handler(&[&format!("31990:{}:", author.to_hex())]), None);
        assert_eq!(handler(&[&format!("31990:{}", author.to_hex())]), None);
        assert_eq!(handler(&[&format!("31990:{}:a\nb", author.to_hex())]), None);
        assert_eq!(handler(&["wss://relay.example.com"]), None);
    }

    #[test]
    fn a_note_knows_what_it_was_written_with_however_it_is_put_together() {
        let keys = Keys::generate();
        let client = Tag::parse(["client", "Avestruz"]).unwrap();
        let named = EventBuilder::new(Kind::TextNote, "gm").tags([client.clone()]).finalize(&keys).unwrap();
        let plain = EventBuilder::new(Kind::TextNote, "gm").finalize(&keys).unwrap();

        let avestruz = Some(Client { name: "Avestruz".to_string(), handler: None });
        assert_eq!(Note::in_full(&named).client, avestruz);
        assert_eq!(Note::from(named).client, avestruz);
        assert_eq!(Note::from(plain).client, None);
        // And what is being written, which goes out naming it or not.
        assert_eq!(Note::being_written("gm", &[client], keys.public_key(), 7).client, avestruz);
        assert_eq!(Note::being_written("gm", &[], keys.public_key(), 7).client, None);
    }

    #[test]
    fn what_is_being_written_reads_as_the_note_it_would_be() {
        let keys = Keys::generate();
        let text = "# gm\nlook at **this**\nhttps://cdn.example.com/a.jpg\n".to_string() + &"and more ".repeat(200);
        let said = Tag::parse(["imeta", "url https://cdn.example.com/a.jpg", "dim 800x600"]).unwrap();

        let written = Note::being_written(&text, std::slice::from_ref(&said), keys.public_key(), 7);
        let event = EventBuilder::new(Kind::TextNote, &text).tags([said]).finalize(&keys).unwrap();
        let published = Note::in_full(&event);

        assert_eq!(written.content, published.content, "as the note in full would read, once out");
        assert!(written.content.whole.is_none(), "nothing of it is cut, long as it is");
        assert_eq!(written.content.images[0].size, Some((800, 600)), "what it says of a file attached counts");
        assert_eq!((written.author, written.created_at, written.reply_to), (keys.public_key(), 7, None));
    }

    #[test]
    fn marked_tags_say_what_a_note_replies_to() {
        assert_eq!(reply(&[]), None, "no e tags: not a reply");
        assert_eq!(reply(&[(1, "root")]), Some((id(1), id(1))), "straight to the root");
        assert_eq!(reply(&[(1, "root"), (2, "reply")]), Some((id(1), id(2))));
        assert_eq!(reply(&[(2, "reply"), (1, "root")]), Some((id(1), id(2))), "whatever the order");
        assert_eq!(reply(&[(1, "root"), (3, "mention")]), Some((id(1), id(1))), "a cited note is not answered");
        assert_eq!(reply(&[(3, "mention")]), None, "citing alone is not replying");
    }

    #[test]
    fn unmarked_tags_say_it_by_position() {
        assert_eq!(reply(&[(1, "")]), Some((id(1), id(1))));
        assert_eq!(reply(&[(1, ""), (2, "")]), Some((id(1), id(2))));
        assert_eq!(reply(&[(1, ""), (2, ""), (3, "")]), Some((id(1), id(3))), "first the root, last the parent");
        assert_eq!(reply(&[(1, "root"), (2, "")]), Some((id(1), id(2))), "a marked root and a parent by position");
    }

    #[test]
    fn tags_that_name_no_event_are_passed_over() {
        let tags = Tags::from_list(vec![
            Tag::parse(["e", "not an id"]).unwrap(),
            Tag::parse(["p", &id(7).to_hex()]).unwrap(),
            Tag::parse(["e", &id(1).to_hex()]).unwrap(),
        ]);
        assert_eq!(note_reply_to(&tags), Some(ReplyTo { root: id(1), parent: id(1) }));
    }

    #[test]
    fn what_somebody_says_about_themselves_is_read_as_what_a_note_says() {
        use crate::nostr::content::{CustomEmoji, Segment};
        let (person, sponsor) = (Keys::generate().public_key(), Keys::generate().public_key());
        let quoted = EventBuilder::new(Kind::TextNote, "worth a look").finalize(&Keys::generate()).unwrap();
        let emoji = CustomEmoji { shortcode: "bolt".into(), url: "https://example.com/bolt.png".into() };
        let said = format!(
            "  all news :bolt:\n\n➤ Sponsors: nostr:{} and https://example.com/us\nnostr:{}  ",
            sponsor.to_bech32().unwrap(),
            quoted.id.to_bech32().unwrap()
        );
        let about = Note::about(&said, std::slice::from_ref(&emoji), person);

        // Whoever it names is named, and the emoji of their own is one.
        assert!(about.content.segments.contains(&Segment::Mention(sponsor)));
        assert!(about.content.segments.contains(&Segment::Emoji(emoji.clone())));
        assert!(about.people().any(|named| named == sponsor));
        // The note it quotes is to be looked for, as a note's is.
        assert_eq!(about.content.quotes.iter().map(|quote| quote.id).collect::<Vec<_>>(), [quoted.id]);
        assert!(about.names_something());
        // All of it, with no page shown under it, and no space around it.
        assert!(about.content.whole.is_none() && about.content.previews.is_empty());
        assert_eq!(about.content, Note::about(said.trim(), &[emoji], person).content);
        // It is known by who says it: no two are taken for each other.
        assert_eq!(about.id.as_bytes(), &person.to_bytes());
        assert_ne!(Note::about("the same", &[], person).id, Note::about("the same", &[], sponsor).id);

        // Plain words name nothing.
        let plain = Note::about("just words, and https://example.com", &[], person);
        assert!(!plain.names_something());
        assert_eq!(plain.people().collect::<Vec<_>>(), [person]);
    }

    #[test]
    fn a_feed_row_cuts_a_long_note_and_its_own_view_does_not() {
        let long = "word ".repeat(FEED_NOTE_MAX_CHARS);
        let event = EventBuilder::new(Kind::TextNote, long.clone()).finalize(&Keys::generate()).unwrap();
        let shown = |note: &Note| note.content.line_chars.iter().sum::<usize>();

        assert_eq!(shown(&Note::in_full(&event)), long.trim().chars().count());
        assert_eq!(shown(&Note::from(event)), FEED_NOTE_MAX_CHARS);
    }

    #[test]
    fn a_note_is_shown_with_the_first_few_notes_it_quotes_that_are_at_hand() {
        let (me, them, friend) = (Keys::generate(), Keys::generate(), Keys::generate().public_key());
        let said = |text: String, keys: &Keys| Note::from(EventBuilder::new(Kind::TextNote, text).finalize(keys).unwrap());
        let quoted: Vec<Note> =
            (0..5).map(|number| said(format!("quoted {number} nostr:{}", friend.to_bech32().unwrap()), &them)).collect();
        let addresses: Vec<String> = quoted.iter().map(|note| format!("nostr:{}", note.id.to_bech32().unwrap())).collect();
        let note = said(format!("look {}", addresses.join(" ")), &me);
        assert_eq!(note.content.quotes.len(), 5);
        assert!(note.quoted.is_empty(), "nothing is at hand until it is looked for");

        // The second is not to be found, and the last two are more than a
        // row shows.
        let found: HashMap<EventId, Note> =
            [0, 2, 3, 4].into_iter().map(|number: usize| (quoted[number].id, quoted[number].clone())).collect();
        let note = note.with_quoted(&found);
        assert_eq!(note.quoted, [quoted[0].clone(), quoted[2].clone()]);
        assert_eq!(note.quoted(quoted[2].id), Some(&quoted[2]));
        assert_eq!(note.quoted(quoted[1].id), None);

        // Showing it takes knowing who wrote what it quotes, and whom
        // those mention.
        let people: Vec<PublicKey> = note.people().collect();
        assert_eq!(people, [me.public_key(), them.public_key(), friend, them.public_key(), friend]);
        assert_eq!(note.quoted_count(), 2);

        // And so on down: a quoted note that is shown with one it quotes.
        let third = Keys::generate();
        let inner = said("the first of them".to_string(), &third);
        let mut outer = note.clone();
        outer.quoted[0].quoted = vec![inner];
        assert_eq!(outer.quoted_count(), 3);
        assert_eq!(outer.people().nth(3), Some(third.public_key()), "after the note that quotes it, before the next");
    }

    #[test]
    fn someone_goes_by_their_profile_name_or_else_their_short_key() {
        let key = PublicKey::parse("npub180cvv07tjdrrgpa0j7j7tmnyl2yr6yr7l8j4s3evf6u64th6gkwsyjh6w6").unwrap();
        let mut profiles = HashMap::new();
        assert_eq!(display_name(&profiles, &key), "npub180cv…h6w6");

        profiles.insert(key, Profile::default());
        assert_eq!(display_name(&profiles, &key), "npub180cv…h6w6", "a profile without a name");

        profiles.insert(key, Profile { name: Some("fiatjaf".into()), ..Profile::default() });
        assert_eq!(display_name(&profiles, &key), "fiatjaf");
    }

    #[test]
    fn a_comment_answers_what_it_names_in_small_letters_under_what_it_names_in_capitals() {
        let keys = Keys::generate();
        let comment = |tags: &[&[&str]]| {
            EventBuilder::new(Kind::Comment, "said")
                .tags(tags.iter().map(|tag| Tag::parse(tag.iter().copied()).unwrap()))
                .finalize(&keys)
                .unwrap()
        };
        let (about, answered) = (id(1).to_hex(), id(2).to_hex());

        // An answer to a comment, on an event.
        let deep = comment(&[&["E", &about], &["K", "20"], &["e", &answered], &["k", "1111"]]);
        assert_eq!(reply_to(&deep), Some(ReplyTo { root: id(1), parent: id(2) }));
        assert!(Note::from(deep).is_reply());

        // On an article, named by its address: the comment answered stands
        // for the conversation.
        let on_article = comment(&[&["A", "30023:aa:herons"], &["K", "30023"], &["e", &answered], &["k", "1111"]]);
        assert_eq!(reply_to(&on_article), Some(ReplyTo { root: id(2), parent: id(2) }));

        // On a web page: nothing to name as a note, and a reply all the same.
        let on_page = comment(&[&["I", "https://example.com/"], &["K", "web"], &["i", "https://example.com/"], &["k", "web"]]);
        assert_eq!(reply_to(&on_page), None);
        let shown = Note::from(on_page);
        assert!(shown.is_reply());
        assert_eq!(shown.kind, Kind::Comment);
    }

    #[test]
    fn only_notes_and_comments_reply_to_anything() {
        let keys = Keys::generate();
        let citing = Tag::parse(["e", &id(1).to_hex()]).unwrap();
        let article = EventBuilder::new(Kind::LongFormTextNote, "# Cites a note").tag(citing.clone()).finalize(&keys).unwrap();
        let note = EventBuilder::new(Kind::TextNote, "answers one").tag(citing).finalize(&keys).unwrap();

        assert_eq!(reply_to(&article), None);
        assert!(!Note::from(article).is_reply());
        assert_eq!(reply_to(&note), Some(ReplyTo { root: id(1), parent: id(1) }));
    }

    #[test]
    fn a_profile_prefers_the_display_name_and_skips_blank_ones() {
        let name = |content: &str| Profile::from_content(content).name;
        assert_eq!(name(r#"{"name":"fiatjaf","display_name":"Fiat Jaf"}"#).as_deref(), Some("Fiat Jaf"));
        assert_eq!(name(r#"{"name":"fiatjaf","display_name":"  "}"#).as_deref(), Some("fiatjaf"));
        assert_eq!(name(r#"{"name":" padded "}"#).as_deref(), Some("padded"));
        assert_eq!(name(r#"{"about":"no name here"}"#), None);
    }

    #[test]
    fn a_profile_keeps_the_short_name_that_is_not_the_one_shown() {
        let handle = |content: &str| Profile::from_content(content).handle;
        assert_eq!(handle(r#"{"name":"fiatjaf","display_name":"Fiat Jaf"}"#).as_deref(), Some("fiatjaf"));
        // Without the sign some write before it, on one line, and no
        // longer than a short name is.
        assert_eq!(handle(r#"{"name":" @fiat\njaf ","display_name":"Fiat Jaf"}"#).as_deref(), Some("fiat jaf"));
        let long = handle(&format!(r#"{{"name":"{}","display_name":"Fiat Jaf"}}"#, "x".repeat(200))).unwrap();
        assert!(long.chars().count() <= super::HANDLE_MAX_CHARS + 1 && long.ends_with('\u{2026}'), "{long}");
        // The one shown over again says nothing, however it is written;
        // and one that is what shows is no short name beside it.
        assert_eq!(handle(r#"{"name":"reed","display_name":"Reed"}"#), None);
        assert_eq!(handle(r#"{"name":"fiatjaf"}"#), None);
        assert_eq!(handle(r#"{"name":"fiatjaf","display_name":"  "}"#), None);
        assert_eq!(handle(r#"{"display_name":"Fiat Jaf"}"#), None);
        assert_eq!(handle(r#"{"name":"@","display_name":"Fiat Jaf"}"#), None);
    }

    #[test]
    fn a_profile_picture_is_kept_only_if_it_can_be_fetched() {
        let picture = |content: &str| Profile::from_content(content).picture;
        assert_eq!(picture(r#"{"picture":" https://example.com/me.png "}"#).as_deref(), Some("https://example.com/me.png"));
        assert_eq!(picture(r#"{"picture":"http://example.com/me.png"}"#), None, "not https");
        assert_eq!(picture(r#"{"picture":"data:image/png;base64,AAAA"}"#), None);
        assert_eq!(picture(r#"{"picture":"not an address"}"#), None);
        assert_eq!(picture(r#"{"name":"nobody"}"#), None);
    }

    #[test]
    fn a_profile_banner_is_kept_as_its_picture_is() {
        let banner = |content: &str| Profile::from_content(content).banner;
        assert_eq!(banner(r#"{"banner":"https://example.com/wide.jpg"}"#).as_deref(), Some("https://example.com/wide.jpg"));
        assert_eq!(banner(r#"{"banner":"http://example.com/wide.jpg"}"#), None, "not https");
        assert_eq!(banner(r#"{"picture":"https://example.com/me.png"}"#), None);
    }

    #[test]
    fn a_profile_says_which_name_its_author_claims() {
        let nip05 = |content: &str| Profile::from_content(content).nip05;
        assert_eq!(nip05(r#"{"nip05":" ana@example.com "}"#).as_deref(), Some("ana@example.com"));
        assert_eq!(nip05(r#"{"nip05":""}"#), None);
        assert_eq!(nip05(r#"{"name":"ana"}"#), None);
    }

    #[test]
    fn a_profile_says_where_its_author_can_be_zapped() {
        let lightning = |content: &str| Profile::from_content(content).lightning;
        assert_eq!(lightning(r#"{"lud16":" ana@example.com "}"#).as_deref(), Some("ana@example.com"));
        assert_eq!(lightning(r#"{"lud16":""}"#), None);
        assert_eq!(lightning(r#"{"name":"ana"}"#), None);
    }

    #[test]
    fn a_profile_says_what_its_author_says_of_themselves_up_to_a_length() {
        let about = |content: &str| Profile::from_content(content).about;
        assert_eq!(
            about(r#"{"about":" bird watcher\nand relay operator "}"#).as_deref(),
            Some("bird watcher\nand relay operator")
        );
        assert_eq!(about(r#"{"about":"   "}"#), None);
        assert_eq!(about(r#"{"name":"ana"}"#), None);

        let long = about(&format!(r#"{{"about":"{}"}}"#, "a".repeat(ABOUT_MAX_CHARS + 50))).unwrap();
        assert_eq!(long.chars().count(), ABOUT_MAX_CHARS + 1, "cut, and marked as cut");
    }

    #[test]
    fn a_profile_website_is_kept_only_if_it_is_a_web_address() {
        let website = |content: &str| Profile::from_content(content).website.map(|website| (website.url, website.label));
        let (url, label) = website(r#"{"website":" https://www.example.com/me "}"#).unwrap();
        assert_eq!((url.as_str(), label.as_str()), ("https://www.example.com/me", "example.com/me"));
        // Written without a scheme, as people do.
        let (url, label) = website(r#"{"website":"example.com"}"#).unwrap();
        assert_eq!((url.as_str(), label.as_str()), ("https://example.com/", "example.com"));

        assert_eq!(website(r#"{"website":"javascript://example.com/%0Aalert(1)"}"#), None);
        assert_eq!(website(r#"{"website":"file:///etc/passwd"}"#), None);
        assert_eq!(website(r#"{"website":"not a website"}"#), None);
        assert_eq!(website(r#"{"website":""}"#), None);
    }

    #[test]
    fn content_that_is_not_a_profile_gives_an_empty_one() {
        assert_eq!(Profile::from_content("not json"), Profile::default());
        assert_eq!(Profile::from_content(""), Profile::default());
    }

    #[test]
    fn a_short_npub_keeps_both_ends() {
        let key = PublicKey::parse("npub180cvv07tjdrrgpa0j7j7tmnyl2yr6yr7l8j4s3evf6u64th6gkwsyjh6w6").unwrap();
        assert_eq!(short_npub(&key), "npub180cv…h6w6");
    }

    #[test]
    fn an_article_is_a_card_where_it_is_listed_and_all_it_says_where_it_is_opened() {
        let keys = Keys::generate();
        let body = "A paragraph on\ntwo lines.\n\n![a bird](https://example.com/bird.png)";
        let event = EventBuilder::new(Kind::LongFormTextNote, body)
            .tags([Tag::identifier("on-birds"), Tag::custom("title", ["On birds"])])
            .finalize(&keys)
            .unwrap();

        let listed = Note::from(event.clone());
        let article = listed.article.as_ref().unwrap();
        assert_eq!((article.title.as_str(), article.identifier.as_str(), article.whole), ("On birds", "on-birds", false));
        assert_eq!(listed.content, Content::default(), "none of what it says");
        assert_eq!(listed.reply_to, None);

        let opened = Note::in_full(&event);
        assert!(opened.article.as_ref().is_some_and(|article| article.whole));
        assert_eq!(opened.content, content::parse_article(body, &Tagged::default()));
        assert_eq!(opened.content.segments.len(), 2, "its text, and its picture where it is");

        // A note that names it is shown with it, once, when it is at hand.
        let link = ArticleLink {
            kind: event.kind,
            author: keys.public_key(),
            identifier: "on-birds".to_string(),
            relay: None,
            label: String::new(),
        };
        assert!(listed.is_article_at(&link));
        assert!(!listed.is_article_at(&ArticleLink { identifier: "another".to_string(), ..link.clone() }));
        let mut naming = Note::from(EventBuilder::new(Kind::TextNote, "see").finalize(&keys).unwrap());
        naming.content.articles = vec![link.clone()];
        assert_eq!(naming.article_named(&link), None);
        let naming = naming.with_articles(std::slice::from_ref(&listed)).with_articles(std::slice::from_ref(&listed));
        assert_eq!(naming.quoted, [listed.clone()]);
        assert_eq!(naming.article_named(&link), Some(&listed));
        // Whoever wrote it is among those the row needs to know.
        assert!(naming.people().any(|person| person == keys.public_key()));
    }

    #[test]
    fn a_profile_brings_the_emoji_its_name_and_what_it_says_are_written_with() {
        let keys = Keys::generate();
        let profile = |content: &str, tags: &[&[&str]]| {
            let tags = tags.iter().map(|tag| Tag::parse(tag.iter().copied()).unwrap());
            Profile::of(&EventBuilder::new(Kind::Metadata, content).tags(tags).finalize(&keys).unwrap())
        };
        fn emoji(shortcode: &str) -> [&str; 3] {
            ["emoji", shortcode, "https://example.com/e.png"]
        }
        let said = r#"{"name":"liminal :cat:","about":"I like :dog: and :bird:"}"#;
        let told = profile(said, &[&emoji("cat"), &emoji("dog"), &emoji("unused"), &["emoji", "bird", "not an address"]]);
        // Those it is written with, and that have a picture on the web.
        let codes: Vec<&str> = told.emoji.iter().map(|emoji| emoji.shortcode.as_str()).collect();
        assert_eq!(codes, ["cat", "dog"]);
        assert_eq!(told.name.as_deref(), Some("liminal :cat:"));
        // Where there is no room for a picture, the name goes without.
        assert_eq!(told.plain_name().as_deref(), Some("liminal"));
        let known = HashMap::from([(keys.public_key(), told)]);
        assert_eq!(display_name(&known, &keys.public_key()), "liminal");

        // One with no such tags is as it was, colons and all; and a name
        // that is nothing but an emoji is still a name.
        let plain = profile(said, &[]);
        assert_eq!((plain.emoji.len(), plain.plain_name().as_deref()), (0, Some("liminal :cat:")));
        assert_eq!(plain, Profile::from_content(said));
        let only = profile(r#"{"name":":cat:"}"#, &[&emoji("cat")]);
        assert_eq!(only.plain_name().as_deref(), Some(":cat:"));
    }
}
