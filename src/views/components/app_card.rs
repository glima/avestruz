// SPDX-License-Identifier: MIT

//! An app that says what it is on Nostr (NIP-89) where it is shown: a
//! card, where a note names it; and, on the profile of somebody who
//! recommends it, a small rounded label with its picture and its name
//! ([`app_chip`]), which shows the card under it when it is pressed.
//!
//! The card says what the app says of itself, laid out as a profile is.
//! Across its top is the picture the app gives for there, all of it, or
//! a plain band if it gives none; over the foot of that, the app's own
//! picture, round as a person's is, or a disc with its initial until
//! there is one; and beside it the app's name. Under them: who speaks
//! for it and where its website is; what it says it is; and then, each
//! as a row of small rounded labels, the sorts of thing it is, what else
//! on Nostr is of it, the kinds of event it shows, the NIPs it
//! implements, and where it runs. The kinds this client shows too are
//! set apart by what is behind them, as the sorts of thing are. A press
//! on the label of a NIP opens where that NIP is written down.
//!
//! It is as tall whatever the app says, and whether what it says is at
//! hand or not, so that a row is as tall before that is found as after:
//! its head is as tall as how wide the card is makes it, with a picture
//! there or without; each part under it has as many lines as it may at
//! the most; and what an app that says little leaves empty is at the
//! foot of the card. Of labels that do not fit their rows, the last says
//! how many more there are, and a press on it has the card show all of
//! them, and all of what the app says it is, growing down from where it
//! is; what puts that away again is then at its foot. Which cards show
//! all is each list's own (see [`Expanded`](crate::state::Expanded)),
//! and each profile's, of the one it shows.
//!
//! Until the app is found the card has what its address calls it, and
//! says that no more is known. Pressed anywhere else, it opens the app's
//! website in the browser, if it gives one.

use cosmic::Element;
use cosmic::iced::alignment::Vertical;
use cosmic::iced::widget::Stack;
use cosmic::iced::widget::text::Wrapping;
use cosmic::iced::{Alignment, Background, Border, Color, Length, mouse};
use cosmic::widget::{self, container, text};
use nostr_sdk::prelude::{Kind, PublicKey};

use crate::fl;
use crate::helpers::truncate_chars;
use crate::images::{ImageShape, ImageState, ImageStore, STRIP_ASPECT};
use crate::messages::Message;
use crate::nostr::app::{App, AppLink};
use crate::nostr::client::is_shown;
use crate::nostr::models::display_name;
use crate::views::components::avatar::avatar;
use crate::views::components::link_preview::{PREVIEW_DIM, cut_line};
use crate::views::components::note_row::{RowContext, RowSizes, line_height};
use crate::views::components::{CARD_BORDER, CARD_RADIUS, MediaPlaceholder, Picture, waiting};

/// The room between the card's edge and what it says under its head,
/// and between the parts of that.
const PADDING: f32 = 12.0;
const PART_SPACING: f32 = 6.0;

/// The room around the picture across the top of the card, between it
/// and the card's edge, and how round its corners are.
const BANNER_FRAME: f32 = 4.0;
const BANNER_RADIUS: f32 = 6.0;

/// How wide the app's picture is; how wide the ring around it is, which
/// sets it apart from the picture across the top; how much of it hangs
/// under that; and the room between it and the name.
const PICTURE_SIZE: f32 = 56.0;
const PICTURE_RING: f32 = 3.0;
const PICTURE_UNDER: f32 = 26.0;
const PICTURE_GAP: f32 = 10.0;

/// How strongly what is behind the app's picture shows: enough for a
/// picture drawn dark on nothing, or light on nothing, to be seen on
/// either theme.
const PICTURE_BACKING_ALPHA: f32 = 0.12;

/// How far under the picture across the top the app's name starts at
/// the least, and how much larger than a note's text it is.
const NAME_DROP: f32 = 3.0;
const NAME_LARGER: u16 = 2;

/// A label: the room in it around its words, the room between two in a
/// row and between two rows, and how strongly what is behind one shows,
/// plain and set apart.
const LABEL_PADDING: [f32; 2] = [2.0, 8.0];
pub(super) const LABEL_GAP: f32 = 4.0;
pub(super) const LABEL_ALPHA: f32 = 0.10;
const LABEL_APART_ALPHA: f32 = 0.28;

