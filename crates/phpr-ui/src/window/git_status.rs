//! The Git status of the project: which files differ and which branch is checked out. Read with
//! `phpr-vcs` off the UI thread, again and again, so that changes from anywhere show up.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::gpui::{AppContext as _, Context, Window};
use phpr_vcs::{
    Change, CommitFile, CommitPart, Entry, EntryKind, Git, GitError, Repository, Status,
};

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
    /// The branch it tracks, if any.
    pub(super) upstream: Option<String>,
    /// Commits that are not pushed and commits that are not pulled.
    pub(super) ahead: u32,
    pub(super) behind: u32,
    pub(super) files: FileStatuses,
    /// The same for the Commit window, ordered by path.
    changes: Vec<crate::commit_view::Change>,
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
        let mut changes: Vec<_> = status
            .entries
            .iter()
            .map(|entry| {
                let mut path = root.to_owned();
                path.extend(entry.path.split('/'));
                crate::commit_view::Change {
                    file: CommitFile {
                        path: entry.path.clone(),
                        original: entry.original.clone(),
                        untracked: entry.kind == EntryKind::Untracked,
                    },
                    path,
                    status: FileStatus::of(entry),
                }
            })
            .collect();
        changes.sort_by(|a, b| a.file.path.cmp(&b.file.path));
        GitState {
            branch,
            upstream: status.branch.upstream.clone(),
            ahead: status.branch.ahead,
            behind: status.branch.behind,
            files: Arc::new(files),
            changes,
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
    /// Forgets the repository of the closed project; a running refresh ends.
    pub(super) fn reset_git(&mut self, cx: &mut Context<Self>) {
        self.git_generation += 1;
        self.repository = None;
        self.git_tabs.drop_log();
        self.sync_git_view(cx);
        self.set_git_state(GitState::default(), cx);
        self.partial_commits.clear();
        self.sync_partial_commits(cx);
        self.clear_bases(cx);
    }

    /// Follows the Git status of the project at `root` until another one is opened. An
    /// untrusted project runs no git.
    pub(super) fn start_git(&mut self, root: &Path, cx: &mut Context<Self>) {
        self.reset_git(cx);
        let git = match Git::for_directory(root, &self.session.git_paths(), self.session.trusted())
        {
            Ok(git) => git,
            Err(err) => {
                tracing::info!(%err, "no Git for this project");
                return;
            }
        };
        let git = git.logging_to(self.console.clone());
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
                            this.repository = Some(repository.clone());
                            // The log follows `HEAD`: a commit, a pull, a checkout.
                            let head = commit_of(status);
                            if this
                                .git_tabs
                                .head
                                .replace(head.clone())
                                .is_some_and(|old| old != head)
                                && let Some(log) = this.git_tabs.log.clone()
                            {
                                log.update(cx, |log, cx| log.refresh(cx));
                            }
                            let state = GitState::new(repository.root(), status);
                            this.set_git_state(state, cx);
                            this.set_bases(Some(commit_of(status)), &bases, cx);
                        }
                        Err(failure) => {
                            this.repository = None;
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

    /// Reads the Git status off the UI thread right now instead of waiting for the polling loop,
    /// for actions that change it: a resolved conflict, for example. A project opened in the
    /// meantime (`git_generation`) discards the result.
    pub(super) fn reread_git_status(&mut self, cx: &mut Context<Self>) {
        let Some(repository) = self.repository.clone() else {
            return;
        };
        let generation = self.git_generation;
        cx.spawn(async move |this, cx| {
            let state = cx
                .background_spawn(async move {
                    repository
                        .status()
                        .ok()
                        .map(|status| GitState::new(repository.root(), &status))
                })
                .await;
            this.update(cx, |this, cx| {
                if this.git_generation == generation
                    && let Some(state) = state
                {
                    this.set_git_state(state, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Commits off the UI thread (hooks may take long) and reads the status right after.
    pub(super) fn run_commit(
        &mut self,
        files: Vec<CommitFile>,
        message: String,
        amend: bool,
        push: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_all_now(cx);
        let Some(repository) = self.repository.clone() else {
            self.commit.update(cx, |view, cx| {
                view.committed(Err("There is no Git repository".to_owned()), window, cx);
            });
            return;
        };
        // Files with blocks left out are committed from the text of the chosen blocks.
        let (whole, chosen): (Vec<CommitFile>, Vec<CommitFile>) = files
            .into_iter()
            .partition(|file| !self.partial_commits.contains_key(&file.path));
        if amend && !chosen.is_empty() {
            self.commit.update(cx, |view, cx| {
                let problem = "Parts of a file cannot be committed with Amend yet".to_owned();
                view.committed(Err(problem), window, cx);
            });
            return;
        }
        let parts: Vec<(String, Vec<bool>, String)> = chosen
            .iter()
            .filter_map(|file| {
                let (included, text) = self.partial_commits.get(&file.path)?;
                Some((file.path.clone(), included.clone(), text.clone()))
            })
            .collect();
        let count = whole.len() + parts.len();
        let committed_names: Vec<String> = whole
            .iter()
            .map(|file| file.path.clone())
            .chain(parts.iter().map(|part| part.0.clone()))
            .collect();
        let files = whole;
        let root = repository.root().to_owned();
        let generation = self.git_generation;
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if parts.is_empty() {
                        repository
                            .commit(&files, &message, amend)
                            .map_err(|err| err.to_string())?;
                    } else {
                        let parts = parts_to_commit(&repository, &root, &parts)?;
                        repository
                            .commit_with_parts(&files, &parts, &message)
                            .map_err(|err| err.to_string())?;
                    }
                    // The list should not show the committed files until the next read.
                    Ok::<_, String>(
                        repository
                            .status()
                            .ok()
                            .map(|status| (GitState::new(repository.root(), &status), status)),
                    )
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                if this.git_generation != generation {
                    return;
                }
                let outcome = match result {
                    Ok(read) => {
                        for name in &committed_names {
                            this.partial_commits.remove(name);
                        }
                        this.sync_partial_commits(cx);
                        if let Some((state, _)) = read {
                            this.set_git_state(state, cx);
                        }
                        let files = if count == 1 { "file" } else { "files" };
                        let message = match (amend, count) {
                            (true, 0) => "Commit message amended".to_owned(),
                            (true, _) => format!("{count} {files} amended"),
                            (false, _) => format!("{count} {files} committed"),
                        };
                        this.show_message(message, cx);
                        if push {
                            this.open_push_dialog(window, cx);
                        }
                        Ok(())
                    }
                    Err(problem) => Err(problem),
                };
                this.commit
                    .update(cx, |view, cx| view.committed(outcome, window, cx));
            })
            .ok();
        })
        .detach();
    }

    /// The message of the last commit, for `Amend`.
    pub(super) fn load_last_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let repository = self.repository.clone();
        cx.spawn_in(window, async move |this, cx| {
            let last = cx
                .background_spawn(async move {
                    repository.map_or_else(
                        || Err("There is no Git repository".to_owned()),
                        |repository| repository.last_message().map_err(|err| err.to_string()),
                    )
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.commit
                    .update(cx, |view, cx| view.set_last_message(last, window, cx));
            })
            .ok();
        })
        .detach();
    }

    /// The recent commit messages, for the history button of the Commit window.
    pub(super) fn load_recent_messages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let repository = self.repository.clone();
        cx.spawn_in(window, async move |this, cx| {
            let messages = cx
                .background_spawn(async move {
                    repository.map_or_else(
                        || Err("There is no Git repository".to_owned()),
                        |repository| {
                            repository
                                .recent_messages(30)
                                .map_err(|err| err.to_string())
                        },
                    )
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.commit.update(cx, |view, cx| {
                    view.set_recent_messages(messages, window, cx)
                });
            })
            .ok();
        })
        .detach();
    }

    fn open_files(&self, cx: &Context<Self>) -> Vec<OpenFile> {
        self.tabs
            .all()
            .filter_map(|editor| {
                let editor = editor.read(cx);
                let path = editor.path()?.to_owned();
                Some((path, editor.base_commit().map(str::to_owned)))
            })
            .collect()
    }

    fn set_bases(&mut self, commit: Option<String>, bases: &[Base], cx: &mut Context<Self>) {
        for (path, text) in bases {
            for editor in self.tabs.all() {
                if editor.read(cx).path() == Some(path.as_path()) {
                    let (commit, text) = (commit.clone(), text.clone());
                    editor.update(cx, |editor, cx| editor.set_base(commit, text, cx));
                }
            }
        }
    }

    fn clear_bases(&mut self, cx: &mut Context<Self>) {
        for editor in self.tabs.all() {
            if editor.read(cx).base_commit().is_some() {
                editor.update(cx, |editor, cx| editor.set_base(None, None, cx));
            }
        }
    }

    /// Drops the chosen blocks of files that are not checked, and tells the Commit window and the
    /// open diff what goes into the commit; call it after every change of `partial_commits` or of
    /// the checked files.
    pub(super) fn sync_partial_commits(&mut self, cx: &mut Context<Self>) {
        let checked = self.commit.read(cx).checked().clone();
        self.partial_commits
            .retain(|name, _| checked.contains(name));
        let names = self.partial_commits.keys().cloned().collect();
        self.commit
            .update(cx, |view, cx| view.set_partial(names, cx));
        if let Some(diff) = &self.diff {
            let parts = self
                .partial_commits
                .iter()
                .map(|(name, (included, _))| (name.clone(), included.clone()))
                .collect();
            diff.update(cx, |view, cx| view.set_included(checked, parts, cx));
        }
    }

    fn set_git_state(&mut self, state: GitState, cx: &mut Context<Self>) {
        if self.git == state {
            return;
        }
        let files = Arc::clone(&state.files);
        let changes = state.changes.clone();
        self.git = state;
        self.commit
            .update(cx, |view, cx| view.set_changes(changes, cx));
        // Files that are gone from the changes are not checked any more.
        self.sync_partial_commits(cx);
        self.project_view
            .update(cx, |view, cx| view.set_file_statuses(files, cx));
        cx.notify();
    }
}

/// The text to commit for files whose blocks were chosen: the last commit with the chosen blocks
/// of the text they were chosen in. A file that changed since then is refused.
fn parts_to_commit(
    repository: &Repository,
    root: &Path,
    chosen: &[(String, Vec<bool>, String)],
) -> Result<Vec<CommitPart>, String> {
    let mut parts = Vec::new();
    for (name, included, chosen_in) in chosen {
        let path = name
            .split('/')
            .fold(root.to_owned(), |path, part| path.join(part));
        let on_disk = std::fs::read_to_string(&path).map_err(|err| format!("{name}: {err}"))?;
        // The editors were saved before; a file that is not as chosen in was changed since.
        if on_disk != *chosen_in {
            return Err(format!(
                "{name} changed after its parts were chosen. Open its diff again."
            ));
        }
        let committed = repository
            .committed_text(&path)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| format!("{name} is not UTF-8 text in the last commit"))?;
        parts.push(CommitPart {
            path: name.clone(),
            text: phpr_editor::partial_text(&committed, &on_disk, included),
        });
    }
    Ok(parts)
}
