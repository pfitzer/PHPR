//! The file watcher of a local project: it watches the directories that are not ignored, one by
//! one, and reports the entries that appeared, vanished or were renamed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::watch_helper::State;

/// A running watcher. Dropping it ends it.
pub(crate) struct LocalWatch {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for LocalWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("file watcher thread panicked");
        }
    }
}

/// Watches the tree below `root`, which is done when this returns (so that nothing that changes
/// during a scan is missed). `limit` is set when the platform cannot watch more directories.
/// `None` if no watcher can be made.
pub(crate) fn start(
    root: &Path,
    limit: &Arc<AtomicBool>,
) -> Option<(LocalWatch, Receiver<PathBuf>)> {
    let (events, incoming) = channel::<notify::Result<notify::Event>>();
    let watcher = notify::recommended_watcher(move |event| {
        // Nobody receives when the watcher is gone.
        let _ = events.send(event);
    })
    .map_err(|err| tracing::warn!(%err, "the file index will not follow changes"))
    .ok()?;
    let mut state = State::new(watcher);
    state.watch_tree(root);
    if state.limit_reached() {
        limit.store(true, Ordering::Release);
    }
    let (sender, receiver) = channel::<PathBuf>();
    let stop = Arc::new(AtomicBool::new(false));
    let (ended, limit) = (Arc::clone(&stop), Arc::clone(limit));
    let thread = std::thread::Builder::new()
        .name("phpr-index-watch".to_owned())
        .spawn(move || {
            while !ended.load(Ordering::Acquire) {
                match incoming.recv_timeout(Duration::from_millis(100)) {
                    Ok(Ok(event)) => {
                        for path in state.changed(event) {
                            // The index is gone when nobody receives.
                            let _ = sender.send(path);
                        }
                        if state.limit_reached() {
                            limit.store(true, Ordering::Release);
                        }
                    }
                    Ok(Err(err)) => tracing::warn!(%err, "file watcher error"),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .map_err(|err| tracing::warn!(%err, "the file index will not follow changes"))
        .ok()?;
    Some((
        LocalWatch {
            stop,
            thread: Some(thread),
        },
        receiver,
    ))
}