/// How wide a character of a label is taken to be, as a share of its
/// size: more than it is on average, so that the labels counted into a
/// row fit it.
const LABEL_CHAR_WIDTH_PER_SIZE: f32 = 0.56;

/// How wide what a row of labels is of is, in times the size it is set
/// in: room for the longest of them.
const HEADING_WIDTH_PER_SIZE: f32 = 6.5;

/// How many lines the card has at the most for what the app says it
/// is; and how many rows of labels for each thing it says of itself
/// after that, until it is asked for all of them: the sorts of thing it
/// is, what else is of it, the kinds it shows, the NIPs it implements,
/// and where it runs.
const ABOUT_LINES: f32 = 2.0;
const LABEL_ROWS: [usize; 5] = [1, 1, 2, 1, 1];

/// How much of what its address calls an app is shown, until the app
/// has said what it is called.
const CALLED_MAX_CHARS: usize = 64;

/// Where the NIP numbered `nip` is written down.
fn nip_address(nip: &str) -> String {
    format!("https://github.com/nostr-protocol/nips/blob/master/{nip}.md")
}

/// How tall a label is in a card set in `sizes`.
fn label_height(sizes: RowSizes) -> f32 {
    line_height(sizes.time()) + 2.0 * LABEL_PADDING[0]
}

/// The size the app's name is set in.
fn name_size(sizes: RowSizes) -> u16 {
    sizes.preview_title() + NAME_LARGER
}

/// How tall the picture across the top of a card `width` wide is, with
/// the room around it: all of a picture [`STRIP_ASPECT`] times as wide
/// as it is tall, as wide as the card has room for.
fn banner_height(width: f32) -> f32 {
    let across = (width - 2.0 * (CARD_BORDER + BANNER_FRAME)).max(0.0);
    across / STRIP_ASPECT as f32 + 2.0 * BANNER_FRAME
}

/// How tall what is under the picture across the top is, in the head of
/// the card: what hangs there of the app's own picture, or its name if
/// that is taller.
fn under_banner_height(sizes: RowSizes) -> f32 {
    PICTURE_UNDER.max(NAME_DROP + line_height(name_size(sizes)))
}

/// How tall what is under the head is at the most, until the card is
/// asked for all the app says: who speaks for the app, what it says it
/// is, and every row of labels there may be.
fn body_height(sizes: RowSizes) -> f32 {
    let label = label_height(sizes);
    let rows: usize = LABEL_ROWS.iter().sum();
    let between_rows = (rows - LABEL_ROWS.len()) as f32 * LABEL_GAP;
    let labels = rows as f32 * label + between_rows + (LABEL_ROWS.len() - 1) as f32 * PART_SPACING;
    PART_SPACING + label + PART_SPACING + ABOUT_LINES * line_height(sizes.preview_description()) + PART_SPACING + labels + PADDING
}

/// How tall the card of an app is in a row set in `sizes` and `width`
/// wide, whatever the app says, until it is asked for all of that.
pub fn app_card_height(sizes: RowSizes, width: f32) -> f32 {
    2.0 * CARD_BORDER + banner_height(width) + under_banner_height(sizes) + body_height(sizes)
}

