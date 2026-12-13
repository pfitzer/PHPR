//! Things that take a while to stop (the language server): they are stopped on a background
//! thread, and the application waits for them only after its window is gone, so that no process
//! stays behind and the UI never stalls.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Set once the main window starts closing.
static CLOSING: AtomicBool = AtomicBool::new(false);

/// Notes that the main window is closing. The UI library destroys the window after that and logs
/// errors about its handle while doing so (see [`is_closing`]).
pub(crate) fn begin_closing() {
    CLOSING.store(true, Ordering::Release);
}

/// Whether the main window has started to close.
pub fn is_closing() -> bool {
    CLOSING.load(Ordering::Acquire)
}

/// The stops that may still be running.
static PENDING: Mutex<Vec<Receiver<()>>> = Mutex::new(Vec::new());

/// Drops `value` on a background thread.
pub(crate) fn in_background<T: Send + 'static>(value: T) {
    let (done, finished) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("phpr-shutdown".into())
        .spawn(move || {
            drop(value);
            // Nobody listens any more if the application did not wait.
            let _ = done.send(());
        });
    match spawned {
        Ok(_) => PENDING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(finished),
        // The value was dropped with the closure, on this thread.
        Err(err) => tracing::warn!(%err, "cannot stop in the background"),
    }
}

/// Waits for the running stops, at most `timeout` altogether. Not for the UI thread while a
/// window is open.
pub(crate) fn wait(timeout: Duration) {
    let pending = std::mem::take(&mut *PENDING.lock().unwrap_or_else(PoisonError::into_inner));
    let deadline = Instant::now() + timeout;
    for finished in pending {
        let left = deadline.saturating_duration_since(Instant::now());
        if finished.recv_timeout(left) == Err(mpsc::RecvTimeoutError::Timeout) {
            tracing::warn!("gave up waiting for the shutdown");
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    struct Slow(Arc<AtomicBool>);

    impl Drop for Slow {
        fn drop(&mut self) {
            std::thread::sleep(Duration::from_millis(300));
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn stopping_returns_at_once_and_waiting_sees_it_through() {
        let stopped = Arc::new(AtomicBool::new(false));
        let before = Instant::now();
        in_background(Slow(Arc::clone(&stopped)));
        assert!(before.elapsed() < Duration::from_millis(200));
        wait(Duration::from_secs(10));
        assert!(stopped.load(Ordering::SeqCst));
    }
}
