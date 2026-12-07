// SPDX-License-Identifier: MIT

//! Opening a note's thread, and gathering its conversation.
//!
//! A thread opens for one note: from a row of a feed, from a row of another
//! thread, or from a reference to the note in what another says. It shows at
//! once with whatever of the conversation is at hand, which is the note
//! itself when it came from a row. The event store is asked for the rest
//! and answers within the frame; the relays are asked at the same time and
//! answer when they do.
//!
//! A thread is a page: it opens over whatever is on show, and Back closes
//! it (see [`crate::handlers::navigation`]).
//!
//! An account that names a provider of trust scores has a network (see
//! [`crate::nostr::trust`]): who the provider is is found out when the
//! account is, and it is asked about those who wrote in a conversation
//! along with the conversation, each of them once. An answer from
//! outside the network shows folded, until its reader unfolds it (see
//! [`crate::nostr::thread`]).

use std::collections::HashSet;
use std::sync::Arc;

use cosmic::prelude::*;
use nostr_sdk::prelude::{EventId, PublicKey};

use crate::fl;
use crate::handlers::feed::fetch_error_text;
use crate::handlers::navigation::scroll_list_to;
use crate::messages::Message;
use crate::nostr::article::ArticleLink;
use crate::nostr::client::{FetchError, Source};
use crate::nostr::models::Note;
use crate::nostr::outbox::Whereabouts;
use crate::nostr::thread::Thread;
use crate::nostr::trust::{Asking, Network, Provider, Ranks};
use crate::state::{AppModel, Page, ThreadState, Trust, ViewState};
use crate::views::components::RowSizes;
use crate::views::thread::estimated_row_height;

/// How far down `state`'s list the focused note starts, its rows set in
/// `sizes`: nowhere, until it is known.
fn focused_offset(state: &ThreadState, sizes: RowSizes) -> f32 {
    let above = state.focused_shown().and_then(|row| state.shown.get(..row)).unwrap_or_default();
    state.heights.total(above, |row| row.id, |row, width| estimated_row_height(state, row, sizes, width))
}

impl AppModel {
    /// The note `id`, if it is at hand: in the thread, the profile, the
    /// bookmarks or the search on show, or in the feed.
    pub(crate) fn note_at_hand(&self, id: EventId) -> Option<Note> {
        let in_thread = self.thread_on_top().into_iter().flat_map(|state| state.thread.rows()).map(|row| &row.note);
        let in_profile = self.profile_on_top().into_iter().flat_map(|state| state.notes.feed.all());
        let in_bookmarks = self.bookmarks_on_top().into_iter().flat_map(|page| &page.notes.notes);
        let in_search = self.search_on_top().into_iter().flat_map(|page| &page.notes);
        let told = self.notifications.list.notes();
        let at_hand =
            in_thread.chain(in_profile).chain(in_bookmarks).chain(in_search).chain(told).chain(self.following.feed.all());
        // The note itself: not as somebody reposted it, which is how a
        // list of what they posted has it.
        at_hand.into_iter().find(|note| note.id == id).cloned().map(Note::itself)
    }

    /// Whether the thread of the note `focused` is the one on show.
    fn thread_on_show(&self, focused: EventId) -> bool {
        self.view_state == ViewState::Page && self.thread_on_top().is_some_and(|state| state.thread.focused() == focused)
    }

