//! `Import/Export | Export Data to File...` and the `Export...` button of the table editor: the
//! `Export Data` dialog. The format (CSV, TSV, JSON, SQL) and its options are chosen here, the data
//! goes to a file or the clipboard. The last choices are remembered per data source
//! (`docs/parity/database.md`).

use std::io::BufWriter;
use std::sync::Arc;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, ClipboardItem, Context, Entity, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use phpr_db::{ExportOptions, Format, TableQuery};

use super::{MainWindow, color};
use crate::grid::grouped;
use crate::metrics;
use crate::table_view::TableView;

/// An option of the SQL format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SqlOption {
    Inserts,
    CreateTable,
    DropTable,
    ColumnList,
    MultiRow,
    QualifiedName,
}

/// An option of the JSON format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JsonOption {
    RowsAsArrays,
    TypedValues,
    Pretty,
}

/// What can have the keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Format,
    Sql(SqlOption),
    Json(JsonOption),
    Save,
    Clipboard,
    Cancel,
}

const SQL_OPTIONS: [SqlOption; 6] = [
    SqlOption::Inserts,
    SqlOption::CreateTable,
    SqlOption::DropTable,
    SqlOption::ColumnList,
    SqlOption::MultiRow,
    SqlOption::QualifiedName,
];

const JSON_OPTIONS: [JsonOption; 3] = [
    JsonOption::RowsAsArrays,
    JsonOption::TypedValues,
    JsonOption::Pretty,
];

/// The open dialog.
pub(super) struct ExportDialog {
    source_id: String,
    source_name: String,
    query: TableQuery,
    format: Format,
    options: ExportOptions,
    focus: Control,
    running: bool,
    error: Option<String>,
    /// The table editor that asked, which shows the outcome in its status line.
    editor: Option<Entity<TableView>>,
}

/// Where the data goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Output {
    File,
    Clipboard,
}

impl ExportDialog {
    /// The controls in the order of the `Tab` key; the options are those of the chosen format.
    fn controls(&self) -> Vec<Control> {
        let mut controls = vec![Control::Format];
        match self.format {
            Format::Sql => controls.extend(SQL_OPTIONS.map(Control::Sql)),
            Format::Json => controls.extend(JSON_OPTIONS.map(Control::Json)),
            Format::Csv | Format::Tsv => {}
        }
        controls.extend([Control::Save, Control::Clipboard, Control::Cancel]);
        controls
    }

    fn sql_value(&self, option: SqlOption) -> bool {
        let sql = &self.options.sql;
        match option {
            SqlOption::Inserts => sql.inserts,
            SqlOption::CreateTable => sql.create_table,
            SqlOption::DropTable => sql.drop_table,
            SqlOption::ColumnList => sql.column_list,
            SqlOption::MultiRow => sql.multi_row,
            SqlOption::QualifiedName => sql.qualified_name,
        }
    }

    fn toggle_sql(&mut self, option: SqlOption) {
        let sql = &mut self.options.sql;
        let flag = match option {
            SqlOption::Inserts => &mut sql.inserts,
            SqlOption::CreateTable => &mut sql.create_table,
            SqlOption::DropTable => &mut sql.drop_table,
            SqlOption::ColumnList => &mut sql.column_list,
            SqlOption::MultiRow => &mut sql.multi_row,
            SqlOption::QualifiedName => &mut sql.qualified_name,
        };
        *flag = !*flag;
    }

    fn json_value(&self, option: JsonOption) -> bool {
        let json = &self.options.json;
        match option {
            JsonOption::RowsAsArrays => json.rows_as_arrays,
            JsonOption::TypedValues => json.typed_values,
            JsonOption::Pretty => json.pretty,
        }
    }

    fn toggle_json(&mut self, option: JsonOption) {
        let json = &mut self.options.json;
        let flag = match option {
            JsonOption::RowsAsArrays => &mut json.rows_as_arrays,
            JsonOption::TypedValues => &mut json.typed_values,
            JsonOption::Pretty => &mut json.pretty,
        };
        *flag = !*flag;
    }

