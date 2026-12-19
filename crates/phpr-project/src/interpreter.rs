//! The PHP interpreter of a project (ADR 0003): the one of the system PHPR runs on, or, for a
//! project in a WSL distribution, the `php` of the distribution, found the way the user's
//! terminal finds it (login shell and `direnv`) or at a configured path. Commands run in the
//! project folder, and paths are translated between the Windows and the Linux form at the
//! boundary.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::docker::{Docker, DockerError, classify};
use crate::docker_run::{DockerKind, DockerRun, DockerTarget, PathMap};
use crate::executables::{ExecutablePaths, Source};
use crate::location::{Location, WslPath};
use crate::wsl_shell::{self, NOT_FOUND, PROGRAM_MARK, is_shell_noise};

/// The configured `php` executables: for the project, for the WSL distribution, for all local
/// projects.
pub type PhpPaths = ExecutablePaths;

/// Why `php` could not be run.
#[derive(Debug, thiserror::Error)]
pub enum InterpreterError {
    /// There is no such program.
    #[error("PHP was not found: `{program}` {place}")]
    NotFound {
        /// What was looked for.
        program: String,
        /// Where (`on this system`, `in the WSL distribution X`).
        place: String,
    },
    /// `direnv` does not run the program: it has not been told that the `.envrc` of the folder
    /// may be loaded.
    #[error(
        "The environment of the project is not allowed yet. Run `direnv allow` in the project \
         folder ({detail})"
    )]
    Blocked {
        /// What `direnv` said.
        detail: String,
    },
    /// The project must be trusted before Docker starts what its Compose file says.
    #[error("Docker runs only for trusted projects: trust the project first")]
    Untrusted,
    /// The program did not answer in time. A Nix environment that is loaded for the first time
    /// is built or downloaded first, which can take minutes, and goes on in the distribution.
    #[error(
        "PHP did not answer within {seconds} seconds {place}. An environment that is loaded for \
         the first time can take minutes and keeps loading: try again later"
    )]
    TimedOut {
        /// Where.
        place: String,
        /// How long it was waited for.
        seconds: u64,
    },
    /// The program could not be started or ended with a message instead of an answer.
    #[error("cannot run PHP {place}: {message}")]
    Failed {
        /// Where.
        place: String,
        /// What went wrong.
        message: String,
    },
}

/// What `php` says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpInfo {
    /// `PHP_VERSION`, for example `8.3.6`.
    pub version: String,
    /// `PHP_BINARY`: the executable, as the system it runs on writes it.
    pub binary: String,
}

/// What a PHP run wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpOutput {
    /// The exit code; `None` if the program was ended by a signal.
    pub code: Option<i32>,
    /// Standard output, as the program wrote it (Linux paths in a WSL project).
    pub stdout: String,
    /// Standard error without what the shell added, as the program wrote it.
    pub stderr: String,
}

/// The `php` that belongs to a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpInterpreter {
    location: Location,
    program: String,
    source: Source,
    directory: PathBuf,
    /// Set for a project that runs its PHP in a container (ADR 0010).
    docker: Option<DockerRun>,
}

impl PhpInterpreter {
    /// The interpreter for commands run in `directory`: that of the WSL distribution if the folder
    /// is in one, else the one of this system.
    #[must_use]
    pub fn for_directory(directory: &Path, paths: &PhpPaths) -> PhpInterpreter {
        let location = Location::of(directory);
        let chosen = paths.choose(directory);
        let program = chosen.program.unwrap_or_else(|| "php".to_owned());
        PhpInterpreter {
            location,
            program,
            source: chosen.source,
            directory: directory.to_owned(),
            docker: None,
        }
    }

    /// The interpreter of a project that runs PHP in a container: the folder stays here, only
    /// the commands run in the container, and the paths among the arguments and in the output are
    /// translated through `target.workdir` (ADR 0010). `running` says whether the service or
    /// container runs now ([`Docker::is_running`], a question to ask off the UI thread): it is
    /// started with `exec` then, and with `run --rm` if it is a stopped service or an image.
    ///
    /// # Errors
    /// [`InterpreterError::Untrusted`] unless the project is `trusted`, and
    /// [`InterpreterError::Failed`] if the folder in the container is not set or a stopped
    /// container is named (PHPR starts no long-lived containers).
    pub fn for_docker(
        directory: &Path,
        target: &DockerTarget,
        running: bool,
        trusted: bool,
    ) -> Result<PhpInterpreter, InterpreterError> {
        let docker = Docker::for_directory(directory);
        PhpInterpreter::for_docker_with(docker, directory, target, running, trusted)
    }

