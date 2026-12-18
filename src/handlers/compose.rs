// SPDX-License-Identifier: MIT

//! Writing a note, a reply or a quote, keeping drafts, and publishing.
//!
//! A note, a reply or a quote is written in a view of its own. What is
//! written belongs to what it is written to: leaving the composer keeps the
//! text as that target's draft, and coming back finds it. The draft of a
//! new note is also written to a file whenever the composer or the popup is
//! left, so it is there after a restart.
//!
//! Cancel, beside the way to publish, leaves and keeps nothing, without
//! asking: it is what rubbing out all that was written and then leaving
//! comes to, so there is no draft after it, and the files on their way to
//! be attached are called off.
//!
//! Backspace leaves the composer as well, and may keep nothing too (see
//! [`Leaving`]). With nothing written there is
//! nothing to keep, and it leaves. With something written it asks first:
//! keep it as a draft, discard it, or go on writing.
//!
//! ```mermaid
//! flowchart TD
//!     key["Backspace, with nothing in the text for it to rub out, or with the keyboard out of the text"] --> held{"Was it held down, rubbing the text out until a moment ago?"}
//!     held -->|"yes"| nothing["Nothing: rubbing out what was written is not leaving"]
//!     held -->|"no"| written{"Is anything written, or a file on its way to be attached?"}
//!     written -->|"no"| leave["The composer is left, and there is no draft"]
//!     written -->|"yes"| ask["It asks: keep it as a draft?"]
//!     ask -->|"Enter"| keep["Left, and what was written is kept as the draft"]
//!     ask -->|"Backspace"| discard["Left, and nothing is kept: the draft is gone, and the files are called off"]
//!     ask -->|"Escape"| stay["Not left: the keyboard is back in the text"]
//! ```
//!
//! A quote is written as a note is, with the note it quotes on show under
//! the text. That note's address is put under what was written when it goes
//! out, and may be all that goes out: a quote needs nothing said.
//!
//! What is written can be looked at as it would show once it is out, in
//! place of the text: the control above the text chooses, and Ctrl+P is
//! the other of the two. It is what publishing would send, read as a row
//! reads a note and shown whole: Markdown, pictures, videos, the page it
//! links to, the people it names and the notes it quotes, which are looked
//! for as a list would look for them. The text is not written to
//! meanwhile, so what shows is what would go out; a file that gets where
//! it was going meanwhile shows too. Pressing somebody it names, or a note
//! it quotes, leaves the composer as the way back does: what was written
//! is kept.
//!
//! ```mermaid
//! flowchart LR
//!     text["The text"] -->|"Preview, Ctrl+P"| note["As a note that is not one yet"]
//!     note --> shown["Shown as a row would show it, whole"]
//!     note -->|"it quotes notes"| sought["Looked for: the store, then the relays"]
//!     sought -->|"it says the same still"| shown
//!     shown -->|"Write, Ctrl+P"| text
//!     shown -->|"Publish, Ctrl+Enter"| out["Signed and sent"]
//! ```
//!
//! A file is attached by sending it to the account's media servers and
//! putting its address in the text (see [`crate::handlers::media`]). What
//! the note says of that file goes out with it, as long as the address is
//! still in the text.
//!
//! Publishing has the account's signer sign (its key from the keyring, or
//! its remote signer) and sends to the connected relays. Until a relay has
//! taken it the text stays where it is; once one has, the note or the quote
//! shows at the top of the feed, or the reply in its place in the thread.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use cosmic::iced::widget::operation::focus;
use cosmic::prelude::*;
use cosmic::widget::segmented_button;
use cosmic::widget::text_editor::{Action, Content, Edit, Motion};
use nostr_sdk::prelude::{EventId, PublicKey, Tag};

use crate::drafts::{self, Draft};
use crate::fl;
use crate::handlers::auth::sign_error_text;
use crate::handlers::feed::no_relay_text;
use crate::helpers::unix_now;
use crate::messages::{Message, PublishFailure};
use crate::nostr::account::Signer;
use crate::nostr::blossom;
use crate::nostr::client::{NostrService, PublishError};
use crate::nostr::compose::{self, Target};
use crate::nostr::feed::Listing;
use crate::nostr::mentions;
use crate::nostr::models::Note;
use crate::state::{AppModel, Composer, Preview, ViewState};
use crate::views::compose::COMPOSE_EDITOR_ID;

/// How long after the text was last rubbed out a Backspace is still taken
/// for the one that did it, held down: longer than the gap between the
/// repeats of a held key, which come some thirty to a second, and
/// shorter than the gap between two presses made on purpose.
const RUBBING_OUT: Duration = Duration::from_millis(150);

