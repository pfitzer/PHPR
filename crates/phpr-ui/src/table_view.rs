//! The table editor of the Database tool window: the rows of a table or view in a grid with paging,
//! sorting, a `WHERE` filter and editing that is written on `Submit` (`docs/parity/database.md`).
//! The view holds the page and the pending changes; the window reads and writes the database off
//! the UI thread and hands the results back.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use gpui_kit::gpui::{
    AnyElement, App, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    Render, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, div, px, rgba, uniform_list,
};
use phpr_db::{Cell, Change, Order, Page, TableDetails, TableQuery};

use crate::metrics;
use crate::text_field::{FieldKey, TextField};
use crate::theme::Theme;
use crate::window::color;

/// How many rows a page has.
pub(crate) const PAGE_SIZE: u32 = 500;

const COLUMN_WIDTH: f32 = 160.0;
const NUMBER_WIDTH: f32 = 56.0;
const ROW_HEIGHT: f32 = 22.0;

/// What the window is asked to read or write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TableRequest {
    /// The keys of the table, which say whether it can be edited.
    Details {
        /// The id of the data source.
        source: String,
        /// The schema.
        schema: String,
        /// The table.
        table: String,
    },
    /// A page of rows.
    Page {
        /// The id of the data source.
        source: String,
        /// What to read.
        query: TableQuery,
        /// The first row.
        offset: u64,
        /// The answer is dropped if the view asked again meanwhile.
        generation: u64,
    },
    /// The number of rows.
    Count {
        /// The id of the data source.
        source: String,
        /// What to count.
        query: TableQuery,
        /// The answer is dropped if the view asked again meanwhile.
        generation: u64,
    },
    /// Write the changes in one transaction.
    Submit {
        /// The id of the data source.
        source: String,
        /// The schema.
        schema: String,
        /// The table.
        table: String,
        /// The changes.
        changes: Vec<Change>,
    },
}

/// What the view asks the window to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TableEvent {
    /// Close the editor.
    Close,
    /// Read or write something.
    Load(TableRequest),
    /// Write all rows of the query to a file of the user's choice.
    Export {
        /// The id of the data source.
        source: String,
        /// What to export.
        query: TableQuery,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Loading,
    Ready,
    Failed(String),
}

struct Editing {
    row: usize,
    column: usize,
    field: TextField,
}

/// The table editor.
pub(crate) struct TableView {
    theme: Theme,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    source: String,
    source_name: String,
    schema: String,
    table: String,
    is_view: bool,
    columns: Vec<String>,
    /// The names of the primary key's columns; empty until read, or if there is none.
    key_names: Vec<String>,
    details_read: bool,
    rows: Vec<Vec<Cell>>,
    total: Option<u64>,
    offset: u64,
    state: State,
    generation: u64,
    count_generation: u64,
    filter: TextField,
    filter_focused: bool,
    applied_filter: String,
    order: Option<Order>,
    selected: Option<(usize, usize)>,
    editing: Option<Editing>,
    edits: HashMap<(usize, usize), Cell>,
    /// New rows; `None` is a column that gets its default.
    inserted: Vec<Vec<Option<Cell>>>,
    deleted: BTreeSet<usize>,
    submitting: bool,
    status: Option<String>,
}

impl EventEmitter<TableEvent> for TableView {}

impl Focusable for TableView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// `1234567` as `1,234,567`.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

impl TableView {
    pub(crate) fn new(
        theme: Theme,
        source: String,
        source_name: String,
        schema: String,
        table: String,
        is_view: bool,
        cx: &mut Context<Self>,
    ) -> TableView {
        TableView {
            theme,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            source,
            source_name,
            schema,
            table,
            is_view,
            columns: Vec::new(),
            key_names: Vec::new(),
            details_read: false,
            rows: Vec::new(),
            total: None,
            offset: 0,
            state: State::Loading,
            generation: 0,
            count_generation: 0,
            filter: TextField::new(),
            filter_focused: false,
            applied_filter: String::new(),
            order: None,
            selected: None,
            editing: None,
            edits: HashMap::new(),
            inserted: Vec::new(),
            deleted: BTreeSet::new(),
            submitting: false,
            status: None,
        }
    }