/// Kinds of event that are the same to whoever reads, and what they are
/// called.
type Named = (&'static [u16], fn() -> String);

/// The kinds of event that have a name here. Every kind
/// [shown here](is_shown) is among them.
const KINDS_NAMED: [Named; 19] = [
    (&[0], || fl!("app-kind-profiles")),
    (&[1], || fl!("app-kind-notes")),
    (&[6, 16], || fl!("app-kind-reposts")),
    (&[7], || fl!("app-kind-reactions")),
    (&[4, 14], || fl!("app-kind-messages")),
    (&[20], || fl!("app-kind-pictures")),
    (&[21, 22, 34235, 34236], || fl!("app-kind-videos")),
    (&[1111], || fl!("app-kind-comments")),
    (&[5128], || fl!("app-kind-snapshots")),
    (&[9735], || fl!("app-kind-zaps")),
    (&[9802], || fl!("app-kind-highlights")),
    (&[15128, 35128], || fl!("app-kind-websites")),
    (&[30023], || fl!("app-kind-articles")),
    (&[30311], || fl!("app-kind-streams")),
    (&[30402], || fl!("app-kind-listings")),
    (&[30617], || fl!("app-kind-repository")),
    (&[33953], || fl!("app-kind-ebooks")),
    (&[34609], || fl!("app-kind-magazines")),
    (&[39731], || fl!("app-kind-issues")),
];

/// What a kind of event an app shows is called, where it is one that
/// [has a name here](KINDS_NAMED); and its number, where it is not.
fn kind_named(kind: u16) -> String {
    let named = KINDS_NAMED.iter().find(|(kinds, _)| kinds.contains(&kind));
    named.map_or_else(|| fl!("app-kind-other", kind = kind), |(_, name)| name())
}

/// What a label says, whether it is set apart from the others, and
/// where on the web a press on it leads, if anywhere.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Label {
    says: String,
    apart: bool,
    opens: Option<String>,
}

impl Label {
    /// A label that says `says` and leads nowhere, set `apart` or not.
    fn plain(says: impl Into<String>, apart: bool) -> Self {
        Self { says: says.into(), apart, opens: None }
    }
}

/// `kinds` of event as labels: each name once, in the order they come,
/// and set apart if this client shows a kind of that name.
fn kinds_as_labels(kinds: &[u16]) -> Vec<Label> {
    let mut labels: Vec<Label> = Vec::new();
    for kind in kinds {
        let (says, apart) = (kind_named(*kind), is_shown(Kind::from_u16(*kind)));
        match labels.iter_mut().find(|label| label.says == says) {
            Some(label) => label.apart |= apart,
            None => labels.push(Label::plain(says, apart)),
        }
    }
    labels
}

/// Which of the labels that are `widths` wide go on each of no more
/// than `rows` rows that are `width` wide, in their order, and how many
/// are left out. Whenever some are, the last row keeps room `more` wide
/// for what says how many.
fn flowed(widths: &[f32], width: f32, rows: usize, more: f32) -> (Vec<Vec<usize>>, usize) {
    // All of them, if they fit as they are; and if not, as many as
    // leave room after them on the last row.
    match placed(widths, width, rows, 0.0) {
        (all, 0) => (all, 0),
        _ => placed(widths, width, rows, LABEL_GAP + more),
    }
}

/// As [`flowed`], with room `kept` wide left after every label on the
/// last row but the last label of all.
fn placed(widths: &[f32], width: f32, rows: usize, kept: f32) -> (Vec<Vec<usize>>, usize) {
    let mut placed: Vec<Vec<usize>> = vec![Vec::new()];
    let mut used = 0.0;
    for (which, wide) in widths.iter().enumerate() {
        loop {
            let on_the_last = placed.len() >= rows;
            let empty = placed.last().is_none_or(Vec::is_empty);
            let start = if empty { 0.0 } else { used + LABEL_GAP };
            let kept = if on_the_last && which + 1 < widths.len() { kept } else { 0.0 };
            if start + wide + kept <= width || (empty && !on_the_last) {
                if let Some(row) = placed.last_mut() {
                    row.push(which);
                }
                used = start + wide;
                break;
            }
            if on_the_last {
                placed.retain(|row| !row.is_empty());
                return (placed, widths.len() - which);
            }
            placed.push(Vec::new());
            used = 0.0;
        }
    }
    placed.retain(|row| !row.is_empty());
    (placed, 0)
}

/// How the card is drawn: the size and the colours of its labels, and
/// whether a press on one does anything, which it does not while a menu
/// is open over the list.
#[derive(Debug, Clone, Copy)]
struct Look {
    sizes: RowSizes,
    ink: Color,
    dim: Color,
    accent: Color,
    pressed: bool,
}