    /// Like [`for_docker`](Self::for_docker), starting the container with `docker` (another
    /// program, or the one of a WSL distribution).
    ///
    /// # Errors
    /// As [`for_docker`](Self::for_docker).
    pub fn for_docker_with(
        docker: Docker,
        directory: &Path,
        target: &DockerTarget,
        running: bool,
        trusted: bool,
    ) -> Result<PhpInterpreter, InterpreterError> {
        PhpInterpreter::for_docker_in(docker, directory, directory, target, running, trusted)
    }

    /// Like [`for_docker_with`](Self::for_docker_with) for a command that runs in `working`, a
    /// folder of the project `directory`: it runs in the same folder of the container.
    ///
    /// # Errors
    /// As [`for_docker`](Self::for_docker).
    pub fn for_docker_in(
        docker: Docker,
        directory: &Path,
        working: &Path,
        target: &DockerTarget,
        running: bool,
        trusted: bool,
    ) -> Result<PhpInterpreter, InterpreterError> {
        let map = PathMap::new(directory, &target.workdir);
        let cwd = map
            .to_remote(&working.to_string_lossy())
            .unwrap_or_else(|| target.workdir.clone());
        let run = DockerRun {
            target: target.clone(),
            running,
            docker,
            map,
            cwd,
        };
        if !trusted {
            return Err(InterpreterError::Untrusted);
        }
        let fail = |message: &str| InterpreterError::Failed {
            place: run.place(),
            message: message.to_owned(),
        };
        if !target.workdir.starts_with('/') {
            return Err(fail(
                "the folder of the project in the container is not set",
            ));
        }
        if target.kind == DockerKind::Container && !running {
            return Err(fail("the container is not running: start it first"));
        }
        if target.kind == DockerKind::Service
            && let Err(message) = target.service_uses_exec(running)
        {
            return Err(fail(&message));
        }
        Ok(PhpInterpreter {
            location: Location::of(directory),
            program: target.php().to_owned(),
            source: Source::Project,
            directory: directory.to_owned(),
            docker: Some(run),
        })
    }

    /// The same place and environment running another program: `composer` instead of `php`.
    #[must_use]
    pub fn with_program(&self, program: &str) -> PhpInterpreter {
        PhpInterpreter {
            program: program.to_owned(),
            ..self.clone()
        }
    }

