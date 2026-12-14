//! `git clone` for the Welcome screen: checks the request, runs the clone with progress and the
//! possibility to cancel, and takes away what a failed or cancelled clone left behind.
//!
//! Every function that runs git blocks: call them off the UI thread.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use phpr_project::WslPath;

use crate::console::Console;
use crate::git::{Git, GitError, GitPaths, collect};

/// How often a running clone is looked at for the cancel flag.
const POLL: Duration = Duration::from_millis(100);

/// Why a clone request is refused before git is asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CloneProblem {
    /// No URL was given.
    #[error("Enter the URL of the repository")]
    EmptyUrl,
    /// The URL would be read as an option of git.
    #[error("The URL must not start with a dash")]
    UrlIsAnOption,
    /// The URL has a line break or a control character in it.
    #[error("The URL must not contain control characters")]
    UrlHasControlCharacters,
    /// No directory was given.
    #[error("Enter the directory to clone into")]
    EmptyDirectory,
    /// The directory is not an absolute path.
    #[error("The directory must be an absolute path")]
    DirectoryNotAbsolute,
    /// There is something in the directory already.
    #[error("{0} exists and is not empty")]
    DirectoryNotEmpty(PathBuf),
    /// A file is where the directory should be.
    #[error("{0} is a file")]
    DirectoryIsAFile(PathBuf),
}

/// Checks a clone request without touching the network.
///
/// # Errors
/// What is wrong with the URL or the directory.
pub fn validate_clone(url: &str, directory: &str) -> Result<(), CloneProblem> {
    let url = url.trim();
    if url.is_empty() {
        return Err(CloneProblem::EmptyUrl);
    }
    if url.starts_with('-') {
        return Err(CloneProblem::UrlIsAnOption);
    }
    if url.chars().any(char::is_control) {
        return Err(CloneProblem::UrlHasControlCharacters);
    }
    let directory = directory.trim();
    if directory.is_empty() {
        return Err(CloneProblem::EmptyDirectory);
    }
    let path = Path::new(directory);
    if !path.is_absolute() {
        return Err(CloneProblem::DirectoryNotAbsolute);
    }
    if path.is_file() {
        return Err(CloneProblem::DirectoryIsAFile(path.to_owned()));
    }
    if path.is_dir() && std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some()) {
        return Err(CloneProblem::DirectoryNotEmpty(path.to_owned()));
    }
    Ok(())
}

/// The name git gives the folder of a clone of `url`: the last part of the path without `.git`
/// (`https://host/team/app.git` and `git@host:team/app.git` are `app`). Empty if there is none.
#[must_use]
pub fn repository_name(url: &str) -> String {
    let url = url.trim().trim_end_matches(['/', '\\']);
    let url = url.strip_suffix(".git").unwrap_or(url);
    let last = url.rsplit(['/', '\\', ':']).next().unwrap_or("");
    last.chars()
        .filter(|c| !c.is_control() && !matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
        .collect()
}

/// How far a clone is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneProgress {
    /// What git is doing: `Receiving objects`, `Resolving deltas`, ...
    pub phase: String,
    /// How much of it is done, in percent, if git says.
    pub percent: Option<u8>,
}

impl CloneProgress {
    /// Reads a progress line of git (`Receiving objects:  45% (45/100), 1.00 MiB | 1.00 MiB/s`).
    /// `None` for every other line (`Cloning into ...`, `remote: ...`, messages).
    #[must_use]
    pub fn parse(line: &str) -> Option<CloneProgress> {
        let line = line.trim();
        let line = line.strip_prefix("remote: ").unwrap_or(line);
        let (phase, rest) = line.split_once(':')?;
        if phase.is_empty() || phase.contains(char::is_whitespace) && phase.split(' ').count() > 3 {
            return None;
        }
        let first = rest.split_whitespace().next()?;
        let percent = first.strip_suffix('%')?.parse::<u8>().ok()?;
        Some(CloneProgress {
            phase: phase.to_owned(),
            percent: Some(percent.min(100)),
        })
    }
}

