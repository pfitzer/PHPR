//! The content of the Project tool window: the file tree of the open project.
//!
//! Directories are listed when they are expanded. The tree follows changes on disk through a file
//! watcher that observes the expanded directories.

use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AppContext as _, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement, Pixels,
    Point, Render, Rgba, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, canvas, div, point, px, uniform_list,
};
use phpr_project::{EntryKind, Project, ProjectWatcher, Row, SortBy, Sorting};
use phpr_settings::{ProjectSort, ProjectViewSettings};

use crate::icons::{FileKind, SMALL_ICON_SIZE, icon};
use crate::metrics;
use crate::theme::Theme;
use crate::window::{FileStatuses, color, home_directory, shorten_home};

/// How often the watcher is polled for changes.
const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Indent per nesting level.
const INDENT: f32 = 16.0;

/// What the Project view asks the window to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProjectViewEvent {
    /// The user opened a file (double click or Enter).
    OpenFile(PathBuf),
    /// A single click on a file, with `Open Files with Single Click`: opens it as a preview.
    OpenPreview(PathBuf),
    /// `Delete` on the selection.
    Delete(Vec<PathBuf>),
    /// `Shift+F6` on the selected file or folder.
    Rename(PathBuf),
    /// `Ctrl+X` on the selection.
    Cut(Vec<PathBuf>),
    /// `Ctrl+C` on the selection.
    Copy(Vec<PathBuf>),
    /// `Ctrl+V`: paste into the selected folder, or the folder of the selected file.
    Paste(PathBuf),
    /// `Ctrl+Shift+C`: the absolute paths of the selection as text, one per line.
    CopyPath(Vec<PathBuf>),
    /// `F6` on the selection.
    Move(Vec<PathBuf>),
    /// Files and folders were dropped on a folder.
    MoveInto {
        /// What was dragged: the whole selection if a selected row was.
        paths: Vec<PathBuf>,
        /// Where it was dropped.
        folder: PathBuf,
    },
    /// The context menu of a file or folder was asked for, at this place.
    ContextMenu(PathBuf, Point<Pixels>),
}

/// How many folders `Expand Selected` lists at most.
const EXPAND_LIMIT: usize = 400;

/// The folder of the scratch files inside `Scratches and Consoles`.
pub(crate) const SCRATCHES_FOLDER: &str = "scratches";
/// The name of the node `External Libraries`. Its rows have virtual, relative paths below it, so
/// they never equal the row of the same folder in the project tree.
const LIBRARIES_NODE: &str = "External Libraries";

/// The folder of the consoles inside `Scratches and Consoles`.
const CONSOLES_FOLDER: &str = "consoles";

/// The order of the tree that the options ask for.
fn sorting_of(options: &ProjectViewSettings) -> Sorting {
    Sorting {
        by: match options.sort_by {
            ProjectSort::Name => SortBy::Name,
            ProjectSort::Type => SortBy::Type,
            ProjectSort::ModifiedNewestFirst => SortBy::ModifiedNewestFirst,
            ProjectSort::ModifiedOldestFirst => SortBy::ModifiedOldestFirst,
        },
        folders_first: options.folders_always_on_top,
    }
}

/// `1 B`, `2.3 kB`, `4.5 MB`: the size as PhpStorm writes it (units of 1000).
fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// The path after the name of the root row: the whole path of the project in the form of the
/// platform, with the home folder as `~`.
fn root_location(path: &Path, home: Option<&Path>) -> String {
    let text = shorten_home(&path.to_string_lossy(), home);
    if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text
    }
}

/// The text after the name of an entry with `File Details`: the size of a file, and the date of
/// the last change.
fn details_text(is_dir: bool, size: u64, modified: Option<SystemTime>) -> Option<String> {
    let date = modified
        .and_then(|time| jiff::Timestamp::try_from(time).ok())
        .map(|time| {
            time.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        });
    match (is_dir, date) {
        (true, date) => date,
        (false, Some(date)) => Some(format!("{}, {date}", size_text(size))),
        (false, None) => Some(size_text(size)),
    }
}

/// The character a key types into the speed search, if it types one: no control character, and a
/// space only into a search that is open.
fn search_char(event: &KeyDownEvent, open: bool) -> Option<String> {
    let text = event.keystroke.key_char.as_deref()?;
    let mut chars = text.chars();
    let typed = chars.next()?;
    (chars.next().is_none() && !typed.is_control() && (open || !typed.is_whitespace()))
        .then(|| text.to_owned())
}

/// The rows (indexes) whose names contain `text`, ignoring case.
fn matching_rows(rows: &[Row], text: &str) -> Vec<usize> {
    let needle = text.to_lowercase();
    rows.iter()
        .enumerate()
        .filter(|(_, row)| !needle.is_empty() && row.name.to_lowercase().contains(&needle))
        .map(|(index, _)| index)
        .collect()
}

/// The files and folders being dragged in the tree: the selection, if the row dragged is in it.
#[derive(Clone)]
struct DraggedPaths(Vec<PathBuf>);

/// What follows the mouse while something is dragged.
struct DragGhost {
    name: SharedString,
    background: Rgba,
    foreground: Rgba,
}

impl Render for DragGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.0))
            .py(px(2.0))
            .bg(self.background)
            .text_color(self.foreground)
            .child(self.name.clone())
    }
}

