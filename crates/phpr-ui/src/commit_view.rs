//! The Commit tool window: the changed files with checkboxes, the message and `Commit`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    div, px,
};
use phpr_vcs::CommitFile;

use crate::icons::{FileKind, SMALL_ICON_SIZE, icon};
use crate::metrics;
use crate::text_field::TextField;
use crate::theme::{Color, Theme};
use crate::window::{FileStatus, color};

/// One file that differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    /// What is committed.
    pub(crate) file: CommitFile,
    /// The file on disk.
    pub(crate) path: PathBuf,
    pub(crate) status: FileStatus,
}

/// What the view asks the window to do.
pub(crate) enum CommitViewEvent {
    /// Commit these files with this message.
    Commit {
        files: Vec<CommitFile>,
        message: String,
        amend: bool,
        /// `Commit and Push...`: open the push window afterwards.
        push: bool,
    },
    /// `Amend` was checked: the message of the last commit is wanted.
    LastMessage,
    /// The history button was pressed: the recent commit messages are wanted.
    RecentMessages,
    /// Open a file (`F4`).
    Open(PathBuf),
    /// Show the diff of the file with this path in the repository (double click, `Ctrl+D`).
    ShowDiff(String),
    /// A file without included blocks was checked: all its blocks go into the commit.
    IncludeAllBlocks(String),
    /// `Accept Yours` or `Accept Theirs` for a file in conflict.
    AcceptConflict { path: String, side: phpr_vcs::Side },
    /// `Merge...` for a file in conflict.
    Merge(String),
    /// A right click on a file (already selected): its context menu is wanted at `position`.
    ContextMenu {
        /// The path in the repository.
        path: String,
        position: Point<Pixels>,
    },
}

/// What the box of a file or a group shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CheckState {
    Unchecked,
    /// Only a part of it goes into the commit.
    Partial,
    Checked,
}

impl From<bool> for CheckState {
    fn from(checked: bool) -> CheckState {
        if checked {
            CheckState::Checked
        } else {
            CheckState::Unchecked
        }
    }
}

/// The content of the tool window.
pub(crate) struct CommitView {
    theme: Theme,
    focus: FocusHandle,
    changes: Vec<Change>,
    /// The checked files, by their path in the repository.
    checked: HashSet<String>,
    /// The files with blocks left out of the commit, as the window knows them: `Partial`, or
    /// `Unchecked` if no block is left.
    partial: HashMap<String, CheckState>,
    /// The file under the selection.
    selected: Option<String>,
    message: Entity<TextareaState>,
    /// A commit is running.
    busy: bool,
    /// `Amend` is checked.
    amend: bool,
    /// The message before `Amend` replaced it.
    before_amend: Option<String>,
    /// Why the last commit did not happen, or what is missing for one.
    problem: Option<String>,
    /// The open list of recent messages.
    recent: Option<Recent>,
}

/// The popup of the history button.
struct Recent {
    messages: Vec<String>,
    filter: TextField,
    selected: usize,
}

impl Recent {
    /// The messages the typed text leaves.
    fn shown(&self) -> Vec<&String> {
        let typed = self.filter.text().to_lowercase();
        self.messages
            .iter()
            .filter(|message| message.to_lowercase().contains(&typed))
            .collect()
    }
}

impl EventEmitter<CommitViewEvent> for CommitView {}

impl Focusable for CommitView {
    /// The message field: typing goes there.
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.message.read(cx).focus_handle(cx)
    }
}

impl CommitView {
    pub(crate) fn new(theme: Theme, window: &mut Window, cx: &mut Context<Self>) -> CommitView {
        let message = cx.new(|cx| TextareaState::new(window, cx).placeholder("Commit Message"));
        CommitView {
            theme,
            focus: cx.focus_handle(),
            changes: Vec::new(),
            checked: HashSet::new(),
            partial: HashMap::new(),
            selected: None,
            message,
            busy: false,
            amend: false,
            before_amend: None,
            problem: None,
            recent: None,
        }
    }