/// What a line of git says that is worth telling the user when the clone fails.
fn is_message(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty()
        && CloneProgress::parse(line).is_none()
        && !line.starts_with("Cloning into")
        && !line.starts_with("remote: Enumerating")
        && !line.starts_with("remote: Counting")
        && !line.starts_with("remote: Compressing")
        && !line.starts_with("remote: Total")
}

/// The nearest folder of `path` that exists: git is started there.
fn existing_ancestor(path: &Path) -> Option<&Path> {
    path.ancestors().find(|dir| dir.is_dir())
}

/// Clones `url` into `target`, which must not exist or be empty (see [`validate_clone`]). Git is
/// that of the system the target lies on (a WSL distribution for a path there). Nothing is asked
/// on a terminal: credentials come from the user's credential helper. `progress` gets every line
/// git writes; `cancel` ends the clone when it is set. A failed or cancelled clone leaves no
/// folder behind that it made.
///
/// # Errors
/// [`GitError::Cancelled`], or what git said.
pub fn clone_repository(
    paths: &GitPaths,
    url: &str,
    target: &Path,
    console: &Console,
    cancel: &AtomicBool,
    mut progress: impl FnMut(&str) + Send,
) -> Result<(), GitError> {
    let url = url.trim();
    let existed = target.is_dir();
    let Some(start) = existing_ancestor(target) else {
        return Err(GitError::Failed {
            system: crate::git::System::Local,
            message: format!("{} cannot be reached", target.display()),
        });
    };
    let git = Git::for_clone(start, paths).logging_to(console.clone());
    if cancel.load(Ordering::Relaxed) {
        return Err(GitError::Cancelled);
    }
    // Where git writes: the path as the system of the git knows it.
    let destination = match WslPath::parse(target) {
        Some(wsl) => wsl.linux_path().to_owned(),
        None => target.to_string_lossy().into_owned(),
    };
    let args = ["clone", "--progress", "--", url, destination.as_str()];
    let mut command = git.command(
        &args,
        &[("LC_ALL", "C"), ("GIT_TERMINAL_PROMPT", "0")],
        crate::git::Environment::Plain,
    );
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let id = console.start(&format!("git clone {url} {destination}"));
    let outcome = run(&git, command, console, id, cancel, &mut progress);
    let failure = match &outcome {
        Ok(()) => None,
        Err(GitError::Cancelled) => Some("was cancelled".to_owned()),
        Err(err) => Some(err.to_string()),
    };
    console.finish(id, failure.as_deref());
    if outcome.is_err() {
        remove_leftovers(target, existed);
    }
    outcome
}

/// Runs the prepared clone and waits for it, looking at `cancel`.
fn run(
    git: &Git,
    mut command: std::process::Command,
    console: &Console,
    id: u64,
    cancel: &AtomicBool,
    progress: &mut (impl FnMut(&str) + Send),
) -> Result<(), GitError> {
    let mut child = command.spawn().map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            git.missing()
        } else {
            git.failed(err.to_string())
        }
    })?;
    let stderr = child.stderr.take();
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| {
            collect(stderr, |line| {
                progress(line);
                if CloneProgress::parse(line).is_none() {
                    console.output(id, true, line);
                }
                is_message(line)
            })
        });
        let status = loop {
            if cancel.load(Ordering::Relaxed) {
                // Ending git closes its output, which ends the reader.
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(GitError::Cancelled);
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => std::thread::sleep(POLL),
                Err(err) => return Err(git.failed(err.to_string())),
            }
        };
        let said = reader
            .join()
            .ok()
            .and_then(Result::ok)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default();
        if status.success() {
            return Ok(());
        }
        let message = said
            .lines()
            .map(|line| line.trim_end_matches(['\n', '\r']))
            .filter(|line| !line.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        Err(git.failed(if message.is_empty() {
            "the clone failed".to_owned()
        } else {
            message
        }))
    })
}

