//! The file index of a project: every file that is not ignored, scanned in the background and kept
//! current from file system events.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::ignore_rules::IgnoreRules;
use crate::local_watch::{self, LocalWatch};
use crate::location::{Location, WslPath};
use crate::matcher::{Match, Pattern};
use crate::vfs::{EntryKind, OsFs, Vfs};
use crate::wsl_watch::{Helper, Report, Watch};

/// Directory names that are never indexed.
const HIDDEN_NAMES: [&str; 1] = [".git"];

/// How deep directories are followed (guards against symbolic link cycles).
const MAX_DEPTH: usize = 40;

/// Events that arrive within this time are handled together.
const DEBOUNCE: Duration = Duration::from_millis(200);

/// The longest time events are collected before the index is updated, however busy the file system
/// is (a build or a dev server writing continuously must not starve the update).
const MAX_WINDOW: Duration = Duration::from_secs(1);

/// The most directories collected in one window.
const MAX_CHANGED: usize = 2000;

/// A file of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedFile {
    /// The full path.
    pub path: PathBuf,
    /// The file name.
    pub name: String,
    /// The directory relative to the project root, `/`-separated; empty for the root itself.
    pub directory: String,
}

/// A search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// The matching file.
    pub file: IndexedFile,
    /// How it matched.
    pub matched: Match,
}

struct Shared {
    files: RwLock<Vec<IndexedFile>>,
    ready: AtomicBool,
    stop: AtomicBool,
    /// The platform cannot watch more directories, so changes may be missed.
    watch_limit: Arc<AtomicBool>,
}

/// The index. Dropping it stops the background thread.
pub struct FileIndex {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl FileIndex {
    /// Starts scanning `root` on a background thread; the index is ready when the scan is done.
    pub fn spawn(root: PathBuf) -> FileIndex {
        FileIndex::spawn_with(root, Arc::new(OsFs), true)
    }

    /// Like [`FileIndex::spawn`] on any file system; `watch` turns on the update from file system
    /// events (only meaningful for the operating system's file system).
    pub fn spawn_with(root: PathBuf, vfs: Arc<dyn Vfs>, watch: bool) -> FileIndex {
        let shared = Arc::new(Shared {
            files: RwLock::new(Vec::new()),
            ready: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            watch_limit: Arc::new(AtomicBool::new(false)),
        });
        let worker = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("phpr-index".to_owned())
            .spawn(move || run(&worker, &root, vfs.as_ref(), watch))
            .map_err(|err| tracing::error!(%err, "cannot start the file index thread"))
            .ok();
        FileIndex { shared, thread }
    }

    /// Whether the first scan is done.
    pub fn is_ready(&self) -> bool {
        self.shared.ready.load(Ordering::Acquire)
    }

    /// Whether the platform could not watch all directories (on Linux the limit of inotify
    /// watches, `fs.inotify.max_user_watches`): the index may miss changes then.
    pub fn watch_limit_reached(&self) -> bool {
        self.shared.watch_limit.load(Ordering::Acquire)
    }

    /// The number of indexed files so far.
    pub fn len(&self) -> usize {
        self.shared.files.read().map_or(0, |files| files.len())
    }

    /// Whether no file is indexed (yet).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The best `limit` files for `query`, best first. A query without a name part matches
    /// nothing; ties are broken by shorter paths, then alphabetically. `boost` adds to the score of
    /// files that should come first (recently opened ones).
    pub fn search(&self, query: &str, limit: usize, boost: impl Fn(&Path) -> i32) -> Vec<Hit> {
        let pattern = Pattern::parse(query);
        if pattern.is_empty() {
            return Vec::new();
        }
        let Ok(files) = self.shared.files.read() else {
            return Vec::new();
        };
        let mut scored: Vec<(usize, Match)> = files
            .iter()
            .enumerate()
            .filter_map(|(position, file)| {
                let mut matched = pattern.matches(&file.directory, &file.name)?;
                matched.score += boost(&file.path);
                Some((position, matched))
            })
            .collect();
        let order = |a: &(usize, Match), b: &(usize, Match)| {
            b.1.score
                .cmp(&a.1.score)
                .then_with(|| files[a.0].directory.len().cmp(&files[b.0].directory.len()))
                .then_with(|| files[a.0].path.cmp(&files[b.0].path))
        };
        if scored.len() > limit {
            scored.select_nth_unstable_by(limit, order);
            scored.truncate(limit);
        }
        scored.sort_by(order);
        scored
            .into_iter()
            .map(|(position, matched)| Hit {
                file: files[position].clone(),
                matched,
            })
            .collect()
    }
    /// A copy of the indexed files (for a search over all of them).
    pub fn files(&self) -> Vec<IndexedFile> {
        self.shared
            .files
            .read()
            .map(|files| files.clone())
            .unwrap_or_default()
    }

