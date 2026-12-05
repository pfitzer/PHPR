//! Finding and running git.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use phpr_project::WslPath;

use crate::status::Status;
use crate::trust::is_trusted;

/// The oldest git that has everything used here (`--pathspec-from-file`).
pub const MINIMUM_VERSION: Version = Version(2, 26, 0);

/// What `env` returns when the program does not exist.
const NOT_FOUND: i32 = 127;

/// A git version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// Reads `git version 2.51.1.windows.1`.
    fn parse(output: &str) -> Option<Version> {
        let number = output.trim().strip_prefix("git version ")?;
        let mut parts = number.split(['.', ' ', '-']).map(|part| part.parse().ok());
        Some(Version(
            parts.next()??,
            parts.next()??,
            parts.next().flatten().unwrap_or(0),
        ))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The system whose git is used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum System {
    /// The system PHPR runs on.
    Local,
    /// A WSL distribution.
    Wsl(String),
}

impl fmt::Display for System {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            System::Local if cfg!(windows) => f.write_str("Windows"),
            System::Local => f.write_str("this system"),
            System::Wsl(distro) => write!(f, "the WSL distribution {distro}"),
        }
    }
}

/// Why git could not be used.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    /// The user has not trusted the project.
    #[error("git does not run in {0}: the project is not trusted")]
    Untrusted(PathBuf),
    /// There is no git on the system of the code. There is no fallback.
    #[error("git was not found on {system} (looked for `{program}`)")]
    Missing {
        /// The system.
        system: System,
        /// The configured program or `git`.
        program: String,
    },
    /// The git is too old.
    #[error("git {found} on {system} is too old, at least {MINIMUM_VERSION} is needed")]
    TooOld {
        /// The system.
        system: System,
        /// Its version.
        found: Version,
    },
    /// The directory is not part of a repository.
    #[error("{0} is not in a git repository")]
    NotARepository(PathBuf),
    /// Git, or the way to it, failed.
    #[error("git on {system} failed: {message}")]
    Failed {
        /// The system.
        system: System,
        /// What it said.
        message: String,
    },
}

/// The configured paths of the git executable, per system.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitPaths {
    /// On the system PHPR runs on; `None` means `git` from the `PATH`.
    pub local: Option<String>,
    /// Per WSL distribution.
    pub wsl: BTreeMap<String, String>,
}

/// The git that belongs to a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Git {
    system: System,
    program: String,
    /// The directory as the host sees it.
    directory: PathBuf,
}

impl Git {
    /// The git for `directory`, which must be inside a trusted folder. Nothing is run yet.
    ///
    /// # Errors
    /// [`GitError::Untrusted`].
    pub fn for_directory<P: AsRef<Path>>(
        directory: &Path,
        paths: &GitPaths,
        trusted: &[P],
    ) -> Result<Git, GitError> {
        if !is_trusted(directory, trusted) {
            return Err(GitError::Untrusted(directory.to_owned()));
        }
        let (system, configured) = match WslPath::parse(directory) {
            Some(wsl) => {
                let configured = paths.wsl.get(wsl.distro());
                (System::Wsl(wsl.distro().to_owned()), configured)
            }
            None => (System::Local, paths.local.as_ref()),
        };
        let program = configured
            .map(|path| path.trim())
            .filter(|path| !path.is_empty())
            .unwrap_or("git")
            .to_owned();
        Ok(Git {
            system,
            program,
            directory: directory.to_owned(),
        })
    }

    /// The system whose git this is.
    #[must_use]
    pub fn system(&self) -> &System {
        &self.system
    }