    /// Chooses the format `step` places on from the current one (wrapping around).
    fn step_format(&mut self, step: isize) {
        let all = Format::ALL;
        let at = all.iter().position(|f| *f == self.format).unwrap_or(0) as isize;
        let next = (at + step).rem_euclid(all.len() as isize) as usize;
        self.set_format(all[next]);
    }

    /// Chooses a format; the focus stays on a control that the format still has.
    fn set_format(&mut self, format: Format) {
        self.format = format;
        self.error = None;
        if !self.controls().contains(&self.focus) {
            self.focus = Control::Format;
        }
    }
}

/// What to tell after an export.
fn export_message(
    count: u64,
    format: Format,
    options: &ExportOptions,
    target: &str,
    to_clipboard: bool,
) -> String {
    let place = if to_clipboard {
        "the clipboard".to_owned()
    } else {
        target.to_owned()
    };
    if format == Format::Sql && !options.sql.inserts {
        format!("Structure exported to {place}")
    } else if to_clipboard {
        format!("{} rows copied to {place}", grouped(count))
    } else {
        format!("{} rows exported to {place}", grouped(count))
    }
}

/// Writes the rows of `query` in `format` into `out`.
fn write_export(
    source: &phpr_db::DataSource,
    store: &Arc<dyn phpr_db::PasswordStore>,
    query: &TableQuery,
    format: Format,
    options: &ExportOptions,
    out: &mut dyn std::io::Write,
) -> Result<u64, String> {
    let password = if source.kind.is_server() {
        store.load(&source.id).map_err(|err| err.to_string())?
    } else {
        None
    };
    phpr_db::export(source, password.as_ref(), query, format, options, out)
        .map_err(|err| err.to_string())
}

impl MainWindow {
    /// `Export Data to File...` of a table or view in the tree.
    pub(super) fn export_object(
        &mut self,
        source_id: &str,
        schema: &str,
        table: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = TableQuery {
            schema: schema.to_owned(),
            table: table.to_owned(),
            ..TableQuery::default()
        };
        self.open_export_dialog(source_id, query, None, cx);
    }

    /// Opens the dialog with the last choices for the data source.
    pub(super) fn open_export_dialog(
        &mut self,
        source_id: &str,
        query: TableQuery,
        editor: Option<Entity<TableView>>,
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
        let (format, options) = self.session.export_options(source_id);
        self.export_dialog = Some(ExportDialog {
            source_id: source.id,
            source_name: source.name,
            query,
            format,
            options,
            focus: Control::Save,
            running: false,
            error: None,
            editor,
        });
        cx.notify();
    }

