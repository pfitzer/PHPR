//! `Tools | Dump...` and `Restore...` of a data source: the dialog for `mysqldump` / `mysql` (or
//! `sqlite3`) with the program, the database, the file and more options, and the command line that
//! will run. The program runs on this system with its output in the Run window; the password is
//! handed over in the environment.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, PathPromptOptions, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_db::{DataSource, ToolMode, ToolOptions};
use phpr_project::PhpInterpreter;

use super::{MainWindow, color};
use crate::metrics;
use crate::text_field::{FieldKey, TextField};

/// Where the keyboard is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Executable,
    Database,
    File,
    Extra,
    Run,
    Cancel,
}

const SPOTS: [Spot; 6] = [
    Spot::Executable,
    Spot::Database,
    Spot::File,
    Spot::Extra,
    Spot::Run,
    Spot::Cancel,
];

/// The open dialog.
pub(super) struct ToolDialog {
    source: DataSource,
    mode: ToolMode,
    executable: TextField,
    database: TextField,
    file: TextField,
    extra: TextField,
    spot: Spot,
    error: Option<String>,
    running: bool,
}

impl ToolDialog {
    fn options(&self) -> ToolOptions {
        ToolOptions {
            executable: self.executable.text(),
            file: self.file.text(),
            database: self.database.text(),
            extra: self.extra.text(),
        }
    }

    /// The command line as shown (without the password), or why there is none yet.
    fn preview(&self) -> Result<String, String> {
        phpr_db::tool_command(&self.source, None, self.mode, &self.options())
            .map(|command| command.display())
            .map_err(|err| err.to_string())
    }

    fn title(&self) -> String {
        let program = phpr_db::default_program(self.source.kind, self.mode);
        match self.mode {
            ToolMode::Dump => format!("Dump {} with '{program}'", self.source.name),
            ToolMode::Restore => format!("Restore {} with '{program}'", self.source.name),
        }
    }

    fn field_mut(&mut self, spot: Spot) -> Option<&mut TextField> {
        match spot {
            Spot::Executable => Some(&mut self.executable),
            Spot::Database => Some(&mut self.database),
            Spot::File => Some(&mut self.file),
            Spot::Extra => Some(&mut self.extra),
            _ => None,
        }
    }
}

impl MainWindow {
    /// Opens the dialog for `mode` on a data source; `database` is the one the row stands for.
    pub(super) fn open_tool_dialog(
        &mut self,
        source_id: &str,
        mode: ToolMode,
        database: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.tool_dialog.is_some() {
            return;
        }
        let Some(source) = self.data_source_key(cx).and_then(|key| {
            self.session
                .data_sources(&key)
                .into_iter()
                .find(|known| known.id == source_id)
        }) else {
            return;
        };
        self.popup = None;
        let database = database.unwrap_or_else(|| {
            if source.kind.is_server() {
                source.database.clone()
            } else {
                String::new()
            }
        });
        self.tool_dialog = Some(ToolDialog {
            source,
            mode,
            executable: TextField::new(),
            database: TextField::with_text(&database),
            file: TextField::new(),
            extra: TextField::new(),
            spot: Spot::File,
            error: None,
            running: false,
        });
        cx.notify();
    }

