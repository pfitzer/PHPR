//! `New Project`: chooses where the code runs (this system or a running WSL distribution, ADR
//! 0003) and browses the file system of that place for the project folder.
//!
//! Listing a folder and asking `wsl.exe` for the distributions run on background tasks; the
//! results of an older request are dropped.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_project::{
    DirEntry, OsFs, distribution_home, list_folders, parent_folder, running_distributions,
};

use super::{MainWindow, color};
use crate::icons::{SMALL_ICON_SIZE, icon};
use crate::metrics;

/// The key context of the window while the dialog is open.
pub(crate) const KEY_CONTEXT: &str = "NewProjectDialog";

/// Where the code runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    /// On the system PHPR runs on.
    Local,
    /// In a running WSL distribution.
    Wsl,
}

/// The open dialog.
pub(super) struct NewProjectDialog {
    target: Target,
    /// The running distributions; `None` until they are listed.
    distros: Option<Vec<String>>,
    /// The index of the chosen distribution.
    distro: Option<usize>,
    /// The folder whose subfolders are shown.
    folder: Option<PathBuf>,
    entries: Vec<DirEntry>,
    selected: Option<usize>,
    /// Counts the requests, so that a late answer to an older one is ignored.
    request: u64,
    loading: bool,
    problem: Option<String>,
    scroll: ScrollHandle,
}

impl NewProjectDialog {
    fn new() -> NewProjectDialog {
        NewProjectDialog {
            target: Target::Local,
            distros: None,
            distro: None,
            folder: None,
            entries: Vec::new(),
            selected: None,
            request: 0,
            loading: false,
            problem: None,
            scroll: ScrollHandle::new(),
        }
    }

    /// The project the dialog would open: the selected subfolder, else the shown folder.
    fn chosen(&self) -> Option<PathBuf> {
        match self.selected.and_then(|index| self.entries.get(index)) {
            Some(entry) => Some(entry.path.clone()),
            None => self.folder.clone(),
        }
    }

    fn move_selection(&mut self, down: bool) {
        let count = self.entries.len();
        if count == 0 {
            return;
        }
        let next = match (self.selected, down) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(index), true) => (index + 1) % count,
            (Some(index), false) => (index + count - 1) % count,
        };
        self.selected = Some(next);
        self.scroll.scroll_to_item(next);
    }

    #[cfg(test)]
    pub(super) fn target(&self) -> Target {
        self.target
    }

    #[cfg(test)]
    pub(super) fn folder(&self) -> Option<&std::path::Path> {
        self.folder.as_deref()
    }

    #[cfg(test)]
    pub(super) fn names(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|entry| entry.name.clone())
            .collect()
    }

    #[cfg(test)]
    pub(super) fn selected_name(&self) -> Option<&str> {
        let entry = self.entries.get(self.selected?)?;
        Some(&entry.name)
    }

    #[cfg(test)]
    pub(super) fn distributions(&self) -> Option<&[String]> {
        self.distros.as_deref()
    }
}

/// The folder a local project is looked for first.
fn local_start() -> PathBuf {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .unwrap_or_else(std::env::temp_dir)
}