/// Whether dropping `dragged` on `folder` moves it somewhere else.
fn drop_moves(dragged: &Path, folder: &Path) -> bool {
    dragged.parent() != Some(folder) && !folder.starts_with(dragged)
}

/// What dropping `dragged` on `folder` moves: everything that goes somewhere else.
fn dropped_on(dragged: &[PathBuf], folder: &Path) -> Vec<PathBuf> {
    dragged
        .iter()
        .filter(|path| drop_moves(path, folder))
        .cloned()
        .collect()
}

/// The text a drag shows: the name of one item, else how many there are.
fn ghost_text(names: &[String]) -> String {
    match names {
        [one] => one.clone(),
        many => format!("{} items", many.len()),
    }
}

/// The file tree.
pub(crate) struct ProjectView {
    theme: Theme,
    project: Option<Project>,
    watcher: Option<ProjectWatcher>,
    rows: Vec<Row>,
    /// The lead of the selection: the row with the caret.
    selected: Option<PathBuf>,
    /// All selected rows including the lead, while there are several; else empty.
    marked: HashSet<PathBuf>,
    /// Where a range with `Shift` starts.
    anchor: Option<PathBuf>,
    /// A click on a selected row of a multiple selection selects only that row, but only when the
    /// button comes up without a drag.
    release_to: Option<PathBuf>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    /// The Git status of the changed files.
    statuses: FileStatuses,
    /// Where the selected row was drawn, for a menu opened with the keyboard.
    selected_at: Rc<Cell<Option<Point<Pixels>>>>,
    /// The `Behavior` options.
    behavior: ProjectViewSettings,
    /// The text of the speed search, while there is one.
    search: Option<String>,
    /// `Scratches and Consoles`: a second tree below the project, outside of it.
    scratches: Option<Project>,
    /// `External Libraries`: the language level and the Composer packages of the project.
    libraries: Option<Libraries>,
}

/// What the node `External Libraries` shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Libraries {
    /// The `vendor` folder.
    pub(crate) vendor: PathBuf,
    /// The constraint of `require.php` in `composer.json`, shown as `< PHP … >`.
    pub(crate) php: Option<String>,
    /// The installed packages as `vendor/package`.
    pub(crate) packages: Vec<String>,
    /// Whether the node is open.
    open: bool,
}

impl Libraries {
    /// The content of the node; it starts closed, as in PhpStorm.
    pub(crate) fn new(vendor: PathBuf, php: Option<String>, packages: Vec<String>) -> Libraries {
        Libraries {
            vendor,
            php,
            packages,
            open: false,
        }
    }

    /// The rows of the node: the node itself, then the language level and the packages.
    fn rows(&self) -> Vec<Row> {
        let row =
            |path: PathBuf, name: String, depth: usize, kind: EntryKind, expanded: bool| Row {
                path,
                name,
                depth,
                kind,
                expanded,
                ignored: false,
                error: None,
                size: 0,
                modified: None,
            };
        let mut rows = vec![row(
            PathBuf::from(LIBRARIES_NODE),
            LIBRARIES_NODE.to_owned(),
            0,
            EntryKind::Directory,
            self.open,
        )];
        if self.open {
            if let Some(php) = &self.php {
                rows.push(row(
                    Path::new(LIBRARIES_NODE).join("<php>"),
                    format!("< PHP {php} >"),
                    1,
                    EntryKind::File,
                    false,
                ));
            }
            rows.extend(self.packages.iter().map(|package| {
                row(
                    Path::new(LIBRARIES_NODE).join(package),
                    package.clone(),
                    1,
                    EntryKind::Directory,
                    false,
                )
            }));
        }
        rows
    }
}

/// Reads what `External Libraries` shows for the project `root`: the PHP constraint of
/// `composer.json` and the packages in its `vendor` folder. It reads the disk.
pub(crate) fn libraries_of(root: &Path) -> Libraries {
    let manifest = match phpr_project::ComposerManifest::read(root) {
        Ok(manifest) => manifest,
        Err(err) => {
            tracing::warn!(%err, "composer.json cannot be read for External Libraries");
            None
        }
    };
    let vendor_dir = manifest
        .as_ref()
        .map(|manifest| manifest.vendor_dir.as_str())
        .filter(|dir| !dir.is_empty())
        .unwrap_or("vendor");
    let vendor = root.join(vendor_dir);
    let php = manifest.and_then(|manifest| manifest.require.get("php").cloned());
    let packages = phpr_project::installed_packages(&vendor);
    Libraries::new(vendor, php, packages)
}

/// Whether the path belongs to a row of `External Libraries` (no file of the disk).
fn is_virtual(path: &Path) -> bool {
    path.starts_with(LIBRARIES_NODE)
}

impl EventEmitter<ProjectViewEvent> for ProjectView {}