    /// The indexed file with this path.
    pub fn get(&self, path: &Path) -> Option<IndexedFile> {
        let files = self.shared.files.read().ok()?;
        files.iter().find(|file| file.path == path).cloned()
    }
}

impl Drop for FileIndex {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("file index thread panicked");
        }
    }
}

fn run(shared: &Shared, root: &Path, vfs: &dyn Vfs, watch: bool) {
    // Watching starts before the scan, so that nothing that changes while it runs is missed.
    // Windows cannot watch the share of a distribution; a helper inside it does.
    let started = watch.then(|| match Location::of(root) {
        Location::Wsl(project) => watch_wsl(&project, root, &shared.watch_limit)
            .map(|(helper, events)| (Source::Wsl(helper), events)),
        Location::Local => local_watch::start(root, &shared.watch_limit)
            .map(|(watcher, events)| (Source::Local(watcher), events)),
    });
    let mut found = Vec::new();
    scan_directory(vfs, root, root, &IgnoreRules::none(), 0, &mut found);
    if let Ok(mut files) = shared.files.write() {
        *files = found;
    }
    shared.ready.store(true, Ordering::Release);
    let Some((source, receiver)) = started.flatten() else {
        return;
    };
    while !shared.stop.load(Ordering::Acquire) {
        match receiver.recv_timeout(Duration::from_millis(100)) {
            Ok(first) => {
                let changed = collect_changes(&first, &receiver, &shared.stop);
                for directory in changed {
                    if shared.stop.load(Ordering::Acquire) {
                        break;
                    }
                    update_directory(shared, vfs, root, &directory);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // Ends the watching.
    drop(source);
}

/// The directories that changed: that of `first` and of what follows in the debounce window. The
/// window ends after [`DEBOUNCE`] of silence, but also after [`MAX_WINDOW`] or [`MAX_CHANGED`]
/// directories, and when the index is stopped.
fn collect_changes(
    first: &Path,
    receiver: &Receiver<PathBuf>,
    stop: &AtomicBool,
) -> BTreeSet<PathBuf> {
    collect_within(first, receiver, stop, DEBOUNCE, MAX_WINDOW)
}

fn collect_within(
    first: &Path,
    receiver: &Receiver<PathBuf>,
    stop: &AtomicBool,
    debounce: Duration,
    window: Duration,
) -> BTreeSet<PathBuf> {
    let started = Instant::now();
    let mut changed = BTreeSet::new();
    changed.insert(directory_of(first));
    while changed.len() < MAX_CHANGED && started.elapsed() < window && !stop.load(Ordering::Acquire)
    {
        match receiver.recv_timeout(debounce) {
            Ok(path) => {
                changed.insert(directory_of(&path));
            }
            Err(_) => break,
        }
    }
    changed
}

/// What keeps the events coming.
enum Source {
    Local(#[expect(dead_code, reason = "held to keep watching")] LocalWatch),
    Wsl(#[expect(dead_code, reason = "held to keep watching")] Helper),
}

fn watch_wsl(
    project: &WslPath,
    root: &Path,
    limit: &Arc<AtomicBool>,
) -> Option<(Helper, Receiver<PathBuf>)> {
    let (reports, incoming) = channel::<Report>();
    let helper = Helper::start(project, reports)?;
    helper.send(&Watch::Tree(root));
    let (sender, receiver) = channel::<PathBuf>();
    let limit = Arc::clone(limit);
    std::thread::Builder::new()
        .name("phpr-index-wsl".to_owned())
        .spawn(move || {
            for report in incoming {
                match report {
                    Report::Changed(path) => {
                        if sender.send(path).is_err() {
                            break;
                        }
                    }
                    Report::LimitReached => limit.store(true, Ordering::Release),
                    Report::Ready => {}
                }
            }
        })
        .ok()?;
    Some((helper, receiver))
}

/// The directory whose listing an event concerns.
fn directory_of(path: &Path) -> PathBuf {
    path.parent()
        .map_or_else(|| path.to_owned(), Path::to_owned)
}

fn relative_directory(root: &Path, dir: &Path) -> String {
    dir.strip_prefix(root)
        .map(|relative| {
            relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default()
}

/// Lists `dir` recursively into `out`, skipping ignored entries.
fn scan_directory(
    vfs: &dyn Vfs,
    root: &Path,
    dir: &Path,
    parent_rules: &IgnoreRules,
    depth: usize,
    out: &mut Vec<IndexedFile>,
) {
    let rules = IgnoreRules::for_directory(parent_rules, dir, dir == root, vfs);
    let Ok(entries) = vfs.read_dir(dir) else {
        return;
    };
    let directory = relative_directory(root, dir);
    for entry in entries {
        if HIDDEN_NAMES.contains(&entry.name.as_str()) {
            continue;
        }
        let is_dir = entry.kind == EntryKind::Directory;
        if rules.is_ignored(&entry.path, is_dir) {
            continue;
        }
        if is_dir {
            if depth < MAX_DEPTH {
                scan_directory(vfs, root, &entry.path, &rules, depth + 1, out);
            }
        } else {
            out.push(IndexedFile {
                path: entry.path,
                name: entry.name,
                directory: directory.clone(),
            });
        }
    }
}

/// The ignore rules that apply to the entries of `dir`, read from the root down.
fn rules_for(vfs: &dyn Vfs, root: &Path, dir: &Path) -> Option<IgnoreRules> {
    let relative = dir.strip_prefix(root).ok()?;
    let mut rules = IgnoreRules::for_directory(&IgnoreRules::none(), root, true, vfs);
    let mut current = root.to_owned();
    for component in relative.components() {
        let name = component.as_os_str().to_string_lossy();
        if HIDDEN_NAMES.contains(&name.as_ref()) {
            return None;
        }
        current.push(component);
        if rules.is_ignored(&current, true) {
            return None;
        }
        rules = IgnoreRules::for_directory(&rules, &current, false, vfs);
    }
    Some(rules)
}

/// Brings the index in line with the current content of `dir`: files that appeared or vanished
/// directly in it, new subdirectories (scanned recursively) and removed ones.
fn update_directory(shared: &Shared, vfs: &dyn Vfs, root: &Path, dir: &Path) {
    // Everything that reads the file system happens before the lock is taken, so that searches
    // are only held up for the swap itself.
    let Some(rules) = rules_for(vfs, root, dir) else {
        // Inside an ignored or hidden directory: nothing to do, but forget stale entries.
        forget_below(shared, dir);
        return;
    };
    let Ok(entries) = vfs.read_dir(dir) else {
        forget_below(shared, dir);
        return;
    };
    let directory = relative_directory(root, dir);
    let mut wanted_files = BTreeSet::new();
    let mut wanted_dirs = BTreeSet::new();
    for entry in &entries {
        if HIDDEN_NAMES.contains(&entry.name.as_str()) {
            continue;
        }
        let is_dir = entry.kind == EntryKind::Directory;
        if rules.is_ignored(&entry.path, is_dir) {
            continue;
        }
        if is_dir {
            wanted_dirs.insert(entry.path.clone());
        } else {
            wanted_files.insert(entry.path.clone());
        }
    }
    // A subdirectory without any entry is new (or empty): scan it.
    let unscanned: Vec<PathBuf> = {
        let Ok(files) = shared.files.read() else {
            return;
        };
        wanted_dirs
            .iter()
            .filter(|subdirectory| !files.iter().any(|file| file.path.starts_with(subdirectory)))
            .cloned()
            .collect()
    };
    let mut scanned = Vec::new();
    for subdirectory in &unscanned {
        if shared.stop.load(Ordering::Acquire) {
            return;
        }
        scan_directory(vfs, root, subdirectory, &rules, 1, &mut scanned);
    }
    let Ok(mut files) = shared.files.write() else {
        return;
    };
    // Forget what is gone: direct files and everything below vanished subdirectories.
    files.retain(|file| match file.path.parent() {
        Some(parent) if parent == dir => wanted_files.contains(&file.path),
        _ => match file.path.strip_prefix(dir) {
            Ok(below) => below
                .components()
                .next()
                .is_none_or(|first| wanted_dirs.contains(&dir.join(first))),
            Err(_) => true,
        },
    });
    let known: BTreeSet<PathBuf> = files
        .iter()
        .filter(|file| file.path.parent() == Some(dir))
        .map(|file| file.path.clone())
        .collect();
    for entry in entries {
        if wanted_files.contains(&entry.path) && !known.contains(&entry.path) {
            files.push(IndexedFile {
                path: entry.path,
                name: entry.name,
                directory: directory.clone(),
            });
        }
    }
    files.append(&mut scanned);
}

/// Forgets the indexed files at and below `dir`.
fn forget_below(shared: &Shared, dir: &Path) {
    if let Ok(mut files) = shared.files.write() {
        files.retain(|file| !file.path.starts_with(dir));
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Instant;

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> TempDir {
            let dir = std::env::temp_dir().join(format!("phpr-index-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            TempDir(dir)
        }

        fn file(&self, relative: &str) {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
            fs::write(path, "x").expect("write");
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_constant_event_stream_still_ends_the_window() {
        let (sender, receiver) = channel::<PathBuf>();
        let quit = Arc::new(AtomicBool::new(false));
        let writer_quit = Arc::clone(&quit);
        let writer = std::thread::spawn(move || {
            let mut n = 0;
            while !writer_quit.load(Ordering::Acquire) {
                if sender.send(PathBuf::from(format!("/p/d{n}/f"))).is_err() {
                    break;
                }
                n += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let stop = AtomicBool::new(false);
        let started = Instant::now();
        let changed = collect_within(
            Path::new("/p/first"),
            &receiver,
            &stop,
            Duration::from_millis(200),
            Duration::from_millis(300),
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(changed.len() > 1);
        // A stopped index does not collect at all.
        stop.store(true, Ordering::Release);
        let started = Instant::now();
        let changed = collect_within(
            Path::new("/p/first"),
            &receiver,
            &stop,
            Duration::from_millis(200),
            Duration::from_secs(60),
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(changed.len(), 1);
        quit.store(true, Ordering::Release);
        writer.join().expect("writer thread");
    }

    fn wait_until(what: &str, condition: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if condition() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("timed out waiting for {what}");
    }

    fn names(index: &FileIndex, query: &str) -> Vec<String> {
        index
            .search(query, 50, |_| 0)
            .into_iter()
            .map(|hit| format!("{}/{}", hit.file.directory, hit.file.name))
            .collect()
    }

    #[test]
    fn scans_files_and_skips_ignored_and_git_entries() {
        let dir = TempDir::new("scan");
        fs::write(dir.0.join(".gitignore"), "vendor/\n*.log\n").expect("ignore");
        dir.file("src/User.php");
        dir.file("src/deep/er/Order.php");
        dir.file("vendor/lib/x.php");
        dir.file("app.log");
        dir.file(".git/HEAD");
        let index = FileIndex::spawn_with(dir.0.clone(), Arc::new(OsFs), false);
        wait_until("the scan", || index.is_ready());
        assert_eq!(index.len(), 3, "User.php, Order.php and .gitignore");
        assert_eq!(names(&index, "user"), ["src/User.php"]);
        assert_eq!(names(&index, "order"), ["src/deep/er/Order.php"]);
        assert!(names(&index, "x.php").is_empty());
        assert!(names(&index, "head").is_empty());
        assert_eq!(names(&index, "er/order"), ["src/deep/er/Order.php"]);
    }

    #[test]
    fn search_is_limited_and_ordered_best_first() {
        let dir = TempDir::new("order");
        dir.file("a/UserController.php");
        dir.file("User.php");
        dir.file("deep/er/UserTest.php");
        dir.file("unrelated.txt");
        let index = FileIndex::spawn_with(dir.0.clone(), Arc::new(OsFs), false);
        wait_until("the scan", || index.is_ready());
        let all = names(&index, "user");
        assert_eq!(all[0], "/User.php");
        assert_eq!(all.len(), 3);
        assert_eq!(index.search("user", 1, |_| 0).len(), 1);
        // The boost puts a recent file first.
        let boosted = index.search("user", 3, |path| {
            if path.ends_with("UserTest.php") {
                500
            } else {
                0
            }
        });
        assert_eq!(boosted[0].file.name, "UserTest.php");
        assert!(index.search("", 10, |_| 0).is_empty());
        assert!(index.get(&dir.0.join("User.php")).is_some());
    }

    #[test]
    fn follows_changes_on_disk() {
        let dir = TempDir::new("watch");
        dir.file("src/a.php");
        let index = FileIndex::spawn(dir.0.clone());
        wait_until("the scan", || index.is_ready());
        assert_eq!(names(&index, "php").len(), 1);
        // A new file, a new directory with files, and a deletion.
        dir.file("src/b.php");
        dir.file("new/dir/c.php");
        wait_until("new files", || names(&index, "php").len() == 3);
        fs::remove_file(dir.0.join("src").join("a.php")).expect("remove");
        wait_until("the deletion", || names(&index, "a.php").is_empty());
        fs::remove_dir_all(dir.0.join("new")).expect("remove dir");
        wait_until("the removed directory", || names(&index, "php").len() == 1);
    }

    #[test]
    fn ignored_directories_are_not_indexed_when_files_appear_in_them() {
        let dir = TempDir::new("ignored-watch");
        fs::write(dir.0.join(".gitignore"), "build/\n").expect("ignore");
        dir.file("build/out.php");
        dir.file("src/a.php");
        let index = FileIndex::spawn(dir.0.clone());
        wait_until("the scan", || index.is_ready());
        dir.file("build/more.php");
        dir.file("src/b.php");
        wait_until("the new source file", || !names(&index, "b.php").is_empty());
        assert!(names(&index, "more.php").is_empty());
        assert!(names(&index, "out.php").is_empty());
    }

    #[test]
    fn an_idle_index_does_not_read_directories() {
        use std::sync::atomic::AtomicUsize;

        /// Counts the directory listings of the operating system's file system.
        struct Counting(AtomicUsize);

        impl Vfs for Counting {
            fn read_dir(&self, path: &Path) -> Result<Vec<crate::DirEntry>, crate::ProjectError> {
                self.0.fetch_add(1, Ordering::SeqCst);
                OsFs.read_dir(path)
            }

            fn is_dir(&self, path: &Path) -> bool {
                OsFs.is_dir(path)
            }

            fn read_to_string(&self, path: &Path) -> Option<String> {
                OsFs.read_to_string(path)
            }
        }

        let dir = TempDir::new("idle");
        dir.file("a/one.php");
        dir.file("b/two.php");
        dir.file("c/three.php");
        let vfs = Arc::new(Counting(AtomicUsize::new(0)));
        let index = FileIndex::spawn_with(dir.0.clone(), vfs.clone(), true);
        wait_until("the scan", || index.is_ready());
        std::thread::sleep(Duration::from_millis(500));
        let settled = vfs.0.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(
            vfs.0.load(Ordering::SeqCst),
            settled,
            "the idle index listed directories again"
        );
        // Changes by other programs are still followed.
        dir.file("a/four.php");
        wait_until("the new file", || !names(&index, "four.php").is_empty());
    }

    #[test]
    fn dropping_the_index_stops_the_thread() {
        let dir = TempDir::new("drop");
        dir.file("a.php");
        let index = FileIndex::spawn(dir.0.clone());
        wait_until("the scan", || index.is_ready());
        let started = Instant::now();
        drop(index);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
