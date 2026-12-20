//! The path chooser for a container: the folders and files inside the Docker (Compose) container
//! of the project, behind the `...` buttons of the settings that take a path in it. The listing
//! runs off the UI thread through `docker exec` (`docker compose run` for a service that does not
//! run); a failure is shown in the dialog (`docs/parity/composer.md`).

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_project::{Docker, DockerTarget, RemoteEntry};

use super::settings_dialog::ComposerControl;
use super::{MainWindow, color};
use crate::metrics;
use crate::text_field::{FieldKey, TextField};

/// Where the keyboard is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Path,
    List,
    Ok,
    Cancel,
}

const SPOTS: [Spot; 4] = [Spot::Path, Spot::List, Spot::Ok, Spot::Cancel];

/// A row of the list: `..` or an entry of the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    name: String,
    directory: bool,
}

/// The open dialog.
pub(super) struct RemoteDialog {
    control: ComposerControl,
    title: String,
    docker: Docker,
    project: std::path::PathBuf,
    target: DockerTarget,
    /// The folder that is listed.
    folder: String,
    entries: Vec<RemoteEntry>,
    selected: usize,
    path: TextField,
    spot: Spot,
    loading: bool,
    error: Option<String>,
    /// Counts the listings, so that the answer to an older one is ignored.
    generation: u64,
}

impl RemoteDialog {
    /// `..` (below the root there is none) and the entries.
    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        if self.folder != "/" {
            rows.push(Row {
                name: "..".to_owned(),
                directory: true,
            });
        }
        rows.extend(self.entries.iter().map(|entry| Row {
            name: entry.name.clone(),
            directory: entry.directory,
        }));
        rows
    }

    /// The path of a name in the listed folder.
    fn join(&self, name: &str) -> String {
        if name == ".." {
            return parent_of(&self.folder);
        }
        if self.folder == "/" {
            format!("/{name}")
        } else {
            format!("{}/{name}", self.folder)
        }
    }
}

/// The folder above one; the root is its own parent.
fn parent_of(folder: &str) -> String {
    match folder.trim_end_matches('/').rsplit_once('/') {
        Some(("", _)) | None => "/".to_owned(),
        Some((parent, _)) => parent.to_owned(),
    }
}

/// The folder to start in: the one of the path in the field, else the project folder in the
/// container, else the root.
fn start_folder(text: &str, workdir: &str) -> String {
    let text = text.trim();
    if text.starts_with('/') {
        return if text.ends_with('/') {
            text.to_owned()
        } else {
            parent_of(text)
        };
    }
    if workdir.starts_with('/') {
        workdir.to_owned()
    } else {
        "/".to_owned()
    }
}

impl MainWindow {
    /// Opens the chooser behind the `...` of a path of the settings that runs in the container.
    /// Returns `false` if the project has no container (the system chooser is the one to use).
    pub(super) fn open_remote_dialog(
        &mut self,
        control: ComposerControl,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.remote_dialog.is_some() {
            return true;
        }
        let Some((project, target, docker, text)) = self
            .settings_dialog
            .as_ref()
            .and_then(|dialog| dialog.container_chooser(control))
        else {
            return false;
        };
        let folder = start_folder(&text, &target.workdir);
        let place = match target.kind {
            phpr_project::DockerKind::Service => "service",
            phpr_project::DockerKind::Container => "container",
            phpr_project::DockerKind::Image => "image",
        };
        self.remote_dialog = Some(RemoteDialog {
            control,
            title: format!("Select Path in {place} {}", target.name),
            docker,
            project,
            target,
            folder: folder.clone(),
            entries: Vec::new(),
            selected: 0,
            path: TextField::with_text(&text),
            spot: Spot::List,
            loading: false,
            error: None,
            generation: 0,
        });
        self.remote_load(&folder, cx);
        true
    }

