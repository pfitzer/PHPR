//! Logging with `tracing` to the console and to the log files, and the panic hook.

use std::backtrace::Backtrace;
use std::fmt;
use std::panic;
use std::path::PathBuf;

use anyhow::{Result, anyhow};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, SubscriberExt as _};
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{EnvFilter, Layer};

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

/// The error codes that end the messages of the UI library about a window whose handle is gone:
/// `ERROR_INVALID_WINDOW_HANDLE` and the one of the vsync thread. The text before them is in the
/// system language.
const WINDOW_GONE_CODES: [&str; 2] = ["(0x80070578)", "(0x80040102)"];

/// Whether this is a message of the UI library about the handle of a window that is closed.
fn is_window_gone(level: Level, message: &str) -> bool {
    level == Level::ERROR
        && WINDOW_GONE_CODES
            .iter()
            .any(|code| message.trim_end().ends_with(code))
}

/// Reads the message of an event.
struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

/// Drops the errors about an invalid window handle while the window is closing (`closing`).
///
/// Destroying a window makes the UI library (`gpui-windows`) ask for it once more from its own
/// threads: the vsync thread, the dispatcher, the drop of the window. Each time it logs an error
/// that nobody can act on, about 15 of them at every close. Everything else is still logged, and
/// so is this very error while the window is open.
pub(crate) struct ClosingNoise<F>(pub(crate) F);

impl<S, F> Layer<S> for ClosingNoise<F>
where
    S: Subscriber,
    F: Fn() -> bool + Send + Sync + 'static,
{
    fn event_enabled(&self, event: &Event<'_>, _ctx: Context<'_, S>) -> bool {
        let level = *event.metadata().level();
        if level != Level::ERROR || !(self.0)() {
            return true;
        }
        let mut message = Message(String::new());
        event.record(&mut message);
        !is_window_gone(level, &message.0)
    }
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
        .with(ClosingNoise(phpr_ui::is_closing))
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

    /// What a subscriber with `ClosingNoise` writes for these events.
    fn logged(closing: bool, emit: impl FnOnce()) -> String {
        use std::sync::{Arc, Mutex};

        #[derive(Clone)]
        struct Shared(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Shared {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                std::io::Write::write(&mut *self.0.lock().unwrap(), bytes)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let buffer = Shared(Arc::new(Mutex::new(Vec::new())));
        let writer = buffer.clone();
        let subscriber = tracing_subscriber::registry()
            .with(ClosingNoise(move || closing))
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(move || writer.clone()),
            );
        tracing::subscriber::with_default(subscriber, emit);
        let bytes = buffer.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn invalid_window_handle_errors_are_dropped_while_the_window_closes() {
        let text = logged(true, || {
            tracing::error!("Ungültiges Fensterhandle (0x80070578)");
            tracing::error!("Invalid window handle. (0x80040102)");
            tracing::error!("failed to open a file (0x80070002)");
            tracing::error!("a real error");
            tracing::warn!("Invalid window handle. (0x80070578)");
        });
        for line in text.lines().filter(|line| line.contains("ERROR")) {
            assert!(
                !line.contains("0x80070578") && !line.contains("0x80040102"),
                "{text}"
            );
        }
        // Other errors, also with an error code, and warnings stay.
        assert!(
            text.contains("failed to open a file (0x80070002)"),
            "{text}"
        );
        assert!(text.contains("a real error"), "{text}");
        assert!(text.contains("WARN"), "{text}");
        assert_eq!(text.matches("ERROR").count(), 2, "{text}");
    }

    #[test]
    fn invalid_window_handle_errors_are_logged_while_the_window_is_open() {
        let text = logged(false, || {
            tracing::error!("Invalid window handle. (0x80070578)");
        });
        assert!(
            text.contains("Invalid window handle. (0x80070578)"),
            "{text}"
        );
    }

    #[test]
    fn only_the_two_codes_at_the_end_of_an_error_count() {
        assert!(is_window_gone(Level::ERROR, "x (0x80070578)"));
        assert!(is_window_gone(Level::ERROR, "x (0x80040102)\n"));
        assert!(!is_window_gone(Level::ERROR, "(0x80070578) and more"));
        assert!(!is_window_gone(Level::WARN, "x (0x80070578)"));
        assert!(!is_window_gone(Level::ERROR, "x (0x80070005)"));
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