/// What Backspace does to the composer, pressed to leave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Leaving {
    /// Leave: there is nothing to keep.
    Leave,
    /// Ask whether what was written is kept as a draft.
    Ask,
    /// Leave, and keep nothing: it was asked, and this is the answer.
    Discard,
}

impl Leaving {
    /// What Backspace does to a composer with something `written` in it
    /// or not, a file on its way to be attached to it (`attaching`) or
    /// not, and the question already `asked` or not.
    pub(crate) fn on_backspace(written: bool, attaching: bool, asked: bool) -> Self {
        match (asked, written || attaching) {
            (true, _) => Self::Discard,
            (false, true) => Self::Ask,
            (false, false) => Self::Leave,
        }
    }
}

/// Whether a Backspace pressed at `now` is one held down that has been
/// rubbing the text out, which was last changed at `rubbed`.
fn held_from_rubbing_out(rubbed: Option<Instant>, now: Instant) -> bool {
    rubbed.is_some_and(|rubbed| now.saturating_duration_since(rubbed) < RUBBING_OUT)
}

/// Have `signer` sign what is `written` as `author`'s note, or reply to
/// what `target` names, which `answered` wrote, or, if it is about a
/// passage, as a highlight of that with the text for what is said of it;
/// and send it to the relays, with `said`
/// for what it says of the files it links to. The text of a quote names
/// what it quotes already. Returns it as a row shows it.
async fn publish(
    service: NostrService,
    signer: Signer,
    author: PublicKey,
    target: Target,
    answered: Option<PublicKey>,
    written: Draft,
    said: Vec<Tag>,
) -> Result<Note, PublishFailure> {
    let parent = match target {
        // What a quote quotes is in its text.
        Target::Note | Target::Quote(_) => None,
        Target::Reply(id) => {
            let answered = answered.ok_or(PublishFailure::NoteGone)?;
            Some(service.event(id, answered).await.ok_or(PublishFailure::NoteGone)?)
        }
    };
    // About a passage from a page, it is a highlight of the page, and
    // the text what is said of it.
    let unsigned = match &written.highlighted {
        Some(highlighted) => compose::highlight(highlighted, &written.text, author),
        None => compose::build(&written.text, parent.as_ref(), author),
    }
    .tags(said);
    let event = service.sign_and_publish(&signer, author, unsigned).await.map_err(PublishFailure::Failed)?;
    Ok(service.note(event).await)
}

/// The tags a note or a comment goes out with beside those its text and
/// what it answers ask for: `said`, of the files it links to, and, if the
/// settings say to name the client (`named`), the tag that does. The look
/// at what is being written has them too, and so shows the client named
/// as the note will; a draft kept has `said` alone: the client is named
/// in what is published, when it is.
fn going_out_with(mut said: Vec<Tag>, named: bool) -> Vec<Tag> {
    if named {
        said.push(compose::client_tag());
    }
    said
}

/// What is in `composer` as it would go out: the text, without the space
/// around it, with the people it names by name named by key and what it
/// names by a bare address named as a note names it, and under the text
/// of a quote the address of the note it quotes.
fn outgoing(composer: &Composer) -> String {
    // Those it names by name, it names by key; and what it names by an
    // address alone is named as NIP-21 has it (see `nostr::mentions`).
    let text = mentions::addressed(&mentions::written_out(composer.content.text().trim(), &composer.mentions));
    match (composer.target, &composer.about) {
        (Target::Quote(_), Some(quoted)) => compose::quote(&text, quoted),
        _ => text,
    }
}

/// Where writing is in the control that chooses between it and the look
/// at how what is written would show, and where the look is.
const WRITE_TAB: u16 = 0;
const PREVIEW_TAB: u16 = 1;

/// Whether `found` is `shown`, which is being written and looked at, with
/// no fewer of the notes it quotes: what was looked for when it said
/// something else is not what it says now.
fn is_the_same_with_more(shown: &Note, found: &Note) -> bool {
    shown.content == found.content && shown.quoted_count() <= found.quoted_count()
}

/// Why an event did not go out, in the user's language.
pub(crate) fn publish_error_text(error: PublishError) -> String {
    match error {
        PublishError::Sign(error) => sign_error_text(error),
        PublishError::NoRelayReachable => no_relay_text(),
        PublishError::Refused(reason) => fl!("compose-error-refused", reason = reason),
        PublishError::Failed(error) => fl!("compose-error-failed", error = error),
    }
}

/// Why what was written did not go out, in the user's language.
fn publish_failure_text(failure: PublishFailure) -> String {
    match failure {
        PublishFailure::NoteGone => fl!("compose-error-parent-gone"),
        PublishFailure::Failed(error) => publish_error_text(error),
    }
}

