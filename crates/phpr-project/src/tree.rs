//! The lazily loaded file tree of a project.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use crate::ProjectError;
use crate::ignore_rules::IgnoreRules;
use crate::location::Location;
use crate::vfs::{DirEntry, EntryKind, OsFs, Vfs};

/// Directory names that never show up in the tree: version control internals and the project
/// files of the JetBrains IDEs, which PhpStorm hides in the Project view as well.
const HIDDEN_NAMES: [&str; 2] = [".git", ".idea"];

/// A visible row of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The full path.
    pub path: PathBuf,
    /// The file name (the project name for the root).
    pub name: String,
    /// Nesting depth; the root is 0.
    pub depth: usize,
    /// File or directory.
    pub kind: EntryKind,
    /// Whether the directory is expanded (always `false` for files).
    pub expanded: bool,
    /// Whether a `.gitignore` rule ignores the entry (shown dimmed).
    pub ignored: bool,
    /// Why the directory could not be read, if it could not.
    pub error: Option<String>,
    /// The size in bytes; 0 for a directory.
    pub size: u64,
    /// When it was last changed, if known.
    pub modified: Option<SystemTime>,
}

/// What the entries of a folder are ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortBy {
    /// By name, ignoring case.
    #[default]
    Name,
    /// By file type (the extension), then by name.
    Type,
    /// The most recently changed first.
    ModifiedNewestFirst,
    /// The longest unchanged first.
    ModifiedOldestFirst,
}

/// How the tree orders the entries of a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sorting {
    /// The order within folders and within files.
    pub by: SortBy,
    /// Folders before files, whatever the order is.
    pub folders_first: bool,
}

impl Default for Sorting {
    fn default() -> Sorting {
        Sorting {
            by: SortBy::Name,
            folders_first: true,
        }
    }
}

#[derive(Debug)]
struct Node {
    name: String,
    kind: EntryKind,
    size: u64,
    modified: Option<SystemTime>,
    ignored: bool,
    expanded: bool,
    /// `None` until the directory was listed.
    children: Option<Vec<PathBuf>>,
    error: Option<String>,
    /// The ignore rules that apply to the entries of this directory.
    rules: IgnoreRules,
}

/// An open project: a root directory and a lazily loaded tree below it.
pub struct Project {
    root: PathBuf,
    vfs: Arc<dyn Vfs>,
    nodes: HashMap<PathBuf, Node>,
    sorting: Sorting,
}

/// What the order of the entries looks at.
struct Item<'a> {
    name: &'a str,
    kind: EntryKind,
    modified: Option<SystemTime>,
}

impl<'a> Item<'a> {
    fn of(entry: &'a DirEntry) -> Item<'a> {
        Item {
            name: &entry.name,
            kind: entry.kind,
            modified: entry.modified,
        }
    }
}

/// The extension in lower case, empty if there is none (`.env` has none).
fn extension(name: &str) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[dot + 1..].to_lowercase(),
        _ => String::new(),
    }
}

/// Folders first if asked, then by the chosen order, then names case-insensitively (as the
/// PhpStorm project view does).
fn compare(a: &Item<'_>, b: &Item<'_>, sorting: &Sorting) -> Ordering {
    let rank = |kind: EntryKind| match kind {
        EntryKind::Directory => 0,
        EntryKind::File => 1,
    };
    let folders = if sorting.folders_first {
        rank(a.kind).cmp(&rank(b.kind))
    } else {
        Ordering::Equal
    };
    let primary = match sorting.by {
        SortBy::Name => Ordering::Equal,
        SortBy::Type => extension(a.name).cmp(&extension(b.name)),
        // An entry without a time comes last.
        SortBy::ModifiedNewestFirst => b.modified.cmp(&a.modified),
        SortBy::ModifiedOldestFirst => match (a.modified, b.modified) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        },
    };
    folders
        .then(primary)
        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        .then_with(|| a.name.cmp(b.name))
}

impl Project {
    /// Opens the directory `root` on the operating system's file system. The root is expanded.
    ///
    /// # Errors
    /// Returns an error if `root` is not a directory.
    pub fn open(root: impl Into<PathBuf>) -> Result<Project, ProjectError> {
        Project::open_with(root, Arc::new(OsFs))
    }

