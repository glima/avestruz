// SPDX-License-Identifier: MIT

//! Fetching from the web: the one client everything is fetched with, and
//! the one way of fetching.
//!
//! Every address comes from whoever wrote a profile or a note. Only `https`
//! is fetched, redirects included; nothing waits longer than
//! [`FETCH_TIMEOUT`]; and no more is read than the caller is ready to keep,
//! so a hostile address costs a refused request at worst. Of a web page
//! only the head is read, and that only if the server calls it a page.
//!
//! Videos are the one thing fetched that is not fetched here: see
//! [`crate::video`].

use std::time::Duration;

use crate::partial::Sent;

/// How long anything gets to arrive.
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);

/// Name the TLS crypto provider for every connection, relays and pictures
/// alike, before any is made: ring. Named, rather than left to rustls to
/// work out from which crate features happen to be on: with two
/// providers compiled in it can't, and panics at the first connection
/// instead. Naming it again changes nothing.
///
/// rustls calls ring deprecated since 0.23.48, for having no
/// post-quantum key exchange, and would have aws-lc-rs instead. It stays
/// ring for now: `nostr-sdk` 0.45 compiles ring in whatever it is asked
/// for, so aws-lc-rs would be a second crypto library in the binary and
/// not a replacement. That is the one thing allowed here.
pub fn name_tls_provider() {
    #[allow(deprecated)]
    let ring = rustls::crypto::ring::default_provider();
    let _ = ring.install_default();
}

/// The HTTP client: `https` only, redirects included, and never waiting
/// longer than [`FETCH_TIMEOUT`].
pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .https_only(true)
        .timeout(FETCH_TIMEOUT)
        .user_agent(concat!("avestruz/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_default()
}

/// Why something could not be fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unfetched {
    /// What went wrong, for the journal.
    pub reason: String,
    /// Whether it may be there for the asking later: nobody answered, or
    /// whoever did could not just then. Not where the answer was no, or
    /// was more than is kept, or the address is none that is fetched.
    pub passing: bool,
}

impl Unfetched {
    /// What was there is of no use, and will be none the next time: too
    /// much of it, or not what it was asked for as.
    pub fn for_good(reason: impl Into<String>) -> Self {
        Self { reason: reason.into(), passing: false }
    }
}

/// Whether a server that answers `status` may answer otherwise later: it
/// failed (5xx), or it asks to be asked again (408, 425, 429). Any other
/// refusal is its answer.
fn status_passes(status: reqwest::StatusCode) -> bool {
    status.is_server_error() || matches!(status.as_u16(), 408 | 425 | 429)
}

/// Why `error` kept something from being fetched, and whether that may
/// pass: an address that is not fetched, or a chain of redirects without
/// end, will be the same the next time; a server that was not reached,
/// or an answer that broke off, may not be.
fn unfetched(error: &reqwest::Error) -> Unfetched {
    let passing = match error.status() {
        Some(status) => status_passes(status),
        None => !error.is_builder() && !error.is_redirect(),
    };
    Unfetched { reason: error.to_string(), passing }
}

/// How long the system is given to say whether a name is that of a
/// host. It was asked a moment before, by whatever failed to reach that
/// host, and knows.
const NAME_WAIT: Duration = Duration::from_secs(5);

/// Whether the host `url` names is none: the system, asked for its
/// address, says that nothing goes by that name, or nothing that has an
/// address. Not where it could not find out, as with no network, nor
/// where it was not heard from in time: only a no is one.
pub async fn names_no_host(url: &str) -> bool {
    let Some(host) = reqwest::Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_string)) else {
        return false;
    };
    let asked = tokio::task::spawn_blocking(move || dns_lookup::lookup_host(&host).map(drop));
    match tokio::time::timeout(NAME_WAIT, asked).await {
        Ok(Ok(Err(why))) => is_no_host(why.kind()),
        _ => false,
    }
}

/// Whether a lookup that failed as `kind` says that there is no such
/// host, and not that it could not be found out.
fn is_no_host(kind: dns_lookup::LookupErrorKind) -> bool {
    use dns_lookup::LookupErrorKind::{NoData, NoName};
    matches!(kind, NoName | NoData)
}

/// What is at `url`, if it answers with success and is no more than
/// `max_bytes` long.
pub async fn get(http: &reqwest::Client, url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    get_or_why(http, url, max_bytes).await.map_err(|why| why.reason)
}