    fn command(&self, args: &[&str], environment: &[(&str, &str)]) -> Command {
        let mut command = match (&self.system, WslPath::parse(&self.directory)) {
            (System::Wsl(distro), Some(wsl)) => {
                let mut command = Command::new("wsl.exe");
                command.args(["-d", distro, "--cd", wsl.linux_path(), "--exec", "env"]);
                command.args(
                    environment
                        .iter()
                        .map(|(name, value)| format!("{name}={value}")),
                );
                command.arg(&self.program).args(args);
                // The messages of `wsl.exe` itself.
                command.env("WSL_UTF8", "1");
                command
            }
            _ => {
                let mut command = Command::new(&self.program);
                command.arg("-C").arg(&self.directory).args(args);
                command.envs(environment.iter().copied());
                // Set when PHPR is started from a hook; they would point at that repository.
                for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
                    command.env_remove(name);
                }
                command
            }
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            // CREATE_NO_WINDOW
            command.creation_flags(0x0800_0000);
        }
        command
    }

    fn missing(&self) -> GitError {
        GitError::Missing {
            system: self.system.clone(),
            program: self.program.clone(),
        }
    }

    fn failed(&self, message: impl Into<String>) -> GitError {
        GitError::Failed {
            system: self.system.clone(),
            message: message.into(),
        }
    }

    /// Runs git and returns its standard output.
    fn run(&self, args: &[&str]) -> Result<String, GitError> {
        let bytes = self.run_bytes(args)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn run_bytes(&self, args: &[&str]) -> Result<Vec<u8>, GitError> {
        // Messages are read, nothing may wait for a password, and reading must not take locks
        // away from the user's own git.
        let environment = [
            ("LC_ALL", "C"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_OPTIONAL_LOCKS", "0"),
        ];
        self.execute(args, &environment, None)
    }

    /// Runs git with `input` on its standard input.
    fn execute(
        &self,
        args: &[&str],
        environment: &[(&str, &str)],
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>, GitError> {
        let mut command = self.command(args, environment);
        command
            .stdin(match input {
                Some(_) => Stdio::piped(),
                None => Stdio::null(),
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let spawned = command.spawn().and_then(|mut child| {
            if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
                // A program that ends without reading is reported by its status.
                if let Err(err) = stdin.write_all(input) {
                    tracing::debug!(%err, "git did not read its input");
                }
            }
            child.wait_with_output()
        });
        let output: Output = spawned.map_err(|err| {
            if self.system == System::Local && err.kind() == io::ErrorKind::NotFound {
                // The directory may be what is missing.
                if self.directory.is_dir() {
                    return self.missing();
                }
            }
            self.failed(err.to_string())
        })?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        if self.system != System::Local && output.status.code() == Some(NOT_FOUND) {
            return Err(self.missing());
        }
        let mut message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if message.is_empty() {
            message = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        }
        if message.contains("not a git repository") {
            return Err(GitError::NotARepository(self.directory.clone()));
        }
        Err(self.failed(message))
    }

    /// The version, if it is new enough.
    ///
    /// # Errors
    /// If git is missing, too old or cannot be run.
    pub fn version(&self) -> Result<Version, GitError> {
        let output = self.run(&["--version"])?;
        let found = Version::parse(&output)
            .ok_or_else(|| self.failed(format!("unknown version: {}", output.trim())))?;
        if found < MINIMUM_VERSION {
            return Err(GitError::TooOld {
                system: self.system.clone(),
                found,
            });
        }
        Ok(found)
    }

    /// Opens the repository the directory belongs to.
    ///
    /// # Errors
    /// If git is unusable or the directory is not in a repository.
    pub fn repository(self) -> Result<Repository, GitError> {
        self.version()?;
        // The way up from the directory (`../../`), so that the root is written like the
        // directory is, and not as git resolves it.
        let up = self.run(&["rev-parse", "--show-cdup"])?;
        let steps = up.matches("../").count();
        let root = self
            .directory
            .ancestors()
            .nth(steps)
            .ok_or_else(|| self.failed(format!("unexpected repository path: {up}")))?
            .to_owned();
        Ok(Repository { git: self, root })
    }
}

/// A file to commit, as the status names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitFile {
    /// The path from the root of the repository.
    pub path: String,
    /// The former path of a renamed file; it is committed with it.
    pub original: Option<String>,
    /// The file is not yet known to git.
    pub untracked: bool,
}

/// A repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    git: Git,
    root: PathBuf,
}

impl Repository {
    /// The top folder of the work tree, written like the directory it was opened from.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The git in use.
    #[must_use]
    pub fn git(&self) -> &Git {
        &self.git
    }

    /// Commits exactly these files with their content in the work tree; whatever else is staged
    /// stays staged. Hooks run, with the user's configuration.
    ///
    /// # Errors
    /// What git or a hook said; nothing is committed then.
    pub fn commit(&self, files: &[CommitFile], message: &str) -> Result<(), GitError> {
        // At the root, so that the paths mean what the status said.
        let git = Git {
            directory: self.root.clone(),
            ..self.git.clone()
        };
        // Hooks see the user's own language and locks; only a password prompt cannot work.
        let environment = [("GIT_TERMINAL_PROMPT", "0")];
        let pathspecs = |paths: Vec<&str>| -> Vec<u8> {
            paths
                .iter()
                // Names with `*` or `[` are files, not patterns.
                .flat_map(|path| format!(":(literal){path}\0").into_bytes())
                .collect()
        };
        const FROM_INPUT: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];
        let untracked: Vec<&str> = files
            .iter()
            .filter(|file| file.untracked)
            .map(|file| file.path.as_str())
            .collect();
        if !untracked.is_empty() {
            let args = ["add", FROM_INPUT[0], FROM_INPUT[1]];
            git.execute(&args, &environment, Some(&pathspecs(untracked.clone())))?;
        }
        let all = files
            .iter()
            .flat_map(|file| std::iter::once(&file.path).chain(&file.original))
            .map(String::as_str)
            .collect();
        let args = ["commit", "-m", message, FROM_INPUT[0], FROM_INPUT[1]];
        let result = git.execute(&args, &environment, Some(&pathspecs(all)));
        if result.is_err() && !untracked.is_empty() {
            // Leave the files as unversioned as they were.
            let args = ["reset", "-q", FROM_INPUT[0], FROM_INPUT[1]];
            if let Err(err) = git.execute(&args, &environment, Some(&pathspecs(untracked))) {
                tracing::warn!(%err, "cannot unstage the new files again");
            }
        }
        result.map(|_| ())
    }

    /// The text of a file as of the last commit. `None` if the commit does not have it (a new
    /// file, no commit yet), if it is outside the repository or not UTF-8.
    ///
    /// # Errors
    /// If git fails.
    pub fn committed_text(&self, path: &Path) -> Result<Option<String>, GitError> {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return Ok(None);
        };
        let parts: Vec<_> = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect();
        let object = format!("HEAD:{}", parts.join("/"));
        match self.git.run_bytes(&["cat-file", "blob", &object]) {
            Ok(bytes) => Ok(String::from_utf8(bytes).ok().map(|text| {
                text.trim_start_matches(|c| u32::from(c) == 0xFEFF)
                    .to_owned()
            })),
            // The messages for a path or a commit that does not exist.
            Err(GitError::Failed { message, .. })
                if message.contains("does not exist")
                    || message.contains("exists on disk, but not in")
                    || message.contains("Not a valid object name")
                    || message.contains("invalid object name") =>
            {
                Ok(None)
            }
            Err(err) => Err(err),
        }
    }

    /// The branch and all files that differ, untracked ones included.
    ///
    /// # Errors
    /// If git fails or its output is not understood.
    pub fn status(&self) -> Result<Status, GitError> {
        let output = self.git.run(&[
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=all",
            "-z",
        ])?;
        Status::parse(&output)
            .map_err(|record| self.git.failed(format!("unknown status record: {record}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_versions() {
        let parse = Version::parse;
        assert_eq!(
            parse("git version 2.51.1.windows.1\r\n"),
            Some(Version(2, 51, 1))
        );
        assert_eq!(parse("git version 2.43.0"), Some(Version(2, 43, 0)));
        assert_eq!(parse("git version 3.0"), Some(Version(3, 0, 0)));
        assert_eq!(parse("hg 1.0"), None);
        assert!(Version(2, 25, 9) < MINIMUM_VERSION);
    }
}
