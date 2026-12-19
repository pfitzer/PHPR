//! `Import/Export | Import Data from File...`: a CSV (or TSV) file into a table of the Database tool
//! window. The dialog shows how the columns of the file are matched to the columns of the table
//! and the first rows, and imports in one transaction.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use super::{MainWindow, color};
use crate::grid::grouped;
use crate::metrics;

/// How many rows of the file the dialog shows.
const PREVIEW_ROWS: usize = 5;

/// Which control has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Header,
    Import,
    Cancel,
}

const CONTROLS: [Control; 3] = [Control::Header, Control::Import, Control::Cancel];

/// The open dialog.
pub(super) struct ImportDialog {
    source_id: String,
    source_name: String,
    schema: String,
    table: String,
    file: String,
    rows: Vec<Vec<String>>,
    table_columns: Vec<String>,
    /// The first row names the columns.
    header: bool,
    focus: Control,
    running: bool,
    error: Option<String>,
}

impl ImportDialog {
    /// The columns of the file that go into the table.
    fn mapping(&self) -> Vec<(usize, String)> {
        self.rows.first().map_or_else(Vec::new, |first| {
            phpr_db::map_columns(first, &self.table_columns, self.header)
        })
    }

    /// The rows to import: all but the header.
    fn data_rows(&self) -> &[Vec<String>] {
        if self.header {
            self.rows.get(1..).unwrap_or_default()
        } else {
            &self.rows
        }
    }
}

/// The delimiter of a file: tabs for `.tsv`, else the one of `,` and `;` that the first line has
/// more of.
fn delimiter_of(path: &Path, text: &str) -> char {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    if matches!(extension.as_deref(), Some("tsv" | "tab")) {
        return '\t';
    }
    let first = text.lines().next().unwrap_or_default();
    if first.matches(';').count() > first.matches(',').count() {
        ';'
    } else {
        ','
    }
}

/// Whether the first row looks like a header: some of its cells are names of columns.
fn looks_like_header(first: &[String], columns: &[String]) -> bool {
    !phpr_db::map_columns(first, columns, true).is_empty()
}

