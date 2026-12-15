//! Finding and running git.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, BufRead as _, BufReader, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};

use phpr_project::WslPath;

use crate::console::Console;
use crate::status::Status;
use crate::trust::is_trusted;

/// The oldest git that has everything used here (`--pathspec-from-file`).
pub const MINIMUM_VERSION: Version = Version(2, 26, 0);

/// What `env` returns when the program does not exist.
const NOT_FOUND: i32 = 127;

/// Run by `sh` in a distribution: starts the user's login shell, interactive so that it reads
/// everything the Terminal reads, and in it `$1` (a script) with the remaining arguments. Shells
/// that do not understand `sh` syntax are replaced by `bash`.
const IN_LOGIN_SHELL: &str = r#"inner=$1; shift
shell=$(getent passwd "$(id -u)" | cut -d: -f7)
case ${shell##*/} in bash|zsh|sh|dash|ksh) ;; *) shell=bash ;; esac
exec "$shell" -ilc 'exec sh -c "$0" sh "$@"' "$inner" "$@""#;

/// What the script below writes in front of the path of the program it runs.
const PROGRAM_MARK: &str = "phpr-program:";

/// Loads the environment `direnv` gives the folder, if `direnv` is installed (it refuses folders
/// whose `.envrc` the user has not allowed), says which program is found there and runs it.
const WITH_DIRENV: &str = r#"report='printf "phpr-program:%s\n" "$(command -v "$1")" >&2; exec "$@"'
if command -v direnv >/dev/null 2>&1; then
exec direnv exec . sh -c "$report" sh "$@"
fi
exec sh -c "$report" sh "$@""#;

/// Where a program of the distribution runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Environment {
    /// As the distribution starts programs: fast, and nothing writes to the output.
    Plain,
    /// With what the user's shell and `direnv` set up, for hooks and the tools they call.
    Shell,
}

/// What a shell without a terminal says about that.
fn shell_noise(line: &str) -> bool {
    line.contains("cannot set terminal process group")
        || line.contains("no job control in this shell")
}

fn locked(line: &Mutex<String>) -> MutexGuard<'_, String> {
    line.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads a stream to its end and hands every line (also those ending in `\r`, as progress does)