    /// Show the thread of the note `id`, over whatever is on show now.
    /// `whereabouts` is where the note may be if the account's own relays
    /// don't have it, as whatever named it said.
    pub fn handle_open_thread(&mut self, id: EventId, whereabouts: Whereabouts) -> Task<cosmic::Action<Message>> {
        let Some(service) = self.nostr.clone() else {
            return Task::none();
        };
        if self.thread_on_show(id) {
            return Task::none();
        }
        let thread = Thread::new(id, self.note_at_hand(id));
        let opened = self.open_page(Page::Thread(Box::new(ThreadState::new(thread))));

        // With a provider of trust scores, it is asked about those who
        // wrote in the conversation before any of it is shown: what an
        // answer is shown as depends on it (see [`crate::nostr::thread`]).
        let asking = self.trust.provider.clone().map(|provider| {
            Arc::new(Asking {
                provider,
                me: self.account.as_ref().map(|account| account.public_key),
                follows: self.follows.iter().flatten().copied().collect(),
                ranks: self.trust.ranks.clone(),
            })
        });
        let ask = |source: Source| {
            let (service, whereabouts, asking) = (service.clone(), whereabouts.clone(), asking.clone());
            let asked = async move { service.thread_with_ranks(source, id, &whereabouts, asking.as_deref()).await };
            Task::perform(asked, move |(result, ranks)| {
                cosmic::Action::App(Message::ThreadLoaded { focused: id, source, result, ranks })
            })
        };
        Task::batch([opened, ask(Source::Store), ask(Source::Relays)])
    }

    /// A note names an article that was not at hand when its row was put
    /// together, and the link that stands for it was pressed: look for
    /// it where its address says it may be, and show it once it is found.
    pub fn handle_open_article(&mut self, link: ArticleLink) -> Task<cosmic::Action<Message>> {
        let Some(service) = self.nostr.clone() else {
            return Task::none();
        };
        Task::perform(async move { service.article(link).await.map(|event| event.id) }, |found| {
            cosmic::Action::App(Message::ArticleFound(found))
        })
    }

    /// The article that was looked for was found, as the event `found`,
    /// which the store has now: show it, as the note a thread is for. Or
    /// it was not, which is said.
    pub fn handle_article_found(&mut self, found: Option<EventId>) -> Task<cosmic::Action<Message>> {
        match found {
            Some(id) => self.handle_open_thread(id, Whereabouts::default()),
            None => {
                self.error_message = Some(fl!("article-not-found"));
                Task::none()
            }
        }
    }

    /// The conversation around a thread's note came from the store or from
    /// the relays (or didn't), with what the account's provider of trust
    /// scores says of those who wrote in it. It goes to every open thread
    /// of that note.
    pub fn handle_thread_loaded(
        &mut self,
        focused: EventId,
        source: Source,
        result: Result<Vec<Note>, FetchError>,
        ranks: Ranks,
    ) -> Task<cosmic::Action<Message>> {
        let on_show = self.thread_on_show(focused);
        let row_before = self.thread_on_top().and_then(ThreadState::focused_shown);
        let learned = !ranks.is_empty();
        if learned {
            tracing::info!(
                "thread: {} of those who wrote in it asked about ({source:?}), {} of them outside the network",
                ranks.len(),
                ranks.outside()
            );
        }
        self.trust.ranks.extend(ranks);

        let notes = match result {
            Ok(notes) => {
                tracing::info!("thread: {} note(s) from {source:?}", notes.len());
                notes
            }
            Err(e) => {
                tracing::error!("thread could not be fetched from {source:?}: {e:?}");
                self.error_message = Some(fetch_error_text(e));
                Vec::new()
            }
        };
        let mut people = Vec::new();
        self.with_threads(|state, network, _| {
            if state.thread.focused() == focused {
                // Before it is shown anew: what was kept back for the
                // relays to answer is kept back no longer.
                if source == Source::Relays {
                    state.loading = false;
                }
                people.extend(state.take(notes.iter().cloned(), network));
            }
        });
        let ids: Vec<EventId> = notes.iter().map(|note| note.id).collect();
        let looked_up = Task::batch([self.look_up_people(people), self.look_up_engagement(ids)]);

        // Notes that came in above the focused one pushed it down, perhaps
        // out of view: bring it back to the top. When nothing above it
        // changed, the list stays where the reader has it.
        let row_after = self.thread_on_top().and_then(ThreadState::focused_shown);
        let anchored = match self.thread_on_top() {
            Some(state) if on_show && row_after != row_before => {
                scroll_list_to(focused_offset(state, RowSizes::new(self.config.note_text_size())))
            }
            _ => Task::none(),
        };
        // What was learned of who wrote here goes for what the account
        // is told of, too.
        let judged = if learned { self.judge_notifications() } else { Task::none() };
        Task::batch([looked_up, anchored, judged])
    }

