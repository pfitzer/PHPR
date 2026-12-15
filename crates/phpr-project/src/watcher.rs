//! Watching the directories that the project tree shows.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use crate::ProjectError;
use crate::location::Location;
use crate::wsl_watch::{Helper, Report, Watch};

enum Source {
    Local(RecommendedWatcher),
    /// Inside a WSL distribution; started with the first directory of it.
    Wsl {
        helper: Option<Helper>,
        reports: Sender<Report>,
        incoming: Receiver<Report>,
    },
}

/// Watches directories (not recursively) and reports which of them changed.
pub struct ProjectWatcher {
    source: Source,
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
                // Opening a file or directory is reported on Linux; a read changes nothing.
                Ok(event) if event.kind.is_access() => {}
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
            source: Source::Local(watcher),
            changes,
            watched: HashSet::new(),
        })
    }

    /// A watcher for the project at `root`: inside its distribution for a WSL project.
    ///
    /// # Errors
    /// As [`ProjectWatcher::new`].
    pub fn for_root(root: &Path) -> Result<ProjectWatcher, ProjectError> {
        if let Location::Local = Location::of(root) {
            return ProjectWatcher::new();
        }
        let (reports, incoming) = channel();
        // Nothing arrives here: the reports of the helper take its place.
        let (_, changes) = channel();
        Ok(ProjectWatcher {
            source: Source::Wsl {
                helper: None,
                reports,
                incoming,
            },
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
            match &mut self.source {
                Source::Local(watcher) => {
                    // A deleted directory is no longer watched anyway.
                    let _ = watcher.unwatch(&dir);
                }
                Source::Wsl { helper, .. } => {
                    if let Some(helper) = helper {
                        helper.send(&Watch::Forget(&dir));
                    }
                }
            }
            self.watched.remove(&dir);
        }
        for dir in directories {
            if self.watched.contains(dir) {
                continue;
            }
            match &mut self.source {
                Source::Local(watcher) => match watcher.watch(dir, RecursiveMode::NonRecursive) {
                    Ok(()) => {
                        self.watched.insert(dir.clone());
                    }
                    Err(err) => tracing::debug!(%err, dir = %dir.display(), "cannot watch"),
                },
                Source::Wsl {
                    helper, reports, ..
                } => {
                    if helper.is_none()
                        && let Location::Wsl(project) = Location::of(dir)
                    {
                        *helper = Helper::start(&project, reports.clone());
                    }
                    if let Some(helper) = helper {
                        helper.send(&Watch::Directory(dir));
                        self.watched.insert(dir.clone());
                    }
                }
            }
        }
    }

    /// The watched directories in which something changed since the last call.
    pub fn take_changed_directories(&self) -> Vec<PathBuf> {
        let mut changed: Vec<PathBuf> = Vec::new();
        let mut paths: Vec<PathBuf> = self.changes.try_iter().collect();
        if let Source::Wsl { incoming, .. } = &self.source {
            paths.extend(incoming.try_iter().filter_map(|report| match report {
                Report::Changed(path) => Some(path),
                Report::Ready | Report::LimitReached => None,
            }));
        }
        for path in paths {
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

    #[test]
    fn reading_a_watched_directory_reports_no_change() {
        let dir = std::env::temp_dir().join(format!("phpr-watch-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("a.php"), "x").expect("write");
        let mut watcher = ProjectWatcher::new().expect("watcher");
        watcher.set_directories(std::slice::from_ref(&dir));
        // Listing the directory and reading a file only opens them.
        let listed = std::fs::read_dir(&dir).expect("list").count();
        assert_eq!(listed, 1);
        assert_eq!(
            std::fs::read_to_string(dir.join("a.php")).expect("read"),
            "x"
        );
        std::thread::sleep(Duration::from_millis(500));
        assert!(
            watcher.take_changed_directories().is_empty(),
            "a read was reported as a change"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
