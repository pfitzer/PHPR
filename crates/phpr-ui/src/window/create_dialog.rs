//! `New | Table...`, `New | Column...` and `New | Index...` of the Database tool window: a dialog
//! that defines the object, shows the SQL that will run and creates it. Nothing runs before
//! `Create`.

use std::sync::Arc;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_db::{ColumnDef, Creation, IndexDef, Kind};

use super::{MainWindow, color};
use crate::metrics;
use crate::text_field::{FieldKey, TextField, pointer, text_children};

/// What the dialog creates; the table of a column or an index is the one it is opened for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NewTarget {
    /// A table in a schema.
    Table,
    /// A column of this table.
    Column(String),
    /// An index of this table.
    Index(String),
}

/// A cell of a column's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    Name,
    Type,
    NotNull,
    Primary,
    Auto,
    Default,
}

const CELLS: [Cell; 6] = [
    Cell::Name,
    Cell::Type,
    Cell::NotNull,
    Cell::Primary,
    Cell::Auto,
    Cell::Default,
];

impl Cell {
    fn title(self) -> &'static str {
        match self {
            Cell::Name => "Name",
            Cell::Type => "Type",
            Cell::NotNull => "Not null",
            Cell::Primary => "Key",
            Cell::Auto => "Auto",
            Cell::Default => "Default",
        }
    }

    fn width(self) -> f32 {
        match self {
            Cell::Name => 150.0,
            Cell::Type | Cell::Default => 120.0,
            Cell::NotNull | Cell::Primary | Cell::Auto => 56.0,
        }
    }

    fn is_check(self) -> bool {
        matches!(self, Cell::NotNull | Cell::Primary | Cell::Auto)
    }
}

/// Where the keyboard is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    TableName,
    Cell(usize, Cell),
    IndexName,
    IndexColumns,
    IndexUnique,
    AddColumn,
    RemoveColumn,
    Create,
    Cancel,
}

struct ColumnRow {
    name: TextField,
    data_type: TextField,
    default: TextField,
    not_null: bool,
    primary: bool,
    auto: bool,
}

impl ColumnRow {
    fn blank() -> ColumnRow {
        ColumnRow {
            name: TextField::new(),
            data_type: TextField::new(),
            default: TextField::new(),
            not_null: false,
            primary: false,
            auto: false,
        }
    }

    fn def(&self) -> ColumnDef {
        ColumnDef {
            name: self.name.text(),
            data_type: self.data_type.text(),
            not_null: self.not_null,
            primary_key: self.primary,
            auto_increment: self.auto,
            default: self.default.text(),
        }
    }

    fn text_mut(&mut self, cell: Cell) -> Option<&mut TextField> {
        match cell {
            Cell::Name => Some(&mut self.name),
            Cell::Type => Some(&mut self.data_type),
            Cell::Default => Some(&mut self.default),
            _ => None,
        }
    }

    fn flag_mut(&mut self, cell: Cell) -> Option<&mut bool> {
        match cell {
            Cell::NotNull => Some(&mut self.not_null),
            Cell::Primary => Some(&mut self.primary),
            Cell::Auto => Some(&mut self.auto),
            _ => None,
        }
    }
}

/// The open dialog.
pub(super) struct CreateDialog {
    source_id: String,
    source_name: String,
    kind: Kind,
    schema: String,
    target: NewTarget,
    table_name: TextField,
    columns: Vec<ColumnRow>,
    index_name: TextField,
    index_columns: TextField,
    unique: bool,
    spot: Spot,
    running: bool,
    error: Option<String>,
}

