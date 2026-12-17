//! Running a PHP script with the output coming in as it is written: the process of the Run tool
//! window. [`PhpInterpreter::run_within`] returns at the end only; this is the streaming variant.

use std::ffi::OsString;
use std::io::{self, Read};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::interpreter::{InterpreterError, PhpInterpreter, blocked_environment};
use crate::location::Location;
use crate::wsl_shell::{NOT_FOUND, PROGRAM_MARK, is_shell_noise};

/// How often a running program is looked at.
const POLL: Duration = Duration::from_millis(25);

/// How long the output of a program that has ended is waited for: a child it started can keep the
/// pipes open for much longer (`sleep 30` in a script that was stopped), and the window must not
/// wait for that.
const GRACE: Duration = Duration::from_millis(1500);

/// How much is read from standard output at once.
const CHUNK: usize = 8192;

/// Where a piece of output came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStream {
    /// Standard output.
    Stdout,
    /// Standard error.
    Stderr,
}

/// What a running program did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunEvent {
    /// Text the program wrote (Linux paths in a WSL project): pieces of any size from standard
    /// output, whole lines (with their line break) from standard error.
    Output {
        /// Which stream.
        stream: OutputStream,
        /// The text.
        text: String,
    },
    /// The program ended; always the last event. The code is `None` if a signal ended it.
    Finished {
        /// The exit code.
        code: Option<i32>,
    },
    /// The program could not be run (the reason for the message); the last event.
    Failed(String),
}

/// A program that was started: its events and the means to end it. Dropping it ends the program.
#[derive(Debug)]
pub struct RunningProcess {
    events: Receiver<RunEvent>,
    child: Arc<Mutex<Option<Child>>>,
    stopped: Arc<AtomicBool>,
}

impl RunningProcess {
    /// What the program did so far; ends with [`RunEvent::Finished`] or [`RunEvent::Failed`].
    #[must_use]
    pub fn events(&self) -> &Receiver<RunEvent> {
        &self.events
    }

    /// Ends the program (the Stop button). It does not wait; [`RunEvent::Finished`] follows.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Ok(mut child) = self.child.lock()
            && let Some(child) = child.as_mut()
        {
            let _ = child.kill();
        }
    }

    /// Whether [`stop`](Self::stop) was called.
    #[must_use]
    pub fn was_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

impl Drop for RunningProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The options that make Xdebug connect to a listener at `host` and `port` for one run of a
/// script, whatever the `php.ini` says: they go to `php` in front of the script.
#[must_use]
pub fn xdebug_options(host: &str, port: u16) -> Vec<OsString> {
    [
        "-dxdebug.mode=debug".to_owned(),
        "-dxdebug.start_with_request=yes".to_owned(),
        "-dxdebug.discover_client_host=0".to_owned(),
        format!("-dxdebug.client_host={host}"),
        format!("-dxdebug.client_port={port}"),
    ]
    .into_iter()
    .map(OsString::from)
    .collect()
}

/// Splits `text` into arguments as a shell does for quotes: words are separated by white space,
/// `'...'` and `"..."` keep it together, and a backslash in double quotes escapes `"` and `\`.
/// An unclosed quote runs to the end.
#[must_use]
pub fn split_arguments(text: &str) -> Vec<String> {
    let mut arguments = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') if matches!(chars.peek(), Some('"' | '\\')) => {
                current.extend(chars.next());
            }
            (Some(_), c) => current.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    arguments.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            (None, c) => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        arguments.push(current);
    }
    arguments
}

/// Decodes bytes that arrive in pieces: a character that is cut in two stays for the next piece.
#[derive(Default)]
struct Utf8Pieces {
    pending: Vec<u8>,
}

impl Utf8Pieces {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut text = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(valid) => {
                    text.push_str(valid);
                    self.pending.clear();
                    return text;
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    text.push_str(&String::from_utf8_lossy(&self.pending[..valid]));
                    match err.error_len() {
                        // Bytes that are no UTF-8 at all: a replacement character.
                        Some(length) => {
                            text.push('\u{fffd}');
                            self.pending.drain(..valid + length);
                        }
                        // The end of a character that comes with the next piece.
                        None => {
                            self.pending.drain(..valid);
                            return text;
                        }
                    }
                }
            }
        }
    }

    fn finish(&mut self) -> String {
        let text = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        text
    }
}

fn send(events: &Sender<RunEvent>, stream: OutputStream, text: String) {
    if !text.is_empty() {
        // The receiver is gone if the window moved on.
        let _ = events.send(RunEvent::Output { stream, text });
    }
}

fn pump_stdout(mut stream: impl Read, events: Sender<RunEvent>) {
    let mut pieces = Utf8Pieces::default();
    let mut buffer = vec![0u8; CHUNK];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => send(&events, OutputStream::Stdout, pieces.push(&buffer[..read])),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => {
                tracing::debug!(%err, "cannot read what PHP wrote");
                break;
            }
        }
    }
    send(&events, OutputStream::Stdout, pieces.finish());
}

/// Standard error by lines, without what the shell of a WSL start adds. Returns the line in
/// which `direnv` says the environment is blocked, if there was one.
fn pump_stderr(stream: impl Read, events: &Sender<RunEvent>) -> Option<String> {
    use std::io::BufRead as _;
    let mut reader = io::BufReader::new(stream);
    let mut blocked = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&line).into_owned();
                let plain = text.trim_end_matches(['\r', '\n']);
                if is_shell_noise(plain) || plain.starts_with(PROGRAM_MARK) {
                    continue;
                }
                if blocked.is_none() {
                    blocked = blocked_environment(plain);
                }
                send(events, OutputStream::Stderr, text);
            }
        }
    }
    blocked
}