impl AppModel {
    /// Whether the account can publish: someone is signed in with a key.
    pub(crate) fn can_publish(&self) -> bool {
        self.account.as_ref().is_some_and(|account| account.can_sign)
    }

    /// Open the composer on `target`, which is about `about` if it is about
    /// a note, with what was written to it before, the cursor after it, and
    /// the keyboard in the text.
    fn open_composer(&mut self, target: Target, about: Option<Note>) -> Task<cosmic::Action<Message>> {
        if !self.can_publish() {
            return Task::none();
        }
        // What was kept names people by key: by name again here, as far
        // as their names are known.
        let name_of = |person: &PublicKey| Some(self.profiles.get(person)?.plain_name()?.into_owned());
        let (written, named) = mentions::shown(self.drafts.get(target), name_of);
        let mut content = Content::with_text(&written);
        content.perform(Action::Move(Motion::DocumentEnd));
        // Whoever is followed may be named: what is known of them is at
        // hand by the time an at sign is typed.
        let follows = self.follows.clone().unwrap_or_default();
        let people = self.look_up_people(follows);
        self.composer = Some(Composer {
            target,
            about,
            content,
            publishing: false,
            error: None,
            leaving: false,
            rubbed: None,
            preview: None,
            pasting: None,
            emoji: None,
            mention: None,
            mentions: named,
            spelt: None,
            spell: None,
            highlight: self.drafts.highlighted(target).cloned(),
        });
        self.compose_tabs.activate_position(WRITE_TAB);
        self.view_state = ViewState::Compose;
        Task::batch([focus(COMPOSE_EDITOR_ID.clone()), people])
    }

    /// Writing, or looking at how what is written would show, was chosen
    /// in the control above the text: `chosen` is that choice in it.
    pub fn handle_select_compose_tab(&mut self, chosen: segmented_button::Entity) -> Task<cosmic::Action<Message>> {
        match self.compose_tabs.data::<bool>(chosen).copied() {
            Some(preview) => self.show_compose_preview(preview),
            None => Task::none(),
        }
    }

    /// Ctrl+P: the other of the two. Nothing, where nothing is being
    /// written.
    pub fn handle_toggle_compose_preview(&mut self) -> Task<cosmic::Action<Message>> {
        match &self.composer {
            // Not while it is asked what was pasted is meant as: the
            // answer is written into the text.
            Some(composer) if composer.pasting.is_some() => Task::none(),
            Some(composer) if self.view_state == ViewState::Compose => self.show_compose_preview(composer.preview.is_none()),
            _ => Task::none(),
        }
    }

    /// Show what is written as it would show once out (`preview`), or the
    /// text again, with the keyboard back in it. A video that played in
    /// what is not looked at any more is held.
    fn show_compose_preview(&mut self, preview: bool) -> Task<cosmic::Action<Message>> {
        let Some(composer) = self.composer.as_mut() else {
            return Task::none();
        };
        if preview {
            self.compose_tabs.activate_position(PREVIEW_TAB);
            return self.preview_composed();
        }
        composer.preview = None;
        self.compose_tabs.activate_position(WRITE_TAB);
        self.videos.pause();
        focus(COMPOSE_EDITOR_ID.clone())
    }

    /// Put together how what is in the composer would show, as it is now:
    /// what [`Self::handle_publish`] would send, read as a row reads a
    /// note, with what it says of the files attached to it. The note a
    /// quote is about is at hand; any other that the text names is looked
    /// for, and so is everyone it mentions.
    fn preview_composed(&mut self) -> Task<cosmic::Action<Message>> {
        let Some(author) = self.account.as_ref().map(|account| account.public_key) else {
            return Task::none();
        };
        let Some(composer) = self.composer.as_mut() else {
            return Task::none();
        };
        let text = outgoing(composer);
        let at_hand: HashMap<EventId, Note> = composer.about.iter().map(|note| (note.id, note.clone())).collect();
        let said = going_out_with(self.media.said_in(&text), self.config.name_client);
        let note = match &composer.highlight {
            Some(highlighted) => Note::highlight_being_written(highlighted, &text, &said, author, unix_now()),
            None => Note::being_written(&text, &said, author, unix_now()),
        }
        .with_quoted(&at_hand);
        composer.preview = Some(Preview::of(note.clone()));

        let people = self.look_up_people(note.people().collect());
        let quoted = match self.nostr.clone() {
            // What it quotes and names is looked for: notes, articles,
            // websites, live streams and apps.
            Some(service)
                if note.quotes_shown().next().is_some()
                    || note.articles_shown().next().is_some()
                    || note.sites_shown().next().is_some()
                    || note.streams_shown().next().is_some()
                    || note.apps_shown().next().is_some() =>
            {
                Task::perform(async move { service.quoting(note).await }, |note| {
                    cosmic::Action::App(Message::ComposePreviewed(note))
                })
            }
            _ => Task::none(),
        };
        Task::batch([people, quoted])
    }