impl Focusable for ProjectView {
    fn focus_handle(&self, _cx: &gpui_kit::gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ProjectView {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Self>) -> ProjectView {
        let view = ProjectView {
            theme,
            project: None,
            watcher: None,
            rows: Vec::new(),
            selected: None,
            marked: HashSet::new(),
            anchor: None,
            release_to: None,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            statuses: FileStatuses::default(),
            selected_at: Rc::default(),
            behavior: ProjectViewSettings::default(),
            search: None,
            scratches: None,
            libraries: None,
        };
        view.start_polling(cx);
        view
    }

    /// The `Behavior` options: which clicks open files and folders.
    pub(crate) fn set_behavior(&mut self, behavior: ProjectViewSettings) {
        self.behavior = behavior;
        if let Some(project) = &mut self.project {
            project.set_sorting(sorting_of(&behavior));
        }
        self.rebuild();
    }

    /// Shows `Scratches and Consoles` below the project: the tree of `root`, which holds the
    /// folders `scratches` and `consoles`. It is created if it is missing and starts closed.
    pub(crate) fn set_scratch_root(&mut self, root: &Path, cx: &mut Context<Self>) {
        if let Err(err) = std::fs::create_dir_all(root.join(SCRATCHES_FOLDER)) {
            tracing::warn!(%err, "cannot create the folder of the scratch files");
            return;
        }
        match Project::open(root) {
            Ok(mut scratches) => {
                scratches.set_sorting(sorting_of(&self.behavior));
                // The node starts closed, as in PhpStorm.
                scratches.toggle(root);
                self.scratches = Some(scratches);
                self.rebuild();
                cx.notify();
            }
            Err(err) => tracing::warn!(%err, "cannot show the scratch files"),
        }
    }

    /// Shows `External Libraries` below the project.
    pub(crate) fn set_libraries(&mut self, libraries: Libraries, cx: &mut Context<Self>) {
        let open = self.libraries.as_ref().is_some_and(|old| old.open);
        self.libraries = Some(Libraries { open, ..libraries });
        self.rebuild();
        cx.notify();
    }

    /// The row of a library package is a node of the project tree: the folder is shown there.
    fn show_library(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(libraries) = &self.libraries else {
            return;
        };
        let Ok(package) = path.strip_prefix(LIBRARIES_NODE) else {
            return;
        };
        if package == Path::new("<php>") {
            return;
        }
        let target = libraries.vendor.join(package);
        self.reveal(&target, cx);
    }

    /// The folder for new scratch files, if `Scratches and Consoles` is shown.
    pub(crate) fn scratch_files_dir(&self) -> Option<PathBuf> {
        self.scratches
            .as_ref()
            .map(|scratches| scratches.root().join(SCRATCHES_FOLDER))
    }

    /// Reads the scratch folder again (after a file was added) and shows the new file.
    pub(crate) fn scratch_added(&mut self, file: &Path, cx: &mut Context<Self>) {
        if let Some(scratches) = &mut self.scratches {
            if let Some(parent) = file.parent() {
                scratches.refresh(parent);
            }
            scratches.reveal(file);
        }
        self.rebuild();
        cx.notify();
    }

    /// The tree that shows `path`: the scratch files or the project.
    fn tree_of(&mut self, path: &Path) -> Option<&mut Project> {
        let in_scratches = self
            .scratches
            .as_ref()
            .is_some_and(|scratches| path.starts_with(scratches.root()));
        if in_scratches {
            self.scratches.as_mut()
        } else {
            self.project.as_mut()
        }
    }

    /// `Expand Selected`: opens the selected folder and everything below it (the project folder if
    /// a file or nothing is selected). Folders that `.gitignore` ignores and more than
    /// [`EXPAND_LIMIT`] folders are left closed.
    pub(crate) fn expand_selected(&mut self, cx: &mut Context<Self>) {
        let Some(project) = &mut self.project else {
            return;
        };
        let target = self
            .selected
            .clone()
            .filter(|path| project.is_directory(path))
            .unwrap_or_else(|| project.root().to_owned());
        project.expand_all(&target, EXPAND_LIMIT);
        self.rebuild();
        cx.notify();
    }

    /// `Collapse All`: closes every folder; the project folder stays open and is selected.
    pub(crate) fn collapse_all(&mut self, cx: &mut Context<Self>) {
        let Some(project) = &mut self.project else {
            return;
        };
        project.collapse_all();
        let root = project.root().to_owned();
        self.select_only(root);
        self.rebuild();
        self.scroll_to_selection();
        cx.notify();
    }

    /// `Speed Search`: typing in the tree jumps to the entries whose name contains it.
    pub(crate) fn start_speed_search(&mut self, cx: &mut Context<Self>) {
        self.search.get_or_insert_with(String::new);
        cx.notify();
    }

    pub(crate) fn set_file_statuses(&mut self, statuses: FileStatuses, cx: &mut Context<Self>) {
        self.statuses = statuses;
        cx.notify();
    }

    fn start_polling(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL_INTERVAL).await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.apply_disk_changes() {
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    /// Refreshes the directories the watcher reported. Returns whether the tree changed.
    fn apply_disk_changes(&mut self) -> bool {
        let (Some(project), Some(watcher)) = (&mut self.project, &self.watcher) else {
            return false;
        };
        let changed = watcher.take_changed_directories();
        if changed.is_empty() {
            return false;
        }
        for dir in changed {
            project.refresh(&dir);
        }
        self.rebuild();
        true
    }

    /// Shows `project`; the previous one is closed.
    pub(crate) fn set_project(&mut self, mut project: Project, cx: &mut Context<Self>) {
        project.set_sorting(sorting_of(&self.behavior));
        self.search = None;
        self.watcher = match ProjectWatcher::for_root(project.root()) {
            Ok(watcher) => Some(watcher),
            Err(err) => {
                tracing::warn!(%err, "changes on disk will not be tracked");
                None
            }
        };
        let root = project.root().to_owned();
        self.project = Some(project);
        self.select_only(root);
        self.rebuild();
        cx.notify();
    }

    /// Closes the project: the tree is empty and nothing is watched any more.
    pub(crate) fn clear_project(&mut self, cx: &mut Context<Self>) {
        self.search = None;
        self.watcher = None;
        self.selected = None;
        self.marked.clear();
        self.anchor = None;
        self.project = None;
        self.rebuild();
        cx.notify();
    }

    /// The root directory of the open project.
    pub(crate) fn project_root(&self) -> Option<PathBuf> {
        self.project
            .as_ref()
            .map(|project| project.root().to_owned())
    }

    /// The name of the open project.
    pub(crate) fn project_name(&self) -> Option<&str> {
        self.project.as_ref().map(Project::name)
    }

    /// `Reload from Disk`: reads a folder (with what is expanded inside) or the folder of a file
    /// again.
    pub(crate) fn reload(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(project) = &mut self.project else {
            return;
        };
        let directory = if project.is_directory(path) {
            Some(path.to_owned())
        } else {
            path.parent().map(Path::to_owned)
        };
        let Some(directory) = directory else {
            return;
        };
        let mut folders = project.expanded_directories();
        folders.retain(|folder| folder.starts_with(&directory));
        folders.push(directory);
        for folder in folders {
            project.refresh(&folder);
        }
        self.rebuild();
        cx.notify();
    }

    /// The names of the rows, indented by their depth.
    #[cfg(test)]
    pub(crate) fn row_names(&self) -> Vec<String> {
        self.rows
            .iter()
            .skip(1)
            .map(|row| format!("{}{}", "  ".repeat(row.depth.saturating_sub(1)), row.name))
            .collect()
    }

    /// The text of the speed search, if it is open.
    #[cfg(test)]
    pub(crate) fn search_text(&self) -> Option<&str> {
        self.search.as_deref()
    }

    /// Whether the folder is open in the tree.
    #[cfg(test)]
    pub(crate) fn is_expanded(&self, path: &Path) -> bool {
        self.project
            .as_ref()
            .is_some_and(|project| project.expanded_directories().iter().any(|dir| dir == path))
    }

    /// The file or folder under the caret of the selection.
    pub(crate) fn selected_path(&self) -> Option<PathBuf> {
        self.real_selected()
    }

    /// The selected row, unless it is a row of `External Libraries`: the actions of the project
    /// (rename, delete, paste, the menu) do not apply to it.
    fn real_selected(&self) -> Option<PathBuf> {
        self.selected.clone().filter(|path| !is_virtual(path))
    }

    /// What an action takes of the selection: all selected files and folders in the order of the
    /// tree, those inside another selected folder left out.
    pub(crate) fn selected_paths(&self) -> Vec<PathBuf> {
        if self.marked.len() > 1 {
            crate::tree_selection::top_most(&self.rows, &self.marked)
        } else {
            self.real_selected().into_iter().collect()
        }
    }

    /// Whether the row is part of the selection.
    pub(crate) fn in_selection(&self, path: &Path) -> bool {
        self.is_selected(path)
    }

    fn is_selected(&self, path: &Path) -> bool {
        self.selected.as_deref() == Some(path) || self.marked.contains(path)
    }

    /// Selects this one row.
    fn select_only(&mut self, path: PathBuf) {
        self.marked.clear();
        self.anchor = Some(path.clone());
        self.selected = Some(path);
    }

    /// `Ctrl+Click`: adds the row to the selection, or takes it out again.
    fn toggle_selected(&mut self, path: &Path) {
        if self.marked.len() <= 1 {
            self.marked = self.selected.iter().cloned().collect();
        }
        if !self.marked.remove(path) {
            self.marked.insert(path.to_owned());
            self.selected = Some(path.to_owned());
        } else if self.selected.as_deref() == Some(path) {
            // The lead goes to the row that is selected last in the tree.
            self.selected = self
                .rows
                .iter()
                .rev()
                .map(|row| &row.path)
                .find(|candidate| self.marked.contains(*candidate))
                .cloned();
        }
        self.anchor = Some(path.to_owned());
        if self.marked.len() <= 1
            && let Some(only) = self.marked.drain().next()
        {
            self.selected = Some(only);
        }
    }

    /// `Shift+Click` and `Shift+Up/Down`: selects the rows from the anchor to `path`; with `add`
    /// (`Ctrl+Shift`) what was selected stays.
    fn extend_to(&mut self, path: &Path, add: bool) {
        let anchor = self.anchor.clone().or_else(|| self.selected.clone());
        let Some(anchor) = anchor else {
            return;
        };
        let range = crate::tree_selection::range(&self.rows, &anchor, path);
        if range.is_empty() {
            return;
        }
        if !add || self.marked.len() <= 1 {
            self.marked.clear();
        }
        self.marked.extend(range);
        self.anchor = Some(anchor);
        self.selected = Some(path.to_owned());
        if self.marked.len() <= 1 {
            self.marked.clear();
        }
    }

    /// `Ctrl+A`: all the rows in the folder of the lead.
    fn select_siblings(&mut self) {
        let Some(lead) = self.selected.clone() else {
            return;
        };
        let siblings = crate::tree_selection::siblings(&self.rows, &lead);
        if siblings.len() > 1 {
            self.marked = siblings.into_iter().collect();
        }
    }

    /// Selects the file in the tree and expands its ancestors.
    pub(crate) fn reveal(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(project) = &mut self.project else {
            return;
        };
        if project.reveal(path) {
            self.select_only(path.to_owned());
            self.rebuild();
            self.scroll_to_selection();
            cx.notify();
        }
    }

    fn rebuild(&mut self) {
        let Some(project) = &self.project else {
            self.rows.clear();
            return;
        };
        self.rows = project.rows();
        if let Some(libraries) = &self.libraries {
            self.rows.extend(libraries.rows());
        }
        if let Some(scratches) = &self.scratches {
            let root = scratches.root().to_owned();
            self.rows
                .extend(scratches.rows().into_iter().map(|mut row| {
                    row.name = match row.path.as_path() {
                        path if path == root => "Scratches and Consoles".to_owned(),
                        path if path == root.join(SCRATCHES_FOLDER) => "Scratches".to_owned(),
                        path if path == root.join(CONSOLES_FOLDER) => "Consoles".to_owned(),
                        _ => row.name,
                    };
                    row
                }));
        }
        if let Some(watcher) = &mut self.watcher {
            watcher.set_directories(&project.expanded_directories());
        }
        // Keep the selection on rows that still exist.
        if self
            .selected
            .as_ref()
            .is_none_or(|path| !self.rows.iter().any(|row| &row.path == path))
        {
            let first = self.rows.first().map(|row| row.path.clone());
            self.marked.clear();
            self.anchor = first.clone();
            self.selected = first;
        } else if !self.marked.is_empty() {
            let rows = &self.rows;
            self.marked
                .retain(|path| rows.iter().any(|row| &row.path == path));
            if self.marked.len() <= 1 {
                self.marked.clear();
            }
        }
    }

    fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.rows.iter().position(|row| &row.path == selected)
    }

    fn scroll_to_selection(&self) {
        if let Some(index) = self.selected_index() {
            self.scroll.scroll_to_item(index, ScrollStrategy::Center);
        }
    }

    fn select_index(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(index) {
            let path = row.path.clone();
            self.select_only(path);
            self.scroll.scroll_to_item(index, ScrollStrategy::Top);
            cx.notify();
        }
    }

    fn toggle(&mut self, path: &Path, cx: &mut Context<Self>) {
        if is_virtual(path) {
            if path == Path::new(LIBRARIES_NODE) {
                if let Some(libraries) = &mut self.libraries {
                    libraries.open = !libraries.open;
                }
                self.rebuild();
                cx.notify();
            } else {
                self.show_library(path, cx);
            }
            return;
        }
        if let Some(tree) = self.tree_of(path) {
            tree.toggle(path);
        }
        self.rebuild();
        cx.notify();
    }

    /// A click on a row. Two clicks open for good; one click opens only with the single click
    /// options, a file as a preview.
    pub(crate) fn clicked(&mut self, path: &Path, clicks: usize, cx: &mut Context<Self>) {
        if is_virtual(path) {
            // The first click of a single click folder opened it already.
            let single = self.behavior.open_directories_with_single_click;
            if (single && clicks < 2) || (!single && clicks >= 2) {
                self.toggle(path, cx);
            }
            return;
        }
        let is_dir = self.tree_of(path).is_some_and(|p| p.is_directory(path));
        let single_dir = is_dir && self.behavior.open_directories_with_single_click;
        if clicks >= 2 {
            // The first click of a folder opened it already; the second must not close it again.
            if !single_dir {
                self.activate(path, cx);
            }
        } else if single_dir {
            self.toggle(path, cx);
        } else if !is_dir && self.behavior.open_files_with_single_click {
            cx.emit(ProjectViewEvent::OpenPreview(path.to_owned()));
        }
    }

    /// A key while the speed search is open. Returns whether it was for the search.
    fn search_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let m = &event.keystroke.modifiers;
        let plain = !m.control && !m.alt && !m.platform;
        match event.keystroke.key.as_str() {
            "escape" => self.search = None,
            "backspace" if plain => {
                if let Some(text) = &mut self.search {
                    text.pop();
                }
                self.search_jump(cx);
            }
            "up" | "down" if plain => {
                let forward = event.keystroke.key == "down";
                self.search_step(forward, cx);
            }
            "enter" => {
                self.search = None;
                if let Some(path) = self.selected.clone() {
                    self.activate(&path, cx);
                }
            }
            _ if plain && let Some(text) = search_char(event, true) => {
                if let Some(typed) = &mut self.search {
                    typed.push_str(&text);
                }
                self.search_jump(cx);
            }
            // Any other key ends the search and does its own work.
            _ => {
                self.search = None;
                cx.notify();
                return false;
            }
        }
        cx.notify();
        true
    }