/// What is behind a label `height` tall: `fill`, with ends as round as
/// the label is tall.
pub(super) fn pill(fill: Color, height: f32) -> cosmic::theme::Container<'static> {
    cosmic::theme::Container::custom(move |_theme| container::Style {
        background: Some(Background::Color(fill)),
        border: Border { radius: (height / 2.0).into(), ..Border::default() },
        ..container::Style::default()
    })
}

/// What is behind a label, set apart or not, of a card drawn in `ink`
/// with `accent` for what is set apart.
fn label_fill(apart: bool, ink: Color, accent: Color) -> Color {
    if apart { Color { a: LABEL_APART_ALPHA, ..accent } } else { Color { a: LABEL_ALPHA, ..ink } }
}

/// A label with a round picture at its start: `face`, and what it
/// `says`, set in `size`, on `fill`.
fn faced<'a>(
    face: Element<'a, Message>,
    says: String,
    size: u16,
    fill: Color,
) -> container::Container<'a, Message, cosmic::Theme> {
    let says = text(says).size(size).wrapping(Wrapping::None);
    container(widget::Row::new().push(face).push(says).spacing(LABEL_GAP).align_y(Alignment::Center))
        .padding([LABEL_PADDING[0], LABEL_PADDING[1], LABEL_PADDING[0], LABEL_PADDING[0]])
        .class(pill(fill, line_height(size) + 2.0 * LABEL_PADDING[0]))
}

/// An app somebody recommends, as it is listed on their profile: a
/// rounded label with its picture, round, and what it is called, set in
/// `size`. It is set apart if it is the one `chosen`, whose card shows;
/// and a press on it says `on_press`.
pub fn app_chip<'a>(app: &App, images: &'a ImageStore, size: u16, chosen: bool, on_press: Message) -> Element<'a, Message> {
    let theme = cosmic::theme::active();
    let (ink, accent): (Color, Color) = (theme.cosmic().on_bg_color().into(), theme.cosmic().accent_text_color().into());
    let called = app.called();
    let face = avatar(images, app.said.picture.as_deref(), &app.author, &called, line_height(size));
    let chip = faced(face, called, size, label_fill(chosen, ink, accent));
    widget::mouse_area(chip).on_press(on_press).interaction(mouse::Interaction::Pointer).into()
}

/// A small rounded label that says `says`, set apart or not; and a
/// press on it says `on_press`, if it says anything.
fn label<'a>(says: String, apart: bool, on_press: Option<Message>, look: Look) -> Element<'a, Message> {
    let fill = label_fill(apart, look.ink, look.accent);
    let label = container(text(says).size(look.sizes.time()).wrapping(Wrapping::None))
        .padding(LABEL_PADDING)
        .class(pill(fill, label_height(look.sizes)));
    match on_press.filter(|_| look.pressed) {
        Some(on_press) => widget::mouse_area(label).on_press(on_press).interaction(mouse::Interaction::Pointer).into(),
        None => label.into(),
    }
}

/// How wide a label that says `says` is taken to be.
fn label_width(says: &str, sizes: RowSizes) -> f32 {
    says.chars().count() as f32 * f32::from(sizes.time()) * LABEL_CHAR_WIDTH_PER_SIZE + 2.0 * LABEL_PADDING[1]
}

/// How the labels of a card are laid out.
#[derive(Debug, Clone, Copy)]
enum Flow<'m> {
    /// As many as there is room for, in a card this wide inside, on the
    /// rows each thing has; the last says how many more there are, and a
    /// press on it says `more`, which asks for all of them.
    Counted { width: f32, more: &'m Message },
    /// All of them, on as many rows as they take.
    All,
}

