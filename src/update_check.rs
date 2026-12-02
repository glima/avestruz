// SPDX-License-Identifier: MIT

//! Whether a release newer than the one running is out.
//!
//! Asked once each time Avestruz runs, when it starts, and only if the
//! settings say so: the project's latest release on GitHub, which is
//! never a draft nor a pre-release, against the version this was built
//! as. The one thing sent is the request itself, which says which version
//! asks; nothing of the account, and nothing that was read.
//!
//! A check that fails is no news, and shows nothing: there is another
//! the next time Avestruz starts.
//!
//! ```mermaid
//! flowchart TD
//!     start["Avestruz starts, or the setting is turned on"] --> asked{"Was it asked already, this run?"}
//!     asked -->|"yes"| nothing["Nothing"]
//!     asked -->|"no"| github["GitHub is asked for the project's latest release"]
//!     github --> newer{"Is its version higher than the one running?"}
//!     newer -->|"yes"| banner["A line over what the popup shows says so, with a link to what is new, until it is dismissed"]
//!     newer -->|"no, or it could not be asked, or its tag is no version"| nothing
//!     off["The setting is turned off"] --> gone["The line goes, and nothing is asked"]
//! ```
//!
//! Where it is asked from, and what the answer does, is in
//! [`crate::handlers::settings`].

use serde::Deserialize;

use crate::http;

/// How much of GitHub's answer is read at the most: a release with all
/// its files and notes is a fraction of this.
const ANSWER_MAX_BYTES: usize = 512 * 1024;

/// A release newer than the one running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    /// Its version, without the `v` its tag starts with: `0.2.0`.
    pub version: String,
    /// Its page, where what is new in it is said.
    pub url: String,
}

/// What is read of how GitHub describes a release.
#[derive(Debug, Deserialize)]
struct Release {
    /// Its tag: `v1.2.3`.
    tag_name: String,
    /// Its page on GitHub.
    html_url: String,
}

/// Where GitHub says what the latest release is of the project whose
/// source is at `repository`. `None` if that is not on GitHub.
fn latest_release_url(repository: &str) -> Option<String> {
    let project = repository.strip_prefix("https://github.com/")?.trim_end_matches('/');
    (!project.is_empty()).then(|| format!("https://api.github.com/repos/{project}/releases/latest"))
}

/// A version as its three numbers, with or without a leading `v`.
/// Anything else is no version to compare: two numbers, four, or one
/// with something after it, as a pre-release has.
fn version_numbers(version: &str) -> Option<[u64; 3]> {
    let mut numbers = version.strip_prefix('v').unwrap_or(version).split('.').map(|number| number.parse::<u64>().ok());
    let read = [numbers.next()??, numbers.next()??, numbers.next()??];
    numbers.next().is_none().then_some(read)
}

/// `release`, if its version is higher than `running`, each number
/// compared as a number. `None` if either is no version to compare.
fn newer_than(running: &str, release: Release) -> Option<AvailableUpdate> {
    let newer = version_numbers(&release.tag_name)? > version_numbers(running)?;
    newer.then(|| AvailableUpdate {
        version: release.tag_name.strip_prefix('v').unwrap_or(&release.tag_name).to_string(),
        url: release.html_url,
    })
}

/// The project's latest release, if it is newer than what is running.
pub async fn check(http: reqwest::Client) -> Result<Option<AvailableUpdate>, String> {
    let url = latest_release_url(env!("CARGO_PKG_REPOSITORY")).ok_or("the project is not on GitHub")?;
    let answer = http::get_as(&http, &url, "application/vnd.github+json", ANSWER_MAX_BYTES).await?;
    let release: Release = serde_json::from_slice(&answer).map_err(|e| e.to_string())?;
    // Its page is opened in the browser: only one on GitHub, wherever
    // there the project is by then.
    if !release.html_url.starts_with("https://github.com/") {
        return Err(format!("the release's page is not on GitHub: {}", release.html_url));
    }
    Ok(newer_than(env!("CARGO_PKG_VERSION"), release))
}