    /// Selects the first match at or after the selection, else the first one.
    fn search_jump(&mut self, cx: &mut Context<Self>) {
        let Some(text) = &self.search else {
            return;
        };
        let matches = matching_rows(&self.rows, text);
        let from = self.selected_index().unwrap_or(0);
        if let Some(&index) = matches
            .iter()
            .find(|&&index| index >= from)
            .or(matches.first())
        {
            self.select_index(index, cx);
        }
    }

    /// Selects the next (or previous) match, wrapping around.
    fn search_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(text) = &self.search else {
            return;
        };
        let matches = matching_rows(&self.rows, text);
        let from = self.selected_index().unwrap_or(0);
        let target = if forward {
            matches
                .iter()
                .find(|&&index| index > from)
                .or(matches.first())
        } else {
            matches
                .iter()
                .rev()
                .find(|&&index| index < from)
                .or(matches.last())
        };
        if let Some(&index) = target {
            self.select_index(index, cx);
        }
    }

    fn activate(&mut self, path: &Path, cx: &mut Context<Self>) {
        if is_virtual(path) {
            self.toggle(path, cx);
            return;
        }
        let is_dir = self.tree_of(path).is_some_and(|p| p.is_directory(path));
        if is_dir {
            self.toggle(path, cx);
        } else {
            cx.emit(ProjectViewEvent::OpenFile(path.to_owned()));
        }
    }

    /// Handles tree navigation keys. Returns whether the key was used.
    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        // A key without a name (a simulated one) is nothing for the tree, least of all a reason to
        // end the speed search.
        if event.keystroke.key.is_empty() {
            return false;
        }
        let m = &event.keystroke.modifiers;
        if self.search.is_some() && self.search_key(event, cx) {
            return true;
        }
        // The context menu key and `Shift+F10`.
        let menu_key = (event.keystroke.key == "menu" && !m.modified())
            || (event.keystroke.key == "f10" && m.shift && !m.control && !m.alt);
        if menu_key {
            if let (Some(path), Some(at)) = (self.real_selected(), self.selected_at.get()) {
                cx.emit(ProjectViewEvent::ContextMenu(path, at));
            }
            return true;
        }
        // The clipboard keys.
        if m.control && !m.alt && !m.platform {
            let paths = self.selected_paths();
            let event = match (event.keystroke.key.as_str(), m.shift) {
                ("a", false) => {
                    self.select_siblings();
                    cx.notify();
                    return true;
                }
                ("x", false) if !paths.is_empty() => Some(ProjectViewEvent::Cut(paths)),
                ("c", false) if !paths.is_empty() => Some(ProjectViewEvent::Copy(paths)),
                ("c", true) if !paths.is_empty() => Some(ProjectViewEvent::CopyPath(paths)),
                ("v", false) => self.real_selected().map(ProjectViewEvent::Paste),
                _ => None,
            };
            if let Some(event) = event {
                cx.emit(event);
                return true;
            }
        }
        // `Rename...` and `Move...`, the keys of the refactorings.
        if event.keystroke.key == "f6" && !m.control && !m.alt && !m.platform {
            if m.shift {
                if let Some(path) = self.real_selected() {
                    cx.emit(ProjectViewEvent::Rename(path));
                }
            } else {
                let paths = self.selected_paths();
                if !paths.is_empty() {
                    cx.emit(ProjectViewEvent::Move(paths));
                }
            }
            return true;
        }
        if event.keystroke.key == "delete" && !m.modified() {
            let paths = self.selected_paths();
            if !paths.is_empty() {
                cx.emit(ProjectViewEvent::Delete(paths));
            }
            return true;
        }
        // `Shift+Up/Down` extends the selection from the anchor.
        if m.shift
            && !m.control
            && !m.alt
            && !m.platform
            && matches!(event.keystroke.key.as_str(), "up" | "down")
            && let Some(index) = self.selected_index()
        {
            let target = if event.keystroke.key == "down" {
                (index + 1).min(self.rows.len() - 1)
            } else {
                index.saturating_sub(1)
            };
            let path = self.rows[target].path.clone();
            self.extend_to(&path, false);
            self.scroll.scroll_to_item(target, ScrollStrategy::Nearest);
            cx.notify();
            return true;
        }
        // Typing starts the speed search.
        if !m.control
            && !m.alt
            && !m.platform
            && let Some(text) = search_char(event, false)
        {
            self.search = Some(text);
            self.search_jump(cx);
            cx.notify();
            return true;
        }
        if m.control || m.alt || m.platform || m.shift {
            return false;
        }
        let Some(index) = self.selected_index() else {
            return false;
        };
        let row = self.rows[index].clone();
        match event.keystroke.key.as_str() {
            "up" => self.select_index(index.saturating_sub(1), cx),
            "down" => self.select_index((index + 1).min(self.rows.len() - 1), cx),
            "home" => self.select_index(0, cx),
            "end" => self.select_index(self.rows.len() - 1, cx),
            "pageup" => self.select_index(index.saturating_sub(10), cx),
            "pagedown" => self.select_index((index + 10).min(self.rows.len() - 1), cx),
            "right" if row.kind == EntryKind::Directory => {
                if row.expanded {
                    self.select_index((index + 1).min(self.rows.len() - 1), cx);
                } else {
                    self.toggle(&row.path, cx);
                }
            }
            "left" => {
                if row.kind == EntryKind::Directory && row.expanded && row.depth > 0 {
                    self.toggle(&row.path, cx);
                } else if let Some(parent) = (0..index)
                    .rev()
                    .find(|&i| self.rows[i].depth + 1 == row.depth)
                {
                    self.select_index(parent, cx);
                } else if row.kind == EntryKind::Directory && row.expanded {
                    self.toggle(&row.path, cx);
                }
            }
            "enter" => self.activate(&row.path, cx),
            _ => return false,
        }
        true
    }

    fn render_row(
        &self,
        index: usize,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::gpui::AnyElement {
        let ui = &self.theme.ui;
        let Some(row) = self.rows.get(index) else {
            return div().into_any_element();
        };
        let selected = self.is_selected(&row.path);
        let is_dir = row.kind == EntryKind::Directory;
        let chevron = match (is_dir, row.expanded) {
            (true, true) => Some(IconName::ChevronDown),
            (true, false) => Some(IconName::ChevronRight),
            (false, _) => None,
        };
        let kind = if is_dir {
            FileKind::Folder
        } else {
            FileKind::of_file(&row.path)
        };
        // On the selection the icons take its text color; ignored files are greyed out.
        let on_selection = selected && focused;
        let muted = if on_selection {
            Some(ui.selection_foreground)
        } else {
            row.ignored.then_some(ui.menu_disabled_foreground)
        };
        let kind_color = muted.map_or_else(|| kind.color(self.theme.dark), color);
        let chevron_color = color(if on_selection {
            ui.selection_foreground
        } else {
            ui.menu_disabled_foreground
        });
        let path = row.path.clone();
        let menu_path = row.path.clone();
        let chevron_path = row.path.clone();
        let mut label = row.name.clone();
        if row.depth == 0
            && !is_virtual(&row.path)
            && self.scratches.as_ref().is_none_or(|s| s.root() != row.path)
        {
            label = format!(
                "{label}   {}",
                root_location(&row.path, home_directory().as_deref())
            );
        }
        let mut element = div()
            .id(SharedString::from(format!("row-{index}")))
            .debug_selector(move || format!("row-{index}"))
            .flex()
            .flex_row()
            .items_center()
            .h(px(metrics::TREE_ROW_HEIGHT))
            .w_full()
            .pl(px(4.0 + row.depth as f32 * INDENT))
            .whitespace_nowrap()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    // A row outside the selection becomes the selection; the menu then acts on
                    // it. A row inside keeps it.
                    if !this.is_selected(&menu_path) {
                        this.select_only(menu_path.clone());
                    } else {
                        this.selected = Some(menu_path.clone());
                    }
                    if !is_virtual(&menu_path) {
                        cx.emit(ProjectViewEvent::ContextMenu(
                            menu_path.clone(),
                            event.position,
                        ));
                    }
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.search = None;
                    this.release_to = None;
                    let m = event.modifiers;
                    let target = path.clone();
                    if m.shift {
                        // A range; with `Ctrl` as well it is added to what is selected.
                        this.extend_to(&target, m.control || m.platform);
                    } else if m.control || m.platform {
                        this.toggle_selected(&target);
                    } else if this.marked.len() > 1 && this.marked.contains(&target) {
                        // Maybe the start of a drag of the whole selection: it is narrowed to
                        // this row when the button comes up.
                        this.selected = Some(target.clone());
                        this.release_to = Some(target.clone());
                    } else {
                        this.select_only(target.clone());
                        this.clicked(&target, event.click_count, cx);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseUpEvent, _window, cx| {
                    if let Some(path) = this.release_to.take() {
                        this.select_only(path);
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .id(SharedString::from(format!("chevron-{index}")))
                    .w(px(INDENT))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus, cx);
                            this.select_only(chevron_path.clone());
                            let target = chevron_path.clone();
                            this.toggle(&target, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .children(chevron.map(|name| icon(name, SMALL_ICON_SIZE, chevron_color))),
            )
            .child(icon(kind.name(), SMALL_ICON_SIZE, kind_color).mr(px(4.0)))
            .child(label)
            .children(
                self.behavior
                    .show_file_details
                    .then(|| details_text(is_dir, row.size, row.modified))
                    .flatten()
                    .map(|text| {
                        let shade = if on_selection {
                            ui.selection_foreground
                        } else {
                            ui.menu_disabled_foreground
                        };
                        div()
                            .ml(px(8.0))
                            .text_color(color(shade))
                            .child(SharedString::from(text))
                    }),
            );
        // Dragging a row onto a folder (or onto a file, which means its folder) moves it there.
        // Dragging a selected row takes the whole selection along.
        let (dragged_paths, dragged_names) =
            if self.marked.len() > 1 && self.marked.contains(&row.path) {
                let paths = self.selected_paths();
                let names = paths
                    .iter()
                    .map(|path| {
                        path.file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                    })
                    .collect();
                (paths, names)
            } else {
                (vec![row.path.clone()], vec![row.name.clone()])
            };
        let dragged = DraggedPaths(dragged_paths);
        let ghost = (
            SharedString::from(ghost_text(&dragged_names)),
            color(ui.selection_background),
            color(ui.selection_foreground),
        );
        let drop_folder = if is_dir {
            Some(row.path.clone())
        } else {
            row.path.parent().map(Path::to_owned)
        };
        let target = drop_folder.clone();
        let hover = color(ui.hover_background);
        element = element
            .on_drag(dragged, move |_, _offset, _window, cx| {
                let (name, background, foreground) = ghost.clone();
                cx.new(|_| DragGhost {
                    name,
                    background,
                    foreground,
                })
            })
            .on_drop(
                cx.listener(move |this, dragged: &DraggedPaths, _window, cx| {
                    this.release_to = None;
                    if let Some(folder) = &target {
                        let paths = dropped_on(&dragged.0, folder);
                        if !paths.is_empty() {
                            cx.emit(ProjectViewEvent::MoveInto {
                                paths,
                                folder: folder.clone(),
                            });
                        }
                    }
                }),
            )
            .drag_over::<DraggedPaths>(move |style, _, _, _| style.bg(hover));
        let status = self.statuses.get(&row.path);
        let foreground = match status {
            Some(&status) if !is_dir => self.theme.file_status_color(status),
            _ if row.ignored => ui.menu_disabled_foreground,
            _ => ui.tree_foreground,
        };
        element = element.text_color(color(foreground));
        if selected {
            let at = self.selected_at.clone();
            // Below the name, where a menu for the row belongs.
            element = element.child(
                canvas(
                    move |bounds, _window, _cx| {
                        at.set(Some(point(bounds.left(), bounds.bottom())));
                    },
                    |_, (), _, _| {},
                )
                .w(px(0.0))
                .h_full(),
            );
            if focused {
                element = element
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            } else {
                element = element.bg(color(ui.hover_background));
            }
        }
        element.into_any_element()
    }
}

impl Render for ProjectView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let root = div()
            .id("project-view")
            .relative()
            .size_full()
            .bg(color(ui.tree_background))
            .text_color(color(ui.tree_foreground))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if this.key_down(event, cx) {
                    cx.stop_propagation();
                }
            }));
        if self.project.is_none() {
            return root
                .flex()
                .items_center()
                .justify_center()
                .text_color(color(ui.menu_disabled_foreground))
                .child("No project open. Use File | Open.")
                .into_any_element();
        }
        let focused = self.focus.contains_focused(window, cx);
        let count = self.rows.len();
        root.py(px(4.0))
            .child(
                uniform_list(
                    "project-rows",
                    count,
                    cx.processor(
                        move |this: &mut ProjectView,
                              range: std::ops::Range<usize>,
                              _window,
                              cx| {
                            range
                                .map(|index| this.render_row(index, focused, cx))
                                .collect::<Vec<_>>()
                        },
                    ),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            )
            .children(self.search.as_ref().map(|text| {
                let shown = if text.is_empty() {
                    "Type to search".to_owned()
                } else {
                    text.clone()
                };
                let matched = matching_rows(&self.rows, text);
                // Red text when nothing matches, as the search of the IDE does.
                let shade = if text.is_empty() || !matched.is_empty() {
                    ui.foreground
                } else {
                    self.theme.editor.error
                };
                div()
                    .id("speed-search")
                    .absolute()
                    .top(px(2.0))
                    .left(px(24.0))
                    .px(px(8.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(color(ui.popup_border))
                    .bg(color(ui.popup_background))
                    .text_color(color(shade))
                    .child(SharedString::from(shown))
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str) -> Row {
        Row {
            path: PathBuf::from(name),
            name: name.to_owned(),
            depth: 1,
            kind: EntryKind::File,
            expanded: false,
            ignored: false,
            error: None,
            size: 0,
            modified: None,
        }
    }

    #[test]
    fn a_size_is_written_in_units_of_1000() {
        assert_eq!(size_text(0), "0 B");
        assert_eq!(size_text(999), "999 B");
        assert_eq!(size_text(1_000), "1.0 kB");
        assert_eq!(size_text(2_345), "2.3 kB");
        assert_eq!(size_text(4_500_000), "4.5 MB");
        assert_eq!(size_text(7_000_000_000), "7.0 GB");
    }

    #[test]
    fn the_details_are_the_size_and_the_date_and_a_folder_has_a_date_only() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let file = details_text(false, 2_345, Some(at)).unwrap();
        assert!(file.starts_with("2.3 kB, 2027-"), "{file}");
        let folder = details_text(true, 0, Some(at)).unwrap();
        assert!(
            folder.starts_with("2027-") && !folder.contains("kB"),
            "{folder}"
        );
        assert_eq!(details_text(false, 12, None).as_deref(), Some("12 B"));
        assert_eq!(details_text(true, 0, None), None);
    }

    #[test]
    fn the_search_finds_names_that_contain_the_text_in_any_case() {
        let rows = [
            row("src"),
            row("Vendor"),
            row("server.php"),
            row("README.md"),
        ];
        assert_eq!(matching_rows(&rows, "ver"), [2]);
        assert_eq!(matching_rows(&rows, "e"), [1, 2, 3]);
        assert_eq!(matching_rows(&rows, "VEN"), [1]);
        assert_eq!(matching_rows(&rows, "READ"), [3]);
        assert_eq!(matching_rows(&rows, "zzz"), Vec::<usize>::new());
        assert_eq!(
            matching_rows(&rows, ""),
            Vec::<usize>::new(),
            "nothing typed, nothing found"
        );
    }

    #[test]
    fn the_root_row_shows_the_whole_path_in_the_form_of_the_platform() {
        let home = Path::new(if cfg!(windows) {
            "C:\\Users\\me"
        } else {
            "/home/me"
        });
        let sep = std::path::MAIN_SEPARATOR;
        let inside = home.join("work").join("app");
        assert_eq!(
            root_location(&inside, Some(home)),
            format!("~{sep}work{sep}app")
        );
        let (outside, expected) = if cfg!(windows) {
            (Path::new("C:/Users/Public/app"), "C:\\Users\\Public\\app")
        } else {
            (Path::new("/srv/app"), "/srv/app")
        };
        assert_eq!(root_location(outside, Some(home)), expected);
        assert_eq!(root_location(outside, None), expected);
    }

    #[test]
    fn the_options_give_the_order_of_the_tree() {
        let mut options = ProjectViewSettings::default();
        assert_eq!(
            sorting_of(&options),
            Sorting {
                by: SortBy::Name,
                folders_first: true
            }
        );
        options.sort_by = ProjectSort::ModifiedOldestFirst;
        options.folders_always_on_top = false;
        assert_eq!(
            sorting_of(&options),
            Sorting {
                by: SortBy::ModifiedOldestFirst,
                folders_first: false
            }
        );
    }
}
