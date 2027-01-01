//! The questions of the `Worktrees` tab: `New Worktree`, `Delete Worktree` and `Prune Worktrees`.
//! The git calls run off the UI thread; a refusal is shown in the dialog and nothing is
//! discarded unless the user asks for it again.

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_vcs::{NewWorktree, WORKTREE_INCLUDE, copy_worktree_include};

use super::{MainWindow, color};
use crate::metrics;
use crate::text_field::{FieldKey, TextField, pointer};

/// The key context of the window while the dialog is open.
pub(crate) const KEY_CONTEXT: &str = "WorktreeDialog";

/// The most branches the list below a field offers.
const SUGGESTIONS: usize = 6;

/// The three fields of `New Worktree`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Branch,
    /// Where a new branch starts; only there while `Create new branch` is on.
    Start,
    Path,
}

/// What the dialog asks.
enum Mode {
    New {
        branch: TextField,
        start: TextField,
        path: TextField,
        focused: Field,
        /// The path was typed, so the branch does not name it any more.
        path_edited: bool,
        /// Create the branch; else check out an existing one.
        create: bool,
        /// Copy the files that `.worktreeinclude` lists into the new worktree.
        copy_include: bool,
        /// The entry of the list of branches below the field that `Down` and `Up` chose.
        selected: Option<usize>,
    },
    Delete {
        path: PathBuf,
        /// Git refused because of changes; the next answer deletes them too.
        force: bool,
    },
    Prune {
        paths: Vec<PathBuf>,
    },
}

/// The open dialog.
pub(super) struct WorktreeDialog {
    mode: Mode,
    /// The folder of the repository, whose sibling a new worktree goes to.
    root: PathBuf,
    /// The local branches, then those of remotes: what the fields complete.
    branches: Vec<String>,
    /// How many of `branches` are local ones.
    local: usize,
    /// The repository has a `.worktreeinclude`.
    has_include: bool,
    running: bool,
    problem: Option<String>,
}

/// The folder suggested for a branch: next to the repository, named `<repository>-<branch>`.
fn suggested_path(root: &Path, branch: &str) -> String {
    let branch = branch.trim().replace(['/', '\\', ' ', ':'], "-");
    let name = root
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    match (root.parent(), branch.is_empty()) {
        (Some(parent), false) => parent
            .join(format!("{name}-{branch}"))
            .to_string_lossy()
            .into_owned(),
        (Some(parent), true) => {
            let mut text = parent.to_string_lossy().into_owned();
            if !text.ends_with(std::path::MAIN_SEPARATOR) {
                text.push(std::path::MAIN_SEPARATOR);
            }
            text
        }
        (None, _) => String::new(),
    }
}

/// Copies what `.worktreeinclude` lists and tells what came of it; `None` when there was nothing
/// to say.
fn copy_note(from: &Path, to: &Path) -> Option<String> {
    let files = |n: usize| if n == 1 { "file" } else { "files" };
    match copy_worktree_include(from, to) {
        Ok(report) if report.failed.is_empty() => (report.copied > 0).then(|| {
            format!(
                "Added the worktree and copied {} {}",
                report.copied,
                files(report.copied)
            )
        }),
        Ok(report) => {
            let names: Vec<String> = report
                .failed
                .iter()
                .map(|file| file.to_string_lossy().into_owned())
                .collect();
            Some(format!(
                "Added the worktree; {} {} could not be copied: {}",
                names.len(),
                files(names.len()),
                names.join(", ")
            ))
        }
        Err(err) => Some(format!(
            "Added the worktree; {WORKTREE_INCLUDE} could not be read: {err}"
        )),
    }
}

impl WorktreeDialog {
    /// The branches that match what the focused field holds, at most [`SUGGESTIONS`]. Only the
    /// start point and the name of an existing branch complete; a new name does not.
    fn suggestions(&self) -> Vec<String> {
        let Mode::New {
            branch,
            start,
            focused,
            create,
            ..
        } = &self.mode
        else {
            return Vec::new();
        };
        let (text, pool) = match focused {
            Field::Start if *create => (start.text(), &self.branches[..]),
            Field::Branch if !*create => (branch.text(), &self.branches[..self.local]),
            _ => return Vec::new(),
        };
        let needle = text.trim().to_lowercase();
        pool.iter()
            .filter(|name| name.to_lowercase().contains(&needle) && name.as_str() != text.trim())
            .take(SUGGESTIONS)
            .cloned()
            .collect()
    }