    /// Takes the current changes; files that are gone from the list lose their check.
    pub(crate) fn set_changes(&mut self, changes: Vec<Change>, cx: &mut Context<Self>) {
        if self.changes == changes {
            return;
        }
        self.checked
            .retain(|path| changes.iter().any(|change| &change.file.path == path));
        self.changes = changes;
        cx.notify();
    }

    /// Takes the files with blocks left out of the commit.
    pub(crate) fn set_partial(
        &mut self,
        partial: HashMap<String, CheckState>,
        cx: &mut Context<Self>,
    ) {
        if self.partial != partial {
            self.partial = partial;
            cx.notify();
        }
    }

    /// The box of a file: an unchecked one is empty, whatever its diff leaves out.
    pub(crate) fn file_state(&self, path: &str) -> CheckState {
        if !self.checked.contains(path) {
            return CheckState::Unchecked;
        }
        self.partial
            .get(path)
            .copied()
            .unwrap_or(CheckState::Checked)
    }

    /// Whether anything of a file goes into the commit.
    fn is_included(&self, path: &str) -> bool {
        self.file_state(path) != CheckState::Unchecked
    }

    /// Checks a file. If its diff leaves out every block, all of them are included again.
    fn check(&mut self, path: String, cx: &mut Context<Self>) {
        if self.partial.get(&path) == Some(&CheckState::Unchecked) {
            self.partial.remove(&path);
            cx.emit(CommitViewEvent::IncludeAllBlocks(path.clone()));
        }
        self.checked.insert(path);
    }

    /// The box of a group: partial unless all its files are alike.
    pub(crate) fn group_state(&self, unversioned: bool) -> CheckState {
        let mut states = self
            .group(unversioned)
            .map(|change| self.file_state(&change.file.path));
        let first = states.next().unwrap_or(CheckState::Unchecked);
        if states.all(|state| state == first) {
            first
        } else {
            CheckState::Partial
        }
    }

