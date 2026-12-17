//! `Rollback...` (`Ctrl+Alt+Z`) for files of the Commit window: a question that lists what is
//! lost, then restoring the files from the last commit off the UI thread.

use std::path::PathBuf;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};

use super::{FileStatus, MainWindow, color};
use crate::commit_view::Change;
use crate::metrics;

/// The open question.
pub(super) struct RollbackDialog {
    files: Vec<Change>,
    /// Also delete the files that are new to git from the disk.
    delete_added: bool,
    /// Open files among them with changes that are not saved.
    unsaved: usize,
    /// `Rollback` has the keyboard focus, else `Cancel`. What cannot be undone starts on
    /// `Cancel`.
    rollback_focused: bool,
    running: bool,
    problem: Option<String>,
}

impl RollbackDialog {
    #[cfg(test)]
    pub(super) fn count(&self) -> usize {
        self.files.len()
    }
}

impl MainWindow {
    /// `Rollback...`: asks about the checked files of the Commit window, else the selected one.
    pub(super) fn open_rollback_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let files = self.commit.read(cx).rollback_candidates();
        self.open_rollback_of(files, window, cx);
    }

    /// Asks about rolling back exactly these files.
    pub(super) fn open_rollback_of(
        &mut self,
        files: Vec<Change>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rollback_dialog.is_some() {
            return;
        }
        if self.repository.is_none() {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        }
        if files.is_empty() {
            self.show_message(
                "Check or select files in the Commit window to roll them back".to_owned(),
                cx,
            );
            return;
        }
        let unsaved = self
            .tabs
            .iter()
            .filter(|editor| {
                let editor = editor.read(cx);
                editor
                    .path()
                    .is_some_and(|p| files.iter().any(|change| change.path == p))
                    && editor.document().is_modified()
            })
            .count();
        self.popup = None;
        self.find_dialog = None;
        self.rollback_dialog = Some(RollbackDialog {
            files,
            delete_added: false,
            unsaved,
            rollback_focused: false,
            running: false,
            problem: None,
        });
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn close_rollback_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rollback_dialog.as_ref().is_some_and(|d| !d.running) {
            self.rollback_dialog = None;
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// `Rollback`: restores the files, deletes the unversioned ones (recycle bin) and reloads the
    /// editors.
    pub(super) fn run_rollback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(repository), Some(root), Some(dialog)) = (
            self.repository.clone(),
            self.project_view.read(cx).project_root(),
            &mut self.rollback_dialog,
        ) else {
            return;
        };
        if dialog.running || dialog.problem.is_some() {
            return;
        }
        dialog.running = true;
        let delete_added = dialog.delete_added;
        let files: Vec<Change> = dialog.files.clone();
        let commit_files: Vec<_> = files.iter().map(|change| change.file.clone()).collect();
        let unversioned: Vec<PathBuf> = files
            .iter()
            .filter(|change| change.status == FileStatus::Untracked)
            .map(|change| change.path.clone())
            .collect();
        let paths: Vec<PathBuf> = files.iter().map(|change| change.path.clone()).collect();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    repository
                        .rollback(&commit_files, delete_added)
                        .map_err(|err| err.to_string())?;
                    for path in &unversioned {
                        phpr_project::delete(&root, path).map_err(|err| err.to_string())?;
                    }
                    Ok::<(), String>(())
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                // Whatever was restored or removed, the editors must show the disk.
                for editor in this.tabs.all().cloned().collect::<Vec<_>>() {
                    let open = editor
                        .read(cx)
                        .path()
                        .is_some_and(|p| paths.iter().any(|path| path == p));
                    if open {
                        editor.update(cx, |editor, cx| editor.reload(cx));
                    }
                }
                for path in &paths {
                    this.close_deleted_tabs(path, window, cx);
                }
                match result {
                    Ok(()) => {
                        let count = paths.len();
                        let noun = if count == 1 { "file" } else { "files" };
                        this.rollback_dialog = None;
                        this.show_message(format!("Rolled back {count} {noun}"), cx);
                        this.sync_focus(window, cx);
                    }
                    Err(problem) => {
                        if let Some(dialog) = &mut this.rollback_dialog {
                            dialog.running = false;
                            dialog.problem = Some(problem);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The dialog is modal. Returns whether it is open.
    pub(super) fn rollback_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.rollback_dialog else {
            return false;
        };
        match event.keystroke.key.as_str() {
            "escape" => self.close_rollback_dialog(window, cx),
            "tab" | "left" | "right" => {
                dialog.rollback_focused = !dialog.rollback_focused;
                cx.notify();
            }
            "d" if event.keystroke.modifiers.alt => {
                dialog.delete_added = !dialog.delete_added;
                cx.notify();
            }
            // A held key must not run on into the answer.
            "enter" | "space" if !event.is_held => {
                if dialog.rollback_focused && dialog.problem.is_none() {
                    self.run_rollback(window, cx);
                } else {
                    self.close_rollback_dialog(window, cx);
                }
            }
            _ => {}
        }
        true
    }

    pub(super) fn rollback_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.rollback_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let muted = color(ui.menu_disabled_foreground);
        let has_added = dialog
            .files
            .iter()
            .any(|c| matches!(c.status, FileStatus::Added | FileStatus::Renamed));
        let has_unversioned = dialog
            .files
            .iter()
            .any(|c| c.status == FileStatus::Untracked);
        let button = |id: &'static str, label: &'static str, focused: bool| {
            let border = if focused {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            };
            div()
                .id(id)
                .px(px(14.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .border_2()
                .border_color(color(border))
                .hover(move |style| style.bg(hover))
                .child(label)
        };
        let mut list = div()
            .id("rollback-files")
            .flex()
            .flex_col()
            .max_h(px(220.0))
            .overflow_y_scroll();
        for change in &dialog.files {
            let name = change
                .path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let folder = change
                .file
                .path
                .rsplit_once('/')
                .map_or("", |(folder, _)| folder);
            list = list.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .px(px(6.0))
                    .child(
                        div()
                            .text_color(color(self.theme.file_status_color(change.status)))
                            .child(SharedString::from(name)),
                    )
                    .child(
                        div()
                            .text_color(muted)
                            .child(SharedString::from(folder.to_owned())),
                    ),
            );
        }
        let count = dialog.files.len();
        let mut panel = div()
            .id("rollback-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(520.0))
            .p(px(16.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .child("Rollback Changes")
            .child(SharedString::from(format!(
                "Discard the changes in {count} {} and restore {} from the last commit?",
                if count == 1 { "file" } else { "files" },
                if count == 1 { "it" } else { "them" },
            )))
            .child(list);
        if has_added {
            let mark = if dialog.delete_added { "\u{2713}" } else { "" };
            panel = panel.child(
                div()
                    .id("rollback-delete-added")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(dialog) = &mut this.rollback_dialog {
                            dialog.delete_added = !dialog.delete_added;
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
                    .child("Delete local copies of added files (Alt+D)"),
            );
        }
        if has_unversioned {
            panel = panel.child(
                div()
                    .text_color(muted)
                    .child("Unversioned files are moved to the recycle bin."),
            );
        }
        if dialog.unsaved > 0 {
            panel = panel.child(div().text_color(color(self.theme.editor.error)).child(
                SharedString::from(format!(
                    "Unsaved changes in {} open file(s) are lost (undo in the editor brings them back).",
                    dialog.unsaved
                )),
            ));
        }
        if let Some(problem) = &dialog.problem {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        let mut buttons = div().flex().flex_row().justify_end().gap(px(8.0)).child(
            button(
                "rollback-cancel",
                if dialog.problem.is_some() {
                    "Close"
                } else {
                    "Cancel"
                },
                !dialog.rollback_focused || dialog.problem.is_some(),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.close_rollback_dialog(window, cx);
            })),
        );
        if dialog.problem.is_none() {
            let label = if dialog.running {
                "Rolling back..."
            } else {
                "Rollback"
            };
            buttons = buttons.child(
                button("rollback-confirm", label, dialog.rollback_focused).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.run_rollback(window, cx)),
                ),
            );
        }
        Some(
            div()
                .id("rollback-backdrop")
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
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(panel.child(buttons))
                .into_any_element(),
        )
    }
}
