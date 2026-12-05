//! The Git status of the project: which files differ and which branch is checked out. Read with
//! `phpr-vcs` off the UI thread, again and again, so that changes from anywhere show up.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::gpui::{AppContext as _, Context};
use phpr_vcs::{Change, Entry, EntryKind, Git, GitError, Repository, Status};

use super::MainWindow;

/// The pause between two reads.
const INTERVAL: Duration = Duration::from_secs(2);
/// The pause while there is no repository (or no usable git).
const IDLE_INTERVAL: Duration = Duration::from_secs(10);
/// A slow repository is read less often: the pause is at least this multiple of the read.
const SLOWDOWN: u32 = 10;

/// How a file differs, which decides its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileStatus {
    Modified,
    Added,
    Untracked,
    Renamed,
    Deleted,
    Conflict,
}

impl FileStatus {
    fn of(entry: &Entry) -> FileStatus {
        let either = |change| entry.staged == change || entry.unstaged == change;
        match entry.kind {
            EntryKind::Conflict => FileStatus::Conflict,
            EntryKind::Untracked => FileStatus::Untracked,
            EntryKind::Tracked if either(Change::Deleted) => FileStatus::Deleted,
            EntryKind::Tracked if either(Change::Added) => FileStatus::Added,
            EntryKind::Tracked if either(Change::Renamed) || either(Change::Copied) => {
                FileStatus::Renamed
            }
            EntryKind::Tracked => FileStatus::Modified,
        }
    }
}

/// The files that differ, by their path as the project names it.
pub(crate) type FileStatuses = Arc<HashMap<PathBuf, FileStatus>>;

/// What is shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct GitState {
    /// The branch, or the abbreviated commit with a detached head.
    pub(super) branch: Option<String>,
    pub(super) files: FileStatuses,
}

impl GitState {
    fn new(root: &Path, status: &Status) -> GitState {
        let branch = status.branch.name.clone().or_else(|| {
            let commit = status.branch.commit.as_deref()?;
            Some(commit.chars().take(8).collect())
        });
        let files = status
            .entries
            .iter()
            .map(|entry| {
                let mut path = root.to_owned();
                path.extend(entry.path.split('/'));
                (path, FileStatus::of(entry))
            })
            .collect();
        GitState {
            branch,
            files: Arc::new(files),
        }
    }
}

/// An open file and the commit its change markers compare with.
type OpenFile = (PathBuf, Option<String>);

/// The committed text of a file; `None` if the commit does not have it.
type Base = (PathBuf, Option<String>);

/// The commit of a status; empty before the first one.
fn commit_of(status: &Status) -> String {
    status.branch.commit.clone().unwrap_or_default()
}

/// Reads the committed text of the files whose markers compare with another commit.
fn read_bases(repository: &Repository, commit: &str, files: Vec<OpenFile>) -> Vec<Base> {
    files
        .into_iter()
        .filter(|(_, known)| known.as_deref() != Some(commit))
        .map(|(path, _)| {
            let text = repository.committed_text(&path).unwrap_or_else(|err| {
                tracing::warn!(%err, "cannot read the committed text");
                None
            });
            (path, text)
        })
        .collect()
}

/// A failed read: the repository, if it stays open, and why.
type Failure = (Option<Repository>, GitError);

/// One read: opens the repository if that has not happened yet.
fn read(repository: Option<Repository>, git: Git) -> Result<(Repository, Status), Box<Failure>> {
    let repository = match repository {
        Some(repository) => repository,
        None => git.repository().map_err(|err| Box::new((None, err)))?,
    };
    match repository.status() {
        Ok(status) => Ok((repository, status)),
        // Opened anew next time: the repository may be gone.
        Err(err) => Err(Box::new((None, err))),
    }
}

impl MainWindow {
    /// Follows the Git status of the project at `root` until another one is opened. An
    /// untrusted project runs no git.
    pub(super) fn start_git(&mut self, root: &Path, cx: &mut Context<Self>) {
        self.git_generation += 1;
        self.set_git_state(GitState::default(), cx);
        self.clear_bases(cx);
        let git = match Git::for_directory(root, &self.session.git_paths(), self.session.trusted())
        {
            Ok(git) => git,
            Err(err) => {
                tracing::info!(%err, "no Git for this project");
                return;
            }
        };
        let generation = self.git_generation;
        cx.spawn(async move |this, cx| {
            let mut repository = None;
            let mut reported = false;
            loop {
                let (previous, git) = (repository.take(), git.clone());
                let Ok(open) = this.update(cx, |this, cx| this.open_files(cx)) else {
                    break;
                };
                let started = Instant::now();
                let (result, bases) = cx
                    .background_spawn(async move {
                        let result = read(previous, git);
                        let bases = result.as_ref().map_or_else(
                            |_| Vec::new(),
                            |(repository, status)| read_bases(repository, &commit_of(status), open),
                        );
                        (result, bases)
                    })
                    .await;
                let took = started.elapsed();
                let alive = this.update(cx, |this, cx| {
                    if this.git_generation != generation {
                        return false;
                    }
                    match &result {
                        Ok((repository, status)) => {
                            let state = GitState::new(repository.root(), status);
                            this.set_git_state(state, cx);
                            this.set_bases(Some(commit_of(status)), &bases, cx);
                        }
                        Err(failure) => {
                            let err = &failure.1;
                            this.set_git_state(GitState::default(), cx);
                            this.clear_bases(cx);
                            // Once per project, and not for folders without Git.
                            if !reported && !matches!(err, GitError::NotARepository(_)) {
                                reported = true;
                                tracing::warn!(%err, "cannot read the Git status");
                                this.show_message(err.to_string(), cx);
                            }
                        }
                    }
                    true
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
                let pause = match result {
                    Ok((open, _)) => {
                        repository = Some(open);
                        INTERVAL
                    }
                    Err(failure) => {
                        repository = failure.0;
                        IDLE_INTERVAL
                    }
                };
                cx.background_executor()
                    .timer(pause.max(took * SLOWDOWN))
                    .await;
            }
        })
        .detach();
    }

    fn open_files(&self, cx: &Context<Self>) -> Vec<OpenFile> {
        self.tabs
            .iter()
            .filter_map(|editor| {
                let editor = editor.read(cx);
                let path = editor.path()?.to_owned();
                Some((path, editor.base_commit().map(str::to_owned)))
            })
            .collect()
    }

    fn set_bases(&mut self, commit: Option<String>, bases: &[Base], cx: &mut Context<Self>) {
        for (path, text) in bases {
            for editor in self.tabs.iter() {
                if editor.read(cx).path() == Some(path.as_path()) {
                    let (commit, text) = (commit.clone(), text.clone());
                    editor.update(cx, |editor, cx| editor.set_base(commit, text, cx));
                }
            }
        }
    }

    fn clear_bases(&mut self, cx: &mut Context<Self>) {
        for editor in self.tabs.iter() {
            if editor.read(cx).base_commit().is_some() {
                editor.update(cx, |editor, cx| editor.set_base(None, None, cx));
            }
        }
    }

    fn set_git_state(&mut self, state: GitState, cx: &mut Context<Self>) {
        if self.git == state {
            return;
        }
        let files = Arc::clone(&state.files);
        self.git = state;
        self.project_view
            .update(cx, |view, cx| view.set_file_statuses(files, cx));
        cx.notify();
    }
}