impl MainWindow {
    /// `Import Data from File...`: asks for the file, then opens the dialog.
    pub(super) fn import_into_table(
        &mut self,
        source_id: &str,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(gpui_kit::gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let (source_id, schema, table) =
            (source_id.to_owned(), schema.to_owned(), table.to_owned());
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(chosen))) = paths.await else {
                return;
            };
            let Some(path) = chosen.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| {
                this.open_import_dialog(&source_id, &schema, &table, path, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Reads the file and the columns of the table off the UI thread, then opens the dialog.
    pub(super) fn open_import_dialog(
        &mut self,
        source_id: &str,
        schema: &str,
        table: &str,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.data_source_key(cx).and_then(|key| {
            self.session
                .data_sources(&key)
                .into_iter()
                .find(|known| known.id == source_id)
        }) else {
            return;
        };
        let (schema, table) = (schema.to_owned(), table.to_owned());
        let store = Arc::clone(&self.passwords);
        cx.spawn(async move |this, cx| {
            let reading = path.clone();
            let (wanted_schema, wanted_table) = (schema.clone(), table.clone());
            let source_name = source.name.clone();
            let source_id = source.id.clone();
            let outcome = cx
                .background_spawn(async move {
                    let text = std::fs::read(&reading)
                        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                        .map_err(|err| format!("Cannot read {}: {err}", reading.display()))?;
                    let password = if source.kind.is_server() {
                        store.load(&source.id).map_err(|err| err.to_string())?
                    } else {
                        None
                    };
                    let details = phpr_db::table_details(
                        &source,
                        password.as_ref(),
                        &wanted_schema,
                        &wanted_table,
                    )
                    .map_err(|err| err.to_string())?;
                    let rows = phpr_db::parse_csv(&text, delimiter_of(&reading, &text));
                    let columns: Vec<String> = details
                        .columns
                        .into_iter()
                        .map(|column| column.name)
                        .collect();
                    Ok::<_, String>((rows, columns))
                })
                .await;
            this.update(cx, |this, cx| match outcome {
                Ok((rows, table_columns)) => {
                    if rows.is_empty() {
                        this.show_message("The file has no rows".to_owned(), cx);
                        return;
                    }
                    let header = looks_like_header(&rows[0], &table_columns);
                    this.import_dialog = Some(ImportDialog {
                        source_id,
                        source_name,
                        schema,
                        table,
                        file: path
                            .file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                        rows,
                        table_columns,
                        header,
                        focus: Control::Import,
                        running: false,
                        error: None,
                    });
                    cx.notify();
                }
                Err(message) => this.show_message(message, cx),
            })
            .ok();
        })
        .detach();
    }

    fn close_import_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.import_dialog.take().is_some() {
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// `Import`: inserts the rows in one transaction off the UI thread.
    fn run_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.import_dialog else {
            return;
        };
        if dialog.running {
            return;
        }
        let mapping = dialog.mapping();
        if mapping.is_empty() {
            dialog.error = Some("No column of the file matches a column of the table".to_owned());
            cx.notify();
            return;
        }
        dialog.running = true;
        dialog.error = None;
        let rows = dialog.data_rows().to_vec();
        let (source_id, schema, table) = (
            dialog.source_id.clone(),
            dialog.schema.clone(),
            dialog.table.clone(),
        );
        let Some(source) = self.data_source_key(cx).and_then(|key| {
            self.session
                .data_sources(&key)
                .into_iter()
                .find(|known| known.id == source_id)
        }) else {
            return;
        };
        let store = Arc::clone(&self.passwords);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let target = table.clone();
            let outcome = cx
                .background_spawn(async move {
                    let password = if source.kind.is_server() {
                        store.load(&source.id)?
                    } else {
                        None
                    };
                    phpr_db::import_rows(
                        &source,
                        password.as_ref(),
                        &schema,
                        &table,
                        &mapping,
                        &rows,
                    )
                })
                .await;
            this.update_in(cx, |this, window, cx| match outcome {
                Ok(count) => {
                    this.import_dialog = None;
                    this.show_message(
                        format!("{} rows imported into {target}", grouped(count)),
                        cx,
                    );
                    this.sync_focus(window, cx);
                    cx.notify();
                }
                Err(err) => {
                    if let Some(dialog) = &mut this.import_dialog {
                        dialog.running = false;
                        dialog.error = Some(format!("Nothing was imported: {err}"));
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn import_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.import_dialog else {
            return false;
        };
        let at = CONTROLS
            .iter()
            .position(|c| *c == dialog.focus)
            .unwrap_or(0);
        match event.keystroke.key.as_str() {
            "escape" => self.close_import_dialog(window, cx),
            "tab" | "right" | "left" => {
                let backwards = event.keystroke.modifiers.shift || event.keystroke.key == "left";
                let next = if backwards {
                    (at + CONTROLS.len() - 1) % CONTROLS.len()
                } else {
                    (at + 1) % CONTROLS.len()
                };
                dialog.focus = CONTROLS[next];
            }
            "space" if dialog.focus == Control::Header => dialog.header = !dialog.header,
            "enter" | "space" if dialog.focus == Control::Cancel => {
                self.close_import_dialog(window, cx);
            }
            "enter" | "space" => self.run_import(window, cx),
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn import_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.import_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let muted = color(ui.menu_disabled_foreground);
        let mapping = dialog.mapping();
        let data = dialog.data_rows();
        let mut panel = div()
            .id("import-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(640.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(
                div()
                    .text_size(px(15.0))
                    .child(SharedString::from(format!("Import into {}", dialog.table))),
            )
            .child(div().text_color(muted).child(SharedString::from(format!(
                "{} \u{2192} {} ({})",
                dialog.file, dialog.table, dialog.source_name
            ))))
            .child(SharedString::from(format!(
                "{} rows to import, {} of {} columns of the file match",
                grouped(data.len() as u64),
                mapping.len(),
                dialog.rows.first().map_or(0, Vec::len)
            )));
        // The check box for the header.
        panel = panel.child(
            div()
                .id("import-header")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        if let Some(dialog) = &mut this.import_dialog {
                            dialog.focus = Control::Header;
                            dialog.header = !dialog.header;
                            cx.notify();
                        }
                    }),
                )
                .child(
                    div()
                        .w(px(14.0))
                        .h(px(14.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(3.0))
                        .border_1()
                        .border_color(color(if dialog.focus == Control::Header {
                            ui.tab_selected_underline
                        } else {
                            ui.popup_border
                        }))
                        .child(if dialog.header { "\u{2713}" } else { "" }),
                )
                .child("The first row names the columns"),
        );
        // How the columns are matched.
        let mut map = div().flex().flex_col().font_family("JetBrains Mono");
        for column in &dialog.table_columns {
            let from = mapping
                .iter()
                .find(|(_, name)| name == column)
                .map(|(at, _)| {
                    if dialog.header {
                        dialog
                            .rows
                            .first()
                            .and_then(|row| row.get(*at))
                            .cloned()
                            .unwrap_or_default()
                    } else {
                        format!("column {}", at + 1)
                    }
                });
            map = map.child(match from {
                Some(from) => {
                    div().child(SharedString::from(format!("{column}  \u{2190}  {from}")))
                }
                None => div()
                    .text_color(muted)
                    .child(SharedString::from(format!("{column}  (not in the file)"))),
            });
        }
        panel = panel.child(map);
        // The first rows.
        let mut preview = div()
            .flex()
            .flex_col()
            .p(px(8.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.tree_background))
            .font_family("JetBrains Mono");
        for row in data.iter().take(PREVIEW_ROWS) {
            preview = preview.child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(SharedString::from(row.join(" | "))),
            );
        }
        panel = panel.child(preview);
        if dialog.running {
            panel = panel.child(div().text_color(muted).child("Importing\u{2026}"));
        }
        if let Some(error) = &dialog.error {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.console_error))
                    .child(SharedString::from(error.clone())),
            );
        }
        let button = |id: &'static str, label: &'static str, control: Control| {
            div()
                .id(id)
                .px(px(14.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(if dialog.focus == control {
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
                .child(button("import-ok", "Import", Control::Import).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.run_import(window, cx)),
                ))
                .child(
                    button("import-cancel", "Cancel", Control::Cancel).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.close_import_dialog(window, cx),
                    )),
                ),
        );
        Some(
            div()
                .id("import-backdrop")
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

    /// Whether the dialog is open, for the tests.
    #[cfg(test)]
    pub(super) fn import_dialog_open(&self) -> bool {
        self.import_dialog.is_some()
    }

    /// What the dialog says it will do: `(rows, matched columns, header)`, for the tests.
    #[cfg(test)]
    pub(super) fn import_summary(&self) -> Option<(usize, usize, bool)> {
        let dialog = self.import_dialog.as_ref()?;
        Some((
            dialog.data_rows().len(),
            dialog.mapping().len(),
            dialog.header,
        ))
    }

    /// Switches the header check box, for the tests.
    #[cfg(test)]
    pub(super) fn import_toggle_header(&mut self) {
        if let Some(dialog) = &mut self.import_dialog {
            dialog.header = !dialog.header;
        }
    }

    /// Presses `Import`, for the tests.
    #[cfg(test)]
    pub(super) fn import_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_import(window, cx);
    }

    /// Whether the import is running, for the tests.
    #[cfg(test)]
    pub(super) fn import_running(&self) -> bool {
        self.import_dialog.as_ref().is_some_and(|d| d.running)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_delimiter_follows_the_extension_and_the_first_line() {
        assert_eq!(delimiter_of(Path::new("a.tsv"), "a\tb"), '\t');
        assert_eq!(delimiter_of(Path::new("a.csv"), "a;b;c\n1;2;3"), ';');
        assert_eq!(delimiter_of(Path::new("a.csv"), "a,b;c"), ',');
        assert_eq!(delimiter_of(Path::new("a"), ""), ',');
    }

    #[test]
    fn a_header_is_recognized_by_a_column_name() {
        let columns: Vec<String> = ["id", "note"].map(str::to_owned).to_vec();
        assert!(looks_like_header(
            &["ID".to_owned(), "x".to_owned()],
            &columns
        ));
        assert!(!looks_like_header(
            &["1".to_owned(), "x".to_owned()],
            &columns
        ));
    }
}
