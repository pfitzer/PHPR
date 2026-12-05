//! Logging with `tracing` to the console and to the log files, and the panic hook.

use std::backtrace::Backtrace;
use std::panic;
use std::path::PathBuf;

use anyhow::{Result, anyhow};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

use crate::log_file::{LogFile, log_dir};

/// Environment variable that controls the log filter (same syntax as `RUST_LOG`).
pub(crate) const LOG_ENV: &str = "PHPR_LOG";

/// Default log filter used when [`LOG_ENV`] is unset.
pub(crate) const DEFAULT_FILTER: &str = "info";

/// Builds the log filter from the given directive, falling back to [`DEFAULT_FILTER`].
pub(crate) fn build_filter(directive: Option<&str>) -> Result<EnvFilter> {
    EnvFilter::try_new(directive.unwrap_or(DEFAULT_FILTER))
        .map_err(|err| anyhow!("invalid log filter: {err}"))
}

/// Installs the global `tracing` subscriber and the panic hook. Call once at startup. Returns the
/// log directory if logs are written to files.
pub(crate) fn init() -> Result<Option<PathBuf>> {
    let directive = std::env::var(LOG_ENV).ok();
    let filter = build_filter(directive.as_deref())?;
    // Without a file the application still starts and logs to the console.
    let (file, problem) = match log_dir(|name| std::env::var_os(name)) {
        Some(dir) => match LogFile::open(&dir) {
            Ok(file) => (Some((dir, file)), None),
            Err(err) => (None, Some(format!("cannot write logs to {dir:?}: {err}"))),
        },
        None => (None, Some("no directory for log files".to_owned())),
    };
    let dir = file.as_ref().map(|(dir, _)| dir.clone());
    let file_layer = file.map(|(_, file)| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(move || file.clone())
    });
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_target(true))
        .with(file_layer)
        .try_init()
        .map_err(|err| anyhow!("failed to install log subscriber: {err}"))?;
    if let Some(problem) = problem {
        tracing::warn!("{problem}");
    }
    install_panic_hook();
    Ok(dir)
}

/// Logs every panic with its location and a backtrace, then does what happened before.
fn install_panic_hook() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".to_owned());
        let location = info.location().map_or_else(
            || "unknown location".to_owned(),
            |at| format!("{}:{}:{}", at.file(), at.line(), at.column()),
        );
        let thread = std::thread::current();
        tracing::error!(
            %message,
            %location,
            thread = thread.name().unwrap_or("unnamed"),
            backtrace = %Backtrace::force_capture(),
            "PHPR panicked"
        );
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    #[test]
    fn default_filter_is_valid() {
        assert!(build_filter(None).is_ok());
    }

    #[test]
    fn custom_filter_is_accepted() {
        assert!(build_filter(Some("phpr_app=debug,warn")).is_ok());
    }

    #[test]
    fn invalid_filter_is_rejected() {
        assert!(build_filter(Some("phpr_app=notalevel")).is_err());
    }

    #[test]
    #[allow(clippy::panic, reason = "the hook is tested with a panic")]
    fn a_panic_is_written_to_the_log_file() {
        let dir = crate::log_file::tests::test_dir("panic");
        let mut file = LogFile::open(&dir).unwrap();
        file.write_all(b"before\n").unwrap();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || file.clone())
            .finish();
        install_panic_hook();
        tracing::subscriber::with_default(subscriber, || {
            let result = panic::catch_unwind(|| panic!("boom {}", 7));
            assert!(result.is_err());
        });
        let entry = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap();
        let text = std::fs::read_to_string(entry.path()).unwrap();
        assert!(text.contains("PHPR panicked"), "{text}");
        assert!(text.contains("boom 7"), "{text}");
        assert!(text.contains("logging.rs:"), "{text}");
        assert!(text.contains("backtrace="), "{text}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