    /// `path` as the program sees it: the Linux path inside a WSL distribution or a container, else
    /// the path as it is. Needed for an argument that holds a path in the middle (`--opt=/path`).
    #[must_use]
    pub fn remote_path(&self, path: &Path) -> String {
        self.argument(path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }

    /// Whether the PHP runs in a container.
    pub(crate) fn is_docker(&self) -> bool {
        self.docker.is_some()
    }

    /// The program that starts the interpreter: `php`, or `docker` for a container.
    pub(crate) fn launcher(&self) -> &str {
        if self.docker.is_some() {
            "docker"
        } else {
            &self.program
        }
    }

    /// Which setting decided the program.
    #[must_use]
    pub fn source(&self) -> Source {
        self.source
    }

    /// The program that is run: the configured path or `php`.
    #[must_use]
    pub fn program(&self) -> &str {
        &self.program
    }

    /// Where the interpreter runs.
    #[must_use]
    pub fn location(&self) -> &Location {
        &self.location
    }

    pub(crate) fn place(&self) -> String {
        if let Some(run) = &self.docker {
            return run.place();
        }
        match &self.location {
            Location::Local => "on this system".to_owned(),
            Location::Wsl(wsl) => format!("in the WSL distribution {}", wsl.distro()),
        }
    }

    /// Asks the interpreter for its version and its executable, waiting [`DETECT_LIMIT`] at most.
    ///
    /// # Errors
    /// [`InterpreterError::NotFound`] if there is no `php`, [`InterpreterError::Blocked`] for an
    /// environment that is not allowed, [`InterpreterError::TimedOut`] if it takes too long, else
    /// what went wrong.
    pub fn detect(&self) -> Result<PhpInfo, InterpreterError> {
        self.detect_within(DETECT_LIMIT)
    }

    /// Like [`detect`](Self::detect), waiting `limit` at most.
    ///
    /// # Errors
    /// As [`detect`](Self::detect).
    pub fn detect_within(&self, limit: Duration) -> Result<PhpInfo, InterpreterError> {
        let output = self.run_within(
            ["-r", r#"echo PHP_VERSION, "\n", PHP_BINARY;"#],
            Some(limit),
        )?;
        if output.code != Some(0) {
            return Err(InterpreterError::Failed {
                place: self.place(),
                message: output.stderr.trim().to_owned(),
            });
        }
        let mut lines = output.stdout.lines();
        match (lines.next(), lines.next()) {
            (Some(version), Some(binary)) if !version.is_empty() => Ok(PhpInfo {
                version: version.trim().to_owned(),
                binary: binary.trim().to_owned(),
            }),
            _ => Err(InterpreterError::Failed {
                place: self.place(),
                message: format!("unexpected answer: {}", output.stdout.trim()),
            }),
        }
    }

    /// Asks the interpreter whether the Xdebug extension is loaded, waiting `limit` at most.
    ///
    /// `Ok(None)` if the answer is not one of the two expected (a stand-in or a wrapper that
    /// prints something else): the caller should not treat that as a missing extension.
    ///
    /// # Errors
    /// As [`run_within`](Self::run_within).
    pub fn xdebug_loaded(&self, limit: Duration) -> Result<Option<bool>, InterpreterError> {
        let output = self.run_within(
            ["-r", "echo extension_loaded('xdebug') ? '1' : '0';"],
            Some(limit),
        )?;
        Ok(if output.code == Some(0) {
            parse_extension_answer(&output.stdout)
        } else {
            None
        })
    }

    /// Where `docker` is looked for, for messages.
    fn place_of_docker(&self) -> String {
        match &self.location {
            Location::Wsl(wsl) => format!("in the WSL distribution {}", wsl.distro()),
            Location::Local => "on this system".to_owned(),
        }
    }

    /// The Linux form of an argument that is a path in this distribution; other arguments are
    /// passed on as they are.
    fn argument(&self, argument: &OsStr) -> OsString {
        if let Some(run) = &self.docker {
            return run.argument(argument);
        }
        if let Location::Wsl(wsl) = &self.location
            && let Some(linux) = wsl.to_linux(Path::new(argument))
        {
            return OsString::from(linux);
        }
        argument.to_owned()
    }

    /// The command that runs the interpreter in the folder, with the paths among `args`
    /// translated.
    #[must_use]
    pub fn command<I, S>(&self, args: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command_with(args, &[])
    }

    /// Like [`command`](Self::command), with `variables` added to the environment of the program.
    #[must_use]
    pub fn command_with<I, S>(&self, args: I, variables: &[(String, String)]) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let args: Vec<OsString> = args
            .into_iter()
            .map(|arg| self.argument(arg.as_ref()))
            .collect();
        if let Some(run) = &self.docker {
            return run.command(&self.directory, &self.program, args, variables);
        }
        match &self.location {
            Location::Wsl(wsl) => wsl_shell::command(
                wsl.distro(),
                wsl.linux_path(),
                &variables
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_str()))
                    .collect::<Vec<_>>(),
                true,
                &self.program,
                args,
            ),
            Location::Local => {
                let mut command = Command::new(&self.program);
                command
                    .current_dir(&self.directory)
                    .args(args)
                    .envs(variables.iter().map(|(name, value)| (name, value)));
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt as _;
                    // CREATE_NO_WINDOW
                    command.creation_flags(0x0800_0000);
                }
                command
            }
        }
    }

    /// Runs the interpreter and waits for it. Blocks: call it off the UI thread.
    ///
    /// # Errors
    /// [`InterpreterError::NotFound`] if there is no `php`, [`InterpreterError::Blocked`] if
    /// `direnv` does not load the environment, [`InterpreterError::Failed`] if it cannot be
    /// started. A program that ends with an error code is a result, not an error.
    pub fn run<I, S>(&self, args: I) -> Result<PhpOutput, InterpreterError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.run_within(args, None)
    }

    /// Like [`run`](Self::run), but ended after `limit` ([`InterpreterError::TimedOut`]). The
    /// program inside a distribution may go on: an environment that was being built is finished
    /// then, so that the next try is fast.
    ///
    /// # Errors
    /// As [`run`](Self::run), and [`InterpreterError::TimedOut`].
    pub fn run_within<I, S>(
        &self,
        args: I,
        limit: Option<Duration>,
    ) -> Result<PhpOutput, InterpreterError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.run_with_input(args, None, limit)
    }

    /// Whether [`run_with_input`](Self::run_with_input) reaches the program: not through
    /// `docker exec`, which does not forward standard input.
    #[must_use]
    pub fn forwards_input(&self) -> bool {
        self.docker.is_none()
    }

    /// Like [`run_within`](Self::run_within), with `input` as the standard input of the program
    /// (empty without it).
    ///
    /// # Errors
    /// As [`run_within`](Self::run_within).
    pub fn run_with_input<I, S>(
        &self,
        args: I,
        input: Option<&[u8]>,
        limit: Option<Duration>,
    ) -> Result<PhpOutput, InterpreterError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = self.command(args);
        command
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let fail = |err: io::Error| {
            if err.kind() == io::ErrorKind::NotFound {
                InterpreterError::NotFound {
                    program: self.launcher().to_owned(),
                    place: self
                        .docker
                        .as_ref()
                        .map_or_else(|| self.place(), |_| "on this system".to_owned()),
                }
            } else {
                InterpreterError::Failed {
                    place: self.place(),
                    message: err.to_string(),
                }
            }
        };
        let mut child = spawn_retrying(&mut command).map_err(fail)?;
        // The input goes in from a thread of its own: a program that writes a lot before it reads
        // would otherwise block both sides.
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            let input = input.to_vec();
            std::thread::spawn(move || {
                use std::io::Write as _;
                // The program may end before it has read everything.
                let _ = stdin.write_all(&input);
            });
        }
        // Both streams are read at once, so that neither fills up and blocks the program.
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let output = std::thread::spawn(move || read_all(stdout));
        let errors = std::thread::spawn(move || read_all(stderr));
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().map_err(fail)? {
                break Some(status);
            }
            if limit.is_some_and(|limit| started.elapsed() >= limit) {
                // Ends the start of the program; its pipes close with it.
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(POLL);
        };
        let stdout = output.join().unwrap_or_default();
        let stderr = errors.join().unwrap_or_default();
        let Some(status) = status else {
            return Err(InterpreterError::TimedOut {
                place: self.place(),
                seconds: limit.map_or(0, |limit| limit.as_secs()),
            });
        };
        let shell = matches!(self.location, Location::Wsl(_));
        if self.docker.is_some() && shell && status.code() == Some(NOT_FOUND) {
            return Err(InterpreterError::NotFound {
                program: "docker".to_owned(),
                place: self.place_of_docker(),
            });
        }
        if shell && self.docker.is_none() && status.code() == Some(NOT_FOUND) {
            return Err(InterpreterError::NotFound {
                program: self.program.clone(),
                place: self.place(),
            });
        }
        let stderr: String = String::from_utf8_lossy(&stderr)
            .lines()
            .filter(|line| !is_shell_noise(line) && !line.starts_with(PROGRAM_MARK))
            .collect::<Vec<_>>()
            .join("\n");
        if self.docker.is_some() && status.code() != Some(0) {
            if let DockerError::DaemonNotRunning { detail } = classify(&stderr, false) {
                return Err(InterpreterError::Failed {
                    place: self.place(),
                    message: DockerError::DaemonNotRunning { detail }.to_string(),
                });
            }
            if matches!(status.code(), Some(126 | 127))
                && stderr.contains("executable file not found")
            {
                return Err(InterpreterError::NotFound {
                    program: self.program.clone(),
                    place: self.place(),
                });
            }
        }
        if status.code() != Some(0)
            && let Some(detail) = blocked_environment(&stderr)
        {
            return Err(InterpreterError::Blocked { detail });
        }
        Ok(PhpOutput {
            code: status.code(),
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr,
        })
    }

    /// Text the interpreter wrote, with its paths in the form of this system: in a WSL project
    /// `/home/me/app/a.php` becomes `\\wsl.localhost\Distro\home\me\app\a.php`, so that it can be
    /// opened.
    #[must_use]
    pub fn local_paths_in(&self, text: &str) -> String {
        if let Some(run) = &self.docker {
            return paths_in(text, |path| run.map.to_local(path));
        }
        match &self.location {
            Location::Wsl(wsl) => windows_paths_in(text, wsl),
            Location::Local => text.to_owned(),
        }
    }
}