    /// Asks for the keys, the first page and the number of rows. Called once the window listens.
    pub(crate) fn start(&mut self, cx: &mut Context<Self>) {
        cx.emit(TableEvent::Load(TableRequest::Details {
            source: self.source.clone(),
            schema: self.schema.clone(),
            table: self.table.clone(),
        }));
        self.request_page(cx);
        self.request_count(cx);
    }

    /// The id of the data source and the table, for the window.
    pub(crate) fn target(&self) -> (&str, &str, &str) {
        (&self.source, &self.schema, &self.table)
    }

    fn query(&self) -> TableQuery {
        TableQuery {
            schema: self.schema.clone(),
            table: self.table.clone(),
            filter: self.applied_filter.clone(),
            order: self.order.clone(),
        }
    }

    fn request_page(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.state = State::Loading;
        cx.emit(TableEvent::Load(TableRequest::Page {
            source: self.source.clone(),
            query: self.query(),
            offset: self.offset,
            generation: self.generation,
        }));
        cx.notify();
    }

    fn request_count(&mut self, cx: &mut Context<Self>) {
        self.count_generation += 1;
        self.total = None;
        cx.emit(TableEvent::Load(TableRequest::Count {
            source: self.source.clone(),
            query: self.query(),
            generation: self.count_generation,
        }));
    }

    // ----- state ----------------------------------------------------------------------------

    /// Whether rows can be changed: a table with a primary key whose columns are all there.
    fn editable(&self) -> bool {
        !self.is_view
            && !self.key_names.is_empty()
            && self
                .key_names
                .iter()
                .all(|name| self.columns.contains(name))
    }

    fn pending_count(&self) -> usize {
        self.edits.len() + self.inserted.len() + self.deleted.len()
    }

    /// Whether something is waiting for `Submit`; says so in the status line if it is.
    fn blocked(&mut self, cx: &mut Context<Self>) -> bool {
        if self.pending_count() == 0 {
            return false;
        }
        self.status = Some("Submit or revert the changes first".to_owned());
        cx.notify();
        true
    }

    fn row_count(&self) -> usize {
        self.rows.len() + self.inserted.len()
    }

    /// The value shown in a cell, `None` for a column of a new row that gets its default.
    fn cell(&self, row: usize, column: usize) -> Option<&Cell> {
        if let Some(inserted) = row.checked_sub(self.rows.len()) {
            return self.inserted.get(inserted)?.get(column)?.as_ref();
        }
        self.edits
            .get(&(row, column))
            .or_else(|| self.rows.get(row)?.get(column))
    }

    fn set_cell(&mut self, row: usize, column: usize, value: Cell) {
        if let Some(inserted) = row.checked_sub(self.rows.len()) {
            if let Some(slot) = self
                .inserted
                .get_mut(inserted)
                .and_then(|cells| cells.get_mut(column))
            {
                *slot = Some(value);
            }
            return;
        }
        if self.deleted.contains(&row) {
            return;
        }
        let Some(original) = self.rows.get(row).and_then(|cells| cells.get(column)) else {
            return;
        };
        if *original == value {
            self.edits.remove(&(row, column));
        } else {
            self.edits.insert((row, column), value);
        }
    }

    /// The changes `Submit` writes.
    fn changes(&self) -> Vec<Change> {
        let key_of = |row: usize| -> Vec<(String, Cell)> {
            self.key_names
                .iter()
                .filter_map(|name| {
                    let column = self.columns.iter().position(|known| known == name)?;
                    Some((name.clone(), self.rows.get(row)?.get(column)?.clone()))
                })
                .collect()
        };
        let mut changes: Vec<Change> = self
            .deleted
            .iter()
            .map(|&row| Change::Delete { key: key_of(row) })
            .collect();
        for row in 0..self.rows.len() {
            let mut set: Vec<(usize, &Cell)> = self
                .edits
                .iter()
                .filter(|((edited, _), _)| *edited == row)
                .map(|((_, column), value)| (*column, value))
                .collect();
            set.sort_by_key(|(column, _)| *column);
            if !set.is_empty() {
                changes.push(Change::Update {
                    key: key_of(row),
                    set: set
                        .into_iter()
                        .map(|(column, value)| (self.columns[column].clone(), value.clone()))
                        .collect(),
                });
            }
        }
        for row in &self.inserted {
            changes.push(Change::Insert {
                values: row
                    .iter()
                    .enumerate()
                    .filter_map(|(column, value)| {
                        Some((self.columns.get(column)?.clone(), value.clone()?))
                    })
                    .collect(),
            });
        }
        changes
    }