impl MainWindow {
    /// `New Project`: opens the dialog on this system's home folder.
    pub(super) fn open_new_project_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_project_dialog.is_some() {
            return;
        }
        self.popup = None;
        self.find_dialog = None;
        self.new_project_dialog = Some(NewProjectDialog::new());
        self.show_new_project_folder(local_start(), cx);
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn close_new_project_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_project_dialog = None;
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// Lists the subfolders of `folder` in the background and shows them.
    pub(super) fn show_new_project_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.new_project_dialog else {
            return;
        };
        dialog.request += 1;
        dialog.loading = true;
        dialog.problem = None;
        let request = dialog.request;
        let listed = folder.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { list_folders(&OsFs, &listed) })
                .await;
            this.update(cx, |this, cx| {
                let Some(dialog) = &mut this.new_project_dialog else {
                    return;
                };
                if dialog.request != request {
                    return;
                }
                dialog.loading = false;
                match result {
                    Ok(entries) => {
                        dialog.entries = entries;
                        dialog.selected = None;
                        dialog.folder = Some(folder);
                        dialog.scroll.scroll_to_item(0);
                    }
                    Err(err) => dialog.problem = Some(err.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Switches between this system and WSL.
    fn set_new_project_target(&mut self, target: Target, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.new_project_dialog else {
            return;
        };
        if dialog.target == target {
            return;
        }
        dialog.target = target;
        dialog.problem = None;
        let known = dialog.distros.is_some().then(|| dialog_distro(dialog));
        match (target, known) {
            (Target::Local, _) => self.show_new_project_folder(local_start(), cx),
            (Target::Wsl, Some(distro)) => self.choose_new_project_distro(distro, cx),
            (Target::Wsl, None) => self.list_new_project_distributions(cx),
        }
        cx.notify();
    }

    /// Asks `wsl.exe` for the running distributions and picks the first.
    fn list_new_project_distributions(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let distros = cx.background_spawn(async { running_distributions() }).await;
            this.update(cx, |this, cx| {
                this.set_new_project_distributions(distros, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Takes over the running distributions and shows the first one.
    pub(super) fn set_new_project_distributions(
        &mut self,
        distros: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.new_project_dialog else {
            return;
        };
        let first = (!distros.is_empty()).then_some(0);
        dialog.distros = Some(distros);
        dialog.distro = None;
        if dialog.target == Target::Wsl {
            self.choose_new_project_distro(first, cx);
        }
        cx.notify();
    }

    /// Shows the home folder of a distribution (the root if it cannot be found).
    fn choose_new_project_distro(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.new_project_dialog else {
            return;
        };
        let Some(index) = index else {
            dialog.folder = None;
            dialog.entries.clear();
            dialog.selected = None;
            return;
        };
        let Some(name) = dialog.distros.as_ref().and_then(|d| d.get(index)).cloned() else {
            return;
        };
        dialog.distro = Some(index);
        dialog.folder = None;
        dialog.entries.clear();
        dialog.selected = None;
        dialog.loading = true;
        dialog.request += 1;
        let request = dialog.request;
        cx.spawn(async move |this, cx| {
            let home = cx
                .background_spawn(async move { distribution_home(&name) })
                .await;
            this.update(cx, |this, cx| {
                let current = this
                    .new_project_dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.request == request);
                if !current {
                    return;
                }
                match home {
                    Some(home) => this.show_new_project_folder(home, cx),
                    None => {
                        if let Some(dialog) = &mut this.new_project_dialog {
                            dialog.loading = false;
                            dialog.problem = Some("The distribution cannot be reached.".to_owned());
                        }
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Goes into the selected subfolder.
    fn enter_new_project_folder(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &self.new_project_dialog else {
            return;
        };
        if let Some(entry) = dialog.selected.and_then(|index| dialog.entries.get(index)) {
            let path = entry.path.clone();
            self.show_new_project_folder(path, cx);
        }
    }

    /// Goes to the parent folder.
    fn leave_new_project_folder(&mut self, cx: &mut Context<Self>) {
        let parent = self
            .new_project_dialog
            .as_ref()
            .and_then(|dialog| dialog.folder.as_deref())
            .and_then(parent_folder);
        if let Some(parent) = parent {
            self.show_new_project_folder(parent, cx);
        }
    }

    /// `Open`: opens the chosen folder as the project.
    pub(super) fn open_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self
            .new_project_dialog
            .as_ref()
            .and_then(NewProjectDialog::chosen)
        else {
            return;
        };
        self.new_project_dialog = None;
        self.sync_focus(window, cx);
        self.open_project(&path, window, cx);
        cx.notify();
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn new_project_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.new_project_dialog else {
            return false;
        };
        match event.keystroke.key.as_str() {
            "escape" => self.close_new_project_dialog(window, cx),
            "enter" => self.open_new_project(window, cx),
            "down" => dialog.move_selection(true),
            "up" => dialog.move_selection(false),
            "right" => self.enter_new_project_folder(cx),
            "left" | "backspace" => self.leave_new_project_folder(cx),
            "tab" => {
                let next = match dialog.target {
                    Target::Local => Target::Wsl,
                    Target::Wsl => Target::Local,
                };
                self.set_new_project_target(next, cx);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn new_project_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.new_project_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let chip = |id: SharedString, text: SharedString, active: bool| {
            let mut chip = div()
                .id(id)
                .px(px(12.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .child(text);
            chip = if active {
                chip.bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
            } else {
                chip.hover(move |style| style.bg(hover))
            };
            chip
        };
        let mut targets = div().flex().flex_row().items_center().gap(px(8.0)).child(
            div()
                .w(px(72.0))
                .text_color(color(ui.menu_disabled_foreground))
                .child("Runs on:"),
        );
        for (target, label) in [(Target::Local, "Local"), (Target::Wsl, "WSL")] {
            targets = targets.child(
                chip(
                    format!("np-target-{label}").into(),
                    label.into(),
                    dialog.target == target,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.set_new_project_target(target, cx);
                })),
            );
        }
        let mut panel = div()
            .id("new-project-dialog")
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
            .child(div().text_size(px(15.0)).child("New Project"))
            .child(targets);
        if dialog.target == Target::Wsl {
            let mut row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(72.0))
                        .text_color(color(ui.menu_disabled_foreground))
                        .child("Distribution:"),
                );
            match &dialog.distros {
                None => {
                    row = row.child(
                        div()
                            .text_color(color(ui.menu_disabled_foreground))
                            .child("Looking for running distributions\u{2026}"),
                    );
                }
                Some(distros) if distros.is_empty() => {
                    row = row.child(
                        div()
                            .text_color(color(ui.menu_disabled_foreground))
                            .child("No running WSL distribution found."),
                    );
                }
                Some(distros) => {
                    for (index, name) in distros.iter().enumerate() {
                        row = row.child(
                            chip(
                                format!("np-distro-{index}").into(),
                                name.clone().into(),
                                dialog.distro == Some(index),
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _window, cx| {
                                    this.choose_new_project_distro(Some(index), cx);
                                },
                            )),
                        );
                    }
                }
            }
            panel = panel.child(row);
        }
        let folder_text = dialog
            .folder
            .as_ref()
            .map(|folder| folder.to_string_lossy().into_owned())
            .unwrap_or_default();
        let can_go_up = dialog.folder.as_deref().and_then(parent_folder).is_some();
        let mut up = div()
            .id("np-up")
            .px(px(10.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.popup_border));
        up = if can_go_up {
            up.hover(move |style| style.bg(hover))
        } else {
            up.text_color(color(ui.menu_disabled_foreground))
        };
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    up.on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.leave_new_project_folder(cx);
                    }))
                    .child("\u{2191}"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(SharedString::from(folder_text)),
                ),
        );
        let mut list = div()
            .id("np-list")
            .flex()
            .flex_col()
            .h(px(260.0))
            .overflow_y_scroll()
            .track_scroll(&dialog.scroll)
            .border_1()
            .border_color(color(ui.popup_border))
            .rounded(px(4.0));
        for (index, entry) in dialog.entries.iter().enumerate() {
            let selected = dialog.selected == Some(index);
            let mut row = div()
                .id(SharedString::from(format!("np-row-{index}")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .h(px(24.0))
                .px(px(8.0))
                .flex_none();
            row = if selected {
                row.bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
            } else {
                row.hover(move |style| style.bg(hover))
            };
            list = list.child(
                row.on_click(cx.listener(move |this, event: &ClickEvent, _window, cx| {
                    if let Some(dialog) = &mut this.new_project_dialog {
                        dialog.selected = Some(index);
                    }
                    if event.click_count() >= 2 {
                        this.enter_new_project_folder(cx);
                    }
                    cx.notify();
                }))
                .child(icon(
                    IconName::Folder,
                    SMALL_ICON_SIZE,
                    if selected {
                        color(ui.selection_foreground)
                    } else {
                        color(ui.foreground)
                    },
                ))
                .child(SharedString::from(entry.name.clone())),
            );
        }
        if dialog.entries.is_empty() {
            let text = if dialog.loading {
                "Loading\u{2026}"
            } else {
                "No subfolders"
            };
            list = list.child(
                div()
                    .p(px(8.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(text),
            );
        }
        panel = panel.child(list);
        if let Some(problem) = &dialog.problem {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        let button = |id: &'static str, text: &'static str, primary: bool| {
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
                .child(button("np-cancel", "Cancel", false).on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| this.close_new_project_dialog(window, cx),
                )))
                .child(button("np-open", "Open", true).on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| this.open_new_project(window, cx),
                ))),
        );
        Some(
            div()
                .id("new-project-backdrop")
                .absolute()
                .top(px(metrics::MENU_BAR_HEIGHT))
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(60.0))
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }
}

/// The distribution to show when switching back to WSL: the one chosen before, else the first.
fn dialog_distro(dialog: &NewProjectDialog) -> Option<usize> {
    let count = dialog.distros.as_ref().map_or(0, Vec::len);
    dialog
        .distro
        .filter(|index| *index < count)
        .or((count > 0).then_some(0))
}