    /// What is in the composer changed while how it would show is looked
    /// at, and not by being written to: a file attached to it got where it
    /// was going. It shows as it is now.
    pub(crate) fn preview_composed_anew(&mut self) -> Task<cosmic::Action<Message>> {
        match &self.composer {
            Some(composer) if composer.preview.is_some() => self.preview_composed(),
            _ => Task::none(),
        }
    }

    /// The notes that what is being written quotes were looked for: `note`
    /// is it with those that were found. Nothing, if it says something
    /// else by now, or is not looked at any more.
    pub fn handle_compose_previewed(&mut self, note: Note) -> Task<cosmic::Action<Message>> {
        let Some(preview) = self.composer.as_mut().and_then(|composer| composer.preview.as_mut()) else {
            return Task::none();
        };
        if !is_the_same_with_more(&preview.note, &note) {
            return Task::none();
        }
        let people = note.people().collect();
        preview.note = note;
        self.look_up_people(people)
    }

    /// Write a new note.
    pub fn handle_compose_note(&mut self) -> Task<cosmic::Action<Message>> {
        self.open_composer(Target::Note, None)
    }

    /// Write a reply to the note `id`, which is one on show.
    pub fn handle_compose_reply(&mut self, id: EventId) -> Task<cosmic::Action<Message>> {
        match self.note_at_hand(id) {
            Some(note) => self.open_composer(Target::Reply(id), Some(note)),
            None => Task::none(),
        }
    }

    /// Write a note that quotes the note `id`, which is one on show.
    pub fn handle_compose_quote(&mut self, id: EventId) -> Task<cosmic::Action<Message>> {
        self.repost_menu = None;
        self.share_menu = None;
        match self.note_at_hand(id) {
            Some(note) => self.open_composer(Target::Quote(id), Some(note)),
            None => Task::none(),
        }
    }

    /// Something was typed, selected or moved in the composer. Nothing is,
    /// while what is there is on its way out.
    pub fn handle_compose_edited(&mut self, action: Action) {
        if let Some(composer) = self.composer.as_mut().filter(|composer| !composer.publishing) {
            if action.is_edit() {
                composer.error = None;
                composer.rubbed = Some(Instant::now());
            }
            // A colon that was typed may close an emoji's short code: see
            // `handlers::completing`.
            let closed = matches!(action, Action::Edit(Edit::Insert(':')));
            // What was offered for a word is of the text as it was.
            composer.spell = None;
            composer.content.perform(action);
            self.complete_what_is_typed(closed);
        }
    }

    /// Backspace was pressed in the composer's text with nothing left in
    /// it to rub out: leave the composer (see [`Self::handle_abandon_composer`]).
    /// Not if it is the Backspace that rubbed out the last of the text,
    /// still held down: that one was rubbing out, and goes on doing
    /// nothing until it is let go.
    pub fn handle_composer_rubbed_out(&mut self) -> Task<cosmic::Action<Message>> {
        let now = Instant::now();
        match self.composer.as_mut() {
            Some(composer) if held_from_rubbing_out(composer.rubbed, now) => {
                composer.rubbed = Some(now);
                Task::none()
            }
            _ => self.handle_abandon_composer(),
        }
    }

    /// Backspace was pressed to leave the composer: with nothing in the
    /// text, or with the keyboard out of the text. With nothing written
    /// it is left, and there is no draft. With something written, it is
    /// asked whether that is kept as a draft; and pressed again once that
    /// is asked, the answer is no (see [`Leaving`]). Nothing, while what
    /// was written is on its way out.
    pub fn handle_abandon_composer(&mut self) -> Task<cosmic::Action<Message>> {
        let Some((target, written, asked)) = self
            .composer
            .as_ref()
            .filter(|composer| !composer.publishing)
            // A passage it is about is something written, as text is.
            .map(|composer| {
                let written = !composer.content.text().trim().is_empty() || composer.highlight.is_some();
                (composer.target, written, composer.leaving)
            })
        else {
            return Task::none();
        };
        let attaching = self.uploads_for(target).next().is_some();
        match Leaving::on_backspace(written, attaching, asked) {
            Leaving::Leave => self.handle_close_composer(),
            Leaving::Discard => self.handle_discard_draft(),
            Leaving::Ask => {
                if let Some(composer) = self.composer.as_mut() {
                    composer.leaving = true;
                }
                Task::none()
            }
        }
    }