    fn clear_pending(&mut self) {
        self.edits.clear();
        self.inserted.clear();
        self.deleted.clear();
        self.editing = None;
    }

    // ----- results --------------------------------------------------------------------------

    /// The keys of the table were read.
    pub(crate) fn details_loaded(
        &mut self,
        result: Result<TableDetails, String>,
        cx: &mut Context<Self>,
    ) {
        self.details_read = true;
        if let Ok(details) = result {
            self.key_names = details
                .keys
                .into_iter()
                .find(|key| key.kind == phpr_db::KeyKind::Primary)
                .map(|key| key.columns)
                .unwrap_or_default();
        }
        cx.notify();
    }

    /// A page was read. Answers to an older question are dropped.
    pub(crate) fn page_loaded(
        &mut self,
        generation: u64,
        result: Result<Page, String>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation {
            return;
        }
        match result {
            Ok(page) => {
                if page.rows.is_empty() && self.offset > 0 {
                    // Rows were removed and the page is gone: go to the first.
                    self.offset = 0;
                    self.request_page(cx);
                    return;
                }
                self.columns = page.columns;
                self.rows = page.rows;
                self.state = State::Ready;
                self.selected = match self.selected {
                    Some((row, column))
                        if row < self.row_count() && column < self.columns.len() =>
                    {
                        Some((row, column))
                    }
                    _ if self.rows.is_empty() || self.columns.is_empty() => None,
                    _ => Some((0, 0)),
                };
            }
            Err(text) => self.state = State::Failed(text),
        }
        cx.notify();
    }

    /// The number of rows was counted.
    pub(crate) fn count_loaded(
        &mut self,
        generation: u64,
        result: Result<u64, String>,
        cx: &mut Context<Self>,
    ) {
        if generation == self.count_generation {
            self.total = result.ok();
            cx.notify();
        }
    }

    /// The changes were written, or refused: then everything stays as it was.
    pub(crate) fn submitted(&mut self, result: Result<u64, String>, cx: &mut Context<Self>) {
        self.submitting = false;
        match result {
            Ok(count) => {
                self.clear_pending();
                self.status = Some(format!(
                    "{count} row{} written",
                    if count == 1 { "" } else { "s" }
                ));
                self.request_page(cx);
                self.request_count(cx);
            }
            Err(text) => {
                self.status = Some(format!("Nothing was written: {text}"));
                cx.notify();
            }
        }
    }

    /// The export was finished or failed.
    pub(crate) fn exported(
        &mut self,
        result: Result<(u64, String), String>,
        cx: &mut Context<Self>,
    ) {
        self.status = Some(match result {
            Ok((count, file)) => format!("{} rows exported to {file}", grouped(count)),
            Err(text) => format!("Export failed: {text}"),
        });
        cx.notify();
    }

