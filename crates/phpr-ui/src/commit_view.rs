//! The Commit tool window: the changed files with checkboxes, the message and `Commit`.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_vcs::CommitFile;

use crate::icons::{FileKind, SMALL_ICON_SIZE, icon};
use crate::metrics;
use crate::theme::Theme;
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
    },
    /// Open a file (double click).
    Open(PathBuf),
}

/// The content of the tool window.
pub(crate) struct CommitView {
    theme: Theme,
    focus: FocusHandle,
    changes: Vec<Change>,
    /// The checked files, by their path in the repository.
    checked: HashSet<String>,
    message: Entity<TextareaState>,
    /// A commit is running.
    busy: bool,
    /// Why the last commit did not happen, or what is missing for one.
    problem: Option<String>,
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
            message,
            busy: false,
            problem: None,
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
        if !self.checked.remove(path) && committable {
            self.checked.insert(path.to_owned());
        }
        self.problem = None;
        cx.notify();
    }

    /// The header box of a group: checks all its files, or none if all are checked.
    fn toggle_group(&mut self, unversioned: bool, cx: &mut Context<Self>) {
        let paths: Vec<String> = self
            .group(unversioned)
            .filter(|c| c.status != FileStatus::Conflict)
            .map(|c| c.file.path.clone())
            .collect();
        if paths.iter().all(|path| self.checked.contains(path)) {
            for path in paths {
                self.checked.remove(&path);
            }
        } else {
            self.checked.extend(paths);
        }
        self.problem = None;
        cx.notify();
    }

    fn group(&self, unversioned: bool) -> impl Iterator<Item = &Change> {
        self.changes
            .iter()
            .filter(move |c| c.file.untracked == unversioned)
    }

    /// The `Commit` button and `Ctrl+Enter`.
    pub(crate) fn commit(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let files: Vec<CommitFile> = self
            .changes
            .iter()
            .filter(|c| self.checked.contains(&c.file.path))
            .map(|c| c.file.clone())
            .collect();
        let message = self.message.read(cx).value().trim().to_owned();
        self.problem = if files.is_empty() {
            Some("Select files to commit".to_owned())
        } else if message.is_empty() {
            Some("Specify a commit message".to_owned())
        } else {
            self.busy = true;
            cx.emit(CommitViewEvent::Commit { files, message });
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
                self.checked.clear();
                self.message
                    .update(cx, |message, cx| message.set_value("", window, cx));
            }
            Err(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }

    fn checkbox(&self, checked: bool) -> impl IntoElement {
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
            .child(if checked { "\u{2713}" } else { "" })
    }

    fn group_rows(&self, unversioned: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ui = &self.theme.ui;
        let files: Vec<&Change> = self.group(unversioned).collect();
        if files.is_empty() {
            return Vec::new();
        }
        let hover = color(ui.hover_background);
        let all = files.iter().all(|c| self.checked.contains(&c.file.path));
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
                .child(self.checkbox(all))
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
            let (toggled, opened) = (change.file.path.clone(), change.path.clone());
            rows.push(
                div()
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
                    .on_click(cx.listener(move |this, event: &ClickEvent, _window, cx| {
                        if event.click_count() >= 2 {
                            cx.emit(CommitViewEvent::Open(opened.clone()));
                        } else {
                            this.toggle(&toggled, cx);
                        }
                    }))
                    .child(self.checkbox(self.checked.contains(&change.file.path)))
                    .child(icon(
                        kind.name(),
                        SMALL_ICON_SIZE,
                        kind.color(self.theme.dark),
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
                    )
                    .into_any_element(),
            );
        }
        rows
    }
}

impl Render for CommitView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = self.group_rows(false, cx);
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
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                let m = event.keystroke.modifiers;
                if event.keystroke.key == "enter" && m.secondary(cx) && !m.alt && !m.shift {
                    this.commit(cx);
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
                    .flex_none()
                    .px(px(8.0))
                    .child(Textarea::new(&self.message).h(px(130.0))),
            )
            .child(
                div().flex().flex_none().p(px(8.0)).child(
                    div()
                        .id("commit-button")
                        .px(px(16.0))
                        .py(px(4.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(color(ui.popup_border))
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                            this.commit(cx);
                        }))
                        .child(if self.busy { "Committing..." } else { "Commit" }),
                ),
            )
    }
}