    /// Opens `root` on any file system.
    ///
    /// # Errors
    /// Returns an error if `root` is not a directory.
    pub fn open_with(root: impl Into<PathBuf>, vfs: Arc<dyn Vfs>) -> Result<Project, ProjectError> {
        let root = root.into();
        if !vfs.is_dir(&root) {
            return Err(ProjectError::NotADirectory(root));
        }
        let name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        if let Location::Wsl(at) = Location::of(&root) {
            tracing::info!(
                distro = at.distro(),
                path = at.linux_path(),
                "the project is in a WSL distribution"
            );
        }
        let mut nodes = HashMap::new();
        nodes.insert(
            root.clone(),
            Node {
                name,
                kind: EntryKind::Directory,
                size: 0,
                modified: None,
                ignored: false,
                expanded: false,
                children: None,
                error: None,
                rules: IgnoreRules::none(),
            },
        );
        let mut project = Project {
            root,
            vfs,
            nodes,
            sorting: Sorting::default(),
        };
        let root = project.root.clone();
        project.expand(&root);
        Ok(project)
    }

    /// The root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the code of the project lives.
    #[must_use]
    pub fn location(&self) -> Location {
        Location::of(&self.root)
    }

    /// The project name (the name of the root directory).
    pub fn name(&self) -> &str {
        self.nodes
            .get(&self.root)
            .map_or("", |node| node.name.as_str())
    }

    /// Loads (or reloads) the children of a directory. Expanded subdirectories stay expanded and
    /// keep their children, entries that disappeared are dropped.
    fn load(&mut self, dir: &Path) {
        let Some(node) = self.nodes.get(dir) else {
            return;
        };
        if node.kind != EntryKind::Directory {
            return;
        }
        let parent_ignored = node.ignored;
        let is_root = dir == self.root;
        // The rules of this directory come from the rules of its parent plus its own file.
        let parent_rules = dir
            .parent()
            .and_then(|parent| self.nodes.get(parent))
            .map_or_else(IgnoreRules::none, |parent| parent.rules.clone());
        let rules = IgnoreRules::for_directory(&parent_rules, dir, is_root, self.vfs.as_ref());
        let listing = self.vfs.read_dir(dir);
        let (mut entries, error) = match listing {
            Ok(entries) => (entries, None),
            Err(err) => (Vec::new(), Some(err.to_string())),
        };
        entries.retain(|entry| !HIDDEN_NAMES.contains(&entry.name.as_str()));
        let sorting = self.sorting;
        entries.sort_by(|a, b| compare(&Item::of(a), &Item::of(b), &sorting));

        let mut children = Vec::with_capacity(entries.len());
        let mut keep = std::collections::HashSet::new();
        for entry in entries {
            let is_dir = entry.kind == EntryKind::Directory;
            let ignored = parent_ignored || rules.is_ignored(&entry.path, is_dir);
            keep.insert(entry.path.clone());
            children.push(entry.path.clone());
            match self.nodes.get_mut(&entry.path) {
                Some(existing) => {
                    existing.ignored = ignored;
                    existing.kind = entry.kind;
                    existing.name = entry.name;
                    existing.size = entry.size;
                    existing.modified = entry.modified;
                }
                None => {
                    self.nodes.insert(
                        entry.path.clone(),
                        Node {
                            name: entry.name,
                            kind: entry.kind,
                            size: entry.size,
                            modified: entry.modified,
                            ignored,
                            expanded: false,
                            children: None,
                            error: None,
                            rules: IgnoreRules::none(),
                        },
                    );
                }
            }
        }
        // Forget the subtrees of entries that are gone.
        let old: Vec<PathBuf> = self
            .nodes
            .get(dir)
            .and_then(|node| node.children.clone())
            .unwrap_or_default();
        for gone in old.into_iter().filter(|path| !keep.contains(path)) {
            self.forget(&gone);
        }
        if let Some(node) = self.nodes.get_mut(dir) {
            node.children = Some(children);
            node.error = error;
            node.rules = rules;
        }
        // Subdirectories that stay expanded pick up the new rules.
        let expanded: Vec<PathBuf> = self
            .nodes
            .get(dir)
            .and_then(|node| node.children.as_ref())
            .into_iter()
            .flatten()
            .filter(|child| self.nodes.get(*child).is_some_and(|n| n.expanded))
            .cloned()
            .collect();
        for child in expanded {
            self.load(&child);
        }
    }

