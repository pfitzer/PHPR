//! What the commands that change something or talk to a remote were and what they printed, for
//! the `Console` tab. The repeated reads are not recorded, nor are environment variables.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

/// Lines kept at most; the oldest are dropped.
const CAPACITY: usize = 2_000;

/// What a line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// The command itself.
    Command,
    /// Something git or a hook printed.
    Output,
    /// Something that explains why a command failed.
    Error,
}

/// One line of the console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleLine {
    /// What it is.
    pub kind: LineKind,
    /// The text, without credentials.
    pub text: String,
    /// When the command started, for its own line.
    pub time: Option<SystemTime>,
}

#[derive(Debug, Default)]
struct State {
    /// The lines with the number of the command they belong to; whether they came from the
    /// error stream.
    lines: Vec<(u64, bool, ConsoleLine)>,
    commands: u64,
    revision: u64,
}

/// The shared log. Clones are the same log.
#[derive(Debug, Clone, Default)]
pub struct Console(Arc<Mutex<State>>);

impl PartialEq for Console {
    fn eq(&self, other: &Console) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Console {}

/// Removes user and password from URLs (`https://user:token@host` becomes `https://***@host`).
fn redact(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        result.push_str(head);
        let end = tail
            .find(|c: char| c == '/' || c.is_whitespace() || c == '\'' || c == '"')
            .unwrap_or(tail.len());
        match tail[..end].rfind('@') {
            Some(user) => {
                result.push_str("***");
                rest = &tail[user..];
            }
            None => rest = tail,
        }
    }
    result.push_str(rest);
    result
}

/// A message that git itself marks as an error.
fn is_error(line: &str) -> bool {
    ["error:", "fatal:", " ! [rejected]", " ! [remote rejected]"]
        .iter()
        .any(|start| line.starts_with(start))
}

impl Console {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(state: &mut State, id: u64, from_errors: bool, line: ConsoleLine) {
        state.lines.push((id, from_errors, line));
        let excess = state.lines.len().saturating_sub(CAPACITY);
        state.lines.drain(..excess);
        state.revision += 1;
    }

    /// Records the start of a command; returns its number.
    pub(crate) fn start(&self, command: &str) -> u64 {
        let mut state = self.state();
        state.commands += 1;
        let id = state.commands;
        let line = ConsoleLine {
            kind: LineKind::Command,
            text: redact(command),
            time: Some(SystemTime::now()),
        };
        Self::push(&mut state, id, false, line);
        id
    }

    /// Replaces the text of a command line, once more about it is known.
    pub(crate) fn rename(&self, id: u64, command: &str) {
        let mut state = self.state();
        let line = state
            .lines
            .iter_mut()
            .find(|(of, _, line)| *of == id && line.kind == LineKind::Command);
        if let Some((_, _, line)) = line {
            line.text = redact(command);
            state.revision += 1;
        }
    }

    /// Records a line a command printed.
    pub(crate) fn output(&self, id: u64, from_errors: bool, text: &str) {
        let text = redact(text);
        let kind = if is_error(&text) {
            LineKind::Error
        } else {
            LineKind::Output
        };
        let line = ConsoleLine {
            kind,
            text,
            time: None,
        };
        Self::push(&mut self.state(), id, from_errors, line);
    }

    /// Ends a command. If it failed, what it printed to the error stream is the error, and
    /// `reason` is added.
    pub(crate) fn finish(&self, id: u64, failure: Option<&str>) {
        let Some(reason) = failure else {
            return;
        };
        let mut state = self.state();
        for (of, from_errors, line) in &mut state.lines {
            if *of == id && *from_errors {
                line.kind = LineKind::Error;
            }
        }
        let line = ConsoleLine {
            kind: LineKind::Error,
            text: redact(reason),
            time: None,
        };
        Self::push(&mut state, id, false, line);
    }

    /// Grows with every change.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.state().revision
    }

    /// The lines, oldest first.
    #[must_use]
    pub fn lines(&self) -> Vec<ConsoleLine> {
        self.state()
            .lines
            .iter()
            .map(|(_, _, line)| line.clone())
            .collect()
    }

    /// Empties the log.
    pub fn clear(&self) {
        let mut state = self.state();
        state.lines.clear();
        state.revision += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_in_urls_are_removed() {
        assert_eq!(
            redact("To https://me:token@example.com/x.git and ssh://git@host/y"),
            "To https://***@example.com/x.git and ssh://***@host/y"
        );
        assert_eq!(redact("'https://a@b@c.de' x@y"), "'https://***@c.de' x@y");
        assert_eq!(redact("https://example.com/a@b"), "https://example.com/a@b");
    }

    #[test]
    fn the_error_output_of_a_failed_command_turns_into_errors() {
        let console = Console::default();
        let ok = console.start("git push");
        console.output(ok, true, "To somewhere");
        console.finish(ok, None);
        let bad = console.start("git commit");
        console.output(bad, true, "hook says no");
        console.output(bad, false, "plain");
        console.finish(bad, Some("failed with exit code 1"));
        let kinds: Vec<_> = console.lines().iter().map(|line| line.kind).collect();
        use LineKind::{Command, Error, Output};
        assert_eq!(kinds, [Command, Output, Command, Error, Output, Error]);
        console.clear();
        assert!(console.lines().is_empty());
    }

    #[test]
    fn the_log_is_bounded() {
        let console = Console::default();
        let id = console.start("git");
        for number in 0..CAPACITY + 5 {
            console.output(id, false, &number.to_string());
        }
        assert_eq!(console.lines().len(), CAPACITY);
    }
}