/// to `line`, which says whether to keep it.
pub(crate) fn collect(
    stream: Option<impl Read>,
    mut line: impl FnMut(&str) -> bool,
) -> io::Result<Vec<u8>> {
    let mut kept = Vec::new();
    let Some(stream) = stream else {
        return Ok(kept);
    };
    let mut stream = BufReader::new(stream);
    let mut piece = Vec::new();
    loop {
        let buffer = stream.fill_buf()?;
        let ended = buffer.is_empty();
        let end = buffer.iter().position(|&b| b == b'\n' || b == b'\r');
        let take = end.map_or(buffer.len(), |at| at + 1);
        piece.extend_from_slice(&buffer[..take]);
        stream.consume(take);
        if (end.is_some() || ended) && !piece.is_empty() {
            let text = String::from_utf8_lossy(&piece);
            let text = text.trim_end_matches(['\n', '\r']);
            // Bytes that are not text (file contents) are handed on unchanged.
            if text.is_empty() || line(text) {
                kept.extend_from_slice(&piece);
            }
            piece.clear();
        }
        if ended {
            return Ok(kept);
        }
    }
}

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
    /// The user ended the operation.
    #[error("cancelled")]
    Cancelled,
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
    /// Records the commands that change something.
    console: Console,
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
            console: Console::default(),
        })
    }

    /// The git for a clone: it runs in `directory`, which has to exist, and needs no trust (the
    /// user asked for this clone, and nothing of the new folder runs before they are asked about
    /// trusting it). Nothing is run yet.
    pub(crate) fn for_clone(directory: &Path, paths: &GitPaths) -> Git {
        let (system, configured) = match WslPath::parse(directory) {
            Some(wsl) => (
                System::Wsl(wsl.distro().to_owned()),
                paths.wsl.get(wsl.distro()),
            ),
            None => (System::Local, paths.local.as_ref()),
        };
        let program = configured
            .map(|path| path.trim())
            .filter(|path| !path.is_empty())
            .unwrap_or("git")
            .to_owned();
        Git {
            system,
            program,
            directory: directory.to_owned(),
            console: Console::default(),
        }
    }

    /// Records the commands that change something or talk to a remote in `console`.
    #[must_use]
    pub fn logging_to(mut self, console: Console) -> Git {
        self.console = console;
        self
    }

    /// The system whose git this is.
    #[must_use]
    pub fn system(&self) -> &System {
        &self.system
    }

    pub(crate) fn command(
        &self,
        args: &[&str],
        variables: &[(&str, &str)],
        environment: Environment,
    ) -> Command {
        // Only changed on Windows (below).
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut command = match (&self.system, WslPath::parse(&self.directory)) {
            (System::Wsl(distro), Some(wsl)) => {
                let mut command = Command::new("wsl.exe");
                command.args(["-d", distro, "--cd", wsl.linux_path(), "--exec", "env"]);
                command.args(
                    variables
                        .iter()
                        .map(|(name, value)| format!("{name}={value}")),
                );
                if environment == Environment::Shell {
                    // `direnv` would list the names of all variables it sets.
                    command.arg("DIRENV_LOG_FORMAT=");
                    command.args(["sh", "-c", IN_LOGIN_SHELL, "sh", WITH_DIRENV]);
                }
                command.arg(&self.program).args(args);
                // The messages of `wsl.exe` itself.
                command.env("WSL_UTF8", "1");
                command
            }
            _ => {
                let mut command = Command::new(&self.program);
                command.arg("-C").arg(&self.directory).args(args);
                // Set when PHPR is started from a hook; they would point at that repository.
                for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
                    command.env_remove(name);
                }
                // After them: a caller may set them on purpose.
                command.envs(variables.iter().copied());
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

    pub(crate) fn missing(&self) -> GitError {
        GitError::Missing {
            system: self.system.clone(),
            program: self.program.clone(),
        }
    }

    pub(crate) fn failed(&self, message: impl Into<String>) -> GitError {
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

    pub(crate) fn run_bytes(&self, args: &[&str]) -> Result<Vec<u8>, GitError> {
        // Messages are read, nothing may wait for a password, and reading must not take locks
        // away from the user's own git.
        let variables = [
            ("LC_ALL", "C"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_OPTIONAL_LOCKS", "0"),
        ];
        self.execute(args, &variables, Environment::Plain, None)
    }

    /// Runs git with `input` on its standard input.
    fn execute(
        &self,
        args: &[&str],
        variables: &[(&str, &str)],
        environment: Environment,
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>, GitError> {
        let mut command = self.command(args, variables, environment);
        command
            .stdin(match input {
                Some(_) => Stdio::piped(),
                None => Stdio::null(),
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // What runs in the user's environment changes something or talks to a remote.
        let log = (environment == Environment::Shell).then(|| {
            (
                self.console.clone(),
                Mutex::new(self.command_line(&self.program, args)),
            )
        });
        let record = log.as_ref().map(|(console, line)| {
            let id = console.start(&locked(line));
            (console, id)
        });
        let spawned = command.spawn().and_then(|mut child| {
            let stdin = child.stdin.take();
            let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
            std::thread::scope(|scope| {
                if let (Some(input), Some(mut stdin)) = (input, stdin) {
                    scope.spawn(move || {
                        // A program that ends without reading is reported by its status.
                        if let Err(err) = stdin.write_all(input) {
                            tracing::debug!(%err, "git did not read its input");
                        }
                    });
                }
                let errors = scope.spawn(|| {
                    collect(stderr, |line| {
                        let Some((console, id)) = record else {
                            return true;
                        };
                        if let Some(program) = line.strip_prefix(PROGRAM_MARK) {
                            console.rename(id, &self.command_line(program, args));
                            return false;
                        }
                        if !shell_noise(line) {
                            console.output(id, true, line);
                        }
                        true
                    })
                });
                let output = collect(stdout, |line| {
                    if let Some((console, id)) = record {
                        console.output(id, false, line);
                    }
                    true
                });
                let errors = errors.join().unwrap_or_else(|_| Ok(Vec::new()));
                Ok((output?, errors?))
            })
            .and_then(|(stdout, stderr)| {
                Ok(Output {
                    status: child.wait()?,
                    stdout,
                    stderr,
                })
            })
        });
        if let Some((console, id)) = record {
            let failure = match &spawned {
                Ok(output) if output.status.success() => None,
                Ok(output) => Some(match output.status.code() {
                    Some(code) => format!("failed with exit code {code}"),
                    None => "was ended".to_owned(),
                }),
                Err(err) => Some(err.to_string()),
            };
            console.finish(id, failure.as_deref());
        }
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
        let mut message = String::from_utf8_lossy(&output.stderr)
            .lines()
            .filter(|line| !shell_noise(line))
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_owned();
        if message.is_empty() {
            message = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        }
        if message.contains("not a git repository") {
            return Err(GitError::NotARepository(self.directory.clone()));
        }
        Err(self.failed(message))
    }

    /// How a command is shown in the console.
    fn command_line(&self, program: &str, args: &[&str]) -> String {
        let directory = self.directory.display();
        let args: Vec<String> = args
            .iter()
            .map(|arg| {
                if arg.contains([' ', '\n', '"']) {
                    format!("{arg:?}")
                } else {
                    (*arg).to_owned()
                }
            })
            .collect();
        format!("[{directory}] {program} {}", args.join(" "))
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

    /// Runs a command that only reads, at the root.
    pub(crate) fn read(&self, args: &[&str]) -> Result<String, GitError> {
        self.at_root().run(args)
    }

    /// Runs a command that talks to a remote, with the user's environment.
    pub(crate) fn send(&self, args: &[&str]) -> Result<(), GitError> {
        let git = self.at_root();
        let mut variables = vec![("GIT_TERMINAL_PROMPT", "0")];
        // Without a terminal `ssh` must fail instead of waiting for a passphrase that nobody
        // can type. A command the user configured stays theirs.
        if git.system == System::Local
            && std::env::var_os("GIT_SSH_COMMAND").is_none()
            && git.run(&["config", "core.sshCommand"]).is_err()
        {
            variables.push(("GIT_SSH_COMMAND", "ssh -o BatchMode=yes"));
        }
        git.execute(args, &variables, Environment::Shell, None)
            .map(|_| ())
    }

    /// An error of this repository that git did not have to report.
    pub(crate) fn refuse(&self, message: &str) -> GitError {
        self.git.failed(message)
    }

    /// The git of this repository, run at its root.
    fn at_root(&self) -> Git {
        Git {
            directory: self.root.clone(),
            ..self.git.clone()
        }
    }

    /// Commits exactly these files with their content in the work tree; whatever else is staged
    /// stays staged. Hooks run, with the user's configuration.
    ///
    /// # Errors
    /// What git or a hook said; nothing is committed then.
    pub fn commit(&self, files: &[CommitFile], message: &str, amend: bool) -> Result<(), GitError> {
        // At the root, so that the paths mean what the status said.
        let git = self.at_root();
        // Hooks see the user's own language and locks; only a password prompt cannot work.
        let variables = [("GIT_TERMINAL_PROMPT", "0")];
        // Hooks and filters need the tools the user has in a terminal.
        let run = |args: &[&str], input: &[u8]| {
            git.execute(args, &variables, Environment::Shell, Some(input))
        };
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
            run(&args, &pathspecs(untracked.clone()))?;
        }
        let all = files
            .iter()
            .flat_map(|file| std::iter::once(&file.path).chain(&file.original))
            .map(String::as_str)
            .collect();
        let all: Vec<&str> = all;
        let mut args = vec!["commit", "-m", message];
        if amend {
            args.push("--amend");
        }
        // A merge is committed as a whole: git refuses to commit only some files of it.
        let merging = self.is_merging();
        let input = if merging {
            Vec::new()
        } else if all.is_empty() {
            // Only the message: nothing that happens to be staged goes along.
            args.push("--only");
            Vec::new()
        } else {
            args.extend(FROM_INPUT);
            pathspecs(all)
        };
        let result = run(&args, &input);
        if result.is_err() && !untracked.is_empty() {
            // Leave the files as unversioned as they were.
            let args = ["reset", "-q", FROM_INPUT[0], FROM_INPUT[1]];
            if let Err(err) = run(&args, &pathspecs(untracked)) {
                tracing::warn!(%err, "cannot unstage the new files again");
            }
        }
        result.map(|_| ())
    }

    /// Runs a read-only command with something on its standard input.
    pub(crate) fn run_with_input(
        &self,
        args: &[&str],
        variables: &[(&str, &str)],
        environment: Environment,
        input: &[u8],
    ) -> Result<Vec<u8>, GitError> {
        self.at_root()
            .execute(args, variables, environment, Some(input))
    }

    /// The text of a file as of the last commit. `None` if the commit does not have it (a new
    /// file, no commit yet), if it is outside the repository or not UTF-8.
    ///
    /// # Errors
    /// If git fails.
    pub fn committed_text(&self, path: &Path) -> Result<Option<String>, GitError> {
        self.text_at("HEAD", path)
    }

    /// The text of a file in a commit (or any revision git understands). `None` if the commit
    /// does not have the file or it is not UTF-8.
    ///
    /// # Errors
    /// If git fails.
    pub fn text_at(&self, revision: &str, path: &Path) -> Result<Option<String>, GitError> {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return Ok(None);
        };
        let parts: Vec<_> = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect();
        let object = format!("{revision}:{}", parts.join("/"));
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