/// Removes what a clone that did not finish made: the folder, unless it was there before with
/// something of the user's in it (a target is empty or missing, so this is nothing of theirs).
fn remove_leftovers(target: &Path, existed: bool) {
    let result = if existed {
        // Keep the folder the user chose, empty it.
        std::fs::read_dir(target).and_then(|entries| {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    std::fs::remove_dir_all(&path)?;
                } else {
                    std::fs::remove_file(&path)?;
                }
            }
            Ok(())
        })
    } else {
        std::fs::remove_dir_all(target)
    };
    if let Err(err) = result
        && err.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(%err, target = %target.display(), "could not remove what the clone left");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_repository_comes_from_its_url() {
        assert_eq!(repository_name("https://github.com/team/app.git"), "app");
        assert_eq!(repository_name("https://github.com/team/app"), "app");
        assert_eq!(repository_name("https://github.com/team/app/"), "app");
        assert_eq!(repository_name("git@github.com:team/app.git"), "app");
        assert_eq!(repository_name("ssh://git@host:2222/srv/app.git"), "app");
        assert_eq!(repository_name("C:\\repos\\app.git"), "app");
        assert_eq!(repository_name("/srv/git/app.git"), "app");
        assert_eq!(repository_name(""), "");
        assert_eq!(repository_name("  app  "), "app");
    }

    #[test]
    fn requests_that_cannot_work_are_refused() {
        let dir = std::env::temp_dir().join(format!("phpr-clone-validate-{}", std::process::id()));
        let dir_text = dir.to_string_lossy().into_owned();
        assert_eq!(validate_clone("", &dir_text), Err(CloneProblem::EmptyUrl));
        assert_eq!(
            validate_clone("--upload-pack=x", &dir_text),
            Err(CloneProblem::UrlIsAnOption)
        );
        assert_eq!(
            validate_clone("a\nb", &dir_text),
            Err(CloneProblem::UrlHasControlCharacters)
        );
        assert_eq!(
            validate_clone("https://h/a.git", " "),
            Err(CloneProblem::EmptyDirectory)
        );
        assert_eq!(
            validate_clone("https://h/a.git", "relative/dir"),
            Err(CloneProblem::DirectoryNotAbsolute)
        );
        assert_eq!(validate_clone("https://h/a.git", &dir_text), Ok(()));
        std::fs::create_dir_all(&dir).unwrap();
        // An empty folder is fine, one with something in it is not, a file is not.
        assert_eq!(validate_clone("https://h/a.git", &dir_text), Ok(()));
        std::fs::write(dir.join("x"), "x").unwrap();
        assert_eq!(
            validate_clone("https://h/a.git", &dir_text),
            Err(CloneProblem::DirectoryNotEmpty(dir.clone()))
        );
        let file = dir.join("x").to_string_lossy().into_owned();
        assert!(matches!(
            validate_clone("https://h/a.git", &file),
            Err(CloneProblem::DirectoryIsAFile(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn progress_lines_are_read_and_messages_are_not() {
        let line = "Receiving objects:  45% (45/100), 1.00 MiB | 1.00 MiB/s";
        assert_eq!(
            CloneProgress::parse(line),
            Some(CloneProgress {
                phase: "Receiving objects".to_owned(),
                percent: Some(45)
            })
        );
        assert_eq!(
            CloneProgress::parse("remote: Compressing objects: 100% (10/10), done."),
            Some(CloneProgress {
                phase: "Compressing objects".to_owned(),
                percent: Some(100)
            })
        );
        assert_eq!(CloneProgress::parse("Cloning into 'app'..."), None);
        assert_eq!(
            CloneProgress::parse("fatal: repository 'x' does not exist"),
            None
        );
        assert!(is_message("fatal: repository 'x' does not exist"));
        assert!(!is_message("Cloning into 'app'..."));
        assert!(!is_message("Receiving objects:  45% (45/100)"));
    }
}
