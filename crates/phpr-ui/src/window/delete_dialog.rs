//! `Delete` in the Project view: a question that says what will happen, then deleting off the UI
//! thread. Tabs of deleted files are closed without saving, so that they do not come back.

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use phpr_project::{Disposal, delete};

use super::{MainWindow, color};
use crate::metrics;

/// The open question.
pub(super) struct DeleteDialog {
    /// What is deleted: one or several files and folders, none inside another.
    paths: Vec<PathBuf>,
    /// The single item is a folder.
    directory: bool,
    disposal: Disposal,
    /// Open files below `path` with changes that are not saved.
    unsaved: usize,
    /// `Delete` has the keyboard focus, else `Cancel`. What cannot be undone starts on `Cancel`.
    delete_focused: bool,
    deleting: bool,
    problem: Option<String>,
}

/// The name of the last part of a path.
fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// What the dialog asks: for one item its kind and name, for several how many there are.
fn question(paths: &[PathBuf], directory: bool) -> String {
    match paths {
        [one] if directory => format!(
            "Delete directory '{}' and everything inside it?",
            name_of(one)
        ),
        [one] => format!("Delete file '{}'?", name_of(one)),
        many => format!("Delete {} items and everything inside them?", many.len()),
    }
}

/// The disposal for several items: permanent if one of them cannot go to the recycle bin.
fn disposal_of(paths: &[PathBuf]) -> Disposal {
    if paths
        .iter()
        .any(|path| Disposal::of(path) == Disposal::Permanent)
    {
        Disposal::Permanent
    } else {
        Disposal::RecycleBin
    }
}

impl DeleteDialog {
    #[cfg(test)]
    pub(super) fn question_text(&self) -> String {
        question(&self.paths, self.directory)
    }

    #[cfg(test)]
    pub(super) fn delete_focused(&self) -> bool {
        self.delete_focused
    }
}

impl MainWindow {
    /// Whether `path` is being deleted right now, so nothing may write it.
    pub(super) fn is_being_deleted(&self, path: &Path) -> bool {
        self.delete_dialog.as_ref().is_some_and(|dialog| {
            dialog.deleting && dialog.paths.iter().any(|p| path.starts_with(p))
        })
    }

    /// Asks whether to delete a file or folder of the project.
    pub(super) fn ask_delete(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_delete_many(vec![path], window, cx);
    }