/// How long `detect` waits: more than a started environment needs, less than one that is built
/// from nothing.
pub const DETECT_LIMIT: Duration = Duration::from_secs(120);

/// What `php -r "echo extension_loaded(...) ? '1' : '0';"` printed: `Some(true)` for `1`,
/// `Some(false)` for `0`, else `None`.
fn parse_extension_answer(stdout: &str) -> Option<bool> {
    match stdout.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// How often a running program is looked at.
const POLL: Duration = Duration::from_millis(25);

/// What `direnv` says when it does not load a folder's `.envrc` before the user allowed it:
/// `direnv: error /home/me/app/.envrc is blocked. Run `direnv allow` to approve its content`.
pub(crate) fn blocked_environment(stderr: &str) -> Option<String> {
    stderr
        .lines()
        .find(|line| line.contains("direnv") && line.contains("is blocked"))
        .map(|line| line.trim().to_owned())
}

fn read_all(stream: Option<impl io::Read>) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Some(mut stream) = stream
        && let Err(err) = stream.read_to_end(&mut bytes)
    {
        tracing::debug!(%err, "cannot read what PHP wrote");
    }
    bytes
}

/// Whether an absolute Linux path can start after this char.
fn starts_path_after(previous: Option<char>) -> bool {
    previous.is_none_or(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '(' | '[' | '=' | '<'))
}