    // ----- actions --------------------------------------------------------------------------

    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        self.status = None;
        self.request_page(cx);
        self.request_count(cx);
    }

    fn go_to(&mut self, offset: u64, cx: &mut Context<Self>) {
        if self.blocked(cx) || offset == self.offset {
            return;
        }
        self.offset = offset;
        self.status = None;
        self.selected = None;
        self.request_page(cx);
    }

    fn last_offset(&self) -> Option<u64> {
        let total = self.total?;
        Some(total.saturating_sub(1) / u64::from(PAGE_SIZE) * u64::from(PAGE_SIZE))
    }

    fn apply_filter(&mut self, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        let text = self.filter.text().trim().to_owned();
        self.applied_filter = text;
        self.offset = 0;
        self.status = None;
        self.request_page(cx);
        self.request_count(cx);
    }

    /// A click on a header sorts by the column: ascending, descending, unsorted.
    fn sort_by(&mut self, column: usize, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        let Some(name) = self.columns.get(column).cloned() else {
            return;
        };
        self.order = match self.order.take() {
            Some(order) if order.column == name && !order.descending => Some(Order {
                column: name,
                descending: true,
            }),
            Some(order) if order.column == name => None,
            _ => Some(Order {
                column: name,
                descending: false,
            }),
        };
        self.offset = 0;
        self.status = None;
        self.request_page(cx);
    }

    fn add_row(&mut self, cx: &mut Context<Self>) {
        if !self.editable() {
            return;
        }
        self.inserted.push(vec![None; self.columns.len()]);
        let row = self.row_count() - 1;
        self.select(row, 0);
        cx.notify();
    }

    /// `-`: removes the selected row (a new row is simply dropped).
    fn delete_row(&mut self, cx: &mut Context<Self>) {
        let Some((row, column)) = self.selected.filter(|_| self.editable()) else {
            return;
        };
        self.editing = None;
        if let Some(inserted) = row.checked_sub(self.rows.len()) {
            if inserted < self.inserted.len() {
                self.inserted.remove(inserted);
                let last = self.row_count().saturating_sub(1);
                self.selected = (self.row_count() > 0).then_some((row.min(last), column));
            }
        } else if !self.deleted.remove(&row) {
            self.edits.retain(|(edited, _), _| *edited != row);
            self.deleted.insert(row);
        }
        cx.notify();
    }

    fn revert(&mut self, cx: &mut Context<Self>) {
        self.clear_pending();
        self.status = None;
        let last = self.row_count().saturating_sub(1);
        self.selected = self.selected.map(|(row, column)| (row.min(last), column));
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        self.commit_edit();
        if self.submitting || self.pending_count() == 0 {
            return;
        }
        self.submitting = true;
        self.status = Some("Submitting\u{2026}".to_owned());
        cx.emit(TableEvent::Load(TableRequest::Submit {
            source: self.source.clone(),
            schema: self.schema.clone(),
            table: self.table.clone(),
            changes: self.changes(),
        }));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        cx.emit(TableEvent::Close);
    }

    fn select(&mut self, row: usize, column: usize) {
        self.commit_edit();
        self.filter_focused = false;
        self.selected = Some((row, column));
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
    }

    fn begin_edit(&mut self, initial: Option<&str>, cx: &mut Context<Self>) {
        let Some((row, column)) = self.selected.filter(|_| self.editable()) else {
            return;
        };
        if self.deleted.contains(&row) {
            return;
        }
        let mut field = match (initial, self.cell(row, column)) {
            (Some(_), _) | (None, None | Some(Cell::Null)) => TextField::new(),
            (None, Some(Cell::Text(text))) => TextField::with_text(text),
            (None, Some(Cell::Binary(_))) => return,
        };
        match initial {
            Some(text) => {
                field.insert(text);
            }
            None => {
                let length = field.text().chars().count();
                field.select(0, length);
            }
        }
        self.editing = Some(Editing { row, column, field });
        cx.notify();
    }

    fn commit_edit(&mut self) {
        if let Some(edit) = self.editing.take() {
            self.set_cell(edit.row, edit.column, Cell::Text(edit.field.text()));
        }
    }

    /// `Delete`: makes the selected cell `NULL`.
    fn set_null(&mut self, cx: &mut Context<Self>) {
        if let Some((row, column)) = self.selected.filter(|_| self.editable()) {
            self.set_cell(row, column, Cell::Null);
            cx.notify();
        }
    }

    fn copy_selected(&self, cx: &mut Context<Self>) {
        if let Some((row, column)) = self.selected {
            let text = self
                .cell(row, column)
                .map(Cell::to_text)
                .unwrap_or_default();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn move_selection(&mut self, rows: isize, columns: isize, cx: &mut Context<Self>) {
        let (row, column) = self.selected.unwrap_or((0, 0));
        let last_row = self.row_count().saturating_sub(1);
        let last_column = self.columns.len().saturating_sub(1);
        let row = row.saturating_add_signed(rows).min(last_row);
        let column = column.saturating_add_signed(columns).min(last_column);
        if self.row_count() > 0 && !self.columns.is_empty() {
            self.select(row, column);
        }
        cx.notify();
    }

    // ----- input ----------------------------------------------------------------------------

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if modifiers.platform {
            return false;
        }
        if modifiers.control && !modifiers.alt {
            match key {
                "enter" => {
                    self.submit(cx);
                    return true;
                }
                "f5" => {
                    self.reload(cx);
                    return true;
                }
                _ => {}
            }
        }
        if self.editing.is_some() {
            return self.edit_key(event, cx);
        }
        if self.filter_focused {
            return self.filter_key(event, cx);
        }
        if modifiers.control && !modifiers.alt {
            return match key {
                "c" => {
                    self.copy_selected(cx);
                    true
                }
                "delete" => {
                    self.delete_row(cx);
                    true
                }
                _ => false,
            };
        }
        if modifiers.alt {
            if key == "insert" {
                self.add_row(cx);
                return true;
            }
            return false;
        }
        match key {
            "up" => self.move_selection(-1, 0, cx),
            "down" => self.move_selection(1, 0, cx),
            "left" => self.move_selection(0, -1, cx),
            "right" | "tab" => self.move_selection(0, 1, cx),
            "pageup" => self.move_selection(-20, 0, cx),
            "pagedown" => self.move_selection(20, 0, cx),
            "home" => self.move_selection(0, isize::MIN / 2, cx),
            "end" => self.move_selection(0, isize::MAX / 2, cx),
            "enter" | "f2" => self.begin_edit(None, cx),
            "delete" => self.set_null(cx),
            "insert" => self.add_row(cx),
            "escape" => self.close(cx),
            _ => match &event.keystroke.key_char {
                Some(text) if !modifiers.control && !text.chars().any(char::is_control) => {
                    self.begin_edit(Some(text), cx);
                }
                _ => return false,
            },
        }
        true
    }

    fn edit_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        match event.keystroke.key.as_str() {
            "enter" => {
                self.commit_edit();
                cx.notify();
            }
            "escape" => {
                self.editing = None;
                cx.notify();
            }
            "tab" => {
                self.commit_edit();
                self.move_selection(0, 1, cx);
            }
            _ => {
                if let Some(edit) = &mut self.editing
                    && edit.field.handle_key(event, cx) != FieldKey::Ignored
                {
                    cx.notify();
                }
            }
        }
        true
    }

    fn filter_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        match event.keystroke.key.as_str() {
            "enter" => self.apply_filter(cx),
            "escape" => {
                self.filter_focused = false;
                cx.notify();
            }
            _ => {
                if self.filter.handle_key(event, cx) != FieldKey::Ignored {
                    cx.notify();
                }
            }
        }
        true
    }

    // ----- test access ----------------------------------------------------------------------

    /// What a cell shows, for the tests: `NULL`, `<default>` or its text.
    #[cfg(test)]
    pub(crate) fn shown(&self, row: usize, column: usize) -> String {
        match self.cell(row, column) {
            None => "<default>".to_owned(),
            Some(Cell::Null) => "NULL".to_owned(),
            Some(cell) => cell.to_text(),
        }
    }

    /// The column names, for the tests.
    #[cfg(test)]
    pub(crate) fn column_names(&self) -> Vec<String> {
        self.columns.clone()
    }

    /// The number of rows on the page and in new rows, for the tests.
    #[cfg(test)]
    pub(crate) fn shown_rows(&self) -> usize {
        self.row_count()
    }

    /// The total, for the tests.
    #[cfg(test)]
    pub(crate) fn total(&self) -> Option<u64> {
        self.total
    }

    /// The status line, for the tests.
    #[cfg(test)]
    pub(crate) fn status_text(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// The text of the status line as it is drawn, for the tests.
    #[cfg(test)]
    pub(crate) fn status_line_text(&self) -> String {
        self.status_line()
    }

    /// Whether the table can be edited, for the tests.
    #[cfg(test)]
    pub(crate) fn is_editable(&self) -> bool {
        self.editable()
    }

    /// Whether the first page is shown (not loading), for the tests.
    #[cfg(test)]
    pub(crate) fn is_ready(&self) -> bool {
        self.state == State::Ready
    }

    /// Selects a cell, for the tests.
    #[cfg(test)]
    pub(crate) fn select_cell(&mut self, row: usize, column: usize, cx: &mut Context<Self>) {
        self.select(row, column);
        cx.notify();
    }

    /// Types `text` into the selected cell and ends the edit, for the tests.
    #[cfg(test)]
    pub(crate) fn type_into_cell(&mut self, text: &str, cx: &mut Context<Self>) {
        self.begin_edit(Some(text), cx);
        self.commit_edit();
        cx.notify();
    }

    /// The actions of the toolbar, for the tests.
    #[cfg(test)]
    pub(crate) fn act(&mut self, action: &str, cx: &mut Context<Self>) {
        match action {
            "add" => self.add_row(cx),
            "delete" => self.delete_row(cx),
            "null" => self.set_null(cx),
            "revert" => self.revert(cx),
            "submit" => self.submit(cx),
            "reload" => self.reload(cx),
            "next" => self.go_to(self.offset + u64::from(PAGE_SIZE), cx),
            "close" => self.close(cx),
            "apply-filter" => self.apply_filter(cx),
            other => {
                if let Some(name) = other.strip_prefix("sort:")
                    && let Some(column) = self.columns.iter().position(|known| known == name)
                {
                    self.sort_by(column, cx);
                }
            }
        }
    }

    /// Goes to the page that starts at `offset`, for the tests.
    #[cfg(test)]
    pub(crate) fn go_to_for_test(&mut self, offset: u64, cx: &mut Context<Self>) {
        self.go_to(offset, cx);
    }

    /// Types a filter, for the tests.
    #[cfg(test)]
    pub(crate) fn set_filter(&mut self, text: &str) {
        self.filter = TextField::with_text(text);
    }

    // ----- drawing --------------------------------------------------------------------------

    fn button(
        &self,
        id: &'static str,
        label: &str,
        enabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let mut button = div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .h(px(22.0))
            .min_w(px(22.0))
            .px(px(6.0))
            .rounded(px(4.0))
            .child(SharedString::from(label.to_owned()));
        if enabled {
            button = button.hover(move |style| style.bg(hover)).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    action(this, cx);
                }),
            );
        } else {
            button = button.text_color(color(ui.menu_disabled_foreground));
        }
        button.into_any_element()
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let first = self.offset + 1;
        let last = self.offset + self.rows.len() as u64;
        let range = match (self.rows.is_empty(), self.total) {
            (true, _) => "0 rows".to_owned(),
            (false, Some(total)) => {
                format!(
                    "{}\u{2013}{} of {}",
                    grouped(first),
                    grouped(last),
                    grouped(total)
                )
            }
            (false, None) => format!("{}\u{2013}{}", grouped(first), grouped(last)),
        };
        let page = u64::from(PAGE_SIZE);
        let at_start = self.offset == 0;
        let at_end = self.total.is_some_and(|total| self.offset + page >= total)
            || (self.total.is_none() && self.rows.len() < PAGE_SIZE as usize);
        let editable = self.editable();
        let pending = self.pending_count() > 0;
        let separator = || {
            div()
                .w(px(1.0))
                .h(px(16.0))
                .mx(px(4.0))
                .bg(color(self.theme.ui.popup_border))
        };
        div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .h(px(30.0))
            .px(px(6.0))
            .gap(px(2.0))
            .child(self.button("table-first", "|<", !at_start, cx, |this, cx| {
                this.go_to(0, cx);
            }))
            .child(self.button("table-prev", "<", !at_start, cx, |this, cx| {
                this.go_to(this.offset.saturating_sub(u64::from(PAGE_SIZE)), cx);
            }))
            .child(
                div()
                    .px(px(6.0))
                    .text_color(color(ui.foreground))
                    .child(SharedString::from(range)),
            )
            .child(self.button("table-next", ">", !at_end, cx, |this, cx| {
                this.go_to(this.offset + u64::from(PAGE_SIZE), cx);
            }))
            .child(self.button(
                "table-last",
                ">|",
                !at_end && self.total.is_some(),
                cx,
                |this, cx| {
                    if let Some(offset) = this.last_offset() {
                        this.go_to(offset, cx);
                    }
                },
            ))
            .child(separator())
            .child(self.button("table-reload", "Reload", true, cx, |this, cx| {
                this.reload(cx);
            }))
            .child(separator())
            .child(self.button("table-add", "+", editable, cx, |this, cx| {
                this.add_row(cx);
            }))
            .child(
                self.button("table-delete", "\u{2212}", editable, cx, |this, cx| {
                    this.delete_row(cx);
                }),
            )
            .child(
                self.button("table-revert", "Revert", pending, cx, |this, cx| {
                    this.revert(cx);
                }),
            )
            .child(
                self.button("table-submit", "Submit", pending, cx, |this, cx| {
                    this.submit(cx);
                }),
            )
            .child(separator())
            .child(
                self.button("table-csv", "Export CSV", true, cx, |this, cx| {
                    cx.emit(TableEvent::Export {
                        source: this.source.clone(),
                        query: this.query(),
                    });
                }),
            )
            .child(div().flex_1())
            .child(
                div()
                    .px(px(6.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(SharedString::from(format!(
                        "{} \u{203a} {} \u{203a} {}",
                        self.source_name, self.schema, self.table
                    ))),
            )
            .child(
                self.button("table-close", "\u{00d7}", true, cx, |this, cx| {
                    this.close(cx);
                }),
            )
            .into_any_element()
    }

    fn filter_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let (before, after) = self.filter.split();
        let focused = self.filter_focused;
        let mut field = div()
            .id("table-filter")
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .h(px(24.0))
            .px(px(6.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(if focused {
                rgba(ui.tab_selected_underline.to_rgba_u32())
            } else {
                color(ui.popup_border)
            })
            .bg(color(ui.tree_background))
            .font_family("JetBrains Mono")
            .overflow_hidden()
            .whitespace_nowrap()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.commit_edit();
                    this.filter_focused = true;
                    cx.notify();
                }),
            );
        if self.filter.text().is_empty() && !focused {
            field = field.child(
                div()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("Filter: a WHERE condition, for example id > 10 AND name LIKE 'a%'"),
            );
        } else {
            field = field.child(SharedString::from(before));
            if focused {
                field = field.child(div().w(px(1.0)).h(px(14.0)).bg(color(ui.foreground)));
            }
            field = field.child(SharedString::from(after));
        }
        div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .px(px(8.0))
            .pb(px(4.0))
            .child(
                div()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("WHERE"),
            )
            .child(field)
            .into_any_element()
    }

    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let mut row = div()
            .flex()
            .flex_row()
            .flex_none()
            .h(px(ROW_HEIGHT + 2.0))
            .border_b_1()
            .border_color(color(ui.popup_border))
            .child(div().w(px(NUMBER_WIDTH)).flex_none());
        for (index, name) in self.columns.iter().enumerate() {
            let sorted = self
                .order
                .as_ref()
                .filter(|order| &order.column == name)
                .map(|order| {
                    if order.descending {
                        " \u{2193}"
                    } else {
                        " \u{2191}"
                    }
                })
                .unwrap_or_default();
            let key = self.key_names.contains(name);
            let mut head = div()
                .id(SharedString::from(format!("table-header-{index}")))
                .flex()
                .items_center()
                .flex_none()
                .w(px(COLUMN_WIDTH))
                .h_full()
                .px(px(6.0))
                .border_l_1()
                .border_color(color(ui.popup_border))
                .overflow_hidden()
                .whitespace_nowrap()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        this.sort_by(index, cx);
                    }),
                )
                .child(SharedString::from(format!("{name}{sorted}")));
            if key {
                head = head.font_weight(FontWeight::BOLD);
            }
            row = row.child(head);
        }
        row.into_any_element()
    }

    fn render_row(&self, row: usize, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let added = row >= self.rows.len();
        let removed = self.deleted.contains(&row);
        let accent = ui.tab_selected_underline.to_rgba_u32() & 0xFFFF_FF00;
        let mut line = div()
            .flex()
            .flex_row()
            .flex_none()
            .h(px(ROW_HEIGHT))
            .w_full()
            .child(
                div()
                    .flex_none()
                    .w(px(NUMBER_WIDTH))
                    .px(px(6.0))
                    .flex()
                    .justify_end()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(SharedString::from(if added {
                        "*".to_owned()
                    } else {
                        grouped(self.offset + row as u64 + 1)
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus, cx);
                            this.select(row, 0);
                            cx.notify();
                        }),
                    ),
            );
        if removed {
            line = line.bg(rgba(0xC628_2830));
        } else if added {
            line = line.bg(rgba(0x2E7D_3230));
        }
        for column in 0..self.columns.len() {
            let selected = self.selected == Some((row, column));
            let editing = self
                .editing
                .as_ref()
                .filter(|edit| edit.row == row && edit.column == column);
            let mut cell = div()
                .flex_none()
                .w(px(COLUMN_WIDTH))
                .h_full()
                .px(px(6.0))
                .flex()
                .items_center()
                .border_l_1()
                .border_color(color(ui.popup_border))
                .overflow_hidden()
                .whitespace_nowrap()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        this.select(row, column);
                        if event.click_count >= 2 {
                            this.begin_edit(None, cx);
                        }
                        cx.notify();
                    }),
                );
            if self.edits.contains_key(&(row, column)) {
                cell = cell.bg(rgba(accent | 0x38));
            }
            if selected {
                cell = cell.border_1().border_color(rgba(accent | 0xFF));
            }
            if removed {
                cell = cell.line_through();
            }
            cell = match (editing, self.cell(row, column)) {
                (Some(edit), _) => {
                    let (before, after) = edit.field.split();
                    cell.bg(color(ui.tree_background))
                        .font_family("JetBrains Mono")
                        .child(SharedString::from(before))
                        .child(div().w(px(1.0)).h(px(14.0)).bg(color(ui.foreground)))
                        .child(SharedString::from(after))
                }
                (None, Some(Cell::Null)) => cell
                    .text_color(color(ui.menu_disabled_foreground))
                    .italic()
                    .child("NULL"),
                (None, None) => cell
                    .text_color(color(ui.menu_disabled_foreground))
                    .italic()
                    .child("<default>"),
                (None, Some(value @ Cell::Binary(_))) => cell
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(SharedString::from(value.to_text())),
                (None, Some(Cell::Text(text))) => {
                    // A long text shows its first line; the whole is in the cell.
                    cell.child(SharedString::from(
                        text.lines().next().unwrap_or_default().to_owned(),
                    ))
                }
            };
            line = line.child(cell);
        }
        line.into_any_element()
    }

    fn status_line(&self) -> String {
        match (&self.state, &self.status) {
            (State::Failed(text), _) => text.clone(),
            (_, Some(status)) => status.clone(),
            (State::Loading, None) => "Loading\u{2026}".to_owned(),
            (State::Ready, None) if !self.is_view && self.details_read && !self.editable() => {
                "Read-only: the table has no primary key".to_owned()
            }
            (State::Ready, None) if self.is_view => "Read-only: a view".to_owned(),
            (State::Ready, None) => String::new(),
        }
    }
}