/// One thing the app says of itself: what it is (`heading`), and
/// `labels`, laid out as `flow` says on no more than `rows` rows, or on
/// as many as they take. Nothing, if the app says nothing of it.
fn labelled<'a>(heading: String, labels: Vec<Label>, rows: usize, flow: Flow<'_>, look: Look) -> Option<Element<'a, Message>> {
    if labels.is_empty() {
        return None;
    }
    let size = look.sizes.time();
    let heading_width = f32::from(size) * HEADING_WIDTH_PER_SIZE;
    let shown = |Label { says, apart, opens }: Label| label(says, apart, opens.map(Message::OpenUrl), look);
    let said: Element<'a, Message> = match flow {
        Flow::All => {
            let all = labels.into_iter().fold(widget::Row::new().spacing(LABEL_GAP), |row, label| row.push(shown(label)));
            all.wrap().vertical_spacing(LABEL_GAP).into()
        }
        Flow::Counted { width, more } => {
            let widths: Vec<f32> = labels.iter().map(|label| label_width(&label.says, look.sizes)).collect();
            let room = (width - heading_width).max(0.0);
            let (placed, left_out) = flowed(&widths, room, rows, label_width("+99", look.sizes));
            let mut labels: Vec<Option<Label>> = labels.into_iter().map(Some).collect();
            let last = placed.len().saturating_sub(1);
            let mut column = widget::Column::new().spacing(LABEL_GAP);
            for (at, row) in placed.into_iter().enumerate() {
                let mut on_the_row = widget::Row::new().spacing(LABEL_GAP);
                for which in row {
                    on_the_row = on_the_row.push_maybe(labels.get_mut(which).and_then(Option::take).map(shown));
                }
                if at == last && left_out > 0 {
                    on_the_row = on_the_row.push(label(format!("+{left_out}"), false, Some(more.clone()), look));
                }
                column = column.push(on_the_row);
            }
            column.into()
        }
    };
    let heading = text(heading).size(size).class(cosmic::theme::Text::Color(look.dim)).wrapping(Wrapping::None);
    let heading =
        container(heading).width(Length::Fixed(heading_width)).center_y(Length::Fixed(label_height(look.sizes))).clip(true);
    Some(widget::Row::new().push(heading).push(container(said).width(Length::Fill).clip(true)).into())
}

/// What is under the head of the card of the app `of`: who speaks for
/// the app and where its website is, what it says it is, and what else
/// it says of itself, if that is at hand, as `flow` says.
fn body<'a>(of: AppShown<'a>, context: RowContext<'a>, look: Look, flow: Flow<'_>) -> Element<'a, Message> {
    let sizes = look.sizes;
    let app = of.app;
    let said = app.map(|app| &app.said);

    // Who speaks for it, as a label with their picture in it, and
    // where its website is.
    let author = &of.author;
    let whose = display_name(context.profiles, author);
    let picture = context.profiles.get(author).and_then(|profile| profile.picture.as_deref());
    let face = avatar(context.images, picture, author, &whose, line_height(sizes.time()));
    let by = faced(face, fl!("app-by", name = whose.as_ref()), sizes.time(), label_fill(false, look.ink, look.accent));
    let website = said.and_then(|said| said.website.as_ref()).map(|website| {
        let website = text(website.label.as_str()).size(sizes.preview_description()).wrapping(Wrapping::None);
        cut_line(website.class(cosmic::theme::Text::Color(look.accent)))
    });
    let spoken_for = widget::Row::new()
        .push(by)
        .push_maybe(website)
        .spacing(2.0 * LABEL_GAP)
        .align_y(Alignment::Center)
        .height(Length::Fixed(label_height(sizes)));

    let about = match app {
        Some(app) => app.said.about.clone().unwrap_or_default(),
        None => fl!("app-unknown"),
    };
    let about = (!about.is_empty()).then(|| {
        let about = text(about).size(sizes.preview_description()).class(cosmic::theme::Text::Color(look.dim));
        let about = container(about.wrapping(Wrapping::WordOrGlyph)).width(Length::Fill);
        // All of it, where all is asked for; the first lines otherwise.
        match flow {
            Flow::All => about,
            Flow::Counted { .. } => about.max_height(ABOUT_LINES * line_height(sizes.preview_description())).clip(true),
        }
    });

    let mut parts = widget::Column::new().push(spoken_for).push_maybe(about).spacing(PART_SPACING);
    if let Some(app) = app {
        let nip = |nip: &String| Label { says: format!("NIP-{nip}"), apart: false, opens: Some(nip_address(nip)) };
        let said: [(String, Vec<Label>); 5] = [
            (fl!("app-categories"), app.topics.iter().map(|topic| Label::plain(topic, true)).collect()),
            (
                fl!("app-related"),
                kinds_as_labels(&app.related).into_iter().map(|label| Label { apart: false, ..label }).collect(),
            ),
            (fl!("app-handles"), kinds_as_labels(&app.kinds)),
            (fl!("app-implements"), app.nips.iter().map(nip).collect()),
            (fl!("app-available"), app.platforms.iter().map(|platform| Label::plain(platform, false)).collect()),
        ];
        for ((heading, labels), rows) in said.into_iter().zip(LABEL_ROWS) {
            parts = parts.push_maybe(labelled(heading, labels, rows, flow, look));
        }
    }
    container(parts).padding([PART_SPACING, PADDING, PADDING, PADDING]).width(Length::Fill).into()
}