/// Whether a char ends a path in a message such as `in /a/b.php on line 3`, `/a/b.php:12`,
/// `/a/b.php(12)` or `"/a/b.php"`.
fn ends_path(c: char, next: Option<char>) -> bool {
    c.is_whitespace()
        || matches!(c, '"' | '\'' | ')' | ']' | '>' | ',' | ';')
        || (matches!(c, ':' | '(') && next.is_some_and(|n| n.is_ascii_digit()))
}

/// Replaces the absolute Linux paths in `text` by their Windows form in the distribution of
/// `wsl`. Paths of any folder qualify, as the whole file system of the distribution is
/// reachable; what is not a path (`a/b`, `http://x`, a lone `/`) stays.
#[must_use]
pub fn windows_paths_in(text: &str, wsl: &WslPath) -> String {
    paths_in(text, |path| {
        wsl.to_windows(path)
            .map(|windows| windows.to_string_lossy().into_owned())
    })
}

/// Replaces every absolute Linux path in `text` for which `convert` has an answer.
pub(crate) fn paths_in(text: &str, convert: impl Fn(&str) -> Option<String>) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut result = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(&c) = chars.get(index) {
        let previous = index.checked_sub(1).and_then(|i| chars.get(i)).copied();
        if c == '/' && starts_path_after(previous) {
            let mut end = index + 1;
            while let Some(&next) = chars.get(end) {
                if ends_path(next, chars.get(end + 1).copied()) {
                    break;
                }
                end += 1;
            }
            let path: String = chars[index..end].iter().collect();
            if end > index + 1
                && let Some(local) = convert(&path)
            {
                result.push_str(&local);
                index = end;
                continue;
            }
        }
        result.push(c);
        index += 1;
    }
    result
}

/// How often a program that is busy is tried again, and how long to wait before the next try.
const BUSY_TRIES: u32 = 5;
const BUSY_WAIT: Duration = Duration::from_millis(25);

/// Starts the command. A program that was written a moment ago can still be open for writing in a
/// child that another thread forked at the same time; Linux then refuses to run it
/// (`ETXTBSY`, `Text file busy`). That passes within a few milliseconds, so it is tried again.
fn spawn_retrying(command: &mut Command) -> io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match command.spawn() {
            Err(err) if err.kind() == io::ErrorKind::ExecutableFileBusy && tries < BUSY_TRIES => {
                tries += 1;
                std::thread::sleep(BUSY_WAIT * tries);
            }
            other => return other,
        }
    }
}