    fn forget(&mut self, path: &Path) {
        if let Some(node) = self.nodes.remove(path) {
            for child in node.children.into_iter().flatten() {
                self.forget(&child);
            }
        }
    }

    /// Orders the entries of all folders that are listed anew. The order of the next listings
    /// follows it, too.
    pub fn set_sorting(&mut self, sorting: Sorting) {
        self.sorting = sorting;
        let dirs: Vec<PathBuf> = self
            .nodes
            .iter()
            .filter(|(_, node)| node.children.is_some())
            .map(|(path, _)| path.clone())
            .collect();
        for dir in dirs {
            let Some(mut children) = self.nodes.get(&dir).and_then(|node| node.children.clone())
            else {
                continue;
            };
            children.sort_by(|a, b| {
                let item = |path: &PathBuf| {
                    self.nodes.get(path).map(|node| Item {
                        name: node.name.as_str(),
                        kind: node.kind,
                        modified: node.modified,
                    })
                };
                match (item(a), item(b)) {
                    (Some(a), Some(b)) => compare(&a, &b, &sorting),
                    _ => Ordering::Equal,
                }
            });
            if let Some(node) = self.nodes.get_mut(&dir) {
                node.children = Some(children);
            }
        }
    }

    /// The order of the entries.
    pub fn sorting(&self) -> Sorting {
        self.sorting
    }

    /// Expands `dir` and everything below it, folders that a `.gitignore` rule ignores excepted
    /// (they can hold thousands of folders). At most `limit` folders are listed. Returns whether
    /// it stopped at the limit.
    pub fn expand_all(&mut self, dir: &Path, limit: usize) -> bool {
        let mut pending = vec![dir.to_owned()];
        let mut listed = 0;
        while let Some(next) = pending.pop() {
            let skip = next != dir && self.nodes.get(&next).is_none_or(|node| node.ignored);
            if skip || !self.is_directory(&next) {
                continue;
            }
            if listed >= limit {
                return true;
            }
            listed += 1;
            self.expand(&next);
            if let Some(children) = self.nodes.get(&next).and_then(|node| node.children.clone()) {
                // The first folder is popped first, so that the order of the rows stays natural.
                pending.extend(children.into_iter().rev());
            }
        }
        false
    }

    /// Collapses every folder except the root, which stays open.
    pub fn collapse_all(&mut self) {
        let root = self.root.clone();
        for (path, node) in &mut self.nodes {
            if *path != root {
                node.expanded = false;
            }
        }
    }

    /// Expands a directory, listing it on first use.
    pub fn expand(&mut self, dir: &Path) {
        let Some(node) = self.nodes.get_mut(dir) else {
            return;
        };
        if node.kind != EntryKind::Directory {
            return;
        }
        node.expanded = true;
        if node.children.is_none() {
            self.load(dir);
        }
    }

    /// Collapses a directory; its listing is kept for the next expansion.
    pub fn collapse(&mut self, dir: &Path) {
        if let Some(node) = self.nodes.get_mut(dir) {
            node.expanded = false;
        }
    }

    /// Expands a collapsed directory and collapses an expanded one.
    pub fn toggle(&mut self, dir: &Path) {
        if self.is_expanded(dir) {
            self.collapse(dir);
        } else {
            self.expand(dir);
        }
    }

    /// Whether the directory is expanded.
    pub fn is_expanded(&self, dir: &Path) -> bool {
        self.nodes.get(dir).is_some_and(|node| node.expanded)
    }

    /// Lists the directory again (after a change on disk). Directories that were never listed are
    /// left alone.
    pub fn refresh(&mut self, dir: &Path) {
        if self
            .nodes
            .get(dir)
            .is_some_and(|node| node.children.is_some())
        {
            self.load(dir);
        }
    }