impl CreateDialog {
    /// What the fields define.
    fn creation(&self) -> Creation {
        match &self.target {
            NewTarget::Table => Creation::Table {
                schema: self.schema.clone(),
                name: self.table_name.text(),
                columns: self.columns.iter().map(ColumnRow::def).collect(),
            },
            NewTarget::Column(table) => Creation::Column {
                schema: self.schema.clone(),
                table: table.clone(),
                column: self.columns.first().map(ColumnRow::def).unwrap_or_default(),
            },
            NewTarget::Index(table) => Creation::Index {
                schema: self.schema.clone(),
                table: table.clone(),
                index: IndexDef {
                    name: self.index_name.text(),
                    columns: self
                        .index_columns
                        .text()
                        .split(',')
                        .map(|name| name.trim().to_owned())
                        .collect(),
                    unique: self.unique,
                },
            },
        }
    }

    fn statements(&self) -> Result<Vec<String>, String> {
        phpr_db::creation_statements(self.kind, &self.creation()).map_err(|err| err.to_string())
    }

    fn title(&self) -> String {
        match &self.target {
            NewTarget::Table => format!("New table in {}", self.schema),
            NewTarget::Column(table) => format!("New column of {table}"),
            NewTarget::Index(table) => format!("New index of {table}"),
        }
    }

    /// The places the keyboard goes through with `Tab`.
    fn spots(&self) -> Vec<Spot> {
        let mut spots = Vec::new();
        match &self.target {
            NewTarget::Table => {
                spots.push(Spot::TableName);
                for row in 0..self.columns.len() {
                    spots.extend(CELLS.iter().map(|cell| Spot::Cell(row, *cell)));
                }
                spots.push(Spot::AddColumn);
                spots.push(Spot::RemoveColumn);
            }
            NewTarget::Column(_) => {
                spots.extend(CELLS.iter().map(|cell| Spot::Cell(0, *cell)));
            }
            NewTarget::Index(_) => {
                spots.extend([Spot::IndexName, Spot::IndexColumns, Spot::IndexUnique]);
            }
        }
        spots.extend([Spot::Create, Spot::Cancel]);
        spots
    }

    fn text_at(&mut self, spot: Spot) -> Option<&mut TextField> {
        match spot {
            Spot::TableName => Some(&mut self.table_name),
            Spot::IndexName => Some(&mut self.index_name),
            Spot::IndexColumns => Some(&mut self.index_columns),
            Spot::Cell(row, cell) => self.columns.get_mut(row)?.text_mut(cell),
            _ => None,
        }
    }

    /// `Space` on a check box.
    fn toggle(&mut self, spot: Spot) {
        match spot {
            Spot::IndexUnique => self.unique = !self.unique,
            Spot::Cell(row, cell) => {
                if let Some(flag) = self.columns.get_mut(row).and_then(|r| r.flag_mut(cell)) {
                    *flag = !*flag;
                }
            }
            _ => {}
        }
        self.error = None;
    }

    fn is_check(&self) -> bool {
        match self.spot {
            Spot::IndexUnique => true,
            Spot::Cell(_, cell) => cell.is_check(),
            _ => false,
        }
    }

    fn add_column(&mut self) {
        self.columns.push(ColumnRow::blank());
        self.spot = Spot::Cell(self.columns.len() - 1, Cell::Name);
    }

    /// Removes the row the keyboard is in (the last one stays).
    fn remove_column(&mut self) {
        if self.columns.len() <= 1 {
            return;
        }
        let row = match self.spot {
            Spot::Cell(row, _) => row,
            _ => self.columns.len() - 1,
        };
        self.columns.remove(row);
        self.spot = Spot::Cell(row.min(self.columns.len() - 1), Cell::Name);
    }
}

/// The caret in a field that has the keyboard.
fn caret(ui: &crate::theme::UiColors) -> gpui_kit::gpui::Div {
    div().w(px(1.0)).h(px(14.0)).bg(color(ui.foreground))
}