    /// Leave the composer and keep nothing of what was written: its
    /// target has no draft any more, here or on the relay of this
    /// machine, and the files that were on their way to be attached to
    /// it are called off.
    pub fn handle_discard_draft(&mut self) -> Task<cosmic::Action<Message>> {
        let Some(composer) = self.composer.as_mut() else {
            return Task::none();
        };
        composer.content = Content::new();
        composer.highlight = None;
        let target = composer.target;
        let attaching: Vec<u64> = self.uploads_for(target).map(|upload| upload.id).collect();
        for upload in attaching {
            self.handle_cancel_upload(upload);
        }
        self.handle_close_composer()
    }

    /// The passage a new note is about was taken out: what is written is
    /// a note of its own again, and shows as one where that is looked at.
    pub fn handle_drop_highlight(&mut self) -> Task<cosmic::Action<Message>> {
        match self.composer.as_mut().filter(|composer| !composer.publishing) {
            Some(composer) => {
                composer.highlight = None;
                self.preview_composed_anew()
            }
            None => Task::none(),
        }
    }

    /// Not leaving the composer after all: the question is put away, and
    /// the keyboard is back in the text.
    pub fn handle_resume_composer(&mut self) -> Task<cosmic::Action<Message>> {
        match self.composer.as_mut() {
            Some(composer) => {
                composer.leaving = false;
                focus(COMPOSE_EDITOR_ID.clone())
            }
            None => Task::none(),
        }
    }

    /// Keep what is in the composer as its target's draft, and have the
    /// relay of this machine keep it.
    pub(crate) fn keep_draft(&mut self) -> Task<cosmic::Action<Message>> {
        let Some(composer) = &self.composer else {
            return Task::none();
        };
        // Kept as it would go out: who it names, by key.
        let (target, text) = (composer.target, mentions::written_out(&composer.content.text(), &composer.mentions));
        self.drafts.set_highlighted(target, composer.highlight.clone());
        self.drafts.set(target, text);
        self.send_draft(target)
    }

    /// Have the relay of this machine keep the draft for `target` as it
    /// is now, with what it says of the files it links to, unless that is
    /// how it has it. It takes the account's key: the draft is encrypted
    /// to the account and signed. Where that can't
    /// be asked for, the draft of a new note goes to its file.
    pub(crate) fn send_draft(&mut self, target: Target) -> Task<cosmic::Action<Message>> {
        let draft = self.drafts.draft(target);
        if self.drafts_kept.get(&target).is_some_and(|kept| *kept == draft)
            || (draft.is_blank() && !self.drafts_kept.contains_key(&target))
        {
            return Task::none();
        }
        let account = self.account.as_ref().filter(|account| account.can_sign).map(|account| account.public_key);
        let (Some(service), Some(account)) = (self.nostr.clone(), account) else {
            return self.save_note_draft(target);
        };
        let (signer, said) = (self.signer.clone(), self.media.said_in(&draft.text));
        Task::perform(
            async move {
                let result = service.keep_draft(&signer, account, target, &draft, &said).await;
                (draft, result)
            },
            move |(draft, result)| cosmic::Action::App(Message::DraftKept { account, target, draft, result }),
        )
    }

    /// The relay of this machine took `draft` as the draft of `account`
    /// for `target`, or didn't. Taken, the file a new note's draft used
    /// to be kept in is not needed; not taken, that file is where the
    /// draft of a new note goes, so that it is there after a restart.
    pub fn handle_draft_kept(
        &mut self,
        account: PublicKey,
        target: Target,
        draft: Draft,
        result: Result<(), String>,
    ) -> Task<cosmic::Action<Message>> {
        if self.account.as_ref().map(|account| account.public_key) != Some(account) {
            return Task::none();
        }
        match result {
            Ok(()) => {
                if draft.is_blank() {
                    self.drafts_kept.remove(&target);
                } else {
                    self.drafts_kept.insert(target, draft);
                }
                if target == Target::Note {
                    Task::future(drafts::save(self.draft_path.clone(), String::new())).discard()
                } else {
                    Task::none()
                }
            }
            Err(e) => {
                tracing::warn!("a draft could not be kept on the relay of this machine: {e}");
                self.save_note_draft(target)
            }
        }
    }