    /// Asks whether to delete the selected files and folders, once for all of them.
    pub(super) fn ask_delete_many(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.delete_dialog.is_some() {
            return;
        }
        let Some(root) = self.project_view.read(cx).project_root() else {
            return;
        };
        let wanted = paths.len();
        let paths: Vec<PathBuf> = paths.into_iter().filter(|path| *path != root).collect();
        if paths.len() != wanted {
            self.show_message("The project folder cannot be deleted here".to_owned(), cx);
        }
        if paths.is_empty() {
            return;
        }
        let unsaved = self
            .tabs
            .iter()
            .filter(|editor| {
                let editor = editor.read(cx);
                editor
                    .path()
                    .is_some_and(|p| paths.iter().any(|path| p.starts_with(path)))
                    && editor.document().is_modified()
            })
            .count();
        let disposal = disposal_of(&paths);
        let directory = paths
            .first()
            .is_some_and(|path| std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()));
        self.popup = None;
        self.find_dialog = None;
        self.delete_dialog = Some(DeleteDialog {
            paths,
            directory,
            disposal,
            unsaved,
            delete_focused: disposal == Disposal::RecycleBin,
            deleting: false,
            problem: None,
        });
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn close_delete_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What is running cannot be called back.
        if self.delete_dialog.as_ref().is_some_and(|d| !d.deleting) {
            self.delete_dialog = None;
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn run_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.project_view.read(cx).project_root();
        let (Some(root), Some(dialog)) = (root, &mut self.delete_dialog) else {
            return;
        };
        if dialog.deleting || dialog.problem.is_some() {
            return;
        }
        dialog.deleting = true;
        let (paths, disposal) = (dialog.paths.clone(), dialog.disposal);
        // What goes to the recycle bin should be what the editors show.
        if disposal == Disposal::RecycleBin {
            for editor in self.tabs.all().cloned().collect::<Vec<_>>() {
                if editor
                    .read(cx)
                    .path()
                    .is_some_and(|p| paths.iter().any(|path| p.starts_with(path)))
                {
                    editor.update(cx, |editor, _cx| editor.save_now());
                }
            }
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let targets = paths.clone();
            // One after the other; a failure does not stop the rest.
            let results = cx
                .background_spawn(async move {
                    targets
                        .into_iter()
                        .map(|target| {
                            let result = delete(&root, &target);
                            (target, result)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let mut failures = Vec::new();
                for (path, result) in results {
                    this.close_deleted_tabs(&path, window, cx);
                    if let Some(folder) = path.parent() {
                        this.project_view
                            .update(cx, |view, cx| view.reload(folder, cx));
                    }
                    if let Err(err) = result {
                        failures.push(err.to_string());
                    }
                }
                if failures.is_empty() {
                    this.delete_dialog = None;
                } else if let Some(dialog) = &mut this.delete_dialog {
                    dialog.deleting = false;
                    dialog.problem = Some(failures.join("\n"));
                }
                this.sync_focus(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Closes the tabs of files that are gone, without writing them.
    pub(super) fn close_deleted_tabs(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let closed = self.tabs.remove_matching(|editor| {
            editor
                .read(cx)
                .path()
                .is_some_and(|p| p.starts_with(path) && !p.exists())
        });
        for editor in closed {
            if let Some(path) = editor.read(cx).path() {
                self.sync_close(path, cx);
            }
        }
        self.scroll_to_active_tab();
        self.update_window_title(window, cx);
    }

    /// The dialog is modal. Returns whether it is open.
    pub(super) fn delete_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.delete_dialog else {
            return false;
        };
        match event.keystroke.key.as_str() {
            "escape" => self.close_delete_dialog(window, cx),
            "tab" | "left" | "right" => {
                dialog.delete_focused = !dialog.delete_focused;
                cx.notify();
            }
            // A held key must not run on into the answer.
            "enter" | "space" if !event.is_held => {
                if dialog.delete_focused && dialog.problem.is_none() {
                    self.run_delete(window, cx);
                } else {
                    self.close_delete_dialog(window, cx);
                }
            }
            _ => {}
        }
        true
    }

    pub(super) fn delete_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.delete_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let question = question(&dialog.paths, dialog.directory);
        let consequence = match dialog.disposal {
            Disposal::RecycleBin if dialog.paths.len() > 1 => "They are moved to the recycle bin.",
            Disposal::RecycleBin => "It is moved to the recycle bin.",
            Disposal::Permanent => {
                "This cannot be undone: there is no recycle bin here, it is deleted permanently."
            }
        };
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
        let mut panel = div()
            .id("delete-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(520.0))
            .p(px(16.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .child("Delete")
            .child(SharedString::from(question))
            .child(
                div()
                    .id("delete-paths")
                    .max_h(px(160.0))
                    .overflow_y_scroll()
                    .text_color(color(ui.menu_disabled_foreground))
                    .children(
                        dialog
                            .paths
                            .iter()
                            .map(|path| SharedString::from(path.display().to_string())),
                    ),
            )
            .child(consequence);
        if dialog.unsaved > 0 && dialog.disposal == Disposal::Permanent {
            panel = panel.child(div().text_color(color(self.theme.editor.error)).child(
                SharedString::from(format!(
                    "Unsaved changes in {} open file(s) are lost.",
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
                "delete-cancel",
                if dialog.problem.is_some() {
                    "Close"
                } else {
                    "Cancel"
                },
                !dialog.delete_focused || dialog.problem.is_some(),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.close_delete_dialog(window, cx);
            })),
        );
        if dialog.problem.is_none() {
            let label = if dialog.deleting {
                "Deleting..."
            } else {
                "Delete"
            };
            buttons = buttons.child(
                button("delete-confirm", label, dialog.delete_focused).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.run_delete(window, cx)),
                ),
            );
        }
        Some(
            div()
                .id("delete-backdrop")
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