    /// The listed files as a diff shows them.
    pub(crate) fn diff_files(&self) -> Vec<crate::diff_view::DiffFile> {
        self.changes
            .iter()
            .map(|change| {
                let committed = match &change.file.original {
                    Some(original) => {
                        let mut path = change.path.clone();
                        // Back to the root, then to the former path.
                        for _ in change.file.path.split('/') {
                            path.pop();
                        }
                        path.extend(original.split('/'));
                        path
                    }
                    None => change.path.clone(),
                };
                crate::diff_view::DiffFile {
                    path: change.path.clone(),
                    committed,
                    name: change.file.path.clone(),
                    new: matches!(change.status, FileStatus::Added | FileStatus::Untracked),
                    revisions: None,
                }
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn is_checked(&self, path: &str) -> bool {
        self.checked.contains(path)
    }

    /// The listed file with this path in the repository.
    pub(crate) fn change(&self, path: &str) -> Option<&Change> {
        self.changes.iter().find(|change| change.file.path == path)
    }

    /// A right click on a row: selects it and asks for its context menu.
    fn row_menu(
        &mut self,
        path: &str,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        self.select(path, cx);
        cx.emit(CommitViewEvent::ContextMenu {
            path: path.to_owned(),
            position: event.position,
        });
    }

    /// Selects a row without checking it.
    pub(crate) fn select(&mut self, path: &str, cx: &mut Context<Self>) {
        self.selected = Some(path.to_owned());
        cx.notify();
    }

    /// `Ctrl+D` and `F4` on the selected file while the list has the focus.
    fn list_key(&mut self, key: &str, control: bool, cx: &mut Context<Self>) -> bool {
        let Some(change) = self
            .changes
            .iter()
            .find(|c| Some(&c.file.path) == self.selected.as_ref())
        else {
            return false;
        };
        match key {
            "d" if control => cx.emit(CommitViewEvent::ShowDiff(change.file.path.clone())),
            "f4" if !control => cx.emit(CommitViewEvent::Open(change.path.clone())),
            _ => return false,
        }
        true
    }

    /// The paths in the repository of the listed files.
    #[cfg(test)]
    pub(crate) fn listed(&self) -> Vec<&str> {
        self.changes
            .iter()
            .map(|change| change.file.path.as_str())
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn message(&self, cx: &App) -> String {
        self.message.read(cx).value().to_string()
    }

    #[cfg(test)]
    pub(crate) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Checks or unchecks one file. Conflicts cannot be committed.
    pub(crate) fn toggle(&mut self, path: &str, cx: &mut Context<Self>) {
        let committable = self
            .changes
            .iter()
            .any(|c| c.file.path == path && c.status != FileStatus::Conflict);
        if self.is_included(path) {
            self.checked.remove(path);
        } else if committable {
            self.check(path.to_owned(), cx);
        }
        self.problem = None;
        cx.notify();
    }

    /// The header box of a group: checks all its files, or none if all are checked.
    /// The files `Rollback` is about: the checked ones, else the selected one. Conflicts are
    /// not among them.
    pub(crate) fn rollback_candidates(&self) -> Vec<Change> {
        let wanted = |change: &&Change| change.status != FileStatus::Conflict;
        let checked: Vec<Change> = self
            .changes
            .iter()
            .filter(wanted)
            .filter(|c| self.is_included(&c.file.path))
            .cloned()
            .collect();
        if !checked.is_empty() {
            return checked;
        }
        self.changes
            .iter()
            .filter(wanted)
            .find(|c| Some(&c.file.path) == self.selected.as_ref())
            .cloned()
            .into_iter()
            .collect()
    }

    /// The number of changed files, for the tests.
    #[cfg(test)]
    pub(crate) fn changes_count(&self) -> usize {
        self.changes.len()
    }

    /// The number of changed files that can be checked (not in conflict), for the tests.
    #[cfg(test)]
    pub(crate) fn committable_count(&self) -> usize {
        self.group(false).chain(self.group(true)).count()
    }

    /// Types a message, for the tests.
    #[cfg(test)]
    pub(crate) fn set_message(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.message
            .update(cx, |field, cx| field.set_value(text.to_owned(), window, cx));
    }

    /// Checks all changed files, for the tests.
    #[cfg(test)]
    pub(crate) fn check_all(&mut self, cx: &mut Context<Self>) {
        self.toggle_group(false, cx);
    }

    fn toggle_group(&mut self, unversioned: bool, cx: &mut Context<Self>) {
        let paths: Vec<String> = self
            .group(unversioned)
            .filter(|c| c.status != FileStatus::Conflict)
            .map(|c| c.file.path.clone())
            .collect();
        if paths.iter().all(|path| self.is_included(path)) {
            for path in paths {
                self.checked.remove(&path);
            }
        } else {
            for path in paths {
                self.check(path, cx);
            }
        }
        self.problem = None;
        cx.notify();
    }

    fn group(&self, unversioned: bool) -> impl Iterator<Item = &Change> {
        self.changes
            .iter()
            .filter(move |c| c.file.untracked == unversioned && c.status != FileStatus::Conflict)
    }

    /// The `Amend` box: the message of the last commit takes the place of the typed one, and
    /// comes back when it is unchecked.
    pub(crate) fn toggle_amend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.amend = !self.amend;
        self.problem = None;
        if self.amend {
            self.before_amend = Some(self.message.read(cx).value().to_string());
            cx.emit(CommitViewEvent::LastMessage);
        } else if let Some(before) = self.before_amend.take() {
            self.message
                .update(cx, |message, cx| message.set_value(before, window, cx));
        }
        cx.notify();
    }

    /// The message of the last commit has arrived.
    pub(crate) fn set_last_message(
        &mut self,
        last: Result<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.amend {
            return;
        }
        match last {
            Ok(last) => self
                .message
                .update(cx, |message, cx| message.set_value(last, window, cx)),
            Err(problem) => {
                self.amend = false;
                self.problem = Some(problem);
            }
        }
        cx.notify();
    }

    /// The history button: asks for the recent messages; pressed again it closes the list.
    pub(crate) fn toggle_recent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recent.is_some() {
            self.close_recent(window, cx);
        } else {
            cx.emit(CommitViewEvent::RecentMessages);
        }
    }

    /// The recent messages have arrived.
    pub(crate) fn set_recent_messages(
        &mut self,
        messages: Result<Vec<String>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match messages {
            Ok(messages) if messages.is_empty() => {
                self.problem = Some("There are no commit messages yet".to_owned());
            }
            Ok(messages) => {
                self.recent = Some(Recent {
                    messages,
                    filter: TextField::new(),
                    selected: 0,
                });
                // The list takes the keys: the message field would insert them.
                self.focus.focus(window, cx);
            }
            Err(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }

    /// The messages the open list shows, for the tests.
    #[cfg(test)]
    pub(crate) fn recent_shown(&self) -> Vec<String> {
        self.recent
            .as_ref()
            .map(|recent| recent.shown().into_iter().cloned().collect())
            .unwrap_or_default()
    }

    /// The popup takes every key while it is open. Returns whether it did.
    fn recent_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(recent) = &mut self.recent else {
            return false;
        };
        let count = recent.shown().len();
        match event.keystroke.key.as_str() {
            "escape" => self.close_recent(window, cx),
            "down" => recent.selected = (recent.selected + 1) % count.max(1),
            "up" => recent.selected = (recent.selected + count.max(1) - 1) % count.max(1),
            "enter" => {
                let chosen = recent.shown().get(recent.selected).map(|m| (*m).clone());
                if let Some(message) = chosen {
                    self.choose_recent(message, window, cx);
                }
            }
            _ => {
                recent.filter.handle_key(event, cx);
                recent.selected = 0;
            }
        }
        cx.notify();
        true
    }

    /// Closes the list and gives the focus back to the message field.
    fn close_recent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recent = None;
        self.message.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Puts a recent message into the field.
    fn choose_recent(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_recent(window, cx);
        self.message
            .update(cx, |field, cx| field.set_value(message, window, cx));
    }

    /// The `Commit` buttons and `Ctrl+Enter`.
    pub(crate) fn commit(&mut self, push: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let files: Vec<CommitFile> = self
            .changes
            .iter()
            .filter(|c| self.is_included(&c.file.path))
            .map(|c| c.file.clone())
            .collect();
        let message = self.message.read(cx).value().trim().to_owned();
        // Amending may change the message only.
        self.problem = if files.is_empty() && !self.amend {
            Some("Select files to commit".to_owned())
        } else if message.is_empty() {
            Some("Specify a commit message".to_owned())
        } else {
            self.busy = true;
            cx.emit(CommitViewEvent::Commit {
                files,
                message,
                amend: self.amend,
                push,
            });
            None
        };
        cx.notify();
    }

    /// The commit has ended; a successful one empties the message.
    pub(crate) fn committed(
        &mut self,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        match result {
            Ok(()) => {
                self.amend = false;
                self.before_amend = None;
                self.checked.clear();
                self.message
                    .update(cx, |message, cx| message.set_value("", window, cx));
            }
            Err(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }

    /// A check box; `fill` is the color of the partial mark.
    fn checkbox(&self, state: CheckState, fill: Color) -> impl IntoElement {
        let mark = match state {
            CheckState::Unchecked => None,
            CheckState::Partial => Some(
                div()
                    .debug_selector(|| "partial-check".to_owned())
                    .w(px(8.0))
                    .h(px(8.0))
                    .rounded(px(1.0))
                    .bg(color(fill))
                    .into_any_element(),
            ),
            CheckState::Checked => Some("\u{2713}".into_any_element()),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(14.0))
            .h(px(14.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(color(self.theme.ui.popup_border))
            .children(mark)
    }

    /// The list of recent messages above the message field.
    fn recent_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let recent = self.recent.as_ref()?;
        let ui = &self.theme.ui;
        let (before, after) = recent.filter.split();
        let shown = recent.shown();
        let mut list = div()
            .id("recent-list")
            .max_h(px(160.0))
            .overflow_y_scroll()
            .flex()
            .flex_col();
        for (index, message) in shown.iter().enumerate() {
            let first = message.lines().next().unwrap_or_default().to_owned();
            let full = (*message).clone();
            let mut row = div()
                .id(SharedString::from(format!("recent-{index}")))
                .px(px(6.0))
                .py(px(2.0))
                .whitespace_nowrap()
                .overflow_hidden()
                .hover(|style| style.bg(color(ui.hover_background)))
                .child(SharedString::from(first))
                .on_click(cx.listener(move |this, _event: &ClickEvent, window, cx| {
                    this.choose_recent(full.clone(), window, cx);
                }));
            if index == recent.selected {
                row = row
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            list = list.child(row);
        }
        if shown.is_empty() {
            list = list.child(
                div()
                    .px(px(6.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("No matching messages"),
            );
        }
        Some(
            div()
                .flex_none()
                .mx(px(8.0))
                .mb(px(4.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .bg(color(ui.popup_background))
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(3.0))
                        .flex()
                        .flex_row()
                        .child(SharedString::from(before))
                        .child(div().w(px(1.0)).h(px(15.0)).bg(color(ui.foreground)))
                        .child(SharedString::from(after))
                        .children(recent.filter.text().is_empty().then(|| {
                            div()
                                .text_color(color(ui.menu_disabled_foreground))
                                .child("Search")
                        })),
                )
                .child(list)
                .into_any_element(),
        )
    }

    fn button(
        &self,
        id: &'static str,
        hover: gpui_kit::gpui::Rgba,
    ) -> gpui_kit::gpui::Stateful<gpui_kit::gpui::Div> {
        div()
            .id(id)
            .px(px(12.0))
            .py(px(4.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(self.theme.ui.popup_border))
            .whitespace_nowrap()
            .hover(move |style| style.bg(hover))
    }

    /// The files in conflict, above the changes; the selected one has the buttons to resolve it.
    fn conflict_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ui = &self.theme.ui;
        let files: Vec<&Change> = self
            .changes
            .iter()
            .filter(|c| c.status == FileStatus::Conflict)
            .collect();
        if files.is_empty() {
            return Vec::new();
        }
        let hover = color(ui.hover_background);
        let count = if files.len() == 1 {
            "1 file".to_owned()
        } else {
            format!("{} files", files.len())
        };
        let mut rows = vec![
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .h(px(metrics::TREE_ROW_HEIGHT))
                .px(px(8.0))
                .child("Merge Conflicts")
                .child(
                    div()
                        .text_color(color(ui.menu_disabled_foreground))
                        .child(count),
                )
                .into_any_element(),
        ];
        for change in files {
            let name = change
                .path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let folder = change
                .file
                .path
                .rsplit_once('/')
                .map_or("", |(folder, _)| folder);
            let is_selected = self.selected.as_ref() == Some(&change.file.path);
            let clicked = change.file.path.clone();
            let menu_for = change.file.path.clone();
            let mut row = div()
                .id(SharedString::from(format!("conflict-{}", change.file.path)))
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(6.0))
                .h(px(metrics::TREE_ROW_HEIGHT))
                .pl(px(24.0))
                .whitespace_nowrap()
                .hover(move |style| style.bg(hover))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.row_menu(&menu_for, event, window, cx);
                    }),
                )
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.select(&clicked, cx);
                    if event.click_count() >= 2 {
                        cx.emit(CommitViewEvent::Merge(clicked.clone()));
                    }
                }))
                .child(icon(
                    FileKind::of_file(&change.path).name(),
                    SMALL_ICON_SIZE,
                    color(ui.tree_foreground),
                ))
                .child(
                    div()
                        .text_color(color(self.theme.file_status_color(change.status)))
                        .child(SharedString::from(name)),
                )
                .child(
                    div()
                        .text_color(color(ui.menu_disabled_foreground))
                        .child(SharedString::from(folder.to_owned())),
                );
            if is_selected {
                row = row.bg(color(ui.selection_background));
            }
            rows.push(row.into_any_element());
            if is_selected {
                let button = |id: &'static str, label: &'static str| {
                    div()
                        .id(id)
                        .px(px(8.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(color(ui.popup_border))
                        .whitespace_nowrap()
                        .hover(move |style| style.bg(hover))
                        .child(label)
                };
                let (yours, theirs, merge) = (
                    change.file.path.clone(),
                    change.file.path.clone(),
                    change.file.path.clone(),
                );
                rows.push(
                    div()
                        .flex()
                        .flex_row()
                        .flex_none()
                        .flex_wrap()
                        .gap(px(6.0))
                        .pl(px(24.0))
                        .py(px(2.0))
                        .child(button("accept-yours", "Accept Yours").on_click(cx.listener(
                            move |_, _: &ClickEvent, _, cx| {
                                cx.emit(CommitViewEvent::AcceptConflict {
                                    path: yours.clone(),
                                    side: phpr_vcs::Side::Yours,
                                });
                            },
                        )))
                        .child(
                            button("accept-theirs", "Accept Theirs").on_click(cx.listener(
                                move |_, _: &ClickEvent, _, cx| {
                                    cx.emit(CommitViewEvent::AcceptConflict {
                                        path: theirs.clone(),
                                        side: phpr_vcs::Side::Theirs,
                                    });
                                },
                            )),
                        )
                        .child(button("merge-conflict", "Merge...").on_click(cx.listener(
                            move |_, _: &ClickEvent, _, cx| {
                                cx.emit(CommitViewEvent::Merge(merge.clone()));
                            },
                        )))
                        .into_any_element(),
                );
            }
        }
        rows
    }

    fn group_rows(&self, unversioned: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ui = &self.theme.ui;
        let files: Vec<&Change> = self.group(unversioned).collect();
        if files.is_empty() {
            return Vec::new();
        }
        let hover = color(ui.hover_background);
        let title = if unversioned {
            "Unversioned Files"
        } else {
            "Changes"
        };
        let count = if files.len() == 1 {
            "1 file".to_owned()
        } else {
            format!("{} files", files.len())
        };
        let mut rows = vec![
            div()
                .id(title)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .h(px(metrics::TREE_ROW_HEIGHT))
                .px(px(8.0))
                .on_click(cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                    this.toggle_group(unversioned, cx);
                }))
                .child(self.checkbox(self.group_state(unversioned), ui.tree_foreground))
                .child(title)
                .child(
                    div()
                        .text_color(color(ui.menu_disabled_foreground))
                        .child(count),
                )
                .into_any_element(),
        ];
        for change in files {
            let name = change
                .path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let folder = change
                .file
                .path
                .rsplit_once('/')
                .map_or("", |(folder, _)| folder);
            let kind = FileKind::of_file(&change.path);
            let is_selected = self.selected.as_ref() == Some(&change.file.path);
            let (toggled, clicked) = (change.file.path.clone(), change.file.path.clone());
            let menu_for = change.file.path.clone();
            let mut row = div()
                .id(SharedString::from(format!("change-{}", change.file.path)))
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(6.0))
                .h(px(metrics::TREE_ROW_HEIGHT))
                .pl(px(24.0))
                .whitespace_nowrap()
                .hover(move |style| style.bg(hover))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.row_menu(&menu_for, event, window, cx);
                    }),
                )
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.select(&clicked, cx);
                    if event.click_count() >= 2 {
                        cx.emit(CommitViewEvent::ShowDiff(clicked.clone()));
                    }
                }))
                .child(
                    div()
                        .id(SharedString::from(format!("check-{}", change.file.path)))
                        .child(self.checkbox(
                            self.file_state(&change.file.path),
                            if is_selected {
                                ui.selection_foreground
                            } else {
                                ui.tree_foreground
                            },
                        ))
                        .on_click(cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                            cx.stop_propagation();
                            this.toggle(&toggled, cx);
                        })),
                )
                .child(icon(
                    kind.name(),
                    SMALL_ICON_SIZE,
                    if is_selected {
                        color(ui.selection_foreground)
                    } else {
                        kind.color(self.theme.dark)
                    },
                ))
                .child(
                    div()
                        .text_color(color(if is_selected {
                            ui.selection_foreground
                        } else {
                            self.theme.file_status_color(change.status)
                        }))
                        .child(SharedString::from(name)),
                )
                .child(
                    div()
                        .text_color(color(if is_selected {
                            ui.selection_foreground
                        } else {
                            ui.menu_disabled_foreground
                        }))
                        .child(SharedString::from(folder.to_owned())),
                );
            if is_selected {
                row = row
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            rows.push(row.into_any_element());
        }
        rows
    }
}

