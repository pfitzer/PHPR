//! The questions of the `Worktrees` tab: `New Worktree`, `Delete Worktree` and `Prune Worktrees`.
//! The git calls run off the UI thread; a refusal is shown in the dialog and nothing is
//! discarded unless the user asks for it again.

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use phpr_vcs::NewWorktree;

use super::{MainWindow, color};
use crate::metrics;
use crate::text_field::{FieldKey, TextField};

/// The key context of the window while the dialog is open.
pub(crate) const KEY_CONTEXT: &str = "WorktreeDialog";

/// The two fields of `New Worktree`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Branch,
    Path,
}

/// What the dialog asks.
enum Mode {
    New {
        branch: TextField,
        path: TextField,
        focused: Field,
        /// The path was typed, so the branch does not name it any more.
        path_edited: bool,
        /// Create the branch; else check out an existing one.
        create: bool,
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

impl WorktreeDialog {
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
                path: TextField::with_text(&suggested_path(&root, "")),
                focused: Field::Branch,
                path_edited: false,
                create: true,
            },
            window,
            cx,
        );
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
            Add(NewWorktree),
            Delete(PathBuf, bool),
            Prune,
        }
        let (job, done) = match &dialog.mode {
            Mode::New {
                branch,
                path,
                create,
                ..
            } => (
                Job::Add(NewWorktree {
                    path: PathBuf::from(path.text().trim()),
                    branch: branch.text(),
                    create: *create,
                    start: None,
                }),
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
            let result = cx
                .background_spawn(async move {
                    match job {
                        Job::Add(new) => repository.add_worktree(&new),
                        Job::Delete(path, force) => repository.remove_worktree(&path, force),
                        Job::Prune => repository.prune_worktrees(),
                    }
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => {
                        this.worktree_dialog = None;
                        this.show_message(done, cx);
                        this.show_worktrees(window, cx);
                    }
                    Err(err) => {
                        if let Some(dialog) = &mut this.worktree_dialog {
                            dialog.running = false;
                            dialog.problem = Some(err.to_string());
                            // The next answer to a refusal of a delete means it.
                            if let Mode::Delete { force, .. } = &mut dialog.mode {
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
        match event.keystroke.key.as_str() {
            "escape" => self.close_worktree_dialog(window, cx),
            "enter" if !event.is_held => self.run_worktree(window, cx),
            _ if dialog.running => {}
            key => {
                if let Mode::New {
                    branch,
                    path,
                    focused,
                    path_edited,
                    create,
                } = &mut dialog.mode
                {
                    match key {
                        "tab" => {
                            *focused = match focused {
                                Field::Branch => Field::Path,
                                Field::Path => Field::Branch,
                            };
                        }
                        "n" if modifiers.alt => *create = !*create,
                        _ => {
                            let field = match focused {
                                Field::Branch => &mut *branch,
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
                                    Field::Branch => {}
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

    fn worktree_field(&self, label: &'static str, field: &TextField, focused: bool) -> AnyElement {
        let ui = &self.theme.ui;
        let (before, selected, after) = field.split3();
        let mut input = div()
            .flex()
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
            }))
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
                    .w(px(64.0))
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
                path,
                focused,
                create,
                ..
            } => {
                let mark = if *create { "\u{2713}" } else { "" };
                panel = panel
                    .child(self.worktree_field("Branch:", branch, *focused == Field::Branch))
                    .child(self.worktree_field("Path:", path, *focused == Field::Path))
                    .child(
                        div()
                            .id("worktree-create-branch")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                if let Some(WorktreeDialog {
                                    mode: Mode::New { create, .. },
                                    ..
                                }) = &mut this.worktree_dialog
                                {
                                    *create = !*create;
                                    cx.notify();
                                }
                            }))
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
                                    .child(mark),
                            )
                            .child("Create new branch (Alt+N)"),
                    );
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