impl PhpInterpreter {
    /// Starts the interpreter with `args`, with `variables` added to its environment, and returns
    /// at once; the output comes through [`RunningProcess::events`]. Standard input is empty.
    ///
    /// # Errors
    /// [`InterpreterError::NotFound`] if there is no `php` on this system,
    /// [`InterpreterError::Failed`] if it cannot be started. Problems after the start (not found
    /// in a distribution, an environment that is not allowed) are [`RunEvent::Failed`].
    pub fn start(
        &self,
        args: Vec<OsString>,
        variables: &[(String, String)],
    ) -> Result<RunningProcess, InterpreterError> {
        let mut command = self.command_with(args, variables);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                InterpreterError::NotFound {
                    program: self.launcher().to_owned(),
                    place: if self.is_docker() {
                        "on this system".to_owned()
                    } else {
                        self.place()
                    },
                }
            } else {
                InterpreterError::Failed {
                    place: self.place(),
                    message: err.to_string(),
                }
            }
        })?;
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let (sender, events) = mpsc::channel();
        let child = Arc::new(Mutex::new(Some(child)));
        let stopped = Arc::new(AtomicBool::new(false));
        let shell = matches!(self.location(), Location::Wsl(_));
        let (program, place) = (self.program().to_owned(), self.place());

        let out = stdout.map(|stream| {
            let sender = sender.clone();
            std::thread::spawn(move || pump_stdout(stream, sender))
        });
        let err = stderr.map(|stream| {
            let sender = sender.clone();
            std::thread::spawn(move || pump_stderr(stream, &sender))
        });
        let waiting = Arc::clone(&child);
        std::thread::spawn(move || {
            let status = loop {
                let polled = match waiting.lock() {
                    Ok(mut child) => match child.as_mut() {
                        Some(child) => child.try_wait(),
                        None => break None,
                    },
                    Err(_) => break None,
                };
                match polled {
                    Ok(Some(status)) => break Some(status),
                    Ok(None) => std::thread::sleep(POLL),
                    Err(_) => break None,
                }
            };
            // What the program wrote last is still in the pipes; a child that holds them open
            // is not waited for beyond the grace.
            let waited = std::time::Instant::now();
            while waited.elapsed() < GRACE
                && !(out
                    .as_ref()
                    .is_none_or(std::thread::JoinHandle::is_finished)
                    && err
                        .as_ref()
                        .is_none_or(std::thread::JoinHandle::is_finished))
            {
                std::thread::sleep(POLL);
            }
            let blocked = match err {
                Some(err) if err.is_finished() => err.join().ok().flatten(),
                _ => None,
            };
            let code = status.and_then(|status| status.code());
            let last = if shell && code == Some(NOT_FOUND) {
                RunEvent::Failed(InterpreterError::NotFound { program, place }.to_string())
            } else if let Some(detail) = blocked.filter(|_| code != Some(0)) {
                RunEvent::Failed(InterpreterError::Blocked { detail }.to_string())
            } else {
                RunEvent::Finished { code }
            };
            let _ = sender.send(last);
        });
        Ok(RunningProcess {
            events,
            child,
            stopped,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_split_like_a_shell_does_it() {
        assert_eq!(split_arguments("a b  c"), ["a", "b", "c"]);
        assert_eq!(
            split_arguments(r#"--name "a b" 'c d'"#),
            ["--name", "a b", "c d"]
        );
        assert_eq!(split_arguments(r#""say \"hi\"" x"#), [r#"say "hi""#, "x"]);
        assert_eq!(split_arguments(r#"a"b c"d"#), ["ab cd"]);
        assert_eq!(split_arguments(r#"'' x"#), ["", "x"]);
        assert_eq!(split_arguments("'unclosed one"), ["unclosed one"]);
        assert!(split_arguments("   ").is_empty());
        assert!(split_arguments("").is_empty());
    }

    #[test]
    fn the_xdebug_options_name_the_listener_and_come_as_php_options() {
        let options = xdebug_options("172.19.48.1", 9003);
        let text: Vec<String> = options
            .iter()
            .map(|option| option.to_string_lossy().into_owned())
            .collect();
        assert!(
            text.iter().all(|option| option.starts_with("-d")),
            "{text:?}"
        );
        for expected in [
            "-dxdebug.mode=debug",
            "-dxdebug.start_with_request=yes",
            "-dxdebug.client_host=172.19.48.1",
            "-dxdebug.client_port=9003",
        ] {
            assert!(text.iter().any(|option| option == expected), "{expected}");
        }
    }

    #[test]
    fn a_character_cut_between_two_pieces_is_not_lost() {
        let mut pieces = Utf8Pieces::default();
        let euro = "\u{20ac}".as_bytes();
        let first = pieces.push(&[b'a', euro[0], euro[1]]);
        let second = pieces.push(&[euro[2], b'b']);
        assert_eq!(format!("{first}{second}"), "a\u{20ac}b");
        // Bytes that are no UTF-8 become a replacement character.
        assert_eq!(pieces.push(&[b'x', 0xff, b'y']), "x\u{fffd}y");
        // A character that never ends is not dropped silently at the end.
        pieces.push(&[euro[0]]);
        assert_eq!(pieces.finish(), "\u{fffd}");
    }
}