    /// The directories whose listing is currently shown (the ones a watcher has to observe).
    pub fn expanded_directories(&self) -> Vec<PathBuf> {
        self.nodes
            .iter()
            .filter(|(path, node)| node.expanded && self.is_visible(path))
            .map(|(path, _)| path.clone())
            .collect()
    }

    fn is_visible(&self, path: &Path) -> bool {
        if path == self.root {
            return true;
        }
        let mut current = path.parent();
        while let Some(parent) = current {
            if !self.nodes.get(parent).is_some_and(|node| node.expanded) {
                return false;
            }
            if parent == self.root {
                return true;
            }
            current = parent.parent();
        }
        false
    }

    /// Expands all ancestors of `path` so that its row is visible. Returns whether the path is in
    /// the tree afterwards.
    pub fn reveal(&mut self, path: &Path) -> bool {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return false;
        };
        let mut current = self.root.clone();
        self.expand(&current.clone());
        let parts: Vec<_> = relative.components().collect();
        for (index, part) in parts.iter().enumerate() {
            current.push(part);
            if index + 1 < parts.len() {
                self.expand(&current.clone());
            }
        }
        self.nodes.contains_key(path)
    }

    /// Whether `path` is a directory in the tree.
    pub fn is_directory(&self, path: &Path) -> bool {
        self.nodes
            .get(path)
            .is_some_and(|node| node.kind == EntryKind::Directory)
    }

    /// The visible rows in display order.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        self.push_rows(&self.root, 0, &mut rows);
        rows
    }

    fn push_rows(&self, path: &Path, depth: usize, rows: &mut Vec<Row>) {
        let Some(node) = self.nodes.get(path) else {
            return;
        };
        rows.push(Row {
            path: path.to_owned(),
            name: node.name.clone(),
            depth,
            kind: node.kind,
            expanded: node.expanded,
            ignored: node.ignored,
            error: node.error.clone(),
            size: node.size,
            modified: node.modified,
        });
        if node.expanded {
            for child in node.children.iter().flatten() {
                self.push_rows(child, depth + 1, rows);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> TempDir {
            let dir =
                std::env::temp_dir().join(format!("phpr-project-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            TempDir(dir)
        }

        fn file(&self, relative: &str, content: &str) {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
            fs::write(path, content).expect("write");
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn names(project: &Project) -> Vec<String> {
        project
            .rows()
            .iter()
            .skip(1)
            .map(|row| format!("{}{}", "  ".repeat(row.depth - 1), row.name))
            .collect()
    }

    #[test]
    fn lists_folders_first_then_names_case_insensitively() {
        let dir = TempDir::new("sort");
        dir.file("b.php", "");
        dir.file("A.php", "");
        dir.file("src/x.php", "");
        dir.file("Zeta/y.php", "");
        let project = Project::open(&dir.0).expect("open");
        assert_eq!(names(&project), ["src", "Zeta", "A.php", "b.php"]);
    }

    fn sorted_by(project: &mut Project, by: SortBy, folders_first: bool) -> Vec<String> {
        project.set_sorting(Sorting { by, folders_first });
        names(project)
    }

    #[test]
    fn the_order_can_be_by_type_and_folders_need_not_come_first() {
        let dir = TempDir::new("sort-type");
        for name in ["b.php", "a.txt", "c.php", "Makefile", "d.MD", ".env"] {
            dir.file(name, "");
        }
        dir.file("src/x.php", "");
        let mut project = Project::open(&dir.0).expect("open");
        // Without an extension first, then the extensions, each by name; the folder before them.
        assert_eq!(
            sorted_by(&mut project, SortBy::Type, true),
            ["src", ".env", "Makefile", "d.MD", "b.php", "c.php", "a.txt"]
        );
        assert_eq!(
            sorted_by(&mut project, SortBy::Name, false),
            [".env", "a.txt", "b.php", "c.php", "d.MD", "Makefile", "src"]
        );
        assert_eq!(project.sorting().by, SortBy::Name);
    }

    #[test]
    fn the_order_can_be_by_modification_time_and_reaches_listed_subfolders() {
        let dir = TempDir::new("sort-time");
        let times = [("old.php", 1_000), ("mid.php", 2_000), ("new.php", 3_000)];
        for (name, seconds) in times {
            dir.file(name, "");
            dir.file(&format!("src/{name}"), "");
            let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
            for path in [dir.0.join(name), dir.0.join("src").join(name)] {
                fs::File::options()
                    .write(true)
                    .open(path)
                    .expect("open")
                    .set_modified(at)
                    .expect("set the time");
            }
        }
        let mut project = Project::open(&dir.0).expect("open");
        project.expand(&dir.0.join("src"));
        let newest = [
            "src",
            "  new.php",
            "  mid.php",
            "  old.php",
            "new.php",
            "mid.php",
            "old.php",
        ];
        assert_eq!(
            sorted_by(&mut project, SortBy::ModifiedNewestFirst, true),
            newest
        );
        let oldest = [
            "src",
            "  old.php",
            "  mid.php",
            "  new.php",
            "old.php",
            "mid.php",
            "new.php",
        ];
        assert_eq!(
            sorted_by(&mut project, SortBy::ModifiedOldestFirst, true),
            oldest
        );
        // A folder listed after the change follows the order, too.
        project.set_sorting(Sorting::default());
        project.collapse(&dir.0.join("src"));
        project.refresh(&dir.0.join("src"));
        project.expand(&dir.0.join("src"));
        assert_eq!(
            names(&project)[..4],
            ["src", "  mid.php", "  new.php", "  old.php"]
        );
    }

    #[test]
    fn expand_all_opens_everything_but_ignored_folders_and_collapse_all_keeps_the_root() {
        let dir = TempDir::new("expand-all");
        dir.file(
            ".gitignore",
            "vendor/
",
        );
        dir.file("src/a/b/c.php", "");
        dir.file("vendor/lib/x.php", "");
        let mut project = Project::open(&dir.0).expect("open");
        let root = dir.0.clone();
        assert!(!project.expand_all(&root, 100));
        assert_eq!(
            names(&project),
            ["src", "  a", "    b", "      c.php", "vendor", ".gitignore"]
        );
        project.collapse_all();
        assert_eq!(names(&project), ["src", "vendor", ".gitignore"]);
        // A folder below the root can be expanded alone, and a limit stops the work.
        assert!(project.expand_all(&root, 2));
        assert_eq!(names(&project), ["src", "  a", "vendor", ".gitignore"]);
    }

    #[test]
    fn directories_load_lazily_and_collapse_keeps_the_listing() {
        let dir = TempDir::new("lazy");
        dir.file("src/deep/a.php", "");
        let mut project = Project::open(&dir.0).expect("open");
        assert_eq!(names(&project), ["src"]);
        project.expand(&dir.0.join("src"));
        assert_eq!(names(&project), ["src", "  deep"]);
        project.expand(&dir.0.join("src").join("deep"));
        assert_eq!(names(&project), ["src", "  deep", "    a.php"]);
        project.collapse(&dir.0.join("src"));
        assert_eq!(names(&project), ["src"]);
        project.toggle(&dir.0.join("src"));
        assert_eq!(names(&project), ["src", "  deep", "    a.php"]);
        // Files do not expand.
        project.expand(&dir.0.join("src").join("deep").join("a.php"));
        assert_eq!(project.rows().len(), 4);
    }

    #[test]
    fn git_internals_and_idea_are_hidden() {
        let dir = TempDir::new("hidden");
        dir.file(".git/HEAD", "");
        dir.file(".idea/workspace.xml", "");
        dir.file("a.php", "");
        let project = Project::open(&dir.0).expect("open");
        assert_eq!(names(&project), ["a.php"]);
    }

    #[test]
    fn gitignored_entries_are_flagged_including_their_contents() {
        let dir = TempDir::new("ignore");
        dir.file(".gitignore", "vendor/\n*.log\n!keep.log\n");
        dir.file("vendor/lib/a.php", "");
        dir.file("app.log", "");
        dir.file("keep.log", "");
        dir.file("src/main.php", "");
        let mut project = Project::open(&dir.0).expect("open");
        project.expand(&dir.0.join("vendor"));
        project.expand(&dir.0.join("vendor").join("lib"));
        let flags: Vec<(String, bool)> = project
            .rows()
            .into_iter()
            .skip(1)
            .map(|row| (row.name, row.ignored))
            .collect();
        assert_eq!(
            flags,
            [
                ("src".to_owned(), false),
                ("vendor".to_owned(), true),
                ("lib".to_owned(), true),
                ("a.php".to_owned(), true),
                (".gitignore".to_owned(), false),
                ("app.log".to_owned(), true),
                ("keep.log".to_owned(), false),
            ]
        );
    }

    #[test]
    fn nested_ignore_files_apply_below_their_directory() {
        let dir = TempDir::new("nested");
        dir.file("pkg/.gitignore", "*.tmp\n");
        dir.file("pkg/a.tmp", "");
        dir.file("pkg/a.php", "");
        dir.file("b.tmp", "");
        let mut project = Project::open(&dir.0).expect("open");
        project.expand(&dir.0.join("pkg"));
        let ignored: Vec<String> = project
            .rows()
            .into_iter()
            .filter(|row| row.ignored)
            .map(|row| row.name)
            .collect();
        assert_eq!(ignored, ["a.tmp"]);
    }

    #[test]
    fn refresh_picks_up_changes_and_keeps_expanded_state() {
        let dir = TempDir::new("refresh");
        dir.file("src/a.php", "");
        dir.file("src/sub/b.php", "");
        let mut project = Project::open(&dir.0).expect("open");
        let src = dir.0.join("src");
        project.expand(&src);
        project.expand(&src.join("sub"));
        dir.file("src/c.php", "");
        fs::remove_file(src.join("a.php")).expect("remove");
        project.refresh(&src);
        assert_eq!(names(&project), ["src", "  sub", "    b.php", "  c.php"]);
        fs::remove_dir_all(src.join("sub")).expect("remove dir");
        project.refresh(&src);
        assert_eq!(names(&project), ["src", "  c.php"]);
        // A directory that is not in the tree yet is not loaded by a refresh of itself.
        dir.file("other/x.php", "");
        project.refresh(&dir.0.join("other"));
        assert_eq!(names(&project), ["src", "  c.php"]);
        project.refresh(&dir.0);
        assert_eq!(names(&project), ["other", "src", "  c.php"]);
    }

    #[test]
    fn reveal_expands_the_ancestors() {
        let dir = TempDir::new("reveal");
        dir.file("a/b/c/file.php", "");
        let mut project = Project::open(&dir.0).expect("open");
        let target = dir.0.join("a").join("b").join("c").join("file.php");
        assert!(project.reveal(&target));
        assert!(project.rows().iter().any(|row| row.path == target));
        assert!(!project.reveal(&dir.0.join("missing.php")));
        assert!(!project.reveal(Path::new("/elsewhere/x.php")));
    }

    #[test]
    fn expanded_directories_are_the_ones_a_watcher_needs() {
        let dir = TempDir::new("watched");
        dir.file("a/b/x.php", "");
        let mut project = Project::open(&dir.0).expect("open");
        project.expand(&dir.0.join("a"));
        project.expand(&dir.0.join("a").join("b"));
        project.collapse(&dir.0.join("a"));
        // `b` is expanded but hidden below a collapsed parent.
        assert_eq!(project.expanded_directories(), vec![dir.0.clone()]);
    }

    #[test]
    fn opening_a_file_or_missing_path_fails() {
        let dir = TempDir::new("errors");
        dir.file("a.php", "");
        assert!(matches!(
            Project::open(dir.0.join("a.php")),
            Err(ProjectError::NotADirectory(_))
        ));
        assert!(Project::open(dir.0.join("missing")).is_err());
    }

    #[test]
    fn the_project_is_named_after_its_root() {
        let dir = TempDir::new("name");
        let project = Project::open(&dir.0).expect("open");
        assert!(project.name().starts_with("phpr-project-name-"));
        assert_eq!(project.rows()[0].depth, 0);
    }
}