impl Render for TableView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.theme.ui.clone();
        let width = NUMBER_WIDTH + COLUMN_WIDTH * self.columns.len() as f32;
        let failed = matches!(self.state, State::Failed(_)) && self.columns.is_empty();
        let grid = if failed {
            div().flex_1().into_any_element()
        } else {
            let list = uniform_list(
                "table-rows",
                self.row_count(),
                cx.processor(|this: &mut TableView, range: Range<usize>, _, cx| {
                    range
                        .map(|row| this.render_row(row, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .flex_1();
            div()
                .id("table-grid")
                .flex_1()
                .min_h(px(0.0))
                .overflow_x_scroll()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .h_full()
                        .w(px(width.max(1.0)))
                        .min_w_full()
                        .child(self.header(cx))
                        .child(list),
                )
                .into_any_element()
        };
        let status = self.status_line();
        let status_error = matches!(self.state, State::Failed(_))
            || status.starts_with("Nothing was written")
            || status.starts_with("Export failed");
        div()
            .id("table-view")
            .size_full()
            .flex()
            .flex_col()
            .bg(color(ui.tree_background))
            .text_color(color(ui.tree_foreground))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if this.key_down(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(self.toolbar(cx))
            .child(self.filter_bar(cx))
            .child(grid)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .h(px(metrics::TREE_ROW_HEIGHT))
                    .px(px(8.0))
                    .border_t_1()
                    .border_color(color(ui.popup_border))
                    .text_color(if status_error {
                        rgba(0xD94F_4FFF)
                    } else {
                        color(ui.menu_disabled_foreground)
                    })
                    .child(SharedString::from(status)),
            )
    }
}