    #[cfg(test)]
    pub(super) fn suggested(&self) -> Vec<String> {
        self.suggestions()
    }

    #[cfg(test)]
    pub(super) fn start_text(&self) -> Option<String> {
        match &self.mode {
            Mode::New { start, .. } => Some(start.text()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn offers_include(&self) -> bool {
        self.has_include && !self.branches.is_empty()
    }

    /// Which field of `New Worktree` has the keyboard, for tests.
    #[cfg(test)]
    pub(super) fn focused_field(&self) -> Option<&'static str> {
        match &self.mode {
            Mode::New { focused, .. } => Some(match focused {
                Field::Branch => "branch",
                Field::Start => "start",
                Field::Path => "path",
            }),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn path_text(&self) -> Option<String> {
        match &self.mode {
            Mode::New { path, .. } => Some(path.text()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    #[cfg(test)]
    pub(super) fn is_force(&self) -> bool {
        matches!(self.mode, Mode::Delete { force: true, .. })
    }

    #[cfg(test)]
    pub(super) fn is_running(&self) -> bool {
        self.running
    }
}

impl MainWindow {
    fn open_worktree_dialog(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.repository.as_ref().map(|r| r.root().to_owned()) else {
            return;
        };
        self.popup = None;
        self.find_dialog = None;
        self.worktree_dialog = Some(WorktreeDialog {
            mode,
            root,
            branches: Vec::new(),
            local: 0,
            has_include: false,
            running: false,
            problem: None,
        });
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// `New Worktree...`
    pub(super) fn open_new_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.worktree_dialog.is_some() {
            return;
        }
        if self.repository.is_none() {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        }
        let root = self
            .repository
            .as_ref()
            .map(|r| r.root().to_owned())
            .unwrap_or_default();
        self.open_worktree_dialog(
            Mode::New {
                branch: TextField::new(),
                start: TextField::new(),
                path: TextField::with_text(&suggested_path(&root, "")),
                focused: Field::Branch,
                path_edited: false,
                create: true,
                copy_include: false,
                selected: None,
            },
            window,
            cx,
        );
        self.load_worktree_sources(root, cx);
    }

    /// Asks git for the branches to complete and the disk for a `.worktreeinclude`, off the UI
    /// thread.
    fn load_worktree_sources(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let Some(repository) = self.repository.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let (branches, has_include) = cx
                .background_spawn(async move {
                    let branches = repository.branches().ok();
                    (branches, root.join(WORKTREE_INCLUDE).is_file())
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(dialog) = &mut this.worktree_dialog else {
                    return;
                };
                if let Some(branches) = branches {
                    dialog.local = branches.local.len();
                    dialog.branches = branches.local.into_iter().map(|b| b.name).collect();
                    dialog.branches.extend(branches.remote);
                }
                dialog.has_include = has_include;
                if let Mode::New { copy_include, .. } = &mut dialog.mode {
                    *copy_include = has_include;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// `Delete...` for a worktree.
    pub(super) fn ask_delete_worktree(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.worktree_dialog.is_none() {
            self.open_worktree_dialog(Mode::Delete { path, force: false }, window, cx);
        }
    }

    /// `Lock` and `Unlock` for a worktree; the list is read again afterwards.
    pub(super) fn set_worktree_locked(
        &mut self,
        path: PathBuf,
        lock: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.repository.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let folder = path.clone();
            let result = cx
                .background_spawn(async move {
                    if lock {
                        repository.lock_worktree(&folder)
                    } else {
                        repository.unlock_worktree(&folder)
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                let path = path.to_string_lossy();
                let message = match (&result, lock) {
                    (Ok(()), true) => format!("Successfully locked worktree `{path}`"),
                    (Ok(()), false) => format!("Successfully unlocked worktree `{path}`"),
                    (Err(err), true) => format!("Failed to lock worktree: {err}"),
                    (Err(err), false) => format!("Failed to unlock worktree: {err}"),
                };
                this.show_message(message, cx);
                if let Some(view) = this.git_tabs.worktrees.clone() {
                    view.update(cx, |view, cx| view.reload(cx));
                }
            })
            .ok();
        })
        .detach();
    }

    /// `Prune`: asks about the folders that are gone, or says there are none.
    pub(super) fn ask_prune_worktrees(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.worktree_dialog.is_some() {
            return;
        }
        if paths.is_empty() {
            self.show_message("No worktrees to prune".to_owned(), cx);
            return;
        }
        self.open_worktree_dialog(Mode::Prune { paths }, window, cx);
    }

    fn close_worktree_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.worktree_dialog.as_ref().is_some_and(|d| !d.running) {
            self.worktree_dialog = None;
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// The answer: runs git and, when it worked, closes the dialog and shows the tab.
    pub(super) fn run_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(repository), Some(dialog)) = (self.repository.clone(), &mut self.worktree_dialog)
        else {
            return;
        };
        if dialog.running {
            return;
        }
        enum Job {
            Add(NewWorktree, Option<PathBuf>),
            Delete(PathBuf, bool),
            Prune,
        }
        let (job, done) = match &dialog.mode {
            Mode::New {
                branch,
                start,
                path,
                create,
                copy_include,
                ..
            } => (
                Job::Add(
                    NewWorktree {
                        path: PathBuf::from(path.text().trim()),
                        branch: branch.text(),
                        create: *create,
                        start: Some(start.text().trim().to_owned())
                            .filter(|start| *create && !start.is_empty()),
                    },
                    (*copy_include && dialog.has_include).then(|| dialog.root.clone()),
                ),
                "Added the worktree".to_owned(),
            ),
            Mode::Delete { path, force } => (
                Job::Delete(path.clone(), *force),
                "Deleted the worktree".to_owned(),
            ),
            Mode::Prune { .. } => (Job::Prune, "Pruned the worktrees".to_owned()),
        };
        dialog.running = true;
        dialog.problem = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result: Result<Option<String>, phpr_vcs::GitError> = cx
                .background_spawn(async move {
                    match job {
                        Job::Add(new, copy_from) => {
                            repository.add_worktree(&new)?;
                            // The worktree exists now; a file that stays behind is only said.
                            Ok(copy_from.and_then(|from| copy_note(&from, &new.path)))
                        }
                        Job::Delete(path, force) => {
                            repository.remove_worktree(&path, force).map(|()| None)
                        }
                        Job::Prune => repository.prune_worktrees().map(|()| None),
                    }
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(note) => {
                        this.worktree_dialog = None;
                        this.show_message(note.unwrap_or(done), cx);
                        this.show_worktrees(window, cx);
                    }
                    Err(err) => {
                        if let Some(dialog) = &mut this.worktree_dialog {
                            dialog.running = false;
                            dialog.problem = Some(err.to_string());
                            // The next answer to a refusal of a delete means it, but a lock stays.
                            if let Mode::Delete { force, .. } = &mut dialog.mode
                                && !matches!(err, phpr_vcs::GitError::WorktreeLocked(_))
                            {
                                *force = true;
                            }
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Puts the suggestion `index`, else the one that `Down` chose, into the focused field.
    /// Returns whether there was one.
    fn take_worktree_suggestion(&mut self, index: Option<usize>) -> bool {
        let Some(dialog) = &mut self.worktree_dialog else {
            return false;
        };
        let list = dialog.suggestions();
        let root = dialog.root.clone();
        let Mode::New {
            branch,
            start,
            path,
            focused,
            path_edited,
            selected,
            ..
        } = &mut dialog.mode
        else {
            return false;
        };
        let Some(name) = index.or(*selected).and_then(|i| list.get(i)) else {
            return false;
        };
        *selected = None;
        match focused {
            Field::Branch => {
                *branch = TextField::with_text(name);
                if !*path_edited {
                    *path = TextField::with_text(&suggested_path(&root, name));
                }
            }
            Field::Start => *start = TextField::with_text(name),
            Field::Path => return false,
        }
        dialog.problem = None;
        true
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn worktree_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.worktree_dialog else {
            return false;
        };
        let modifiers = event.keystroke.modifiers;
        let root = dialog.root.clone();
        let count = dialog.suggestions().len();
        match event.keystroke.key.as_str() {
            "escape" => self.close_worktree_dialog(window, cx),
            "enter" if !event.is_held => {
                if !self.take_worktree_suggestion(None) {
                    self.run_worktree(window, cx);
                }
            }
            _ if dialog.running => {}
            key => {
                if let Mode::New {
                    branch,
                    start,
                    path,
                    focused,
                    path_edited,
                    create,
                    copy_include,
                    selected,
                } = &mut dialog.mode
                {
                    match key {
                        "tab" => {
                            *focused = match focused {
                                Field::Branch if *create => Field::Start,
                                Field::Branch | Field::Start => Field::Path,
                                Field::Path => Field::Branch,
                            };
                            *selected = None;
                        }
                        "n" if modifiers.alt => {
                            *create = !*create;
                            if !*create && *focused == Field::Start {
                                *focused = Field::Branch;
                            }
                            *selected = None;
                        }
                        "c" if modifiers.alt && dialog.has_include => {
                            *copy_include = !*copy_include;
                        }
                        "down" | "up" => {
                            *selected = match (count, *selected, key) {
                                (0, ..) => None,
                                (_, None, "down") => Some(0),
                                (n, None, _) => Some(n - 1),
                                (n, Some(i), "down") => Some((i + 1) % n),
                                (n, Some(i), _) => Some((i + n - 1) % n),
                            };
                        }
                        _ => {
                            *selected = None;
                            let field = match focused {
                                Field::Branch => &mut *branch,
                                Field::Start => &mut *start,
                                Field::Path => &mut *path,
                            };
                            let changed = match event
                                .keystroke
                                .key_char
                                .as_deref()
                                .filter(|_| modifiers.control && modifiers.alt)
                            {
                                Some(text) => field.insert(text),
                                None => field.handle_key(event, cx) == FieldKey::Changed,
                            };
                            if changed {
                                dialog.problem = None;
                                match focused {
                                    Field::Branch if !*path_edited => {
                                        *path = TextField::with_text(&suggested_path(
                                            &root,
                                            &branch.text(),
                                        ));
                                    }
                                    Field::Branch | Field::Start => {}
                                    Field::Path => *path_edited = true,
                                }
                            }
                        }
                    }
                }
            }
        }
        cx.notify();
        true
    }

    /// One field of `New Worktree`: a click gives it the keyboard.
    fn worktree_field(
        &self,
        label: &'static str,
        field: &TextField,
        which: Field,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let (before, selected, after) = field.split3();
        let mut input = div()
            .id(label)
            .debug_selector(move || format!("worktree-field-{label}"))
            .flex()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    if let Some(WorktreeDialog {
                        mode: Mode::New { focused, .. },
                        ..
                    }) = &mut this.worktree_dialog
                    {
                        *focused = which;
                        cx.notify();
                    }
                }),
            )
            .flex_row()
            .items_center()
            .flex_1()
            .min_w(px(0.0))
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(if focused {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            }));
        input = pointer(
            input,
            field,
            field.text(),
            cx,
            move |this| match &mut this.worktree_dialog {
                Some(WorktreeDialog {
                    mode:
                        Mode::New {
                            branch,
                            start,
                            path,
                            ..
                        },
                    ..
                }) => Some(match which {
                    Field::Branch => branch,
                    Field::Start => start,
                    Field::Path => path,
                }),
                _ => None,
            },
        )
        .child(SharedString::from(before));
        if !selected.is_empty() {
            input = input.child(
                div()
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
                    .child(SharedString::from(selected)),
            );
        }
        if focused {
            input = input.child(div().w(px(1.0)).h(px(15.0)).bg(color(ui.foreground)));
        }
        input = input.child(SharedString::from(after));
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .w(px(72.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(label),
            )
            .child(input)
            .into_any_element()
    }

    pub(super) fn worktree_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.worktree_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let muted = color(ui.menu_disabled_foreground);
        let (title, confirm): (&str, String) = match &dialog.mode {
            Mode::New { .. } => ("New Worktree", "Create".to_owned()),
            Mode::Delete { force: false, .. } => ("Delete Worktree", "Delete Worktree".to_owned()),
            Mode::Delete { force: true, .. } => ("Delete Worktree", "Delete Anyway".to_owned()),
            Mode::Prune { .. } => ("Prune Worktrees", "Prune Worktrees".to_owned()),
        };
        let mut panel = div()
            .id("worktree-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(560.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(div().text_size(px(15.0)).child(title));
        match &dialog.mode {
            Mode::New {
                branch,
                start,
                path,
                focused,
                create,
                copy_include,
                selected,
                ..
            } => {
                let checkbox = |id: &'static str, label: &'static str, on: bool| {
                    div()
                        .id(id)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .w(px(14.0))
                                .h(px(14.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(3.0))
                                .border_1()
                                .border_color(color(ui.popup_border))
                                .child(if on { "\u{2713}" } else { "" }),
                        )
                        .child(label)
                };
                panel = panel
                    .child(self.worktree_field(
                        "Branch:",
                        branch,
                        Field::Branch,
                        *focused == Field::Branch,
                        cx,
                    ))
                    .child(
                        checkbox(
                            "worktree-create-branch",
                            "Create new branch (Alt+N)",
                            *create,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                if let Some(WorktreeDialog {
                                    mode: Mode::New { create, .. },
                                    ..
                                }) = &mut this.worktree_dialog
                                {
                                    *create = !*create;
                                    cx.notify();
                                }
                            },
                        )),
                    );
                if *create {
                    panel = panel.child(self.worktree_field(
                        "Start point:",
                        start,
                        Field::Start,
                        *focused == Field::Start,
                        cx,
                    ));
                }
                let suggestions = dialog.suggestions();
                if !suggestions.is_empty() {
                    let mut list = div()
                        .flex()
                        .flex_col()
                        .ml(px(72.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(color(ui.popup_border));
                    for (index, name) in suggestions.into_iter().enumerate() {
                        let mut row = div()
                            .id(("worktree-suggestion", index))
                            .px(px(8.0))
                            .py(px(2.0))
                            .hover(move |style| style.bg(hover))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.take_worktree_suggestion(Some(index));
                                cx.notify();
                            }))
                            .child(SharedString::from(name));
                        if *selected == Some(index) {
                            row = row
                                .bg(color(ui.selection_background))
                                .text_color(color(ui.selection_foreground));
                        }
                        list = list.child(row);
                    }
                    panel = panel.child(list);
                }
                panel = panel.child(self.worktree_field(
                    "Path:",
                    path,
                    Field::Path,
                    *focused == Field::Path,
                    cx,
                ));
                if dialog.has_include {
                    panel = panel.child(
                        checkbox(
                            "worktree-copy-include",
                            "Copy files listed in .worktreeinclude (Alt+C)",
                            *copy_include,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                if let Some(WorktreeDialog {
                                    mode: Mode::New { copy_include, .. },
                                    ..
                                }) = &mut this.worktree_dialog
                                {
                                    *copy_include = !*copy_include;
                                    cx.notify();
                                }
                            },
                        )),
                    );
                }
            }
            Mode::Delete { path, .. } => {
                panel = panel.child(SharedString::from(format!(
                    "Delete worktree at `{}`?",
                    path.to_string_lossy()
                )));
            }
            Mode::Prune { paths } => {
                let names: Vec<String> = paths
                    .iter()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect();
                panel = panel.child(SharedString::from(format!(
                    "Remove Git records for missing worktrees: `{}`?",
                    names.join("`, `")
                )));
            }
        }
        if let Some(problem) = &dialog.problem {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
            if matches!(dialog.mode, Mode::Delete { force: true, .. }) {
                panel = panel.child(
                    div()
                        .text_color(muted)
                        .child("Delete Anyway discards these changes."),
                );
            }
        }
        let button = |id: &'static str, text: SharedString, primary: bool| {
            let mut button = div()
                .id(id)
                .px(px(14.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .hover(move |style| style.bg(hover))
                .child(text);
            if primary {
                button = button
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            button
        };
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(8.0))
                .child(
                    button("worktree-cancel", "Cancel".into(), false).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.close_worktree_dialog(window, cx),
                    )),
                )
                .child(button("worktree-confirm", confirm.into(), true).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.run_worktree(window, cx)),
                )),
        );
        Some(
            div()
                .id("worktree-backdrop")
                .absolute()
                .top(px(metrics::MENU_BAR_HEIGHT))
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(80.0))
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_worktree_goes_next_to_the_repository() {
        let root = std::env::temp_dir().join("app");
        let suggested = suggested_path(&root, " feature/x y ");
        assert_eq!(
            PathBuf::from(&suggested),
            std::env::temp_dir().join("app-feature-x-y")
        );
        assert!(suggested_path(&root, "").ends_with(std::path::MAIN_SEPARATOR));
    }
}