/// The head of the card of the app `of`: the picture it gives for
/// across the top, all of it; its own picture over the foot of that;
/// and beside it its name, or what its address calls it.
fn head<'a>(of: AppShown<'a>, context: &RowContext<'a>, look: Look) -> Element<'a, Message> {
    let sizes = look.sizes;
    let said = of.app.map(|app| &app.said);
    // The room the picture across the top takes: as wide as the card
    // has room for, and as tall as a picture of those proportions is at
    // that width, the same whether the picture is there, is on its way,
    // or is none. It is a quiet box, which is what shows without one.
    let room = MediaPlaceholder::new(Some((STRIP_ASPECT * 1_000, 1_000)), 0.0).radius(BANNER_RADIUS);
    // And the picture in it, all of it, once it is here; a spinner,
    // while it is on its way.
    let across: Element<'a, Message> =
        match said.and_then(|said| said.banner.as_deref()).map(|banner| context.images.get(banner, ImageShape::Strip)) {
            Some(ImageState::Ready(loaded)) => {
                Stack::new().push(room).push(Picture::new(loaded).filling().radius(BANNER_RADIUS)).into()
            }
            Some(ImageState::Loading) => waiting(room),
            Some(ImageState::Failed) | None => room.into(),
        };
    let across = widget::Column::new()
        .push(container(across).padding(BANNER_FRAME))
        .push(widget::Space::new().height(Length::Fixed(under_banner_height(sizes))));

    let title: String = of.called();
    // The app's picture, with a ring of what the card stands on around
    // it; and a little of the text's colour behind it, for a picture
    // drawn on nothing to show on either theme.
    let picture = avatar(context.images, said.and_then(|said| said.picture.as_deref()), &of.author, &title, PICTURE_SIZE);
    let round = |fill: Color, across: f32| {
        cosmic::theme::Container::custom(move |_theme| container::Style {
            background: Some(Background::Color(fill)),
            border: Border { radius: (across / 2.0).into(), ..Border::default() },
            ..container::Style::default()
        })
    };
    let ground: Color = cosmic::theme::active().cosmic().bg_color().into();
    let ringed_size = PICTURE_SIZE + 2.0 * PICTURE_RING;
    let backed = container(picture).class(round(Color { a: PICTURE_BACKING_ALPHA, ..look.ink }, PICTURE_SIZE));
    let ringed = container(backed).padding(PICTURE_RING).class(round(ground, ringed_size));
    // Both at the foot of the head, whatever its height: the picture
    // over the foot of the one across the top, the name under it.
    let at_the_foot = |what: Element<'a, Message>, left: f32| {
        container(what).height(Length::Fill).align_y(Vertical::Bottom).padding([0.0, PADDING, 0.0, left])
    };
    let name = text(title).size(name_size(sizes)).font(cosmic::font::bold()).wrapping(Wrapping::None);
    let beside = PADDING - PICTURE_RING + ringed_size + PICTURE_GAP;

    Stack::new()
        .push(across)
        .push(at_the_foot(ringed.into(), PADDING - PICTURE_RING))
        .push(at_the_foot(cut_line(name), beside))
        .into()
}

/// Which app a card is of: whose it is and what they called it, and
/// what it says of itself, if that is at hand.
#[derive(Debug, Clone, Copy)]
pub struct AppShown<'a> {
    author: PublicKey,
    identifier: &'a str,
    app: Option<&'a App>,
}