/// As [`get`], saying of what could not be fetched whether that may pass.
pub async fn get_or_why(http: &reqwest::Client, url: &str, max_bytes: usize) -> Result<Vec<u8>, Unfetched> {
    let response = http.get(url).send().await.map_err(|e| unfetched(&e))?;
    read_or_why(response, max_bytes).await
}

/// As [`get_or_why`], asked as a page at `origin` asks: of a host that
/// answers only what is asked from there, and tells by the `Origin` the
/// question comes with.
pub async fn get_from_or_why(http: &reqwest::Client, url: &str, origin: &str, max_bytes: usize) -> Result<Vec<u8>, Unfetched> {
    let response = http.get(url).header(reqwest::header::ORIGIN, origin).send().await.map_err(|e| unfetched(&e))?;
    read_or_why(response, max_bytes).await
}

/// What `url` answers when it is sent `asked`, which is JSON, if it
/// answers with success and with no more than `max_bytes`: what is asked
/// of an interface that is asked so, and not by its address alone.
pub async fn post_json_or_why(http: &reqwest::Client, url: &str, asked: String, max_bytes: usize) -> Result<Vec<u8>, Unfetched> {
    let sent = http.post(url).header(reqwest::header::CONTENT_TYPE, "application/json").body(asked);
    let response = sent.send().await.map_err(|e| unfetched(&e))?;
    read_or_why(response, max_bytes).await
}

/// The bytes of what is at `url` from `first` to `last`, both counted,
/// as its host sends them when it is asked for that range (see
/// [`crate::partial`]). A host that does not answer for ranges sends the
/// file from its start: of that, `most` bytes are read at the most, and
/// no more is waited for.
pub async fn get_range(http: &reqwest::Client, url: &str, first: u64, last: u64, most: u64) -> Result<Sent, Unfetched> {
    use reqwest::header::{CONTENT_RANGE, RANGE};
    let asked = http.get(url).header(RANGE, format!("bytes={first}-{last}"));
    let mut response = asked.send().await.map_err(|e| unfetched(&e))?.error_for_status().map_err(|e| unfetched(&e))?;
    let ranged = response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    let total = if ranged {
        // `bytes 0-65535/1234567`: from where, to where, of how many.
        let said = response.headers().get(CONTENT_RANGE).and_then(|said| said.to_str().ok()).unwrap_or_default();
        let (range, total) = said.trim().strip_prefix("bytes ").and_then(|said| said.split_once('/')).unwrap_or_default();
        if range.split('-').next().and_then(|from| from.trim().parse::<u64>().ok()) != Some(first) {
            return Err(Unfetched::for_good("its host sent another range than the one asked for"));
        }
        total.trim().parse::<u64>().ok()
    } else {
        response.content_length()
    };
    let wanted = if ranged { last.saturating_sub(first).saturating_add(1) } else { most };
    let wanted = usize::try_from(wanted).unwrap_or(usize::MAX);
    let mut bytes = Vec::new();
    let mut ended = false;
    while bytes.len() < wanted {
        match response.chunk().await.map_err(|e| unfetched(&e))? {
            Some(chunk) => bytes.extend_from_slice(chunk.get(..chunk.len().min(wanted - bytes.len())).unwrap_or_default()),
            None => {
                ended = true;
                break;
            }
        }
    }
    // One that ended is as long as what came of it.
    let total = if !ranged && ended { Some(bytes.len() as u64) } else { total };
    Ok(Sent { bytes, total, ranged })
}

/// As [`get`], of an address that has to answer for itself: what came from
/// anywhere it sent the request on to is refused.
pub async fn get_in_place(http: &reqwest::Client, url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let response = http.get(url).send().await.map_err(|e| e.to_string())?;
    if response.url().as_str() != url {
        return Err("redirected".to_string());
    }
    read(response, max_bytes).await
}