    /// Ask the relay of this machine for the account's drafts, once for
    /// an account, while the popup is open: reading them takes the key.
    pub(crate) fn load_drafts(&mut self) -> Task<cosmic::Action<Message>> {
        if self.popup.is_none() || self.drafts_asked {
            return Task::none();
        }
        let account = self.account.as_ref().filter(|account| account.can_sign).map(|account| account.public_key);
        let (Some(service), Some(account)) = (self.nostr.clone(), account) else {
            return Task::none();
        };
        self.drafts_asked = true;
        let signer = self.signer.clone();
        Task::perform(async move { service.kept_drafts(&signer, account).await }, move |result| {
            cosmic::Action::App(Message::KeptDraftsLoaded { account, result })
        })
    }

    /// The relay of this machine said which drafts of `account` it keeps.
    /// Whatever has been written since is newer.
    pub fn handle_kept_drafts_loaded(&mut self, account: PublicKey, result: Result<Vec<(Target, Draft, Vec<Tag>)>, String>) {
        if self.account.as_ref().map(|account| account.public_key) != Some(account) {
            return;
        }
        match result {
            Ok(kept) => {
                tracing::debug!("{} draft(s) kept on the relay of this machine", kept.len());
                for (target, draft, said) in kept {
                    // What it says of the files it links to is said
                    // again when it goes out.
                    for tag in said {
                        if let Some(url) = blossom::imeta_url(&tag).map(str::to_string) {
                            self.media.said.entry(url).or_insert(tag);
                        }
                    }
                    if self.drafts.draft(target).is_blank() {
                        self.drafts.set(target, draft.text.clone());
                        self.drafts.set_highlighted(target, draft.highlighted.clone());
                    }
                    self.drafts_kept.insert(target, draft);
                }
            }
            Err(e) => tracing::warn!("the drafts could not be asked of the relay of this machine: {e}"),
        }
    }

    /// Forget which drafts the relay of this machine has: the account
    /// changed, and they were its own.
    pub(crate) fn reset_kept_drafts(&mut self) {
        self.drafts_kept.clear();
        self.drafts_asked = false;
    }

    /// Write the draft of a new note to its file, if `target` is that: where
    /// it is kept when the relay of this machine can't be given it.
    fn save_note_draft(&self, target: Target) -> Task<cosmic::Action<Message>> {
        if target != Target::Note {
            return Task::none();
        }
        let (path, text) = (self.draft_path.clone(), self.drafts.get(Target::Note).to_string());
        Task::future(drafts::save(path, text)).discard()
    }

    /// The draft of a new note was read at startup. Whatever has been
    /// written since is newer.
    pub fn handle_draft_loaded(&mut self, text: String) {
        if self.drafts.get(Target::Note).is_empty() {
            self.drafts.set(Target::Note, text);
        }
    }

    /// Leave the composer for the view it was opened from, keeping what was
    /// written.
    pub fn handle_close_composer(&mut self) -> Task<cosmic::Action<Message>> {
        let kept = self.keep_draft();
        // A video that played in how it would show has nobody watching.
        if self.composer.as_ref().is_some_and(|composer| composer.preview.is_some()) {
            self.videos.pause();
        }
        self.composer = None;
        Task::batch([kept, self.show_list_view()])
    }

    /// Sign what is in the composer and send it to the relays.
    pub fn handle_publish(&mut self) -> Task<cosmic::Action<Message>> {
        let (Some(service), Some(author)) =
            (self.nostr.clone(), self.account.as_ref().filter(|account| account.can_sign).map(|account| account.public_key))
        else {
            return Task::none();
        };
        // Nor while it is asked what was pasted is meant as: what goes
        // out is what was written, all of it.
        let Some(composer) = self.composer.as_mut().filter(|composer| !composer.publishing && composer.pasting.is_none()) else {
            return Task::none();
        };
        let text = outgoing(composer);
        let target = composer.target;
        // A passage from a page is something to publish with nothing
        // said of it.
        let highlighted = composer.highlight.clone().filter(|_| target == Target::Note);
        // Not while something attached to it is still on its way.
        if (text.is_empty() && highlighted.is_none()) || self.media.uploads.iter().any(|upload| upload.target == target) {
            return Task::none();
        }
        composer.publishing = true;
        composer.error = None;
        let answered = composer.about.as_ref().map(|note| note.author);
        let (signer, said) = (self.signer.clone(), going_out_with(self.media.said_in(&text), self.config.name_client));
        let written = Draft { text, highlighted };
        Task::perform(publish(service, signer, author, target, answered, written, said), move |result| {
            cosmic::Action::App(Message::Published { target, result })
        })
    }

