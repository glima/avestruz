// SPDX-License-Identifier: MIT

//! Runtime-adjustable log level.
//!
//! Avestruz logs to one place: stderr, which cosmic-panel forwards to the
//! systemd journal, and which is the terminal when the applet is run from
//! one.
//!
//! `main` builds the tracing subscriber with its filter wrapped in a
//! [`tracing_subscriber::reload`] layer, then installs a reload hook here
//! with [`install_reload_hook`]. The settings view calls
//! [`set_console_level`] to change how much is logged **live**, without a
//! restart: an applet has no command line to set `RUST_LOG` on.

use std::sync::OnceLock;

use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::FormatTime;

use crate::config::LogLevel;

/// When a line was logged, as the clock on the wall has it and with how
/// far that is from UTC (RFC 3339, to the microsecond): what the lines
/// around it in the journal say.
pub struct LocalTime;

impl LocalTime {
    /// `at`, as a log line says it.
    fn said(at: &jiff::Zoned) -> impl std::fmt::Display + '_ {
        at.strftime("%Y-%m-%dT%H:%M:%S%.6f%:z")
    }
}

impl FormatTime for LocalTime {
    fn format_time(&self, to: &mut Writer<'_>) -> std::fmt::Result {
        write!(to, "{}", Self::said(&jiff::Zoned::now()))
    }
}

/// Rebuilds the filter for a level and swaps it into the live subscriber.
/// Installed once by `main`.
type ReloadHook = Box<dyn Fn(LogLevel) + Send + Sync>;

static RELOAD: OnceLock<ReloadHook> = OnceLock::new();

/// Register the reload hook. Called once from `main` after the tracing
/// subscriber is initialized. Later calls are ignored.
pub fn install_reload_hook(hook: ReloadHook) {
    let _ = RELOAD.set(hook);
}

/// Apply a new log level at runtime.
///
/// Does nothing if the hook hasn't been installed (in tests, which never
/// initialize tracing), so callers don't need to special-case that.
pub fn set_console_level(level: LogLevel) {
    if let Some(hook) = RELOAD.get() {
        hook(level);
    }
}

/// Whether `RUST_LOG` says how much to log. If it does, it is what `main`
/// went by, and it keeps precedence over the setting.
pub fn level_set_by_environment() -> bool {
    std::env::var_os("RUST_LOG").is_some()
}

#[cfg(test)]
mod tests {
    use super::LocalTime;

    #[test]
    fn a_log_line_says_when_by_the_clock_on_the_wall_and_how_far_that_is_from_utc() {
        let at = |zone: &str| jiff::civil::date(2026, 3, 9).at(7, 5, 2, 123_456_789).in_tz(zone).unwrap();
        assert_eq!(LocalTime::said(&at("America/Sao_Paulo")).to_string(), "2026-03-09T07:05:02.123456-03:00");
        assert_eq!(LocalTime::said(&at("UTC")).to_string(), "2026-03-09T07:05:02.123456+00:00");
        assert_eq!(LocalTime::said(&at("Asia/Kolkata")).to_string(), "2026-03-09T07:05:02.123456+05:30");
    }
}