/// What `response` carries, if it is a success and no more than `max_bytes`
/// long.
async fn read(response: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>, String> {
    read_or_why(response, max_bytes).await.map_err(|why| why.reason)
}

/// As [`read`], saying of what could not be read whether that may pass.
async fn read_or_why(response: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>, Unfetched> {
    let mut response = response.error_for_status().map_err(|e| unfetched(&e))?;
    if response.content_length().is_some_and(|length| length > max_bytes as u64) {
        return Err(Unfetched::for_good(format!("larger than {max_bytes} bytes")));
    }

    // A server may not say how much it will send, or may say less than it
    // does: count what arrives.
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| unfetched(&e))? {
        if bytes.len() + chunk.len() > max_bytes {
            return Err(Unfetched::for_good(format!("larger than {max_bytes} bytes")));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// What `url` answers when it is asked for `accept`, up to `max_bytes`:
/// a relay's account of itself, say, which is at the relay's own address
/// for whoever asks for that and not for a page.
pub async fn get_as(http: &reqwest::Client, url: &str, accept: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let response = http.get(url).header(reqwest::header::ACCEPT, accept).send().await.map_err(|e| e.to_string())?;
    let response = response.error_for_status().map_err(|e| e.to_string())?;
    read(response, max_bytes).await
}

/// The head of a web page: where it was found, after whatever redirects,
/// and its bytes as far as they were read.
pub struct PageHead {
    pub url: reqwest::Url,
    pub bytes: Vec<u8>,
}

/// What a link turned out to be, asked for as a web page.
pub enum Linked {
    /// A page: its head.
    Page(PageHead),
    /// A video, as its server calls it. None of it was read.
    Video,
}

/// The media type in what a server calls `content_type`, without what
/// follows it.
fn media_type(content_type: &str) -> &str {
    content_type.split(';').next().unwrap_or_default().trim()
}

/// Whether what a server calls `content_type` is a web page.
fn is_html(content_type: &str) -> bool {
    let kind = media_type(content_type);
    kind.eq_ignore_ascii_case("text/html") || kind.eq_ignore_ascii_case("application/xhtml+xml")
}

/// Whether what a server, or a note, calls `content_type` is of the
/// `family` of types it names before the slash: `video/`, `audio/`.
fn is_of(content_type: &str, family: &str) -> bool {
    media_type(content_type).get(..family.len()).is_some_and(|start| start.eq_ignore_ascii_case(family))
}

/// Whether what a server, or a note, calls `content_type` is a video.
pub fn is_video(content_type: &str) -> bool {
    is_of(content_type, "video/")
}

/// Whether what a note calls `content_type` is a picture.
pub fn is_image(content_type: &str) -> bool {
    is_of(content_type, "image/")
}

/// Whether what a note calls `content_type` is sound alone.
pub fn is_audio(content_type: &str) -> bool {
    is_of(content_type, "audio/")
}

/// Where the head of a page ends in `bytes`, looking from `from` on: at the
/// tag that closes it, or the one that opens the body.
fn head_end(bytes: &[u8], from: usize) -> Option<usize> {
    const ENDS: [&[u8]; 2] = [b"</head", b"<body"];
    (from..bytes.len())
        .find(|&at| ENDS.iter().any(|end| bytes.get(at..at + end.len()).is_some_and(|tag| tag.eq_ignore_ascii_case(end))))
}

/// The head of the web page at `url`: what it sends until its head ends,
/// and `max_bytes` of it at most. Unlike [`get`], a page longer than that
/// is no error: the rest is left unread. What the server doesn't call a
/// web page is refused before any of it is read; if it calls it a video,
/// that is the answer. Of what could not be fetched it says whether that
/// may pass, as [`get_or_why`] does.
pub async fn get_page_head(http: &reqwest::Client, url: &str, max_bytes: usize) -> Result<Linked, Unfetched> {
    let response = http.get(url).header(reqwest::header::ACCEPT, "text/html").send().await.map_err(|e| unfetched(&e))?;
    let mut response = response.error_for_status().map_err(|e| unfetched(&e))?;
    let content_type = response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|value| value.to_str().ok());
    if content_type.is_some_and(is_video) {
        return Ok(Linked::Video);
    }
    if !content_type.is_some_and(is_html) {
        return Err(Unfetched::for_good(format!("not a web page: {}", content_type.unwrap_or("of no kind it names"))));
    }

    let url = response.url().clone();
    let mut bytes = Vec::new();
    while bytes.len() < max_bytes {
        let Some(chunk) = response.chunk().await.map_err(|e| unfetched(&e))? else {
            break;
        };
        // A tag may lie across two chunks: look again from a little before
        // the new one.
        let from = bytes.len().saturating_sub(8);
        let room = max_bytes - bytes.len();
        bytes.extend(chunk.iter().take(room));
        if let Some(end) = head_end(&bytes, from) {
            bytes.truncate(end);
            break;
        }
    }
    Ok(Linked::Page(PageHead { url, bytes }))
}

#[cfg(test)]
mod tests {
    use super::{
        client, get_or_why, head_end, is_audio, is_html, is_no_host, is_video, name_tls_provider, names_no_host, status_passes,
    };
    use reqwest::StatusCode;

    #[test]
    fn what_nobody_answered_for_may_be_there_later_and_what_is_not_fetched_will_not() {
        name_tls_provider();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let http = client();
            // Nothing listens there: nobody answered.
            let unreached = get_or_why(&http, "https://127.0.0.1:9/picture.jpg", 1_000).await.unwrap_err();
            assert!(unreached.passing, "{}", unreached.reason);
            // Not `https`: not fetched, now or later.
            let refused = get_or_why(&http, "http://127.0.0.1:9/picture.jpg", 1_000).await.unwrap_err();
            assert!(!refused.passing, "{}", refused.reason);
        });
    }

    #[test]
    fn a_server_that_failed_may_answer_later_and_one_that_said_no_has_answered() {
        for failed in [500, 502, 503, 504, 408, 425, 429] {
            assert!(status_passes(StatusCode::from_u16(failed).unwrap()), "{failed}");
        }
        for said_no in [400, 401, 403, 404, 410, 451] {
            assert!(!status_passes(StatusCode::from_u16(said_no).unwrap()), "{said_no}");
        }
    }

    #[test]
    fn a_web_page_is_what_the_server_calls_one() {
        assert!(is_html("text/html"));
        assert!(is_html("Text/HTML; charset=utf-8"));
        assert!(is_html("application/xhtml+xml"));
        for other in ["application/pdf", "video/mp4", "text/plain", "application/json", ""] {
            assert!(!is_html(other), "{other}");
        }
    }

    #[test]
    fn sound_is_what_the_note_calls_sound() {
        for sound in ["audio/mpeg", "Audio/Ogg; codecs=opus", " audio/mp4 "] {
            assert!(is_audio(sound), "{sound}");
        }
        for other in ["video/mp4", "application/ogg", "audio", ""] {
            assert!(!is_audio(other), "{other}");
        }
    }

    #[test]
    fn a_video_is_what_the_server_calls_one() {
        for video in ["video/mp4", "Video/WebM; codecs=vp9", " video/quicktime "] {
            assert!(is_video(video), "{video}");
        }
        for other in ["text/html", "application/octet-stream", "audio/mpeg", "image/gif", "video", ""] {
            assert!(!is_video(other), "{other}");
        }
    }

    #[test]
    fn the_head_of_a_page_ends_where_it_closes_or_the_body_opens() {
        let page = b"<html><head><title>a</title></HEAD><body>text</body>";
        assert_eq!(head_end(page, 0), Some(28));
        assert_eq!(head_end(b"<title>a</title><BODY class=x>", 0), Some(16), "a head that is never closed");
        assert_eq!(head_end(b"<html><head><title>a</title><meta", 0), None, "not there yet");
        // Looked for from where the last look left off, less a tag's length.
        assert_eq!(head_end(page, 28), Some(28));
        assert_eq!(head_end(page, 29), Some(35), "the body, having missed the end of the head");
    }

    #[test]
    fn one_tls_provider_is_compiled_in() {
        // ring, which is the one named, and not aws-lc-rs beside it: that
        // is what a dependency turning on a second provider brings, and
        // it would cost a second crypto library in the binary. What is
        // built is what the lockfile lists.
        let lock = include_str!("../Cargo.lock");
        let listed = |name: &str| lock.contains(&format!("\nname = \"{name}\"\n"));
        assert!(listed("ring"));
        assert!(!listed("aws-lc-rs") && !listed("aws-lc-sys"));
        // And with the one named, there is a client to be had.
        name_tls_provider();
        let _ = client();
    }

    #[test]
    fn only_a_no_from_the_system_makes_a_name_that_of_no_host() {
        use dns_lookup::LookupErrorKind::{Again, Fail, IO, NoData, NoName, System, Unknown};
        // There is none by that name, or none with an address.
        assert!(is_no_host(NoName) && is_no_host(NoData));
        // It could not find out: no network, a server that failed.
        for kind in [Again, Fail, System, Unknown, IO] {
            assert!(!is_no_host(kind), "{kind:?}");
        }
    }

    #[tokio::test]
    async fn a_host_that_is_there_or_an_address_that_names_none_is_not_the_name_of_no_host() {
        // This machine, which the system knows without asking anyone.
        assert!(!names_no_host("https://localhost/a/page").await);
        assert!(!names_no_host("https://127.0.0.1/").await);
        // Nothing to ask about.
        assert!(!names_no_host("not an address").await);
        assert!(!names_no_host("mailto:someone@example.com").await);
    }
}