    /// What was written to `target` went out, or didn't.
    pub fn handle_published(&mut self, target: Target, result: Result<Note, PublishFailure>) -> Task<cosmic::Action<Message>> {
        // The composer may have been left, or opened on something else,
        // while this was on its way.
        let open = self.composer.as_ref().is_some_and(|composer| composer.target == target);
        match result {
            Ok(note) => {
                // Done with, on the relay of this machine and in the file.
                self.drafts.set(target, String::new());
                self.drafts.set_highlighted(target, None);
                let saved = Task::batch([self.send_draft(target), self.save_note_draft(target)]);
                let shown = if open {
                    self.composer = None;
                    self.show_list_view()
                } else {
                    Task::none()
                };
                Task::batch([saved, shown, self.show_published(target, note)])
            }
            Err(failure) => {
                tracing::error!("publishing failed: {failure:?}");
                let text = publish_failure_text(failure);
                match self.composer.as_mut().filter(|_| open) {
                    Some(composer) => {
                        composer.publishing = false;
                        composer.error = Some(text);
                    }
                    // The text is its target's draft still: say where
                    // something can be read.
                    None => self.error_message = Some(text),
                }
                Task::none()
            }
        }
    }

    /// Put a note that just went out where it belongs: a new note or a
    /// quote at the top of the feed, brought into view, with the notes that
    /// waited; a reply in every open thread that has the note it answers;
    /// and any of them among its author's notes, wherever their profile is
    /// open.
    fn show_published(&mut self, target: Target, note: Note) -> Task<cosmic::Action<Message>> {
        let mut people = Vec::new();
        // Lists of articles are of nothing else: what was written here
        // is no article. It goes into the list of what its author
        // posted, which is kept aside while their articles show.
        let listed = self.config.feed_mode.listing() == Listing::Notes;
        for state in self.profiles_mut().filter(|state| state.public_key == note.author) {
            let posted = if listed { Some(&mut state.notes) } else { state.notes_aside.as_mut() };
            if let Some(posted) = posted.filter(|list| list.listing == Listing::Notes) {
                people.extend(posted.feed.merge([note.clone()]));
            }
        }
        match target {
            // With the articles on show, it waits with whatever else
            // does for the feed that is kept aside.
            Target::Note | Target::Quote(_) if !listed => {
                if let Some(aside) = self.following_aside.as_mut().filter(|list| list.listing == Listing::Notes) {
                    aside.pending.add(note);
                }
                self.look_up_people(people)
            }
            // With whatever waited to be shown, at the top of the feed:
            // nothing that waits is older than what the feed shows.
            Target::Note | Target::Quote(_) => {
                self.following.pending.add(note);
                let shown = self.show_new_notes(self.following.id);
                Task::batch([shown, self.look_up_people(people)])
            }
            Target::Reply(parent) => {
                self.with_threads(|state, network, _| {
                    if state.thread.contains(parent) {
                        people.extend(state.take([note.clone()], network));
                    }
                });
                // The note answered has one more answer, wherever it shows.
                if let Some(engagement) = self.engagement.get_mut(&parent) {
                    engagement.replies += 1;
                }
                Task::batch([self.look_up_people(people), self.look_up_engagement([note.id])])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Leaving, RUBBING_OUT, going_out_with, held_from_rubbing_out, is_the_same_with_more, outgoing};
    use crate::config::Config;
    use crate::nostr::compose::{self, Target};
    use crate::nostr::mentions;
    use crate::nostr::models::Note;
    use crate::state::Composer;
    use cosmic::widget::text_editor::Content;
    use nostr_sdk::prelude::{EventId, FinalizeEvent, Keys, Tag};
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    /// A composer on `target`, about `about`, with `text` in it.
    fn composer(target: Target, about: Option<Note>, text: &str) -> Composer {
        Composer {
            target,
            about,
            content: Content::with_text(text),
            publishing: false,
            error: None,
            leaving: false,
            rubbed: None,
            preview: None,
            pasting: None,
            emoji: None,
            mention: None,
            mentions: Vec::new(),
            spelt: None,
            spell: None,
            highlight: None,
        }
    }

    #[test]
    fn the_client_is_named_only_when_the_settings_say_so() {
        // Off until it is turned on.
        assert!(!Config::default().name_client);
        let said = vec![Tag::hashtag("nostr")];

        assert_eq!(going_out_with(said.clone(), false), said);
        assert_eq!(going_out_with(said.clone(), true), [said[0].clone(), compose::client_tag()]);
        assert_eq!(going_out_with(Vec::new(), true), [compose::client_tag()]);
    }

    #[test]
    fn what_goes_out_is_the_text_without_the_space_around_it_and_a_quote_names_its_note() {
        let me = Keys::generate().public_key();
        assert_eq!(outgoing(&composer(Target::Note, None, "\n  gm\n\n")), "gm");

        let quoted = Note { id: EventId::from_byte_array([3; 32]), ..Note::being_written("gn", &[], me, 0) };
        let said = outgoing(&composer(Target::Quote(quoted.id), Some(quoted.clone()), "this "));
        let (text, address) = said.split_once('\n').expect("the address is on a line of its own");
        assert_eq!(text, "this");
        assert!(address.starts_with("nostr:nevent1"), "{address}");
        // With nothing said about it, the address is all there is.
        assert!(outgoing(&composer(Target::Quote(quoted.id), Some(quoted.clone()), "")).starts_with("nostr:nevent1"));
        // What a reply answers is in its tags, not in what it says.
        assert_eq!(outgoing(&composer(Target::Reply(quoted.id), Some(quoted), "gn to you")), "gn to you");

        // Somebody named by name goes out named by key, and is tagged.
        let friend = Keys::generate().public_key();
        let mut naming = composer(Target::Note, None, " gm @friend, and @stranger ");
        naming.mentions.push(mentions::Mentioned { written: "@friend".into(), person: friend });
        let said = outgoing(&naming);
        assert_eq!(said, format!("gm {}, and @stranger", mentions::by_key(&friend)));
        let me = Keys::generate();
        let sent = compose::build(&said, None, me.public_key()).finalize(&me).unwrap();
        assert_eq!(sent.tags.public_keys().collect::<Vec<_>>(), [friend]);

        // A note's address pasted as it is copied goes out as a quote
        // of the note, which is what the row that shows it makes of it.
        let quoted_id = EventId::from_byte_array([3; 32]);
        let pasted = nostr_sdk::prelude::ToBech32::to_bech32(&quoted_id).unwrap();
        let said = outgoing(&composer(Target::Note, None, &format!("look\n{pasted}")));
        assert_eq!(said, format!("look\nnostr:{pasted}"));
        let shown = Note::being_written(&said, &[], me.public_key(), 0);
        assert_eq!(shown.content.quotes.iter().map(|quote| quote.id).collect::<Vec<_>>(), [quoted_id]);
    }

    #[test]
    fn what_is_looked_at_takes_the_notes_found_for_it_only_while_it_says_the_same() {
        let me = Keys::generate().public_key();
        let quoted = Note { id: EventId::from_byte_array([3; 32]), ..Note::being_written("gn", &[], me, 0) };
        let said = outgoing(&composer(Target::Quote(quoted.id), Some(quoted.clone()), "this"));
        let shown = Note::being_written(&said, &[], me, 0);
        let found = shown.clone().with_quoted(&HashMap::from([(quoted.id, quoted)]));
        assert_eq!(found.quoted_count(), 1);

        assert!(is_the_same_with_more(&shown, &found), "the note it quotes was found");
        assert!(is_the_same_with_more(&found, &found), "found again, the same");
        assert!(!is_the_same_with_more(&found, &shown), "what is at hand is not given up for less");
        // It was written to meanwhile: what was found is of what it said.
        let changed = Note::being_written(&format!("{said} too"), &[], me, 0);
        assert!(!is_the_same_with_more(&changed, &found));
    }

    #[test]
    fn backspace_leaves_an_empty_composer_and_asks_before_leaving_one_with_something_in_it() {
        // Nothing written, nothing on its way: there is nothing to keep.
        assert_eq!(Leaving::on_backspace(false, false, false), Leaving::Leave);
        // Something written, or a file on its way to be attached: asked.
        assert_eq!(Leaving::on_backspace(true, false, false), Leaving::Ask);
        assert_eq!(Leaving::on_backspace(false, true, false), Leaving::Ask);
        assert_eq!(Leaving::on_backspace(true, true, false), Leaving::Ask);
        // Once asked, Backspace is the answer that keeps nothing.
        assert_eq!(Leaving::on_backspace(true, false, true), Leaving::Discard);
        assert_eq!(Leaving::on_backspace(false, true, true), Leaving::Discard);
    }

    #[test]
    fn a_backspace_held_down_to_rub_the_text_out_is_not_one_that_leaves() {
        let now = Instant::now() + Duration::from_secs(60);
        // Nothing was rubbed out: the composer was only just opened.
        assert!(!held_from_rubbing_out(None, now));
        // The text was changed a repeat of a held key ago: still held.
        assert!(held_from_rubbing_out(Some(now - Duration::from_millis(40)), now));
        assert!(held_from_rubbing_out(Some(now), now));
        // Changed a while ago: this press is one made on purpose.
        assert!(!held_from_rubbing_out(Some(now - RUBBING_OUT), now));
        assert!(!held_from_rubbing_out(Some(now - Duration::from_secs(5)), now));
        // A clock that reads earlier than it did costs nothing.
        assert!(held_from_rubbing_out(Some(now + Duration::from_millis(10)), now));
    }
}
