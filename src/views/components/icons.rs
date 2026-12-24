// SPDX-License-Identifier: MIT

//! Icons embedded in the binary.

use cosmic::widget::icon;

/// The app icon. Embedded rather than looked up by name in the icon theme, so
/// it is there before the applet is installed.
const APP_ICON_SVG: &[u8] = include_bytes!("../../../resources/icon.svg");

/// The icons of a note's actions. The icon theme has none for a zap, and
/// those it has for the others don't make a set with it.
const REPLY_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/reply-symbolic.svg");
const REPOST_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/repost-symbolic.svg");
const LIKE_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/like-symbolic.svg");
const LIKED_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/liked-symbolic.svg");
const BOOKMARK_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/bookmark-symbolic.svg");
const BOOKMARKED_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/bookmarked-symbolic.svg");
const ZAP_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/zap-symbolic.svg");
const RELAYS_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/relays-symbolic.svg");
const LINK_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/link-symbolic.svg");

/// What stands before what somebody says of themselves on a profile,
/// and for the code of their key. The icon theme has neither an at
/// sign nor a code to scan.
const AT_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/at-symbolic.svg");
const CODE_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/code-symbolic.svg");

/// A bell: what the account is told of. The icon theme's are filled or
/// outlined as the theme likes, and this one goes with the others here.
const BELL_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/bell-symbolic.svg");

/// The icons of the way to the rest of a long note, and back. The icon
/// theme has arrows that go one way, and these go two.
const SHOW_MORE_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/show-more-symbolic.svg");
const SHOW_LESS_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/show-less-symbolic.svg");

/// A shield: what is kept at a distance. The icon theme has locks and
/// badges, each saying something else.
const SHIELD_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/shield-symbolic.svg");

/// A turn back and a turn on, each a thick arrow going round the
/// seconds it goes in a video that plays, as players of podcasts have
/// them. The icon theme has the two arrows of winding a tape, which say
/// neither which way round nor how far.
const SKIP_BACK_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/skip-back-symbolic.svg");
const SKIP_FORWARD_ICON_SVG: &[u8] = include_bytes!("../../../resources/icons/skip-forward-symbolic.svg");

/// An embedded icon that is drawn in whatever colour it is given.
fn symbolic(svg: &'static [u8]) -> icon::Handle {
    let mut handle = icon::from_svg_bytes(svg);
    handle.symbolic = true;
    handle
}

/// A speech bubble: answering a note.
pub fn reply_icon() -> icon::Handle {
    symbolic(REPLY_ICON_SVG)
}

/// Two arrows, each after the other: passing a note on.
pub fn repost_icon() -> icon::Handle {
    symbolic(REPOST_ICON_SVG)
}

/// A heart: in outline for a note that can be liked, filled for one that is.
pub fn like_icon(liked: bool) -> icon::Handle {
    symbolic(if liked { LIKED_ICON_SVG } else { LIKE_ICON_SVG })
}

/// An arrow going round: on, with the clock, or back, against it. The
/// number in it is how many seconds it goes, which is drawn: it is
/// [`SKIP_ON_SECONDS`](crate::video::SKIP_ON_SECONDS) and
/// [`SKIP_BACK_SECONDS`](crate::video::SKIP_BACK_SECONDS).
pub fn skip_icon(on: bool) -> icon::Handle {
    symbolic(if on { SKIP_FORWARD_ICON_SVG } else { SKIP_BACK_ICON_SVG })
}

/// A bolt of lightning: what a note was zapped.
pub fn zap_icon() -> icon::Handle {
    symbolic(ZAP_ICON_SVG)
}

/// A ribbon: in outline for a note that can be bookmarked, filled for one
/// that is.
pub fn bookmark_icon(bookmarked: bool) -> icon::Handle {
    symbolic(if bookmarked { BOOKMARKED_ICON_SVG } else { BOOKMARK_ICON_SVG })
}

/// Two links of a chain: a link to a note, to give to someone.
pub fn link_icon() -> icon::Handle {
    symbolic(LINK_ICON_SVG)
}

/// An at sign: a name at a domain.
pub fn at_icon() -> icon::Handle {
    symbolic(AT_ICON_SVG)
}

/// The corners of a QR code: somebody's key, for another device to scan.
pub fn code_icon() -> icon::Handle {
    symbolic(CODE_ICON_SVG)
}

/// Two arrowheads: pointing apart, for showing more of a long note, or at
/// each other, for showing `less` of it.
pub fn fold_icon(less: bool) -> icon::Handle {
    symbolic(if less { SHOW_LESS_ICON_SVG } else { SHOW_MORE_ICON_SVG })
}

/// A bell: the way to what the account is told of.
pub fn bell_icon() -> icon::Handle {
    symbolic(BELL_ICON_SVG)
}

/// A shield: an answer from outside the account's network.
pub fn shield_icon() -> icon::Handle {
    symbolic(SHIELD_ICON_SVG)
}

/// Two machines, one on the other: the relays a note was seen on.
pub fn relays_icon() -> icon::Handle {
    symbolic(RELAYS_ICON_SVG)
}

/// The app icon. A symbolic icon wherever it is shown: drawn in the theme's
/// foreground colour, which can be told from a dark ground and from a light
/// one, as the colour in the file cannot.
pub fn app_icon() -> icon::Handle {
    symbolic(APP_ICON_SVG)
}