impl<'a> AppShown<'a> {
    /// The app `link` names, where a note names it: what `app` says, if
    /// that is at hand.
    pub fn named(link: &'a AppLink, app: Option<&'a App>) -> Self {
        Self { author: link.address.author, identifier: &link.address.identifier, app }
    }

    /// `app`, which is at hand: one that somebody recommends.
    pub fn found(app: &'a App) -> Self {
        Self { author: app.author, identifier: &app.identifier, app: Some(app) }
    }

    /// What the app is called: what it says it is called, or what its
    /// address calls it, cut if it runs long, until it has said.
    fn called(&self) -> String {
        match self.app {
            Some(app) => app.called(),
            None => truncate_chars(self.identifier, CALLED_MAX_CHARS).into_owned(),
        }
    }
}

/// How much a card shows of what the app says, and what a press says
/// that asks for the other: all of it, or as much as a card first does.
#[derive(Debug, Clone)]
pub struct Showing {
    pub in_full: bool,
    pub toggle: Message,
}

/// The card of the app `of`, showing as much of what it says as
/// `showing` says.
pub fn app_card<'a>(of: AppShown<'a>, showing: Showing, context: &RowContext<'a>) -> Element<'a, Message> {
    let sizes = context.sizes;
    let ink: Color = cosmic::theme::active().cosmic().on_bg_color().into();
    let pressed = !context.under_a_menu();
    let look = Look { sizes, ink, dim: Color { a: PREVIEW_DIM, ..ink }, accent: context.accent, pressed };

    let context_there = *context;
    let Showing { in_full, toggle } = showing;
    let under: Element<'a, Message> = if in_full {
        // All of it, on as many rows as it takes; and under it, what
        // puts it away again.
        let less = label(fl!("app-show-less"), false, Some(toggle), look);
        let less = container(less).padding([0.0, PADDING, PADDING, PADDING]);
        widget::Column::new().push(body(of, context_there, look, Flow::All)).push(less).into()
    } else {
        // As much as a card first shows, in the room it has for that:
        // how many labels a row has room for is told by how wide the
        // card is, which is known once it is laid out.
        let counted = widget::responsive(move |room| {
            let flow = Flow::Counted { width: (room.width - 2.0 * PADDING).max(0.0), more: &toggle };
            container(body(of, context_there, look, flow)).height(Length::Fill).clip(true).into()
        });
        container(counted).width(Length::Fill).height(Length::Fixed(body_height(sizes))).into()
    };
    let inside = widget::Column::new().push(head(of, context, look)).push(under);
    // The card of any other, on what the rows stand on: what rings the
    // app's own picture is of that, in a row that is marked too.
    let on_the_ground = cosmic::theme::Container::custom(|theme| container::Style {
        background: Some(Background::Color(theme.cosmic().bg_color().into())),
        border: Border { color: theme.cosmic().bg_divider().into(), width: CARD_BORDER, radius: CARD_RADIUS.into() },
        ..container::Style::default()
    });
    let card = container(inside).padding(CARD_BORDER).width(Length::Fill).clip(true).class(on_the_ground);
    match of.app.and_then(|app| app.said.website.as_ref()) {
        Some(website) if pressed => widget::mouse_area(card)
            .on_press(Message::OpenUrl(website.url.clone()))
            .interaction(mouse::Interaction::Pointer)
            .into(),
        _ => card.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{LABEL_GAP, app_chip, flowed, kind_named, kinds_as_labels};
    use crate::images::ImageStore;
    use crate::messages::Message;
    use crate::nostr::app::App;
    use crate::nostr::client::is_shown;
    use cosmic::iced::core::{Event, Point, Size, clipboard, mouse};
    use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
    use nostr_sdk::prelude::{EventBuilder, FinalizeEvent, Keys, Kind, Tag};

    #[test]
    fn an_app_somebody_recommends_is_a_label_that_says_which_it_is_when_pressed() {
        let maker = Keys::generate();
        let app = |called: &str, said: &str| {
            let event = EventBuilder::new(Kind::Custom(31990), said).tag(Tag::identifier(called)).finalize(&maker).unwrap();
            App::of(&event).unwrap()
        };
        // One that says what it is called, and one known by what its
        // address calls it.
        let apps = [app("reader", r#"{"name":"Reader"}"#), app("player", "")];
        assert_eq!(apps.iter().map(App::called).collect::<Vec<_>>(), ["Reader", "player"]);
        let images = ImageStore::new(1_000_000).0;
        let person = maker.public_key();
        let chips = apps.iter().enumerate().fold(cosmic::widget::Row::new().spacing(6), |chips, (which, app)| {
            chips.push(app_chip(app, &images, 13, which == 0, Message::ShowRecommendedApp(person, which)))
        });
        let mut renderer = crate::views::components::testing::renderer();
        let mut interface = UserInterface::build(chips, Size::new(400.0, 40.0), Cache::new(), &mut renderer);
        let mut pressed = Vec::new();
        for x in (0..400).step_by(4) {
            let point = Point::new(x as f32, 10.0);
            for event in [
                mouse::Event::CursorMoved { position: point },
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                let _ = interface.update(
                    &[Event::Mouse(event)],
                    mouse::Cursor::Available(point),
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut pressed,
                );
            }
        }
        // Each says which it is, in the order they stand in, and beside
        // them nothing is said.
        let mut which: Vec<usize> = pressed
            .iter()
            .filter_map(|message| match message {
                Message::ShowRecommendedApp(of, which) if *of == person => Some(*which),
                _ => None,
            })
            .collect();
        assert_eq!(which.len(), pressed.len(), "{pressed:?}");
        assert!(which.is_sorted(), "{which:?}");
        which.dedup();
        assert_eq!(which, [0, 1]);
    }

    #[test]
    fn labels_go_on_the_rows_there_are_and_the_rest_are_counted() {
        let ten = [10.0; 6];
        // All of them, where there is room: on one row, or on two.
        assert_eq!(flowed(&ten, 100.0, 1, 20.0), (vec![vec![0, 1, 2, 3, 4, 5]], 0));
        let three = 3.0 * 10.0 + 2.0 * LABEL_GAP;
        assert_eq!(flowed(&ten, three, 2, 20.0), (vec![vec![0, 1, 2], vec![3, 4, 5]], 0));
        // Where there is not, the last row keeps room for what says how
        // many more there are: so it has one fewer than would fit.
        assert_eq!(flowed(&ten, three, 1, 10.0), (vec![vec![0, 1]], 4));
        assert_eq!(flowed(&[10.0; 7], three, 2, 10.0), (vec![vec![0, 1, 2], vec![3, 4]], 2));
        // One wider than a row has a row to itself, unless that is the
        // last there is; and with no room at all, all are left out.
        assert_eq!(flowed(&[50.0, 10.0], 30.0, 2, 10.0), (vec![vec![0], vec![1]], 0));
        assert_eq!(flowed(&[10.0, 50.0], 30.0, 2, 10.0), (vec![vec![0]], 1));
        assert_eq!(flowed(&ten, 0.0, 1, 10.0), (vec![], 6));
        assert_eq!(flowed(&[], 100.0, 2, 10.0), (vec![], 0));
    }

    #[test]
    fn kinds_are_named_once_and_those_shown_here_are_set_apart() {
        let labels = kinds_as_labels(&[6, 16, 1, 7, 40_000]);
        let apart: Vec<bool> = labels.iter().map(|label| label.apart).collect();
        assert_eq!(labels.len(), 4, "both sorts of repost are reposts");
        assert_eq!(apart, [true, true, false, false]);
        assert!(labels[3].says.contains("40000"));
    }

    #[test]
    fn every_kind_shown_here_has_a_name() {
        // What is shown here is known here, so it is not told by its
        // number: that is for what only another app knows.
        let unnamed: Vec<u16> = (0..=u16::MAX)
            .filter(|kind| is_shown(Kind::from_u16(*kind)))
            .filter(|kind| kind_named(*kind).contains(&kind.to_string()))
            .collect();
        assert_eq!(unnamed, [] as [u16; 0]);
        assert!(is_shown(Kind::from_u16(39731)), "as an issue of a magazine is");
    }
}
