#![no_main]

use libfuzzer_sys::fuzz_target;

use cosmic_applet_avestruz::{previews, x_post};

fuzz_target!(|data: &str| {
    // The head of a page a note links to: fetched from wherever the note
    // says, so it is whatever that server chose to send. Reading it for a
    // title, a description and a picture must never panic.
    let Ok(url) = url::Url::parse("https://example.com/a/page") else {
        return;
    };
    let _ = previews::parse(data, &url);

    // A link that may be to a post on X, as a note's author wrote it; and
    // what X answers about one, which is JSON nobody here wrote. Telling
    // the one and reading the other, the token asked with included, must
    // never panic.
    if let Some(post) = x_post::post_at(data) {
        let _ = post.about();
    }
    let _ = x_post::read(data.as_bytes());
});