impl MainWindow {
    /// Opens the dialog for something new in `schema` of a data source.
    pub(super) fn open_create_dialog(
        &mut self,
        source_id: &str,
        schema: &str,
        target: NewTarget,
        cx: &mut Context<Self>,
    ) {
        if self.create_dialog.is_some() {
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
        let mut columns = Vec::new();
        match target {
            NewTarget::Table => {
                // A table starts with the key that most tables have.
                let mut id = ColumnRow::blank();
                id.name = TextField::with_text("id");
                id.data_type = TextField::with_text(if source.kind == Kind::Sqlite {
                    "INTEGER"
                } else {
                    "INT"
                });
                (id.not_null, id.primary, id.auto) = (true, true, true);
                columns.push(id);
            }
            NewTarget::Column(_) => columns.push(ColumnRow::blank()),
            NewTarget::Index(_) => {}
        }
        let spot = match target {
            NewTarget::Table => Spot::TableName,
            NewTarget::Column(_) => Spot::Cell(0, Cell::Name),
            NewTarget::Index(_) => Spot::IndexName,
        };
        self.create_dialog = Some(CreateDialog {
            source_id: source.id,
            source_name: source.name,
            kind: source.kind,
            schema: schema.to_owned(),
            target,
            table_name: TextField::new(),
            columns,
            index_name: TextField::new(),
            index_columns: TextField::new(),
            unique: false,
            spot,
            running: false,
            error: None,
        });
        cx.notify();
    }

    fn close_create_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.create_dialog.take().is_some() {
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// `Create`: runs the statements off the UI thread; on success the tree is read again.
    fn run_creation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.create_dialog else {
            return;
        };
        if dialog.running {
            return;
        }
        let creation = dialog.creation();
        if let Err(message) = dialog.statements() {
            dialog.error = Some(message);
            cx.notify();
            return;
        }
        dialog.running = true;
        dialog.error = None;
        let source_id = dialog.source_id.clone();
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
            let outcome = cx
                .background_spawn(async move {
                    let password = if source.kind.is_server() {
                        store.load(&source.id)?
                    } else {
                        None
                    };
                    phpr_db::apply_creation(&source, password.as_ref(), &creation)
                })
                .await;
            this.update_in(cx, |this, window, cx| match outcome {
                Ok(()) => {
                    this.create_dialog = None;
                    let database = this.database.clone();
                    database.update(cx, |view, cx| view.refresh(&source_id, cx));
                    this.show_message("Created".to_owned(), cx);
                    this.sync_focus(window, cx);
                    cx.notify();
                }
                Err(err) => {
                    if let Some(dialog) = &mut this.create_dialog {
                        dialog.running = false;
                        dialog.error = Some(err.to_string());
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn create_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.create_dialog else {
            return false;
        };
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let spots = dialog.spots();
        let at = spots.iter().position(|s| *s == dialog.spot).unwrap_or(0);
        match key {
            "escape" => self.close_create_dialog(window, cx),
            "tab" => {
                let next = if modifiers.shift {
                    (at + spots.len() - 1) % spots.len()
                } else {
                    (at + 1) % spots.len()
                };
                dialog.spot = spots[next];
            }
            "space" if dialog.is_check() => dialog.toggle(dialog.spot),
            "enter" | "space" if dialog.spot == Spot::Cancel => {
                self.close_create_dialog(window, cx);
            }
            "enter" | "space" if dialog.spot == Spot::AddColumn => dialog.add_column(),
            "enter" | "space" if dialog.spot == Spot::RemoveColumn => dialog.remove_column(),
            "enter" => self.run_creation(window, cx),
            _ => {
                let spot = dialog.spot;
                if let Some(field) = dialog.text_at(spot)
                    && field.handle_key(event, cx) == FieldKey::Changed
                {
                    dialog.error = None;
                }
            }
        }
        cx.notify();
        true
    }

    fn create_cell(
        &self,
        dialog: &CreateDialog,
        row: usize,
        cell: Cell,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let spot = Spot::Cell(row, cell);
        let focused = dialog.spot == spot;
        let Some(data) = dialog.columns.get(row) else {
            return div().into_any_element();
        };
        let mut frame = div()
            .id(SharedString::from(format!(
                "create-cell-{row}-{}",
                cell.title()
            )))
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .w(px(cell.width()))
            .h(px(24.0))
            .px(px(6.0))
            .rounded(px(3.0))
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
                    if let Some(dialog) = &mut this.create_dialog {
                        dialog.spot = spot;
                        if cell.is_check() {
                            dialog.toggle(spot);
                        }
                        cx.notify();
                    }
                }),
            );
        if cell.is_check() {
            let checked = match cell {
                Cell::NotNull => data.not_null,
                Cell::Primary => data.primary,
                _ => data.auto,
            };
            frame = frame
                .justify_center()
                .child(if checked { "\u{2713}" } else { "" });
        } else {
            let field = match cell {
                Cell::Name => &data.name,
                Cell::Type => &data.data_type,
                _ => &data.default,
            };
            let (before, after) = field.split();
            frame = frame.child(SharedString::from(before));
            if focused {
                frame = frame.child(caret(ui));
            }
            frame = frame.child(SharedString::from(after));
        }
        frame.into_any_element()
    }

    fn create_field(
        &self,
        dialog: &CreateDialog,
        label: &'static str,
        text: &TextField,
        spot: Spot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let focused = dialog.spot == spot;
        let input = div()
            .id(SharedString::from(format!("create-field-{label}")))
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(if focused {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    if let Some(dialog) = &mut this.create_dialog {
                        dialog.spot = spot;
                        cx.notify();
                    }
                }),
            );
        let input = pointer(input, text, text.text(), cx, move |this| {
            this.create_dialog
                .as_mut()
                .and_then(|dialog| dialog.text_at(spot))
        });
        let input = text_children(input, text, ui, focused.then_some(px(14.0)));
        div()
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
            .child(input)
            .into_any_element()
    }

    pub(super) fn create_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.create_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let muted = color(ui.menu_disabled_foreground);
        let mut panel = div()
            .id("create-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(780.0))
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
            .child(div().text_color(muted).child(SharedString::from(format!(
                "Data source: {}",
                dialog.source_name
            ))));
        match &dialog.target {
            NewTarget::Table => {
                panel = panel.child(self.create_field(
                    dialog,
                    "Name:",
                    &dialog.table_name,
                    Spot::TableName,
                    cx,
                ));
            }
            NewTarget::Index(_) => {
                panel = panel
                    .child(self.create_field(
                        dialog,
                        "Name:",
                        &dialog.index_name,
                        Spot::IndexName,
                        cx,
                    ))
                    .child(self.create_field(
                        dialog,
                        "Columns:",
                        &dialog.index_columns,
                        Spot::IndexColumns,
                        cx,
                    ))
                    .child(
                        div()
                            .id("create-unique")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                    if let Some(dialog) = &mut this.create_dialog {
                                        dialog.spot = Spot::IndexUnique;
                                        dialog.toggle(Spot::IndexUnique);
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
                                    .border_color(color(if dialog.spot == Spot::IndexUnique {
                                        ui.tab_selected_underline
                                    } else {
                                        ui.popup_border
                                    }))
                                    .child(if dialog.unique { "\u{2713}" } else { "" }),
                            )
                            .child("Unique"),
                    );
            }
            NewTarget::Column(_) => {}
        }
        if !matches!(dialog.target, NewTarget::Index(_)) {
            let mut header = div().flex().flex_row().gap(px(4.0)).text_color(muted);
            for cell in CELLS {
                header = header.child(div().flex_none().w(px(cell.width())).child(cell.title()));
            }
            let mut grid = div().flex().flex_col().gap(px(4.0)).child(header);
            for row in 0..dialog.columns.len() {
                let mut line = div().flex().flex_row().gap(px(4.0));
                for cell in CELLS {
                    line = line.child(self.create_cell(dialog, row, cell, cx));
                }
                grid = grid.child(line);
            }
            panel = panel.child(grid);
        }
        // The SQL that will run.
        let mut sql = div()
            .flex()
            .flex_col()
            .p(px(8.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.tree_background))
            .font_family("JetBrains Mono");
        match dialog.statements() {
            Ok(lines) => {
                for statement in lines {
                    for line in format!("{statement};").lines() {
                        sql = sql.child(
                            div()
                                .flex_none()
                                .whitespace_nowrap()
                                .child(SharedString::from(line.to_owned())),
                        );
                    }
                }
            }
            Err(message) => {
                sql = sql.child(div().text_color(muted).child(SharedString::from(message)));
            }
        }
        panel = panel.child(sql);
        if dialog.running {
            panel = panel.child(div().text_color(muted).child("Running\u{2026}"));
        }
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
        let mut buttons = div().flex().flex_row().gap(px(8.0));
        if dialog.target == NewTarget::Table {
            buttons = buttons
                .child(
                    button("create-add", "Add column", Spot::AddColumn).on_click(cx.listener(
                        |this, _: &ClickEvent, _, cx| {
                            if let Some(dialog) = &mut this.create_dialog {
                                dialog.add_column();
                                cx.notify();
                            }
                        },
                    )),
                )
                .child(
                    button("create-remove", "Remove column", Spot::RemoveColumn).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            if let Some(dialog) = &mut this.create_dialog {
                                dialog.remove_column();
                                cx.notify();
                            }
                        }),
                    ),
                );
        }
        panel = panel.child(
            buttons
                .child(div().flex_1())
                .child(button("create-ok", "Create", Spot::Create).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.run_creation(window, cx)),
                ))
                .child(
                    button("create-cancel", "Cancel", Spot::Cancel).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.close_create_dialog(window, cx),
                    )),
                ),
        );
        Some(
            div()
                .id("create-backdrop")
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
impl MainWindow {
    /// Types into the field the keyboard is in, for the tests.
    pub(super) fn create_type(&mut self, text: &str) {
        if let Some(dialog) = &mut self.create_dialog {
            let spot = dialog.spot;
            if let Some(field) = dialog.text_at(spot) {
                *field = TextField::with_text(text);
            }
        }
    }

    /// Moves the keyboard to a text field or a cell by name, for the tests: `table`, `index`,
    /// `columns`, `unique`, `add` or `row:cell` such as `1:Type`.
    pub(super) fn create_go(&mut self, place: &str) {
        let Some(dialog) = &mut self.create_dialog else {
            return;
        };
        dialog.spot = match place {
            "table" => Spot::TableName,
            "index" => Spot::IndexName,
            "columns" => Spot::IndexColumns,
            "unique" => Spot::IndexUnique,
            "add" => Spot::AddColumn,
            other => {
                let (row, cell) = other.split_once(':').unwrap_or(("0", "Name"));
                let cell = CELLS
                    .iter()
                    .copied()
                    .find(|c| c.title() == cell)
                    .unwrap_or(Cell::Name);
                Spot::Cell(row.parse().unwrap_or(0), cell)
            }
        };
    }

    /// Toggles the check box the keyboard is on, for the tests.
    pub(super) fn create_toggle(&mut self) {
        if let Some(dialog) = &mut self.create_dialog {
            dialog.toggle(dialog.spot);
        }
    }

    /// The statements the dialog would run, for the tests.
    pub(super) fn create_statements_text(&self) -> Option<Result<Vec<String>, String>> {
        self.create_dialog.as_ref().map(CreateDialog::statements)
    }

    /// Whether the dialog is open, for the tests.
    pub(super) fn create_dialog_open(&self) -> bool {
        self.create_dialog.is_some()
    }

    /// Adds a column row, for the tests.
    pub(super) fn create_add_column(&mut self) {
        if let Some(dialog) = &mut self.create_dialog {
            dialog.add_column();
        }
    }

    /// Presses `Create`, for the tests.
    pub(super) fn create_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_creation(window, cx);
    }

    /// Whether a creation is running, for the tests.
    pub(super) fn create_running(&self) -> bool {
        self.create_dialog.as_ref().is_some_and(|d| d.running)
    }
}