#[cfg(all(test, unix))]
mod busy_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// A script that is held open for writing is busy: starting it works once it is closed.
    #[test]
    fn a_program_that_is_busy_is_started_after_a_retry() {
        let dir = std::env::temp_dir().join(format!("phpr busy {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("tool.sh");
        let mut file = std::fs::File::create(&script).unwrap();
        io::Write::write_all(
            &mut file,
            b"#!/bin/sh
echo started
",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let closer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            drop(file);
        });
        let mut command = Command::new(&script);
        command.stdout(std::process::Stdio::piped());
        let child = spawn_retrying(&mut command).unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "started");
        closer.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docker_run::Lifecycle;

    fn wsl(path: &str) -> WslPath {
        WslPath::parse(Path::new(path)).unwrap_or_else(|| panic!("{path}"))
    }

    #[test]
    fn the_answer_about_an_extension_is_one_zero_or_not_understood() {
        assert_eq!(parse_extension_answer("1"), Some(true));
        assert_eq!(parse_extension_answer("0\n"), Some(false));
        assert_eq!(parse_extension_answer("ran in the container"), None);
        assert_eq!(parse_extension_answer(""), None);
    }

    #[test]
    fn paths_in_messages_get_their_windows_form() {
        let project = wsl(r"\\wsl.localhost\Ubuntu\home\me\app");
        let translate = |text: &str| windows_paths_in(text, &project);
        assert_eq!(
            translate("PHP Parse error: syntax error in /home/me/app/src/a.php on line 3"),
            r"PHP Parse error: syntax error in \\wsl.localhost\Ubuntu\home\me\app\src\a.php on line 3"
        );
        assert_eq!(
            translate("#0 /home/me/app/b.php(12): f()\n#1 /home/me/app/c.php:7"),
            "#0 \\\\wsl.localhost\\Ubuntu\\home\\me\\app\\b.php(12): f()\n#1 \\\\wsl.localhost\\Ubuntu\\home\\me\\app\\c.php:7"
        );
        assert_eq!(
            translate(r#"include("/usr/share/php/x.php")"#),
            r#"include("\\wsl.localhost\Ubuntu\usr\share\php\x.php")"#
        );
    }

    #[test]
    fn what_is_no_path_stays() {
        let project = wsl(r"\\wsl.localhost\Ubuntu\home\me");
        for text in [
            "a/b and c/d",
            "see http://example.com/x",
            "10 / 2",
            "/",
            "no paths here",
            "trailing /",
        ] {
            assert_eq!(windows_paths_in(text, &project), text, "{text}");
        }
    }

    fn args_of(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    fn target(kind: DockerKind, name: &str) -> DockerTarget {
        DockerTarget {
            kind,
            name: name.to_owned(),
            workdir: "/app".to_owned(),
            ..Default::default()
        }
    }

    fn target_of(kind: DockerKind) -> DockerTarget {
        target(kind, "php")
    }

    fn docker(kind: DockerKind, running: bool) -> PhpInterpreter {
        PhpInterpreter::for_docker(Path::new("/work/shop"), &target(kind, "php"), running, true)
            .expect("interpreter")
    }

    #[test]
    fn a_running_service_or_container_is_started_with_exec() {
        let service = docker(DockerKind::Service, true);
        let command = service.command_with(
            ["/work/shop/a.php", "--flag"],
            &[("A".to_owned(), "1".to_owned())],
        );
        assert_eq!(command.get_program(), "docker");
        assert_eq!(
            args_of(&command),
            [
                "compose",
                "exec",
                "-T",
                "-w",
                "/app",
                "-e",
                "A=1",
                "php",
                "php",
                "/app/a.php",
                "--flag"
            ]
        );
        assert_eq!(command.get_current_dir(), Some(Path::new("/work/shop")));
        let container = docker(DockerKind::Container, true);
        assert_eq!(
            args_of(&container.command(["-v"])),
            ["exec", "-w", "/app", "php", "php", "-v"]
        );
    }

    #[test]
    fn the_options_of_the_interpreter_reach_the_command() {
        let target = DockerTarget {
            config_files: vec!["docker-compose.yml".to_owned(), "dev.yml".to_owned()],
            environment: vec![("XDEBUG_MODE".to_owned(), "debug".to_owned())],
            php_path: "/usr/local/bin/php8.3".to_owned(),
            ..target(DockerKind::Service, "web")
        };
        let interpreter =
            PhpInterpreter::for_docker(Path::new("/work/shop"), &target, true, true).unwrap();
        assert_eq!(interpreter.program(), "/usr/local/bin/php8.3");
        // The variables of the interpreter come first, those of the run after them.
        let command = interpreter.command_with(["-v"], &[("A".to_owned(), "1".to_owned())]);
        assert_eq!(
            args_of(&command),
            [
                "compose",
                "-f",
                "docker-compose.yml",
                "-f",
                "dev.yml",
                "exec",
                "-T",
                "-w",
                "/app",
                "-e",
                "XDEBUG_MODE=debug",
                "-e",
                "A=1",
                "web",
                "/usr/local/bin/php8.3",
                "-v"
            ]
        );
        // A container and an image get the variables too, but no Compose files.
        let image = DockerTarget {
            environment: vec![("K".to_owned(), "v".to_owned())],
            ..target_of(DockerKind::Image)
        };
        let interpreter =
            PhpInterpreter::for_docker(Path::new("/work/shop"), &image, false, true).unwrap();
        assert_eq!(
            args_of(&interpreter.command(["-v"])),
            [
                "run",
                "--rm",
                "-v",
                "/work/shop:/app",
                "-w",
                "/app",
                "-e",
                "K=v",
                "php",
                "php",
                "-v"
            ]
        );
    }

    #[test]
    fn the_lifecycle_of_a_service_chooses_exec_or_run_and_refuses_a_stopped_service() {
        let with = |lifecycle, running| {
            let target = DockerTarget {
                lifecycle,
                ..target(DockerKind::Service, "web")
            };
            PhpInterpreter::for_docker(Path::new("/work/shop"), &target, running, true)
        };
        // A new container although the service runs.
        let run = with(Lifecycle::Run, true).unwrap();
        assert_eq!(
            args_of(&run.command(["-v"]))[..4],
            ["compose", "run", "--rm", "-T"]
        );
        // The running container, or an error that says so.
        let exec = with(Lifecycle::Exec, true).unwrap();
        assert_eq!(
            args_of(&exec.command(["-v"]))[..3],
            ["compose", "exec", "-T"]
        );
        let err = with(Lifecycle::Exec, false).unwrap_err().to_string();
        assert!(err.contains("not running"), "{err}");
        // Automatic is the same as before.
        assert!(with(Lifecycle::Automatic, false).is_ok());
    }

    #[test]
    fn a_working_folder_of_the_project_is_the_same_folder_in_the_container() {
        let interpreter = PhpInterpreter::for_docker_in(
            Docker::local(),
            Path::new("/work/shop"),
            Path::new("/work/shop/tools"),
            &target(DockerKind::Service, "php"),
            true,
            true,
        )
        .expect("interpreter");
        assert_eq!(
            args_of(&interpreter.command(["-v"])),
            [
                "compose",
                "exec",
                "-T",
                "-w",
                "/app/tools",
                "php",
                "php",
                "-v"
            ]
        );
        // A folder outside the project falls back to the folder of the project.
        let outside = PhpInterpreter::for_docker_in(
            Docker::local(),
            Path::new("/work/shop"),
            Path::new("/elsewhere"),
            &target(DockerKind::Service, "php"),
            true,
            true,
        )
        .expect("interpreter");
        assert!(args_of(&outside.command(["-v"])).contains(&"/app".to_owned()));
    }

    #[test]
    fn a_stopped_service_and_an_image_are_started_with_run() {
        assert_eq!(
            args_of(&docker(DockerKind::Service, false).command(["-v"])),
            [
                "compose", "run", "--rm", "-T", "-w", "/app", "php", "php", "-v"
            ]
        );
        assert_eq!(
            args_of(&docker(DockerKind::Image, false).command(["-v"])),
            [
                "run",
                "--rm",
                "-v",
                "/work/shop:/app",
                "-w",
                "/app",
                "php",
                "php",
                "-v"
            ]
        );
    }

    #[test]
    fn a_docker_interpreter_needs_trust_a_folder_and_a_running_container() {
        let folder = Path::new("/work/shop");
        let service = target(DockerKind::Service, "php");
        assert!(matches!(
            PhpInterpreter::for_docker(folder, &service, true, false),
            Err(InterpreterError::Untrusted)
        ));
        let without = DockerTarget {
            workdir: String::new(),
            ..service
        };
        let err = PhpInterpreter::for_docker(folder, &without, true, true).unwrap_err();
        assert!(err.to_string().contains("not set"), "{err}");
        let err =
            PhpInterpreter::for_docker(folder, &target(DockerKind::Container, "c"), false, true)
                .unwrap_err();
        assert!(err.to_string().contains("not running"), "{err}");
    }

    #[test]
    fn output_of_a_container_names_the_files_of_the_project() {
        let interpreter = docker(DockerKind::Service, true);
        assert_eq!(
            interpreter.local_paths_in(
                "PHP Warning: x in /app/src/a.php on line 3
#0 /usr/lib/php/b.php:7"
            ),
            "PHP Warning: x in /work/shop/src/a.php on line 3
#0 /usr/lib/php/b.php:7"
        );
        assert_eq!(interpreter.place(), "in the Compose service php");
    }

    #[test]
    fn a_blocked_environment_is_told_from_what_direnv_says() {
        let message = "direnv: error /home/me/app/.envrc is blocked. Run `direnv allow` to approve its content";
        assert_eq!(
            blocked_environment(&format!("some noise\n{message}\n")).as_deref(),
            Some(message)
        );
        assert_eq!(blocked_environment("PHP Warning: x in /a/b.php"), None);
        assert_eq!(blocked_environment(""), None);
        let error = InterpreterError::Blocked {
            detail: message.to_owned(),
        };
        assert!(error.to_string().contains("direnv allow"), "{error}");
    }

    #[test]
    fn a_program_that_is_too_slow_is_ended_and_said() {
        // Only on a system where `sleep` is a program: a long wait stands in for a slow start.
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            ("ping", &["-n", "30", "127.0.0.1"])
        } else {
            ("sleep", &["30"])
        };
        let paths = PhpPaths {
            local: Some(program.to_owned()),
            ..PhpPaths::default()
        };
        let interpreter = PhpInterpreter::for_directory(&std::env::temp_dir(), &paths);
        let started = Instant::now();
        let error = interpreter
            .run_within(args, Some(Duration::from_millis(300)))
            .unwrap_err();
        assert!(
            matches!(error, InterpreterError::TimedOut { .. }),
            "{error:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(error.to_string().contains("try again later"));
    }

    #[test]
    fn the_configured_path_or_php_is_run() {
        let mut paths = PhpPaths::default();
        paths
            .wsl
            .insert("Ubuntu".to_owned(), " /opt/php/bin/php ".to_owned());
        paths.local = Some(String::new());
        let in_wsl =
            PhpInterpreter::for_directory(Path::new(r"\\wsl.localhost\Ubuntu\home\me"), &paths);
        assert_eq!(in_wsl.program(), "/opt/php/bin/php");
        // Another distribution, and an empty setting, use `php`.
        let other =
            PhpInterpreter::for_directory(Path::new(r"\\wsl.localhost\Debian\home"), &paths);
        assert_eq!(other.program(), "php");
        let local = PhpInterpreter::for_directory(&std::env::temp_dir(), &paths);
        assert_eq!(local.program(), "php");
        assert_eq!(local.location(), &Location::Local);
    }

    #[test]
    fn arguments_that_are_paths_of_the_distribution_are_translated() {
        let interpreter = PhpInterpreter::for_directory(
            Path::new(r"\\wsl.localhost\Ubuntu\home\me\app"),
            &PhpPaths::default(),
        );
        let translate = |arg: &str| interpreter.argument(OsStr::new(arg));
        assert_eq!(
            translate(r"\\wsl.localhost\Ubuntu\home\me\app\bin\console"),
            OsString::from("/home/me/app/bin/console")
        );
        for plain in [
            "-r",
            "--version",
            r"\\wsl.localhost\Debian\x",
            r"C:\Users\me\a.php",
        ] {
            assert_eq!(translate(plain), OsString::from(plain));
        }
    }

    #[test]
    fn a_missing_local_program_is_not_found() {
        let paths = PhpPaths {
            local: Some("phpr-no-such-php".to_owned()),
            ..PhpPaths::default()
        };
        let interpreter = PhpInterpreter::for_directory(&std::env::temp_dir(), &paths);
        assert!(matches!(
            interpreter.detect(),
            Err(InterpreterError::NotFound { .. })
        ));
        assert!(
            interpreter
                .detect()
                .unwrap_err()
                .to_string()
                .contains("phpr-no-such-php")
        );
    }

    #[test]
    fn local_text_is_not_touched() {
        let interpreter =
            PhpInterpreter::for_directory(&std::env::temp_dir(), &PhpPaths::default());
        assert_eq!(interpreter.local_paths_in("in /a/b.php"), "in /a/b.php");
    }
}
