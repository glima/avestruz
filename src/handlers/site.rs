// SPDX-License-Identifier: MIT

//! Handlers for opening a website kept on Nostr (NIP-5A): the card of
//! one was pressed, or its address was typed where things are searched
//! for.
//!
//! A site is read on a host on the web that serves such sites, which
//! knows each by a name made of whose it is and what it is called (see
//! [`site::host_label`]). Which host has it is not said anywhere, so
//! those of [`SITE_GATEWAYS`](site::SITE_GATEWAYS) are asked in turn,
//! one at a time, so that no more of them hear of the site than have
//! to; and the browser is sent to the first that answers for it. One
//! site is opened at a time: its card says so while a host is looked
//! for.

use std::time::Duration;

use cosmic::prelude::*;

use crate::fl;
use crate::messages::Message;
use crate::nostr::site::{self, SiteLink};
use crate::state::AppModel;

/// How long a host gets to say whether it has a site.
const GATEWAY_WAIT: Duration = Duration::from_secs(10);

/// The first of `addresses`, asked in that order and one at a time,
/// that answers with a page: where a site is, of the places it may be.
/// `None` if none does. Each gets `wait` to answer.
async fn first_answering(http: &reqwest::Client, addresses: Vec<String>, wait: Duration) -> Option<String> {
    for address in addresses {
        // Whether it answers, and not what: nothing of the page is read.
        match http.get(&address).timeout(wait).send().await {
            Ok(answer) if answer.status().is_success() => return Some(address),
            Ok(answer) => tracing::debug!("a host does not have the site: {}", answer.status()),
            Err(e) => tracing::debug!("a host could not be asked for the site: {e}"),
        }
    }
    None
}

impl AppModel {
    /// The card of the site known to hosts as `label` was pressed: look
    /// for a host that has it, and open it there in the browser.
    pub fn handle_open_site(&mut self, label: String) -> Task<cosmic::Action<Message>> {
        if self.site_opening.is_some() {
            return Task::none();
        }
        self.site_opening = Some(label.clone());
        let http = self.http.clone();
        let addresses = site::SITE_GATEWAYS.iter().map(|gateway| site::at_gateway(&label, gateway)).collect();
        Task::perform(async move { first_answering(&http, addresses, GATEWAY_WAIT).await }, |found| {
            cosmic::Action::App(Message::SiteOpened(found))
        })
    }

    /// The address of the site `link` names was typed: open it as its
    /// card would. A site whose name no host can be asked under is said
    /// to be on none.
    pub fn handle_open_site_at(&mut self, link: &SiteLink) -> Task<cosmic::Action<Message>> {
        match link.host_label() {
            Some(label) => self.handle_open_site(label),
            None => {
                self.error_message = Some(fl!("site-not-found"));
                Task::none()
            }
        }
    }

    /// A host has the site that was being opened, at `found`, where the
    /// browser is sent; or none has, which is said.
    pub fn handle_site_opened(&mut self, found: Option<String>) {
        self.site_opening = None;
        match found {
            Some(address) => self.handle_open_url(&address),
            None => self.error_message = Some(fl!("site-not-found")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::first_answering;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// A host that answers everything with `status`, after `delay`, and
    /// counts what it is asked.
    async fn host(status: u16, delay: Duration) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let asked: Arc<AtomicUsize> = Arc::default();
        let count = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::SeqCst);
                let mut read = vec![0; 2048];
                let _ = stream.read(&mut read).await;
                tokio::time::sleep(delay).await;
                let head = format!("HTTP/1.1 {status} Said\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok");
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });
        (address, asked)
    }

    #[test]
    fn a_site_is_where_the_first_host_that_answers_for_it_is_and_no_host_after_is_asked() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let http = reqwest::Client::new();
            let wait = Duration::from_millis(300);
            let (without, asked_without) = host(404, Duration::ZERO).await;
            let (slow, asked_slow) = host(200, Duration::from_secs(2)).await;
            let (with, asked_with) = host(200, Duration::ZERO).await;
            let (after, asked_after) = host(200, Duration::ZERO).await;
            let gone = "http://127.0.0.1:1/".to_string();

            // One that has not got it, one that takes too long, one that
            // can't be reached: the next is asked, until one answers.
            let places = vec![without.clone(), slow.clone(), gone.clone(), with.clone(), after];
            assert_eq!(first_answering(&http, places, wait).await, Some(with));
            let asked = |count: &Arc<AtomicUsize>| count.load(Ordering::SeqCst);
            assert_eq!((asked(&asked_without), asked(&asked_slow), asked(&asked_with)), (1, 1, 1));
            assert_eq!(asked(&asked_after), 0, "the one after hears nothing of it");

            // None has it, and nowhere to ask.
            assert_eq!(first_answering(&http, vec![without, gone], wait).await, None);
            assert_eq!(first_answering(&http, Vec::new(), wait).await, None);
        });
    }
}