    fn close_remote_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.remote_dialog.take().is_some() {
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// Lists a folder off the UI thread.
    fn remote_load(&mut self, folder: &str, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.remote_dialog else {
            return;
        };
        dialog.generation += 1;
        dialog.loading = true;
        dialog.error = None;
        let generation = dialog.generation;
        let (docker, project, target) = (
            dialog.docker.clone(),
            dialog.project.clone(),
            dialog.target.clone(),
        );
        let folder = folder.to_owned();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asked = folder.clone();
            let listing = cx
                .background_spawn(async move { docker.list_directory(&project, &target, &asked) })
                .await;
            this.update(cx, |this, cx| {
                if let Some(dialog) = &mut this.remote_dialog
                    && dialog.generation == generation
                {
                    dialog.loading = false;
                    match listing {
                        Ok(entries) => {
                            dialog.folder = folder;
                            dialog.entries = entries;
                            dialog.selected = 0;
                        }
                        Err(err) => dialog.error = Some(err.to_string()),
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Selects a row; a file goes into the path field.
    fn remote_select(&mut self, index: usize) {
        let Some(dialog) = &mut self.remote_dialog else {
            return;
        };
        let rows = dialog.rows();
        let Some(row) = rows.get(index) else {
            return;
        };
        dialog.selected = index;
        dialog.spot = Spot::List;
        if !row.directory {
            dialog.path = TextField::with_text(&dialog.join(&row.name));
        }
    }

    /// `Enter` or a double click on a row: into the folder, or choose the file.
    fn remote_open_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &self.remote_dialog else {
            return;
        };
        let Some(row) = dialog.rows().get(dialog.selected).cloned() else {
            return;
        };
        let path = dialog.join(&row.name);
        if row.directory {
            self.remote_load(&path, cx);
        } else {
            if let Some(dialog) = &mut self.remote_dialog {
                dialog.path = TextField::with_text(&path);
            }
            self.remote_accept(window, cx);
        }
    }

    /// `OK`: the path of the field goes into the setting.
    fn remote_accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.remote_dialog else {
            return;
        };
        let text = dialog.path.text().trim().to_owned();
        if !text.starts_with('/') || text.ends_with('/') {
            dialog.error =
                Some("Choose a file: its path in the container starts with /".to_owned());
            cx.notify();
            return;
        }
        let control = dialog.control;
        if let Some(settings) = &mut self.settings_dialog {
            settings.set_container_path(control, &text);
        }
        self.close_remote_dialog(window, cx);
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn remote_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.remote_dialog else {
            return false;
        };
        let at = SPOTS.iter().position(|s| *s == dialog.spot).unwrap_or(0);
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => self.close_remote_dialog(window, cx),
            "tab" => {
                let next = if event.keystroke.modifiers.shift {
                    (at + SPOTS.len() - 1) % SPOTS.len()
                } else {
                    (at + 1) % SPOTS.len()
                };
                dialog.spot = SPOTS[next];
            }
            "enter" => match dialog.spot {
                Spot::Cancel => self.close_remote_dialog(window, cx),
                Spot::List => self.remote_open_row(window, cx),
                Spot::Path => {
                    let text = dialog.path.text().trim().to_owned();
                    if text.ends_with('/') && text.len() > 1 {
                        self.remote_load(&text, cx);
                    } else {
                        self.remote_accept(window, cx);
                    }
                }
                Spot::Ok => self.remote_accept(window, cx),
            },
            "up" | "down" | "backspace" | "pageup" | "pagedown" | "home" | "end"
                if dialog.spot == Spot::List =>
            {
                let count = dialog.rows().len();
                let last = count.saturating_sub(1);
                let now = dialog.selected;
                let next = match key {
                    "up" => now.saturating_sub(1),
                    "down" => (now + 1).min(last),
                    "pageup" => now.saturating_sub(10),
                    "pagedown" => (now + 10).min(last),
                    "home" => 0,
                    "end" => last,
                    _ => {
                        // Back to the folder above.
                        let parent = parent_of(&dialog.folder);
                        if dialog.folder != "/" {
                            self.remote_load(&parent, cx);
                        }
                        now
                    }
                };
                if key != "backspace" {
                    self.remote_select(next);
                }
            }
            _ => {
                if dialog.spot == Spot::Path
                    && dialog.path.handle_key(event, cx) == FieldKey::Changed
                {
                    dialog.error = None;
                }
            }
        }
        cx.notify();
        true
    }

    pub(super) fn remote_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.remote_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let muted = color(ui.menu_disabled_foreground);
        let (before, after) = dialog.path.split();
        let path_focused = dialog.spot == Spot::Path;
        let mut input = div()
            .id("remote-path")
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w(px(0.0))
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(if path_focused {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            }))
            .overflow_hidden()
            .whitespace_nowrap()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    if let Some(dialog) = &mut this.remote_dialog {
                        dialog.spot = Spot::Path;
                        cx.notify();
                    }
                }),
            )
            .child(SharedString::from(before));
        if path_focused {
            input = input.child(div().w(px(1.0)).h(px(14.0)).bg(color(ui.foreground)));
        }
        let input = input.child(SharedString::from(after));

        let mut list = div()
            .id("remote-list")
            .flex()
            .flex_col()
            .h(px(300.0))
            .overflow_y_scroll()
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.tree_background))
            .font_family("JetBrains Mono");
        for (index, row) in dialog.rows().into_iter().enumerate() {
            let selected = index == dialog.selected;
            let icon = if row.directory {
                "\u{1f4c1}"
            } else {
                "\u{1f4c4}"
            };
            list = list.child(
                div()
                    .id(SharedString::from(format!("remote-row-{index}")))
                    .flex()
                    .flex_row()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(1.0))
                    .when_selected(
                        selected,
                        color(if dialog.spot == Spot::List {
                            ui.selection_background
                        } else {
                            ui.hover_background
                        }),
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        this.remote_select(index);
                        if event.click_count() >= 2 {
                            this.remote_open_row(window, cx);
                        }
                        cx.notify();
                    }))
                    .child(icon)
                    .child(SharedString::from(row.name)),
            );
        }
        if dialog.loading {
            list = list.child(div().px(px(8.0)).text_color(muted).child("Loading..."));
        }
        let mut panel = div()
            .id("remote-dialog")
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
            .child(
                div()
                    .text_size(px(15.0))
                    .child(SharedString::from(dialog.title.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().text_color(muted).child("Path:"))
                    .child(input),
            )
            .child(
                div()
                    .text_color(muted)
                    .child(SharedString::from(format!("In {}", dialog.folder))),
            )
            .child(list);
        if let Some(error) = &dialog.error {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.console_error))
                    .whitespace_normal()
                    .child(SharedString::from(error.clone())),
            );
        }
        let button = |id: &'static str, label: &'static str, spot: Spot| {
            div()
                .id(id)
                .px(px(14.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(if dialog.spot == spot {
                    ui.tab_selected_underline
                } else {
                    ui.popup_border
                }))
                .hover(move |style| style.bg(hover))
                .child(label)
        };
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(div().flex_1())
                .child(button("remote-ok", "OK", Spot::Ok).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.remote_accept(window, cx)),
                ))
                .child(
                    button("remote-cancel", "Cancel", Spot::Cancel).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.close_remote_dialog(window, cx);
                        },
                    )),
                ),
        );
        Some(
            div()
                .id("remote-backdrop")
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

    /// Whether the dialog is open, for the tests.
    #[cfg(test)]
    pub(super) fn remote_dialog_open(&self) -> bool {
        self.remote_dialog.is_some()
    }

    /// The folder, the path field and the names of the rows, for the tests.
    #[cfg(test)]
    pub(super) fn remote_state(&self) -> Option<(String, String, Vec<String>)> {
        self.remote_dialog.as_ref().map(|dialog| {
            (
                dialog.folder.clone(),
                dialog.path.text(),
                dialog.rows().into_iter().map(|row| row.name).collect(),
            )
        })
    }

    /// The message of the dialog, for the tests.
    #[cfg(test)]
    pub(super) fn remote_error(&self) -> Option<String> {
        self.remote_dialog
            .as_ref()
            .and_then(|dialog| dialog.error.clone())
    }

    /// Fills the list as a listing would, for the tests (no Docker there).
    #[cfg(test)]
    pub(super) fn remote_fill_for_test(&mut self, folder: &str, entries: Vec<(&str, bool)>) {
        if let Some(dialog) = &mut self.remote_dialog {
            dialog.generation += 1;
            dialog.loading = false;
            dialog.folder = folder.to_owned();
            dialog.entries = entries
                .into_iter()
                .map(|(name, directory)| RemoteEntry {
                    name: name.to_owned(),
                    directory,
                })
                .collect();
            dialog.selected = 0;
        }
    }

    /// Selects a row and presses `Enter` on it, for the tests; a folder is not listed (no Docker).
    #[cfg(test)]
    pub(super) fn remote_choose_for_test(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remote_select(index);
        let is_file = self
            .remote_dialog
            .as_ref()
            .and_then(|dialog| dialog.rows().get(index).map(|row| !row.directory))
            .unwrap_or(false);
        if is_file {
            self.remote_open_row(window, cx);
        }
    }
}

/// A fill behind the selected row.
trait WhenSelected {
    fn when_selected(self, selected: bool, background: gpui_kit::gpui::Rgba) -> Self;
}

impl<T: Styled> WhenSelected for T {
    fn when_selected(self, selected: bool, background: gpui_kit::gpui::Rgba) -> Self {
        if selected { self.bg(background) } else { self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parent_of_a_folder_stops_at_the_root() {
        assert_eq!(parent_of("/usr/local/bin"), "/usr/local");
        assert_eq!(parent_of("/usr"), "/");
        assert_eq!(parent_of("/"), "/");
    }

    #[test]
    fn the_chooser_starts_where_the_path_is() {
        assert_eq!(
            start_folder("/usr/local/bin/composer", "/app"),
            "/usr/local/bin"
        );
        assert_eq!(start_folder("/usr/local/", "/app"), "/usr/local/");
        assert_eq!(start_folder("", "/app"), "/app");
        assert_eq!(start_folder("composer", ""), "/");
    }
}