    fn close_export_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.export_dialog.take().is_some() {
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// Does what a control does: chooses, switches or presses.
    fn export_activate(&mut self, control: Control, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.export_dialog else {
            return;
        };
        if dialog.running {
            return;
        }
        dialog.focus = control;
        match control {
            Control::Format => dialog.step_format(1),
            Control::Sql(option) => dialog.toggle_sql(option),
            Control::Json(option) => dialog.toggle_json(option),
            Control::Save => self.run_export(Output::File, window, cx),
            Control::Clipboard => self.run_export(Output::Clipboard, window, cx),
            Control::Cancel => self.close_export_dialog(window, cx),
        }
        cx.notify();
    }

    /// `Save to File...` / `Copy to Clipboard`: writes off the UI thread.
    fn run_export(&mut self, output: Output, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.export_dialog else {
            return;
        };
        if dialog.running {
            return;
        }
        let (format, options) = (dialog.format, dialog.options);
        if format == Format::Sql && !options.sql.inserts && !options.sql.create_table {
            dialog.error =
                Some("Choose INSERT statements, the CREATE TABLE statement or both".to_owned());
            cx.notify();
            return;
        }
        let source_id = dialog.source_id.clone();
        let query = dialog.query.clone();
        let editor = dialog.editor.clone();
        let Some(source) = self.data_source_key(cx).and_then(|key| {
            self.session
                .data_sources(&key)
                .into_iter()
                .find(|known| known.id == source_id)
        }) else {
            return;
        };
        self.session
            .set_export_options(source_id.clone(), format, &options);
        self.session.save_throttled();
        let directory = self
            .project_view
            .read(cx)
            .project_root()
            .unwrap_or_else(std::env::temp_dir);
        let suggested = format!("{}.{}", query.table, format.extension());
        let chosen =
            (output == Output::File).then(|| cx.prompt_for_new_path(&directory, Some(&suggested)));
        let store = Arc::clone(&self.passwords);
        if let Some(dialog) = &mut self.export_dialog {
            dialog.running = true;
            dialog.error = None;
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let path = match chosen {
                Some(chosen) => match crate::file_dialog::chosen_new(chosen.await) {
                    Ok(Some(path)) => Some(path),
                    other => {
                        // Cancelled or no chooser: the dialog stays for another try.
                        this.update(cx, |this, cx| {
                            this.chosen_path(other, cx);
                            if let Some(dialog) = &mut this.export_dialog {
                                dialog.running = false;
                            }
                            cx.notify();
                        })
                        .ok();
                        return;
                    }
                },
                None => None,
            };
            let name = path.as_ref().map_or_else(String::new, |path| {
                path.file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
            });
            let table = query.table.clone();
            let outcome = cx
                .background_spawn(async move {
                    match path {
                        Some(path) => {
                            let file = std::fs::File::create(&path).map_err(|err| {
                                format!("cannot create {}: {err}", path.display())
                            })?;
                            let mut out = BufWriter::new(file);
                            let count =
                                write_export(&source, &store, &query, format, &options, &mut out)?;
                            std::io::Write::flush(&mut out).map_err(|err| err.to_string())?;
                            Ok::<_, String>((count, None))
                        }
                        None => {
                            let mut out = Vec::new();
                            let count =
                                write_export(&source, &store, &query, format, &options, &mut out)?;
                            Ok((count, Some(String::from_utf8_lossy(&out).into_owned())))
                        }
                    }
                })
                .await;
            this.update_in(cx, |this, window, cx| match outcome {
                Ok((count, text)) => {
                    let to_clipboard = text.is_some();
                    if let Some(text) = text {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    let target = if name.is_empty() { table } else { name };
                    let message = export_message(count, format, &options, &target, to_clipboard);
                    match editor {
                        Some(editor) => {
                            editor.update(cx, |view, cx| view.exported(Ok(message), cx));
                        }
                        None => this.show_message(message, cx),
                    }
                    this.close_export_dialog(window, cx);
                }
                Err(message) => {
                    if let Some(dialog) = &mut this.export_dialog {
                        dialog.running = false;
                        dialog.error = Some(format!("Export failed: {message}"));
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn export_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.export_dialog else {
            return false;
        };
        if dialog.running {
            if event.keystroke.key == "escape" {
                // The write cannot be stopped; the dialog closes when it is done.
            }
            return true;
        }
        let controls = dialog.controls();
        let at = controls
            .iter()
            .position(|c| *c == dialog.focus)
            .unwrap_or(0);
        let focus = dialog.focus;
        match event.keystroke.key.as_str() {
            "escape" => self.close_export_dialog(window, cx),
            "tab" => {
                let backwards = event.keystroke.modifiers.shift;
                let next = if backwards {
                    (at + controls.len() - 1) % controls.len()
                } else {
                    (at + 1) % controls.len()
                };
                dialog.focus = controls[next];
            }
            "left" | "up" if focus == Control::Format => dialog.step_format(-1),
            "right" | "down" if focus == Control::Format => dialog.step_format(1),
            "left" | "up" => dialog.focus = controls[(at + controls.len() - 1) % controls.len()],
            "right" | "down" => dialog.focus = controls[(at + 1) % controls.len()],
            "space" => self.export_activate(focus, window, cx),
            "enter" => {
                let control = match focus {
                    Control::Clipboard | Control::Cancel => focus,
                    _ => Control::Save,
                };
                self.export_activate(control, window, cx);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn export_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.export_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let muted = color(ui.menu_disabled_foreground);
        let border_of = |control: Control| {
            color(if dialog.focus == control {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            })
        };
        let table = if dialog.query.schema.is_empty() {
            dialog.query.table.clone()
        } else {
            format!("{}.{}", dialog.query.schema, dialog.query.table)
        };
        let mut panel = div()
            .id("export-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(520.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(div().text_size(px(15.0)).child("Export Data"))
            .child(div().text_color(muted).child(SharedString::from(format!(
                "{table} ({})",
                dialog.source_name
            ))));
        // The format.
        let mut formats = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(div().w(px(70.0)).child("Extractor:"));
        for format in Format::ALL {
            let selected = dialog.format == format;
            formats = formats.child(
                div()
                    .id(SharedString::from(format!(
                        "export-format-{}",
                        format.extension()
                    )))
                    .px(px(12.0))
                    .py(px(3.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(if selected {
                        border_of(Control::Format)
                    } else {
                        color(ui.popup_border)
                    })
                    .when(selected, |tab| {
                        tab.bg(color(ui.selection_background))
                            .text_color(color(ui.selection_foreground))
                    })
                    .hover(move |style| style.bg(hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            if let Some(dialog) = &mut this.export_dialog
                                && !dialog.running
                            {
                                dialog.focus = Control::Format;
                                dialog.set_format(format);
                                cx.notify();
                            }
                        }),
                    )
                    .child(format.label()),
            );
        }
        panel = panel.child(formats);
        // The options of the format.
        let checkbox = |id: String, label: &'static str, checked: bool, control: Control| {
            div()
                .id(SharedString::from(id))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        this.export_activate(control, window, cx);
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
                        .border_color(border_of(control))
                        .child(if checked { "\u{2713}" } else { "" }),
                )
                .child(label)
        };
        let mut options = div().flex().flex_col().gap(px(4.0)).pl(px(76.0));
        match dialog.format {
            Format::Csv | Format::Tsv => {
                options = options.child(div().text_color(muted).child("No options"));
            }
            Format::Sql => {
                for option in SQL_OPTIONS {
                    let label = match option {
                        SqlOption::Inserts => "INSERT statements (the data)",
                        SqlOption::CreateTable => "CREATE TABLE statement (the structure)",
                        SqlOption::DropTable => "DROP TABLE IF EXISTS before it",
                        SqlOption::ColumnList => "Name the columns in the INSERT",
                        SqlOption::MultiRow => "One INSERT for up to 100 rows",
                        SqlOption::QualifiedName => "Table name with its schema",
                    };
                    options = options.child(checkbox(
                        format!("export-sql-{option:?}"),
                        label,
                        dialog.sql_value(option),
                        Control::Sql(option),
                    ));
                }
            }
            Format::Json => {
                for option in JSON_OPTIONS {
                    let label = match option {
                        JsonOption::RowsAsArrays => "Rows as arrays instead of objects",
                        JsonOption::TypedValues => "Numbers and booleans as such (not strings)",
                        JsonOption::Pretty => "One row per line",
                    };
                    options = options.child(checkbox(
                        format!("export-json-{option:?}"),
                        label,
                        dialog.json_value(option),
                        Control::Json(option),
                    ));
                }
            }
        }
        panel = panel.child(options);
        if dialog.running {
            panel = panel.child(div().text_color(muted).child("Exporting\u{2026}"));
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
                .border_color(border_of(control))
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.export_activate(control, window, cx);
                }))
                .child(label)
        };
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(div().flex_1())
                .child(button("export-save", "Save to File\u{2026}", Control::Save))
                .child(button(
                    "export-clipboard",
                    "Copy to Clipboard",
                    Control::Clipboard,
                ))
                .child(button("export-cancel", "Cancel", Control::Cancel)),
        );
        Some(
            div()
                .id("export-backdrop")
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
    pub(super) fn export_dialog_open(&self) -> bool {
        self.export_dialog.is_some()
    }

    /// The chosen format and options, for the tests.
    #[cfg(test)]
    pub(super) fn export_choice(&self) -> Option<(Format, ExportOptions)> {
        self.export_dialog.as_ref().map(|d| (d.format, d.options))
    }

    /// Chooses a format in the open dialog, for the tests.
    #[cfg(test)]
    pub(super) fn export_choose_format(&mut self, format: Format) {
        if let Some(dialog) = &mut self.export_dialog {
            dialog.set_format(format);
        }
    }

    /// Switches an option of the SQL format, for the tests.
    #[cfg(test)]
    pub(super) fn export_toggle_create(&mut self) {
        if let Some(dialog) = &mut self.export_dialog {
            dialog.toggle_sql(SqlOption::CreateTable);
        }
    }

    /// Switches the `INSERT` option, for the tests.
    #[cfg(test)]
    pub(super) fn export_toggle_inserts(&mut self) {
        if let Some(dialog) = &mut self.export_dialog {
            dialog.toggle_sql(SqlOption::Inserts);
        }
    }

    /// Whether the export is running, for the tests.
    #[cfg(test)]
    pub(super) fn export_running(&self) -> bool {
        self.export_dialog.as_ref().is_some_and(|d| d.running)
    }

    /// Presses `Copy to Clipboard`, for the tests.
    #[cfg(test)]
    pub(super) fn export_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_export(Output::Clipboard, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialog() -> ExportDialog {
        ExportDialog {
            source_id: "id".to_owned(),
            source_name: "Source".to_owned(),
            query: TableQuery::default(),
            format: Format::Csv,
            options: ExportOptions::default(),
            focus: Control::Save,
            running: false,
            error: None,
            editor: None,
        }
    }

    #[test]
    fn the_controls_follow_the_format() {
        let mut dialog = dialog();
        assert_eq!(
            dialog.controls(),
            [
                Control::Format,
                Control::Save,
                Control::Clipboard,
                Control::Cancel
            ]
        );
        dialog.set_format(Format::Sql);
        assert_eq!(dialog.controls().len(), 1 + 6 + 3);
        dialog.focus = Control::Sql(SqlOption::MultiRow);
        dialog.set_format(Format::Json);
        assert_eq!(dialog.focus, Control::Format, "the option is gone");
        assert_eq!(dialog.controls().len(), 1 + 3 + 3);
    }

    #[test]
    fn the_format_steps_through_the_list_and_wraps() {
        let mut dialog = dialog();
        dialog.step_format(-1);
        assert_eq!(dialog.format, Format::Sql);
        dialog.step_format(1);
        assert_eq!(dialog.format, Format::Csv);
    }

    #[test]
    fn options_are_switched_one_by_one() {
        let mut dialog = dialog();
        assert!(dialog.sql_value(SqlOption::Inserts));
        dialog.toggle_sql(SqlOption::Inserts);
        dialog.toggle_sql(SqlOption::CreateTable);
        assert!(!dialog.options.sql.inserts && dialog.options.sql.create_table);
        assert!(dialog.json_value(JsonOption::TypedValues));
        dialog.toggle_json(JsonOption::TypedValues);
        assert!(!dialog.options.json.typed_values);
    }

    #[test]
    fn the_message_says_what_was_written() {
        let options = ExportOptions::default();
        assert_eq!(
            export_message(1200, Format::Csv, &options, "t.csv", false),
            "1,200 rows exported to t.csv"
        );
        assert_eq!(
            export_message(3, Format::Json, &options, "t", true),
            "3 rows copied to the clipboard"
        );
        let mut structure = ExportOptions::default();
        structure.sql.inserts = false;
        assert_eq!(
            export_message(0, Format::Sql, &structure, "t.sql", false),
            "Structure exported to t.sql"
        );
    }
}
