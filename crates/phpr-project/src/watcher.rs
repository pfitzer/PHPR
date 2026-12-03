//! Watching the directories that the project tree shows.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use crate::ProjectError;

/// Watches directories (not recursively) and reports which of them changed.
pub struct ProjectWatcher {
    watcher: RecommendedWatcher,
    changes: Receiver<PathBuf>,
    watched: HashSet<PathBuf>,
}

impl ProjectWatcher {
    /// Creates a watcher without any watched directory.
    ///
    /// # Errors
    /// Returns an error if the platform watcher cannot be created.
    pub fn new() -> Result<ProjectWatcher, ProjectError> {
        let (sender, changes) = channel();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            match event {
                Ok(event) => {
                    for path in event.paths {
                        // The receiver is gone when the project closed.
                        let _ = sender.send(path);
                    }
                }
                Err(err) => tracing::warn!(%err, "file watcher error"),
            }
        })?;
        Ok(ProjectWatcher {
            watcher,
            changes,
            watched: HashSet::new(),
        })
    }

    /// Makes the set of watched directories equal to `directories`: new ones are watched, the ones
    /// that are not listed any more are released. A directory that cannot be watched (e.g. it was
    /// just deleted) is skipped.
    pub fn set_directories(&mut self, directories: &[PathBuf]) {
        let wanted: HashSet<&PathBuf> = directories.iter().collect();
        let stale: Vec<PathBuf> = self
            .watched
            .iter()
            .filter(|dir| !wanted.contains(dir))
            .cloned()
            .collect();
        for dir in stale {
            let _ = self.watcher.unwatch(&dir);
            self.watched.remove(&dir);
        }
        for dir in directories {
            if self.watched.contains(dir) {
                continue;
            }
            match self.watcher.watch(dir, RecursiveMode::NonRecursive) {
                Ok(()) => {
                    self.watched.insert(dir.clone());
                }
                Err(err) => tracing::debug!(%err, dir = %dir.display(), "cannot watch"),
            }
        }
    }

    /// The watched directories in which something changed since the last call.
    pub fn take_changed_directories(&self) -> Vec<PathBuf> {
        let mut changed: Vec<PathBuf> = Vec::new();
        while let Ok(path) = self.changes.try_recv() {
            // An event names an entry: the changed listing is that of its parent; a change of the
            // watched directory itself (e.g. it was removed) concerns its parent as well.
            let candidates = [path.parent(), Some(path.as_path())];
            for candidate in candidates.into_iter().flatten() {
                if self.watched.contains(candidate) && !changed.iter().any(|c| c == candidate) {
                    changed.push(candidate.to_owned());
                }
            }
        }
        changed
    }

    /// The directories that are currently watched.
    pub fn watched(&self) -> impl Iterator<Item = &Path> {
        self.watched.iter().map(PathBuf::as_path)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn reports_created_files_in_watched_directories() {
        let dir = std::env::temp_dir().join(format!("phpr-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let mut watcher = ProjectWatcher::new().expect("watcher");
        watcher.set_directories(std::slice::from_ref(&dir));
        assert_eq!(watcher.watched().count(), 1);
        std::fs::write(dir.join("new.php"), "x").expect("write");
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut seen = false;
        while Instant::now() < deadline && !seen {
            seen = watcher.take_changed_directories().contains(&dir);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(seen, "no event for the new file");
        watcher.set_directories(&[]);
        assert_eq!(watcher.watched().count(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
