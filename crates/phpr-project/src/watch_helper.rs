//! The file watcher that runs inside a WSL distribution (ADR 0003), because Windows cannot watch
//! its network share. It is told what to watch on standard input and answers on standard output;
//! it ends when its input ends, so it cannot outlive PHPR.
//!
//! Both directions are records ending in a NUL byte. Commands: `+<dir>` watches one directory,
//! `*<dir>` watches a tree without its ignored directories, `-<dir>` stops watching a directory.
//! Answers: `r` once a `*` command is in place, `c<path>` for an entry that appeared,
//! vanished or was renamed, and `l` when the platform cannot watch more directories.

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

/// Whether the platform said that no more directories can be watched (on Linux the limit of
/// inotify watches, `fs.inotify.max_user_watches`).
pub(crate) fn is_limit(err: &notify::Error) -> bool {
    matches!(err.kind, notify::ErrorKind::MaxFilesWatch)
}

/// The directories of trees that are watched one by one, without the ignored ones: a recursive
/// watch would use one watch of the platform for every directory below the root, also for
/// `node_modules` and `vendor`.
pub(crate) struct State {
    watcher: RecommendedWatcher,
    /// Every watched directory.
    watched: HashSet<PathBuf>,
    /// The roots of the trees.
    trees: Vec<PathBuf>,
    /// A directory could not be watched because the limit is reached.
    limit: bool,
    /// The limit was told to whoever asked.
    limit_told: bool,
}

impl State {
    pub(crate) fn new(watcher: RecommendedWatcher) -> State {
        State {
            watcher,
            watched: HashSet::new(),
            trees: Vec::new(),
            limit: false,
            limit_told: false,
        }
    }

    /// Watches the tree below `root`, without its ignored directories.
    pub(crate) fn watch_tree(&mut self, root: &Path) {
        self.watch_below(root, &IgnoreRules::none(), true, 0);
        self.trees.push(root.to_owned());
    }

    /// Whether the limit of watches was reached.
    pub(crate) fn limit_reached(&self) -> bool {
        self.limit
    }

    /// Whether the limit was reached and this was not asked before.
    fn new_limit(&mut self) -> bool {
        let new = self.limit && !self.limit_told;
        self.limit_told |= self.limit;
        new
    }

    fn watch(&mut self, dir: &Path) {
        if self.watched.contains(dir) {
            return;
        }
        match self.watcher.watch(dir, RecursiveMode::NonRecursive) {
            Ok(()) => {
                self.watched.insert(dir.to_owned());
            }
            Err(err) if is_limit(&err) => {
                if !self.limit {
                    tracing::warn!(%err, dir = %dir.display(), "no more directories can be watched");
                }
                self.limit = true;
            }
            // It may just have been deleted.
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
                self.watch_tree(&dir);
                if self.new_limit() {
                    output.write_all(b"l\0")?;
                }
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

    /// The entries whose directory listing an event changes. Directories that appeared are
    /// watched, and the watches below removed ones are forgotten.
    pub(crate) fn changed(&mut self, event: notify::Event) -> Vec<PathBuf> {
        // Events were lost: report the roots, so that they are listed again.
        let paths = if event.need_rescan() {
            self.trees.clone()
        } else if changes_listing(event.kind) {
            event.paths
        } else {
            return Vec::new();
        };
        for path in &paths {
            if path.is_dir() {
                self.follow_new_directory(path);
            } else if !path.exists() {
                // Forget what was below a removed or renamed directory.
                self.watched
                    .retain(|dir| !dir.starts_with(path) || dir.exists());
            }
        }
        paths
    }

    fn event(&mut self, event: notify::Event, output: &mut impl Write) -> std::io::Result<()> {
        let paths = self.changed(event);
        if self.new_limit() {
            output.write_all(b"l\0")?;
        }
        for path in paths {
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
    run(State::new(watcher), messages, output)
}

#[cfg(test)]
mod tests {
    use notify::event::{AccessKind, AccessMode, CreateKind, DataChange, RemoveKind, RenameMode};

    use super::*;

    /// A temporary project with source folders and ignored ones that hold many more.
    fn project(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("phpr-tree-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in [
            "src/a",
            "src/b",
            "node_modules/x/y/z",
            "vendor/v/w",
            "build/out",
            ".git/objects",
        ] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::write(root.join(".gitignore"), "node_modules/\nbuild/\n").unwrap();
        root
    }

    fn state() -> State {
        State::new(notify::recommended_watcher(|_| {}).unwrap())
    }

    #[test]
    fn ignored_and_hidden_directories_use_no_watches() {
        let root = project("watches");
        let mut state = state();
        state.watch_tree(&root);
        let mut watched: Vec<String> = state
            .watched
            .iter()
            .map(|dir| {
                dir.strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        watched.sort();
        // `vendor` is not in the `.gitignore` here, so it is watched; the others are not.
        assert_eq!(
            watched,
            [
                "",
                "src",
                "src/a",
                "src/b",
                "vendor",
                "vendor/v",
                "vendor/v/w"
            ]
        );
        assert!(!state.limit_reached());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_directory_that_appears_is_watched_unless_it_is_ignored() {
        let root = project("appears");
        let mut state = state();
        state.watch_tree(&root);
        std::fs::create_dir_all(root.join("src/new/deeper")).unwrap();
        std::fs::create_dir_all(root.join("build/new")).unwrap();
        let created = |path: PathBuf| notify::Event {
            kind: EventKind::Create(notify::event::CreateKind::Folder),
            paths: vec![path],
            attrs: notify::event::EventAttributes::new(),
        };
        let paths = state.changed(created(root.join("src/new")));
        assert_eq!(paths, [root.join("src/new")]);
        state.changed(created(root.join("build/new")));
        assert!(state.watched.contains(&root.join("src/new")));
        assert!(state.watched.contains(&root.join("src/new/deeper")));
        assert!(!state.watched.contains(&root.join("build/new")));
        // Removing it forgets the watches below.
        std::fs::remove_dir_all(root.join("src/new")).unwrap();
        let removed = notify::Event {
            kind: EventKind::Remove(RemoveKind::Folder),
            paths: vec![root.join("src/new")],
            attrs: notify::event::EventAttributes::new(),
        };
        state.changed(removed);
        assert!(!state.watched.contains(&root.join("src/new/deeper")));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_limit_of_watches_is_told_once() {
        assert!(is_limit(&notify::Error::new(
            notify::ErrorKind::MaxFilesWatch
        )));
        assert!(!is_limit(&notify::Error::generic("other")));
        let mut state = state();
        assert!(!state.new_limit());
        state.limit = true;
        assert!(state.new_limit());
        assert!(!state.new_limit());
        assert!(state.limit_reached());
    }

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