    fn close_tool_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tool_dialog.take().is_some() {
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// The `...` behind the program or the file: the file chooser of the system.
    fn browse_tool_path(&mut self, spot: Spot, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &self.tool_dialog else {
            return;
        };
        let saving = spot == Spot::File && dialog.mode == ToolMode::Dump;
        let suggested = format!("{}.sql", dialog.source.name.trim_start_matches('@'));
        let directory = self
            .project_view
            .read(cx)
            .project_root()
            .unwrap_or_else(std::env::temp_dir);
        let (chosen_new, chosen_existing) = if saving {
            (
                Some(cx.prompt_for_new_path(&directory, Some(&suggested))),
                None,
            )
        } else {
            (
                None,
                Some(cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: None,
                })),
            )
        };
        cx.spawn_in(window, async move |this, cx| {
            let path: Option<PathBuf> = match (chosen_new, chosen_existing) {
                (Some(receiver), _) => match receiver.await {
                    Ok(Ok(path)) => path,
                    _ => None,
                },
                (_, Some(receiver)) => match receiver.await {
                    Ok(Ok(Some(paths))) => paths.into_iter().next(),
                    _ => None,
                },
                _ => None,
            };
            if let Some(path) = path {
                this.update(cx, |this, cx| {
                    if let Some(dialog) = &mut this.tool_dialog
                        && let Some(field) = dialog.field_mut(spot)
                    {
                        *field = TextField::with_text(&path.to_string_lossy());
                        dialog.error = None;
                        dialog.spot = spot;
                    }
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// `Run`: reads the password off the UI thread, then starts the program in the Run window.
    fn run_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.tool_dialog else {
            return;
        };
        if dialog.running {
            return;
        }
        if let Err(message) = dialog.preview() {
            dialog.error = Some(message);
            cx.notify();
            return;
        }
        dialog.running = true;
        let (source, mode, options) = (dialog.source.clone(), dialog.mode, dialog.options());
        let store = Arc::clone(&self.passwords);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let loading = source.clone();
            let password = cx
                .background_spawn(async move {
                    if loading.kind.is_server() {
                        store.load(&loading.id).map_err(|err| err.to_string())
                    } else {
                        Ok(None)
                    }
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let built = password.and_then(|password| {
                    phpr_db::tool_command(&source, password.as_ref(), mode, &options)
                        .map_err(|err| err.to_string())
                });
                match built {
                    Ok(command) => {
                        this.tool_dialog = None;
                        let title = match mode {
                            ToolMode::Dump => format!("dump {}", source.name),
                            ToolMode::Restore => format!("restore {}", source.name),
                        };
                        let interpreter = PhpInterpreter::for_directory(
                            &std::env::temp_dir(),
                            &this.session.php_paths(),
                        )
                        .with_program(&command.program);
                        let arguments: Vec<OsString> =
                            command.args.iter().map(OsString::from).collect();
                        this.begin_run(
                            title,
                            interpreter,
                            arguments,
                            &command.env,
                            false,
                            window,
                            cx,
                        );
                        this.sync_focus(window, cx);
                    }
                    Err(message) => {
                        if let Some(dialog) = &mut this.tool_dialog {
                            dialog.running = false;
                            dialog.error = Some(message);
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
    pub(super) fn tool_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.tool_dialog else {
            return false;
        };
        let at = SPOTS.iter().position(|s| *s == dialog.spot).unwrap_or(0);
        match event.keystroke.key.as_str() {
            "escape" => self.close_tool_dialog(window, cx),
            "tab" => {
                let next = if event.keystroke.modifiers.shift {
                    (at + SPOTS.len() - 1) % SPOTS.len()
                } else {
                    (at + 1) % SPOTS.len()
                };
                dialog.spot = SPOTS[next];
            }
            "enter" | "space" if dialog.spot == Spot::Cancel => self.close_tool_dialog(window, cx),
            "enter" => self.run_tool(window, cx),
            _ => {
                let spot = dialog.spot;
                if let Some(field) = dialog.field_mut(spot)
                    && field.handle_key(event, cx) == FieldKey::Changed
                {
                    dialog.error = None;
                }
            }
        }
        cx.notify();
        true
    }

    fn tool_field(
        &self,
        dialog: &ToolDialog,
        label: &'static str,
        spot: Spot,
        browse: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let focused = dialog.spot == spot;
        let field = match spot {
            Spot::Executable => &dialog.executable,
            Spot::Database => &dialog.database,
            Spot::File => &dialog.file,
            _ => &dialog.extra,
        };
        let (before, after) = field.split();
        let mut input = div()
            .id(SharedString::from(format!("tool-field-{label}")))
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
            .overflow_hidden()
            .whitespace_nowrap()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    if let Some(dialog) = &mut this.tool_dialog {
                        dialog.spot = spot;
                        cx.notify();
                    }
                }),
            )
            .child(SharedString::from(before));
        if focused {
            input = input.child(div().w(px(1.0)).h(px(14.0)).bg(color(ui.foreground)));
        }
        let mut line = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .w(px(86.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(label),
            )
            .child(input.child(SharedString::from(after)));
        if browse {
            line = line.child(
                div()
                    .id(SharedString::from(format!("tool-browse-{label}")))
                    .px(px(10.0))
                    .py(px(3.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(color(ui.popup_border))
                    .hover(move |style| style.bg(hover))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.browse_tool_path(spot, window, cx);
                    }))
                    .child("..."),
            );
        }
        line.into_any_element()
    }

    pub(super) fn tool_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.tool_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let muted = color(ui.menu_disabled_foreground);
        let mut panel = div()
            .id("tool-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(680.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(
                div()
                    .text_size(px(15.0))
                    .child(SharedString::from(dialog.title())),
            )
            .child(self.tool_field(dialog, "Program:", Spot::Executable, true, cx))
            .child(self.tool_field(dialog, "Database:", Spot::Database, false, cx))
            .child(self.tool_field(dialog, "File:", Spot::File, true, cx))
            .child(self.tool_field(dialog, "Options:", Spot::Extra, false, cx));
        let mut command = div()
            .p(px(8.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.tree_background))
            .font_family("JetBrains Mono")
            .whitespace_normal();
        command = match dialog.preview() {
            Ok(text) => command.child(SharedString::from(text)),
            Err(message) => command.text_color(muted).child(SharedString::from(message)),
        };
        panel = panel.child(command).child(
            div().text_color(muted).child(
                "Runs on this system; the output is in the Run window. The password is not in the command line.",
            ),
        );
        if let Some(error) = &dialog.error {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.console_error))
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
        let run_label = match dialog.mode {
            ToolMode::Dump => "Dump",
            ToolMode::Restore => "Restore",
        };
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(div().flex_1())
                .child(button("tool-run", run_label, Spot::Run).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.run_tool(window, cx)),
                ))
                .child(
                    button("tool-cancel", "Cancel", Spot::Cancel).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.close_tool_dialog(window, cx),
                    )),
                ),
        );
        Some(
            div()
                .id("tool-backdrop")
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

    /// The command line the dialog shows, for the tests.
    #[cfg(test)]
    pub(super) fn tool_preview(&self) -> Option<Result<String, String>> {
        self.tool_dialog.as_ref().map(ToolDialog::preview)
    }

    /// Types into a field of the dialog, for the tests: `program`, `database`, `file`, `options`.
    #[cfg(test)]
    pub(super) fn tool_type(&mut self, field: &str, text: &str) {
        if let Some(dialog) = &mut self.tool_dialog {
            let target = match field {
                "program" => &mut dialog.executable,
                "database" => &mut dialog.database,
                "file" => &mut dialog.file,
                _ => &mut dialog.extra,
            };
            *target = TextField::with_text(text);
        }
    }

    /// Whether the dialog is open, for the tests.
    #[cfg(test)]
    pub(super) fn tool_dialog_open(&self) -> bool {
        self.tool_dialog.is_some()
    }

    /// Presses `Dump` or `Restore`, for the tests.
    #[cfg(test)]
    pub(super) fn tool_run_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_tool(window, cx);
    }
}