#[cfg(test)]
mod tests {
    use super::{AvailableUpdate, Release, latest_release_url, newer_than, version_numbers};

    fn release(tag: &str) -> Release {
        Release { tag_name: tag.to_string(), html_url: format!("https://github.com/glima/avestruz/releases/tag/{tag}") }
    }

    #[test]
    fn the_latest_release_is_asked_of_where_the_source_is() {
        assert_eq!(
            latest_release_url("https://github.com/glima/avestruz").as_deref(),
            Some("https://api.github.com/repos/glima/avestruz/releases/latest")
        );
        assert_eq!(
            latest_release_url("https://github.com/glima/avestruz/").as_deref(),
            Some("https://api.github.com/repos/glima/avestruz/releases/latest")
        );
        // What the crate says of itself is such an address.
        assert!(latest_release_url(env!("CARGO_PKG_REPOSITORY")).is_some());
        // Anywhere else has no such thing to ask.
        assert_eq!(latest_release_url("https://codeberg.org/someone/thing"), None);
        assert_eq!(latest_release_url("https://github.com/"), None);
        assert_eq!(latest_release_url(""), None);
    }

    #[test]
    fn a_version_is_three_numbers() {
        assert_eq!(version_numbers("v1.2.3"), Some([1, 2, 3]));
        assert_eq!(version_numbers("1.2.3"), Some([1, 2, 3]));
        assert_eq!(version_numbers("0.10.0"), Some([0, 10, 0]));
        for not_one in ["1.2", "1.2.3.4", "1.2.3-rc1", "v1.2.x", "nightly", "", "vv1.2.3", "1..3"] {
            assert_eq!(version_numbers(not_one), None, "{not_one}");
        }
        // The version this is built as is one, or nothing would ever be
        // found to be newer.
        assert!(version_numbers(env!("CARGO_PKG_VERSION")).is_some());
    }

    #[test]
    fn only_a_higher_version_is_news() {
        let found = newer_than("0.1.9", release("v0.1.10"));
        let news = AvailableUpdate {
            version: "0.1.10".to_string(),
            url: "https://github.com/glima/avestruz/releases/tag/v0.1.10".to_string(),
        };
        assert_eq!(found, Some(news), "ten is more than nine: numbers, not letters");
        assert!(newer_than("0.1.9", release("v0.2.0")).is_some());
        assert!(newer_than("0.1.9", release("1.0.0")).is_some());
        // The same, or an older one, is none.
        assert_eq!(newer_than("0.1.9", release("v0.1.9")), None);
        assert_eq!(newer_than("0.1.10", release("v0.1.9")), None);
        assert_eq!(newer_than("1.0.0", release("v0.9.9")), None);
        // Nor is what can't be compared, on either side.
        assert_eq!(newer_than("0.1.9", release("nightly")), None);
        assert_eq!(newer_than("0.2.0-rc1", release("v0.2.0")), None);
    }

    #[test]
    fn what_github_says_of_a_release_is_read() {
        // As it answers, less what is not read.
        let answer = r#"{"url":"https://api.github.com/repos/glima/avestruz/releases/1","html_url":"https://github.com/glima/avestruz/releases/tag/v9.9.9","id":1,"tag_name":"v9.9.9","name":"v9.9.9","draft":false,"prerelease":false,"assets":[],"body":"notes"}"#;
        let release: Release = serde_json::from_str(answer).unwrap();
        let found = newer_than(env!("CARGO_PKG_VERSION"), release).unwrap();
        assert_eq!(found.version, "9.9.9");
        assert!(found.url.starts_with(env!("CARGO_PKG_REPOSITORY")));
        // An answer that is not a release is an error, not a release.
        assert!(serde_json::from_str::<Release>(r#"{"message":"Not Found"}"#).is_err());
    }

    #[test]
    fn it_is_asked_unless_it_was_turned_off() {
        assert!(crate::config::Config::default().check_for_updates);
    }
}
