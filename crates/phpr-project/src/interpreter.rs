//! The PHP interpreter of a project (ADR 0003): the one of the system PHPR runs on, or, for a
//! project in a WSL distribution, the `php` of the distribution, found the way the user's
//! terminal finds it (login shell and `direnv`) or at a configured path. Commands run in the
//! project folder, and paths are translated between the Windows and the Linux form at the
//! boundary.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::location::{Location, WslPath};
use crate::wsl_shell::{self, NOT_FOUND, PROGRAM_MARK, is_shell_noise};

/// The configured `php` executables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhpPaths {
    /// On the system PHPR runs on; `None` means `php` from the `PATH`.
    pub local: Option<String>,
    /// Per WSL distribution; `None` means `php` as the login shell finds it.
    pub wsl: BTreeMap<String, String>,
}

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
    directory: PathBuf,
}

impl PhpInterpreter {
    /// The interpreter for commands run in `directory`: that of the WSL distribution if the folder
    /// is in one, else the one of this system.
    #[must_use]
    pub fn for_directory(directory: &Path, paths: &PhpPaths) -> PhpInterpreter {
        let location = Location::of(directory);
        let configured = match &location {
            Location::Wsl(wsl) => paths.wsl.get(wsl.distro()),
            Location::Local => paths.local.as_ref(),
        };
        let program = configured
            .map(|path| path.trim())
            .filter(|path| !path.is_empty())
            .unwrap_or("php")
            .to_owned();
        PhpInterpreter {
            location,
            program,
            directory: directory.to_owned(),
        }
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

    fn place(&self) -> String {
        match &self.location {
            Location::Local => "on this system".to_owned(),
            Location::Wsl(wsl) => format!("in the WSL distribution {}", wsl.distro()),
        }
    }

    /// Asks the interpreter for its version and its executable.
    ///
    /// # Errors
    /// [`InterpreterError::NotFound`] if there is no `php`, else what went wrong.
    pub fn detect(&self) -> Result<PhpInfo, InterpreterError> {
        let output = self.run(["-r", r#"echo PHP_VERSION, "\n", PHP_BINARY;"#])?;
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

    /// The Linux form of an argument that is a path in this distribution; other arguments are
    /// passed on as they are.
    fn argument(&self, argument: &OsStr) -> OsString {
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
        let args: Vec<OsString> = args
            .into_iter()
            .map(|arg| self.argument(arg.as_ref()))
            .collect();
        match &self.location {
            Location::Wsl(wsl) => wsl_shell::command(
                wsl.distro(),
                wsl.linux_path(),
                &[],
                true,
                &self.program,
                args,
            ),
            Location::Local => {
                let mut command = Command::new(&self.program);
                command.current_dir(&self.directory).args(args);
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
    /// [`InterpreterError::NotFound`] if there is no `php`, [`InterpreterError::Failed`] if it
    /// cannot be started. A program that ends with an error code is a result, not an error.
    pub fn run<I, S>(&self, args: I) -> Result<PhpOutput, InterpreterError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = self.command(args);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let fail = |err: io::Error| {
            if err.kind() == io::ErrorKind::NotFound {
                InterpreterError::NotFound {
                    program: self.program.clone(),
                    place: self.place(),
                }
            } else {
                InterpreterError::Failed {
                    place: self.place(),
                    message: err.to_string(),
                }
            }
        };
        let mut child = command.spawn().map_err(fail)?;
        // Both streams are read at once, so that neither fills up and blocks the program.
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (stdout, stderr) = std::thread::scope(|scope| {
            let errors = scope.spawn(move || read_all(stderr));
            let output = read_all(stdout);
            (output, errors.join().unwrap_or_default())
        });
        let status = child.wait().map_err(fail)?;
        let shell = matches!(self.location, Location::Wsl(_));
        if shell && status.code() == Some(NOT_FOUND) {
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
        match &self.location {
            Location::Wsl(wsl) => windows_paths_in(text, wsl),
            Location::Local => text.to_owned(),
        }
    }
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
                && let Some(windows) = wsl.to_windows(&path)
            {
                result.push_str(&windows.to_string_lossy());
                index = end;
                continue;
            }
        }
        result.push(c);
        index += 1;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wsl(path: &str) -> WslPath {
        WslPath::parse(Path::new(path)).unwrap_or_else(|| panic!("{path}"))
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
