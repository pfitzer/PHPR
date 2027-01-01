//! `Clone Repository`: a dialog for the URL and the directory, and the clone itself on a
//! background thread with progress and cancel. When it is done the folder is opened as the
//! project (which asks about trusting it first).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use phpr_vcs::{CloneProgress, GitError, clone_repository, repository_name, validate_clone};

use super::{MainWindow, color};
use crate::metrics;
use crate::text_field::{FieldKey, TextField, pointer};

/// The key context of the window while the dialog is open (`Tab` moves between the fields).
pub(crate) const KEY_CONTEXT: &str = "CloneDialog";

/// How often the progress of a running clone is shown.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

/// The folder inside the home folder that new clones go to, as PhpStorm's default.
const DEFAULT_PARENT: &str = "PhpstormProjects";

/// The two fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Url,
    Directory,
}

/// A clone that is running.
struct Running {
    /// Set to end it.
    cancel: Arc<AtomicBool>,
    /// The last progress line git wrote.
    latest: Arc<Mutex<Option<String>>>,
    /// What the dialog shows of it.
    progress: Option<CloneProgress>,
}

/// The open dialog.
pub(super) struct CloneDialog {
    url: TextField,
    directory: TextField,
    focused: Field,
    /// The folder the clone goes into; the directory is this and the name of the repository,
    /// until the user types in the directory field.
    parent: PathBuf,
    directory_edited: bool,
    running: Option<Running>,
    problem: Option<String>,
}

impl CloneDialog {
    fn new(parent: PathBuf) -> CloneDialog {
        CloneDialog {
            url: TextField::new(),
            directory: TextField::with_text(&with_separator(&parent)),
            focused: Field::Url,
            parent,
            directory_edited: false,
            running: None,
            problem: None,
        }
    }

    fn field_mut(&mut self) -> &mut TextField {
        match self.focused {
            Field::Url => &mut self.url,
            Field::Directory => &mut self.directory,
        }
    }

    /// Puts the name of the repository after the parent folder, unless the user chose a
    /// directory themselves.
    fn follow_url(&mut self) {
        if self.directory_edited {
            return;
        }
        let name = repository_name(&self.url.text());
        let directory = if name.is_empty() {
            with_separator(&self.parent)
        } else {
            self.parent.join(name).to_string_lossy().into_owned()
        };
        self.directory = TextField::with_text(&directory);
    }

    #[cfg(test)]
    pub(super) fn directory_text(&self) -> String {
        self.directory.text()
    }

    #[cfg(test)]
    pub(super) fn url_text(&self) -> String {
        self.url.text()
    }

    #[cfg(test)]
    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    #[cfg(test)]
    pub(super) fn is_running(&self) -> bool {
        self.running.is_some()
    }
}

/// `path` with a trailing separator, as shown while no name follows it.
fn with_separator(path: &Path) -> String {
    let mut text = path.to_string_lossy().into_owned();
    if !text.ends_with(std::path::MAIN_SEPARATOR) {
        text.push(std::path::MAIN_SEPARATOR);
    }
    text
}

/// The folder new clones go into when nothing else is known.
fn default_parent() -> PathBuf {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .unwrap_or_else(std::env::temp_dir)
        .join(DEFAULT_PARENT)
}

/// How a running clone is described to the user.
fn progress_text(progress: Option<&CloneProgress>) -> String {
    match progress {
        Some(CloneProgress {
            phase,
            percent: Some(percent),
        }) => format!("{phase}: {percent}%"),
        Some(CloneProgress { phase, .. }) => phase.clone(),
        None => "Cloning\u{2026}".to_owned(),
    }
}