    /// Every open thread, to be changed as the account's network has it
    /// now: `each` is given the thread, the network, and whether the
    /// thread is the page opened last.
    pub(crate) fn with_threads(&mut self, mut each: impl FnMut(&mut ThreadState, &Network<'_>, bool)) {
        let follows: HashSet<PublicKey> = self.follows.iter().flatten().copied().collect();
        let network = Network {
            me: self.account.as_ref().map(|account| account.public_key),
            follows: &follows,
            ranks: self.trust.provider.as_ref().map(|_| &self.trust.ranks),
        };
        let last = self.pages.len().saturating_sub(1);
        for (at, page) in self.pages.iter_mut().enumerate() {
            if let Page::Thread(state) = page {
                each(state, &network, at == last);
            }
        }
    }

    /// The folded note `id` was clicked, in the thread or among the
    /// notifications on show, or opened from the keyboard: show it in
    /// full. Nothing is scrolled: its row grows down from where it is,
    /// in a thread with the answers to it under it.
    pub fn handle_show_reply(&mut self, id: EventId) {
        if self.view_state != ViewState::Page {
            return;
        }
        if matches!(self.pages.last(), Some(Page::Notifications(_))) {
            if self.notifications.list.unfold(id) {
                self.measure_notifications_anew(&[id]);
            }
            return;
        }
        self.with_threads(|state, network, on_top| {
            if on_top {
                state.unfold(id, network);
            }
        });
    }

    /// Find out who works out trust scores for the account, if somebody
    /// does: from the store now, and from the relays after.
    pub(crate) fn load_trust_provider(&mut self) -> Task<cosmic::Action<Message>> {
        let (Some(service), Some(account)) = (self.nostr.clone(), self.account.as_ref().map(|account| account.public_key)) else {
            return Task::none();
        };
        let ask = |source: Source| {
            let service = service.clone();
            Task::perform(async move { service.trust_provider(account, source).await }, move |result| {
                cosmic::Action::App(Message::TrustProviderLoaded { account, source, result })
            })
        };
        Task::batch([ask(Source::Store), ask(Source::Relays)])
    }

    /// Who works out trust scores for `account` was read from the store,
    /// or came back from the relays: kept, if that is still the account.
    /// What another provider said is another's word, and let go of.
    ///
    /// Threads that are open stay as they are: what they show changes
    /// when they do. What the account is told of is shown by it from
    /// now on (see [`Self::judge_notifications`]).
    pub fn handle_trust_provider_loaded(
        &mut self,
        account: PublicKey,
        source: Source,
        result: Result<Option<Provider>, FetchError>,
    ) -> Task<cosmic::Action<Message>> {
        if self.account.as_ref().is_none_or(|signed_in| signed_in.public_key != account) {
            return Task::none();
        }
        match result {
            Ok(provider) => {
                if provider != self.trust.provider {
                    match &provider {
                        Some(Provider { relay, .. }) => tracing::info!("trust scores are asked of {relay} ({source:?})"),
                        None => tracing::info!("the account names no provider of trust scores ({source:?})"),
                    }
                    self.trust = Trust { known: true, provider, ranks: Ranks::default() };
                    // What another provider was asked is not this one's answer.
                    self.notifications.asking.clear();
                    self.notifications.answered.clear();
                }
            }
            Err(e) => tracing::warn!("the account's provider of trust scores could not be asked for: {e:?}"),
        }
        // Known, one way or the other: nothing waits for it any longer.
        self.trust.known = true;
        self.judge_notifications()
    }
}
