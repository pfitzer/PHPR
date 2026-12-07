//! The file watcher that runs inside a WSL distribution (ADR 0003), because Windows cannot watch
//! its network share. It is told what to watch on standard input and answers on standard output;
//! it ends when its input ends, so it cannot outlive PHPR.
//!
//! Both directions are records ending in a NUL byte. Commands: `+<dir>` watches one directory,
//! `*<dir>` watches a tree without its ignored directories, `-<dir>` stops watching a directory.
//! Answers: `r` once a `*` command is in place, and `c<path>` for an entry that appeared,
//! vanished or was renamed.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use notify::event::{EventKind, ModifyKind};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use crate::ignore_rules::IgnoreRules;
use crate::vfs::{EntryKind, OsFs, Vfs};

/// Directories that are never watched in trees.
const HIDDEN_NAMES: [&str; 1] = [".git"];

/// How deep trees are followed, as the file index does.
const MAX_DEPTH: usize = 40;

enum Message {
    Command(Vec<u8>),
    Event(notify::Result<notify::Event>),
    End,
}

/// Whether an event changes which entries a directory has.
fn changes_listing(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
    )
}

/// The ignore rules above `dir` inside the tree `root`; `None` if `dir` is ignored.
fn rules_above(root: &Path, dir: &Path) -> Option<IgnoreRules> {
    let relative = dir.strip_prefix(root).ok()?;
    let mut rules = IgnoreRules::none();
    let mut current = root.to_owned();
    for (index, part) in relative.components().enumerate() {
        rules = IgnoreRules::for_directory(&rules, &current, index == 0, &OsFs);
        current.push(part);
        let name = part.as_os_str().to_string_lossy();
        if HIDDEN_NAMES.contains(&name.as_ref()) || rules.is_ignored(&current, true) {
            return None;
        }
    }
    Some(rules)
}

struct State {
    watcher: RecommendedWatcher,
    /// Every watched directory.
    watched: HashSet<PathBuf>,
    /// The roots of the trees.
    trees: Vec<PathBuf>,
}

impl State {
    fn watch(&mut self, dir: &Path) {
        if self.watched.contains(dir) {
            return;
        }
        match self.watcher.watch(dir, RecursiveMode::NonRecursive) {
            Ok(()) => {
                self.watched.insert(dir.to_owned());
            }
            // It may just have been deleted, or the limit of watches is reached.
            Err(err) => tracing::debug!(%err, dir = %dir.display(), "cannot watch"),
        }
    }

    /// Watches `dir` and the directories below that are not ignored.
    fn watch_below(&mut self, dir: &Path, parent: &IgnoreRules, is_root: bool, depth: usize) {
        self.watch(dir);
        if depth >= MAX_DEPTH {
            return;
        }
        let rules = IgnoreRules::for_directory(parent, dir, is_root, &OsFs);
        let Ok(entries) = OsFs.read_dir(dir) else {
            return;
        };
        for entry in entries {
            if entry.kind == EntryKind::Directory
                && !HIDDEN_NAMES.contains(&entry.name.as_str())
                && !rules.is_ignored(&entry.path, true)
            {
                self.watch_below(&entry.path, &rules, false, depth + 1);
            }
        }
    }

    /// A directory that appeared inside a tree is watched as well.
    fn follow_new_directory(&mut self, path: &Path) {
        let found = self.trees.iter().find_map(|root| {
            let rules = rules_above(root, path)?;
            Some((rules, path.strip_prefix(root).ok()?.components().count()))
        });
        if let Some((rules, depth)) = found {
            self.watch_below(path, &rules, false, depth);
        }
    }