impl MainWindow {
    /// `Clone Repository`: opens the dialog.
    pub(super) fn open_clone_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clone_dialog.is_some() {
            return;
        }
        self.popup = None;
        self.find_dialog = None;
        self.clone_dialog = Some(CloneDialog::new(default_parent()));
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// `Cancel` or `Escape`: closes the dialog; a running clone is ended first.
    fn close_clone_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &self.clone_dialog else {
            return;
        };
        if let Some(running) = &dialog.running {
            // The clone ends the dialog when it has stopped.
            running.cancel.store(true, Ordering::Relaxed);
            cx.notify();
            return;
        }
        self.clone_dialog = None;
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// `Clone`: checks the request and starts the clone.
    pub(super) fn start_clone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.clone_dialog else {
            return;
        };
        if dialog.running.is_some() {
            return;
        }
        let (url, directory) = (dialog.url.text(), dialog.directory.text());
        if let Err(problem) = validate_clone(&url, &directory) {
            dialog.problem = Some(problem.to_string());
            cx.notify();
            return;
        }
        let target = PathBuf::from(directory.trim());
        let cancel = Arc::new(AtomicBool::new(false));
        let latest = Arc::new(Mutex::new(None));
        dialog.problem = None;
        dialog.running = Some(Running {
            cancel: Arc::clone(&cancel),
            latest: Arc::clone(&latest),
            progress: None,
        });
        let paths = self.session.git_paths();
        let console = self.console.clone();
        let done = Arc::new(AtomicBool::new(false));
        let finished = Arc::clone(&done);
        let (clone_url, clone_target) = (url.trim().to_owned(), target.clone());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let work = cx.background_spawn(async move {
                let result = clone_repository(
                    &paths,
                    &clone_url,
                    &clone_target,
                    &console,
                    &cancel,
                    |line| {
                        *latest.lock().unwrap_or_else(PoisonError::into_inner) =
                            Some(line.to_owned());
                    },
                );
                finished.store(true, Ordering::Relaxed);
                result
            });
            // Shows what git writes while it runs.
            while !done.load(Ordering::Relaxed) {
                cx.background_executor().timer(PROGRESS_INTERVAL).await;
                this.update(cx, |this, cx| this.show_clone_progress(cx))
                    .ok();
            }
            let result = work.await;
            this.update_in(cx, |this, window, cx| {
                this.clone_finished(&target, result, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Takes over the latest progress line of the running clone.
    fn show_clone_progress(&mut self, cx: &mut Context<Self>) {
        let Some(running) = self
            .clone_dialog
            .as_mut()
            .and_then(|dialog| dialog.running.as_mut())
        else {
            return;
        };
        let line = running
            .latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(progress) = line.as_deref().and_then(CloneProgress::parse)
            && running.progress.as_ref() != Some(&progress)
        {
            running.progress = Some(progress);
            cx.notify();
        }
    }

    /// The clone has ended: open the project, or say what went wrong.
    fn clone_finished(
        &mut self,
        target: &Path,
        result: Result<(), GitError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                self.clone_dialog = None;
                self.sync_focus(window, cx);
                self.open_project(target, window, cx);
            }
            Err(GitError::Cancelled) => {
                self.clone_dialog = None;
                self.sync_focus(window, cx);
            }
            Err(err) => {
                if let Some(dialog) = &mut self.clone_dialog {
                    dialog.running = None;
                    dialog.problem = Some(match err {
                        GitError::Failed { message, .. } => message,
                        other => other.to_string(),
                    });
                }
            }
        }
        cx.notify();
    }

    /// The folder button: chooses the folder the clone goes into.
    fn choose_clone_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.clone_dialog.as_ref().and_then(|dialog| {
            crate::file_dialog::start_folder(&dialog.parent.to_string_lossy(), None)
        });
        let chosen =
            crate::file_dialog::choose(window, cx, crate::file_dialog::Pick::Folder, start);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update(cx, |this, cx| {
                if let Some(folder) = this.chosen_path(chosen, cx)
                    && let Some(dialog) = &mut this.clone_dialog
                {
                    dialog.parent = folder;
                    dialog.directory_edited = false;
                    dialog.follow_url();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn clone_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.clone_dialog else {
            return false;
        };
        let running = dialog.running.is_some();
        match event.keystroke.key.as_str() {
            "escape" => self.close_clone_dialog(window, cx),
            "enter" => self.start_clone(window, cx),
            "tab" if !running => {
                dialog.focused = match dialog.focused {
                    Field::Url => Field::Directory,
                    Field::Directory => Field::Url,
                };
                cx.notify();
            }
            _ if running => {}
            _ => {
                // AltGr (Control and Alt) types characters such as `\` on many layouts.
                let text = event.keystroke.key_char.as_deref();
                let modifiers = event.keystroke.modifiers;
                let changed = match text.filter(|_| modifiers.control && modifiers.alt) {
                    Some(text) => dialog.field_mut().insert(text),
                    None => dialog.field_mut().handle_key(event, cx) == FieldKey::Changed,
                };
                if changed {
                    dialog.problem = None;
                    match dialog.focused {
                        Field::Url => dialog.follow_url(),
                        Field::Directory => dialog.directory_edited = true,
                    }
                }
                cx.notify();
            }
        }
        true
    }

    /// One field of the dialog: a label and the box with the caret.
    fn clone_field(
        &self,
        label: &'static str,
        field: &TextField,
        focused: bool,
        cx: &mut Context<Self>,
        which: Field,
    ) -> impl IntoElement {
        let ui = &self.theme.ui;
        let (before, selected, after) = field.split3();
        let border = if focused {
            color(ui.tab_selected_underline)
        } else {
            color(ui.popup_border)
        };
        let mut input = div()
            .id(label)
            .debug_selector(move || format!("clone-field-{label}"))
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w(px(0.0))
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(border)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _window, cx| {
                    if let Some(dialog) = &mut this.clone_dialog
                        && dialog.running.is_none()
                    {
                        dialog.focused = which;
                        cx.notify();
                    }
                }),
            );
        input = pointer(input, field, field.text(), cx, move |this| {
            this.clone_dialog
                .as_mut()
                .filter(|dialog| dialog.running.is_none())
                .map(|dialog| match which {
                    Field::Url => &mut dialog.url,
                    Field::Directory => &mut dialog.directory,
                })
        })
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
    }

    pub(super) fn clone_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.clone_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let running = dialog.running.is_some();
        let button = |id: &'static str, text: &'static str, primary: bool, enabled: bool| {
            let hover = color(ui.hover_background);
            let mut button = div()
                .id(id)
                .px(px(14.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .child(text);
            if !enabled {
                return button.text_color(color(ui.menu_disabled_foreground));
            }
            button = button.hover(move |style| style.bg(hover));
            if primary {
                button = button
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            button
        };
        let mut directory_row =
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(div().flex_1().child(self.clone_field(
                    "Directory:",
                    &dialog.directory,
                    dialog.focused == Field::Directory,
                    cx,
                    Field::Directory,
                )));
        directory_row = directory_row.child(
            div()
                .id("clone-browse")
                .px(px(10.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .hover({
                    let hover = color(ui.hover_background);
                    move |style| style.bg(hover)
                })
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    if this
                        .clone_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.running.is_none())
                    {
                        this.choose_clone_parent(window, cx);
                    }
                }))
                .child("\u{2026}"),
        );
        let mut panel = div()
            .id("clone-dialog")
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
            .child(div().text_size(px(15.0)).child("Clone Repository"))
            .child(self.clone_field(
                "URL:",
                &dialog.url,
                dialog.focused == Field::Url,
                cx,
                Field::Url,
            ))
            .child(directory_row);
        if let Some(running) = &dialog.running {
            panel = panel.child(
                div()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(SharedString::from(progress_text(running.progress.as_ref()))),
            );
        }
        if let Some(problem) = &dialog.problem {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(8.0))
                .child(
                    button("clone-cancel", "Cancel", false, true).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.close_clone_dialog(window, cx),
                    )),
                )
                .child(button("clone-run", "Clone", true, !running).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.start_clone(window, cx)),
                )),
        );
        Some(
            div()
                .id("clone-backdrop")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_directory_follows_the_url_until_it_is_edited() {
        let parent = std::env::temp_dir().join("projects");
        let mut dialog = CloneDialog::new(parent.clone());
        assert_eq!(dialog.directory_text(), with_separator(&parent));
        dialog.url = TextField::with_text("https://github.com/team/app.git");
        dialog.follow_url();
        assert_eq!(
            dialog.directory_text(),
            parent.join("app").to_string_lossy()
        );
        // Typed by the user: the URL does not change it any more.
        dialog.directory = TextField::with_text("/somewhere/else");
        dialog.directory_edited = true;
        dialog.url = TextField::with_text("https://github.com/team/other.git");
        dialog.follow_url();
        assert_eq!(dialog.directory_text(), "/somewhere/else");
    }

    #[test]
    fn progress_is_worded_for_the_dialog() {
        assert_eq!(progress_text(None), "Cloning\u{2026}");
        let progress = CloneProgress {
            phase: "Receiving objects".to_owned(),
            percent: Some(45),
        };
        assert_eq!(progress_text(Some(&progress)), "Receiving objects: 45%");
    }
}