impl Render for CommitView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = self.conflict_rows(cx);
        rows.extend(self.group_rows(false, cx));
        rows.extend(self.group_rows(true, cx));
        let ui = &self.theme.ui;
        let empty = rows.is_empty();
        let hover = color(ui.hover_background);
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(ui.tree_background))
            .text_color(color(ui.tree_foreground))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.recent_key(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                let m = event.keystroke.modifiers;
                if this.focus.is_focused(window)
                    && this.list_key(&event.keystroke.key, m.control, cx)
                {
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "enter" && m.secondary(cx) && !m.alt && !m.shift {
                    this.commit(false, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .id("changed-files")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .py(px(4.0))
                    .children(rows)
                    .children(empty.then(|| {
                        div()
                            .px(px(8.0))
                            .text_color(color(ui.menu_disabled_foreground))
                            .child("No changes")
                    })),
            )
            .children(self.problem.clone().map(|problem| {
                div()
                    .id("commit-problem")
                    .max_h(px(120.0))
                    .overflow_y_scroll()
                    .px(px(8.0))
                    .py(px(4.0))
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem))
            }))
            .child(
                div()
                    .id("amend")
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .on_click(cx.listener(|this, _event: &ClickEvent, window, cx| {
                        this.toggle_amend(window, cx);
                    }))
                    .child(self.checkbox(self.amend.into(), ui.tree_foreground))
                    .child("Amend")
                    .child(
                        div()
                            .id("recent-messages")
                            .ml_auto()
                            .p(px(2.0))
                            .rounded(px(3.0))
                            .hover(move |style| style.bg(hover))
                            .on_click(cx.listener(|this, _event: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.toggle_recent(window, cx);
                            }))
                            .child(icon(
                                IconName::RotateCcwClock,
                                SMALL_ICON_SIZE,
                                color(ui.tree_foreground),
                            )),
                    ),
            )
            .children(self.recent_list(cx))
            .child(
                div()
                    .flex_none()
                    .px(px(8.0))
                    .child(Textarea::new(&self.message).h(px(130.0))),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .gap(px(8.0))
                    .p(px(8.0))
                    .child(
                        self.button("commit-button", hover)
                            .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                                this.commit(false, cx);
                            }))
                            .child(if self.busy {
                                "Committing..."
                            } else if self.amend {
                                "Amend Commit"
                            } else {
                                "Commit"
                            }),
                    )
                    .child(
                        self.button("commit-push-button", hover)
                            .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                                this.commit(true, cx);
                            }))
                            .child("Commit and Push..."),
                    ),
            )
    }
}
