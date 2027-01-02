#![no_main]

use libfuzzer_sys::fuzz_target;

use cosmic_ext_applet_avestruz::{previews, stacker_news, x_post};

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

    // The same of an item on Stacker News: a link that may be to one,
    // what is asked about it, and what Stacker News answers, in which
    // what the item says is Markdown that is read as a note's text is.
    if let Some(item) = stacker_news::item_at(data) {
        let _ = item.asked();
    }
    let _ = stacker_news::read(data.as_bytes());
});