    fn command(&mut self, record: &[u8], output: &mut impl Write) -> std::io::Result<()> {
        let Ok(text) = std::str::from_utf8(record) else {
            return Ok(());
        };
        let mut chars = text.chars();
        let verb = chars.next();
        let dir = PathBuf::from(chars.as_str());
        match verb {
            Some('+') => self.watch(&dir),
            Some('*') => {
                self.watch_below(&dir, &IgnoreRules::none(), true, 0);
                self.trees.push(dir);
                output.write_all(b"r\0")?;
                output.flush()?;
            }
            Some('-') if self.watched.remove(&dir) => {
                // The directory may be gone, then there is nothing to release.
                let _ = self.watcher.unwatch(&dir);
            }
            _ => {}
        }
        Ok(())
    }

    fn event(&mut self, event: notify::Event, output: &mut impl Write) -> std::io::Result<()> {
        // Events were lost: report the roots, so that they are listed again.
        let paths = if event.need_rescan() {
            self.trees.clone()
        } else if changes_listing(event.kind) {
            event.paths
        } else {
            return Ok(());
        };
        for path in paths {
            if path.is_dir() {
                self.follow_new_directory(&path);
            } else if !path.exists() {
                // Forget what was below a removed or renamed directory.
                self.watched
                    .retain(|dir| !dir.starts_with(&path) || dir.exists());
            }
            if let Some(text) = path.to_str() {
                output.write_all(b"c")?;
                output.write_all(text.as_bytes())?;
                output.write_all(b"\0")?;
            }
        }
        output.flush()
    }
}

fn read_commands(input: impl Read, messages: &Sender<Message>) {
    let mut input = BufReader::new(input);
    loop {
        let mut record = Vec::new();
        match input.read_until(0, &mut record) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if record.last() == Some(&0) {
                    record.pop();
                }
                if messages.send(Message::Command(record)).is_err() {
                    break;
                }
            }
        }
    }
    // The main loop is gone if nobody takes this.
    let _ = messages.send(Message::End);
}

fn run(
    mut state: State,
    messages: Receiver<Message>,
    mut output: impl Write,
) -> std::io::Result<()> {
    for message in messages {
        match message {
            Message::Command(record) => state.command(&record, &mut output)?,
            Message::Event(Ok(event)) => state.event(event, &mut output)?,
            Message::Event(Err(err)) => tracing::warn!(%err, "file watcher error"),
            Message::End => break,
        }
    }
    Ok(())
}

/// Serves the protocol until `input` ends or `output` cannot be written.
///
/// # Errors
/// If the platform watcher cannot be created or the output fails.
pub fn serve(input: impl Read + Send + 'static, output: impl Write) -> std::io::Result<()> {
    let (sender, messages) = channel();
    let events = sender.clone();
    let watcher = notify::recommended_watcher(move |event| {
        // The main loop is gone when the input ended.
        let _ = events.send(Message::Event(event));
    })
    .map_err(std::io::Error::other)?;
    thread::Builder::new()
        .name("phpr-watch-input".to_owned())
        .spawn(move || read_commands(input, &sender))?;
    let state = State {
        watcher,
        watched: HashSet::new(),
        trees: Vec::new(),
    };
    run(state, messages, output)
}

#[cfg(test)]
mod tests {
    use notify::event::{AccessKind, AccessMode, CreateKind, DataChange, RemoveKind, RenameMode};

    use super::*;

    #[test]
    fn only_entries_coming_and_going_change_a_listing() {
        assert!(changes_listing(EventKind::Create(CreateKind::File)));
        assert!(changes_listing(EventKind::Remove(RemoveKind::Folder)));
        assert!(changes_listing(EventKind::Modify(ModifyKind::Name(
            RenameMode::Both
        ))));
        // Opening a file or directory, as Linux reports it, is not a change.
        assert!(!changes_listing(EventKind::Access(AccessKind::Open(
            AccessMode::Any
        ))));
        assert!(!changes_listing(EventKind::Access(AccessKind::Close(
            AccessMode::Read
        ))));
        assert!(!changes_listing(EventKind::Modify(ModifyKind::Data(
            DataChange::Content
        ))));
    }
}
