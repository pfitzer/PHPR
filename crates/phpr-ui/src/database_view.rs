//! The content of the Database tool window: the data sources of the project as a tree down to the
//! columns, keys and indexes of a table, loaded lazily (`docs/parity/database.md`). The view holds
//! what was loaded; the window reads the database off the UI thread and hands the result back.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AnyElement, App, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    Pixels, Point, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window,
    div, px,
};
use phpr_db::{Column, DataSource, Index, Key, KeyKind, Kind, TableDetails, TableEntry, TableKind};

use crate::icons::{FileKind, SMALL_ICON_SIZE, icon};
use crate::metrics;
use crate::theme::Theme;
use crate::window::{NewTarget, color};

/// What is done to an object of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StructureAction {
    /// `Drop...`.
    Drop,
    /// `Truncate...`.
    Truncate,
    /// `Rename...`.
    Rename,
    /// `Copy Table to...`.
    Copy,
}

/// What the window is asked to read from a database.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum SchemaRequest {
    /// The schemas of a data source.
    Schemas {
        /// The id of the data source.
        source: String,
    },
    /// The tables and views of a schema.
    Tables {
        /// The id of the data source.
        source: String,
        /// The schema.
        schema: String,
    },
    /// The columns, keys and indexes of a table.
    Details {
        /// The id of the data source.
        source: String,
        /// The schema.
        schema: String,
        /// The table.
        table: String,
    },
}

/// What the view asks the window to do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum DatabaseEvent {
    /// The `+` was pressed: the menu to add a data source is wanted at this position.
    Add(Point<Pixels>),
    /// Edit the data source with this id (`F4`).
    Edit(String),
    /// Remove the data source with this id (`Delete`).
    Remove(String),
    /// A right click on a row (already selected).
    Menu {
        /// The id of the data source the row belongs to.
        id: String,
        /// The name of the row if it is not the data source itself.
        name: Option<String>,
        /// The object the row is, if it is a table, a view, a column or an index.
        object: Option<phpr_db::Object>,
        /// The schema, if the row is a schema or its `tables` folder.
        schema: Option<String>,
        /// Where the menu opens.
        position: Point<Pixels>,
    },
    /// Something has to be read from the database.
    Load(SchemaRequest),
    /// Show the DDL of a table or view (`Ctrl+Q`), or copy it.
    Ddl {
        /// The id of the data source.
        source: String,
        /// The schema.
        schema: String,
        /// The table or view.
        table: String,
        /// Whether it is a view.
        is_view: bool,
        /// Put it on the clipboard instead of showing it.
        copy: bool,
    },
    /// Compare the structure of a schema with another one (`Ctrl+D`).
    Compare {
        /// The id of the data source.
        source: String,
        /// The schema.
        schema: String,
    },
    /// Create a table in a schema, or a column or an index of a table (`Alt+Insert`).
    New {
        /// The id of the data source.
        source: String,
        /// The schema.
        schema: String,
        /// What.
        target: crate::window::NewTarget,
    },
    /// Change the structure of an object: `Delete` drops it, `Shift+F6` renames it.
    Structure {
        /// The id of the data source.
        source: String,
        /// What to do.
        action: StructureAction,
        /// To what.
        object: phpr_db::Object,
    },
    /// Open the SQL console of the data source with this id (`Ctrl+Shift+F10`).
    OpenConsole(String),
    /// Open a table or view in the table editor (`F4`, `Enter`, double click).
    OpenTable {
        /// The id of the data source.
        source: String,
        /// The schema.
        schema: String,
        /// The table or view.
        table: String,
        /// Whether it is a view.
        is_view: bool,
    },
}

/// The state of something that is read in the background.
#[derive(Debug, Clone)]
enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

/// One read of the database, for `Diagnostics`.
struct Reading {
    what: String,
    took: Duration,
    error: Option<String>,
}

/// What was read of one data source.
#[derive(Default)]
struct SourceTree {
    schemas: Option<Load<Vec<String>>>,
    tables: HashMap<String, Load<Vec<TableEntry>>>,
    details: HashMap<(String, String), Load<TableDetails>>,
}

/// What a row stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Source,
    Schema(String),
    Tables(String),
    Table {
        schema: String,
        table: String,
        is_view: bool,
    },
    Group,
    Column {
        schema: String,
        table: String,
        column: String,
    },
    Index {
        schema: String,
        table: String,
        index: String,
    },
    Leaf,
    Message,
}

/// How a row is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Glyph {
    Source,
    Folder,
    Table,
    View,
    Column,
    Key,
    Index,
    None,
}

impl Glyph {
    fn icon(self) -> Option<IconName> {
        Some(match self {
            Glyph::Source => IconName::Database,
            Glyph::Folder => IconName::Folder,
            Glyph::Table => IconName::Grid2x2,
            Glyph::View => IconName::Scan,
            Glyph::Column => IconName::Minus,
            Glyph::Key => IconName::Tag,
            Glyph::Index => IconName::Hash,
            Glyph::None => return None,
        })
    }
}

/// One visible line of the tree.
#[derive(Debug, Clone)]
struct Row {
    /// Unique in the tree.
    id: String,
    /// The id of the data source it belongs to.
    source: String,
    node: Node,
    depth: usize,
    label: String,
    detail: String,
    glyph: Glyph,
    expandable: bool,
    expanded: bool,
    /// A number after the name: how many schemas a data source shows.
    badge: String,
    /// A message row that reports a failure.
    error: bool,
}

/// The ids of rows are paths: the parts are joined by this character, which no name contains.
const SEPARATOR: char = '\u{1f}';

fn child_id(parent: &str, part: &str) -> String {
    format!("{parent}{SEPARATOR}{part}")
}

/// The Database view.
pub(crate) struct DatabaseView {
    theme: Theme,
    focus: FocusHandle,
    scroll: ScrollHandle,
    sources: Vec<DataSource>,
    selected: Option<String>,
    expanded: HashSet<String>,
    trees: HashMap<String, SourceTree>,
    /// When the reads that are on their way were asked for.
    asked: HashMap<SchemaRequest, Instant>,
    /// The reads of each data source, for `Diagnostics`.
    readings: HashMap<String, Vec<Reading>>,
}

impl EventEmitter<DatabaseEvent> for DatabaseView {}

impl Focusable for DatabaseView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// What a data source is, in one short line: `host:port` or the file.
fn detail(source: &DataSource) -> String {
    if source.kind == Kind::Sqlite {
        source.database.clone()
    } else {
        let mut text = format!("{}:{}", source.host, source.port);
        if !source.database.is_empty() {
            text.push('/');
            text.push_str(&source.database);
        }
        text
    }
}

fn column_detail(column: &Column) -> String {
    let mut text = column.data_type.clone();
    if column.primary_key {
        text.push_str("  PK");
    }
    if column.foreign_key {
        text.push_str("  FK");
    }
    if !column.nullable {
        text.push_str("  NOT NULL");
    }
    text
}

fn key_detail(key: &Key) -> String {
    let columns = key.columns.join(", ");
    match &key.kind {
        KeyKind::Primary => format!("({columns})"),
        KeyKind::Foreign { table, columns: to } => {
            format!("({columns}) \u{2192} {table} ({})", to.join(", "))
        }
    }
}

fn index_detail(index: &Index) -> String {
    let columns = index.columns.join(", ");
    if index.unique {
        format!("({columns})  UNIQUE")
    } else {
        format!("({columns})")
    }
}

impl DatabaseView {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Self>) -> DatabaseView {
        DatabaseView {
            theme,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            sources: Vec::new(),
            selected: None,
            expanded: HashSet::new(),
            trees: HashMap::new(),
            asked: HashMap::new(),
            readings: HashMap::new(),
        }
    }

    /// Takes the data sources of the project; the selection stays if its data source does.
    pub(crate) fn set_sources(&mut self, sources: Vec<DataSource>, cx: &mut Context<Self>) {
        self.trees
            .retain(|id, _| sources.iter().any(|source| &source.id == id));
        self.expanded.retain(|id| {
            let root = id.split(SEPARATOR).next().unwrap_or_default();
            sources.iter().any(|source| source.id == root)
        });
        self.sources = sources;
        self.keep_selection();
        cx.notify();
    }

    /// Keeps the selection on a row that is there, else on its data source, else on the first.
    fn keep_selection(&mut self) {
        let rows = self.rows();
        if let Some(selected) = &self.selected {
            if rows.iter().any(|row| &row.id == selected) {
                return;
            }
            let root = selected.split(SEPARATOR).next().unwrap_or_default();
            if rows.iter().any(|row| row.id == root) {
                self.selected = Some(root.to_owned());
                return;
            }
        }
        self.selected = self.sources.first().map(|source| source.id.clone());
    }

    /// Selects a data source.
    pub(crate) fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        self.select_row(id, cx);
    }

    fn select_row(&mut self, id: &str, cx: &mut Context<Self>) {
        self.selected = Some(id.to_owned());
        if let Some(at) = self.rows().iter().position(|row| row.id == id) {
            self.scroll.scroll_to_item(at);
        }
        cx.notify();
    }

    /// Reads a data source again: what was loaded is dropped and what is open is loaded anew.
    pub(crate) fn refresh(&mut self, source: &str, cx: &mut Context<Self>) {
        if self.trees.remove(source).is_some() {
            self.fill(source, cx);
        }
        self.keep_selection();
        cx.notify();
    }

    /// The names shown for the data sources, for the tests.
    #[cfg(test)]
    pub(crate) fn names(&self) -> Vec<String> {
        self.sources.iter().map(|s| s.name.clone()).collect()
    }

    /// The id of the selected data source, for the tests.
    #[cfg(test)]
    pub(crate) fn selected(&self) -> Option<&str> {
        self.selected
            .as_deref()
            .map(|id| id.split(SEPARATOR).next().unwrap_or_default())
    }

    /// The visible rows as indented labels, for the tests.
    #[cfg(test)]
    pub(crate) fn visible(&self) -> Vec<String> {
        self.rows()
            .iter()
            .map(|row| format!("{}{}", "  ".repeat(row.depth), row.label))
            .collect()
    }

    /// Selects the row with this label, for the tests.
    #[cfg(test)]
    pub(crate) fn select_label(&mut self, label: &str, cx: &mut Context<Self>) {
        if let Some(row) = self.rows().into_iter().find(|row| row.label == label) {
            self.select_row(&row.id, cx);
        }
    }

    /// The label of the selected row, for the tests.
    #[cfg(test)]
    pub(crate) fn selected_label(&self) -> Option<String> {
        self.rows()
            .into_iter()
            .find(|row| Some(&row.id) == self.selected.as_ref())
            .map(|row| row.label)
    }

    /// The badge of the row with this label, for the tests.
    #[cfg(test)]
    pub(crate) fn badge_of(&self, label: &str) -> Option<String> {
        self.rows()
            .into_iter()
            .find(|row| row.label == label)
            .map(|row| row.badge)
    }

    /// The detail text of the row with this label, for the tests.
    #[cfg(test)]
    pub(crate) fn detail_of(&self, label: &str) -> Option<String> {
        self.rows()
            .into_iter()
            .find(|row| row.label == label)
            .map(|row| row.detail)
    }

    /// `Enter` on the selected row: opens a table, else opens or closes the row, for the tests.
    #[cfg(test)]
    pub(crate) fn enter_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.selected_row()
            && !self.open_table(&row, cx)
        {
            self.toggle(&row.id, cx);
        }
    }

    /// `Right`, `Enter` or a double click on the selected row, for the tests.
    #[cfg(test)]
    pub(crate) fn toggle_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.clone() {
            self.toggle(&id, cx);
        }
    }

    // ----- the tree -------------------------------------------------------------------------

    /// All visible rows, top to bottom.
    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for source in &self.sources {
            self.source_rows(source, &mut rows);
        }
        rows
    }

    fn source_rows(&self, source: &DataSource, rows: &mut Vec<Row>) {
        let expanded = self.expanded.contains(&source.id);
        rows.push(Row {
            id: source.id.clone(),
            source: source.id.clone(),
            node: Node::Source,
            depth: 0,
            label: source.name.clone(),
            detail: format!("{}  {}", source.kind.label(), detail(source)),
            glyph: Glyph::Source,
            expandable: true,
            expanded,
            badge: match self
                .trees
                .get(&source.id)
                .and_then(|tree| tree.schemas.as_ref())
            {
                Some(Load::Ready(schemas)) => schemas.len().to_string(),
                _ => String::new(),
            },
            error: false,
        });
        if !expanded {
            return;
        }
        let tree = self.trees.get(&source.id);
        match tree.and_then(|tree| tree.schemas.as_ref()) {
            None | Some(Load::Loading) => rows.push(message(&source.id, 1, "Loading\u{2026}")),
            Some(Load::Failed(text)) => rows.push(failure(&source.id, 1, text)),
            Some(Load::Ready(schemas)) if schemas.is_empty() => {
                rows.push(message(&source.id, 1, "No schemas"));
            }
            Some(Load::Ready(schemas)) => {
                for schema in schemas {
                    self.schema_rows(source, schema, tree, rows);
                }
            }
        }
    }

    fn schema_rows(
        &self,
        source: &DataSource,
        schema: &str,
        tree: Option<&SourceTree>,
        rows: &mut Vec<Row>,
    ) {
        let id = child_id(&source.id, &format!("s:{schema}"));
        let expanded = self.expanded.contains(&id);
        rows.push(Row {
            id: id.clone(),
            source: source.id.clone(),
            node: Node::Schema(schema.to_owned()),
            depth: 1,
            label: schema.to_owned(),
            detail: String::new(),
            glyph: Glyph::Folder,
            expandable: true,
            expanded,
            badge: String::new(),
            error: false,
        });
        if !expanded {
            return;
        }
        let folder = child_id(&id, "tables");
        let loaded = tree.and_then(|tree| tree.tables.get(schema));
        let folder_expanded = self.expanded.contains(&folder);
        rows.push(Row {
            id: folder.clone(),
            source: source.id.clone(),
            node: Node::Tables(schema.to_owned()),
            depth: 2,
            label: "tables".to_owned(),
            detail: match loaded {
                Some(Load::Ready(tables)) => tables.len().to_string(),
                _ => String::new(),
            },
            glyph: Glyph::Folder,
            expandable: true,
            expanded: folder_expanded,
            badge: String::new(),
            error: false,
        });
        if !folder_expanded {
            return;
        }
        match loaded {
            None | Some(Load::Loading) => rows.push(message(&folder, 3, "Loading\u{2026}")),
            Some(Load::Failed(text)) => rows.push(failure(&folder, 3, text)),
            Some(Load::Ready(tables)) => {
                for table in tables {
                    self.table_rows(source, schema, table, &folder, tree, rows);
                }
            }
        }
    }

    fn table_rows(
        &self,
        source: &DataSource,
        schema: &str,
        table: &TableEntry,
        folder: &str,
        tree: Option<&SourceTree>,
        rows: &mut Vec<Row>,
    ) {
        let id = child_id(folder, &format!("t:{}", table.name));
        let expanded = self.expanded.contains(&id) && source.introspection.number() >= 2;
        rows.push(Row {
            id: id.clone(),
            source: source.id.clone(),
            node: Node::Table {
                schema: schema.to_owned(),
                table: table.name.clone(),
                is_view: table.kind == TableKind::View,
            },
            depth: 3,
            label: table.name.clone(),
            detail: String::new(),
            glyph: match table.kind {
                TableKind::Table => Glyph::Table,
                TableKind::View => Glyph::View,
            },
            // At level 1 only the names are read: a table has nothing below it.
            expandable: source.introspection.number() >= 2,
            expanded,
            badge: String::new(),
            error: false,
        });
        if !expanded {
            return;
        }
        let loaded =
            tree.and_then(|tree| tree.details.get(&(schema.to_owned(), table.name.clone())));
        match loaded {
            None | Some(Load::Loading) => rows.push(message(&id, 4, "Loading\u{2026}")),
            Some(Load::Failed(text)) => rows.push(failure(&id, 4, text)),
            Some(Load::Ready(details)) => {
                self.detail_rows(source, &id, (schema, &table.name), details, rows);
            }
        }
    }

    fn detail_rows(
        &self,
        source: &DataSource,
        table: &str,
        (schema_name, table_name): (&str, &str),
        details: &TableDetails,
        rows: &mut Vec<Row>,
    ) {
        let mut group = |name: &str,
                         glyph: Glyph,
                         leaves: Vec<(String, String)>,
                         node_of: &dyn Fn(&str) -> Node| {
            if leaves.is_empty() {
                return;
            }
            let id = child_id(table, name);
            let expanded = self.expanded.contains(&id);
            rows.push(Row {
                id: id.clone(),
                source: source.id.clone(),
                node: Node::Group,
                depth: 4,
                label: name.to_owned(),
                detail: leaves.len().to_string(),
                glyph: Glyph::Folder,
                expandable: true,
                expanded,
                badge: String::new(),
                error: false,
            });
            if expanded {
                for (label, detail) in leaves {
                    rows.push(Row {
                        id: child_id(&id, &label),
                        source: source.id.clone(),
                        node: node_of(&label),
                        depth: 5,
                        label,
                        detail,
                        glyph,
                        expandable: false,
                        expanded: false,
                        badge: String::new(),
                        error: false,
                    });
                }
            }
        };
        group(
            "columns",
            Glyph::Column,
            details
                .columns
                .iter()
                .map(|column| (column.name.clone(), column_detail(column)))
                .collect(),
            &|name| Node::Column {
                schema: schema_name.to_owned(),
                table: table_name.to_owned(),
                column: name.to_owned(),
            },
        );
        group(
            "keys",
            Glyph::Key,
            details
                .keys
                .iter()
                .map(|key| (key.name.clone(), key_detail(key)))
                .collect(),
            &|_| Node::Leaf,
        );
        group(
            "indexes",
            Glyph::Index,
            details
                .indexes
                .iter()
                .map(|index| (index.name.clone(), index_detail(index)))
                .collect(),
            &|name| Node::Index {
                schema: schema_name.to_owned(),
                table: table_name.to_owned(),
                index: name.to_owned(),
            },
        );
    }

    /// What has to be read before this row can show its children, if it is not there yet.
    fn request_of(&self, row: &Row) -> Option<SchemaRequest> {
        let tree = self.trees.get(&row.source);
        let source = row.source.clone();
        match &row.node {
            Node::Source => tree
                .is_none_or(|tree| tree.schemas.is_none())
                .then_some(SchemaRequest::Schemas { source }),
            Node::Tables(schema) => tree
                .is_none_or(|tree| !tree.tables.contains_key(schema))
                .then(|| SchemaRequest::Tables {
                    source,
                    schema: schema.clone(),
                }),
            Node::Table { schema, table, .. } => tree
                .is_none_or(|tree| !tree.details.contains_key(&(schema.clone(), table.clone())))
                .then(|| SchemaRequest::Details {
                    source,
                    schema: schema.clone(),
                    table: table.clone(),
                }),
            Node::Schema(_)
            | Node::Group
            | Node::Column { .. }
            | Node::Index { .. }
            | Node::Leaf
            | Node::Message => None,
        }
    }

    /// Asks for everything that is open but not read yet, below one data source.
    fn fill(&mut self, source: &str, cx: &mut Context<Self>) {
        // A request makes the next rows visible, which may need more: go on until none is left.
        loop {
            let wanted = self
                .rows()
                .iter()
                .filter(|row| row.source == source && row.expanded)
                .find_map(|row| self.request_of(row));
            let Some(request) = wanted else {
                return;
            };
            let tree = self.trees.entry(source.to_owned()).or_default();
            match &request {
                SchemaRequest::Schemas { .. } => tree.schemas = Some(Load::Loading),
                SchemaRequest::Tables { schema, .. } => {
                    tree.tables.insert(schema.clone(), Load::Loading);
                }
                SchemaRequest::Details { schema, table, .. } => {
                    tree.details
                        .insert((schema.clone(), table.clone()), Load::Loading);
                }
            }
            self.asked.insert(request.clone(), Instant::now());
            cx.emit(DatabaseEvent::Load(request));
        }
    }

    /// Notes how long a read took and whether it failed.
    fn record(&mut self, request: &SchemaRequest, source: &str, error: Option<String>) {
        let took = self
            .asked
            .remove(request)
            .map_or(Duration::ZERO, |started| started.elapsed());
        let what = match request {
            SchemaRequest::Schemas { .. } => "the schemas".to_owned(),
            SchemaRequest::Tables { schema, .. } => format!("the tables of {schema}"),
            SchemaRequest::Details { schema, table, .. } => {
                format!("the columns of {schema}.{table}")
            }
        };
        self.readings
            .entry(source.to_owned())
            .or_default()
            .push(Reading { what, took, error });
    }

    /// How the reads of a data source went (`Diagnostics | Introspection Statistics`).
    pub(crate) fn statistics(&self, source: &str) -> String {
        let Some(readings) = self.readings.get(source).filter(|list| !list.is_empty()) else {
            return "Nothing was read yet: open the data source in the tree".to_owned();
        };
        let total: Duration = readings.iter().map(|reading| reading.took).sum();
        let slowest = readings.iter().max_by_key(|reading| reading.took);
        let failed = readings
            .iter()
            .filter(|reading| reading.error.is_some())
            .count();
        let mut text = format!("{} reads in {} ms", readings.len(), total.as_millis());
        if let Some(slowest) = slowest {
            text.push_str(&format!(
                ", the slowest was {} ({} ms)",
                slowest.what,
                slowest.took.as_millis()
            ));
        }
        if failed > 0 {
            text.push_str(&format!(", {failed} failed"));
        }
        text
    }

    /// The reads of a data source that failed (`Diagnostics | Show Introspection Errors`).
    pub(crate) fn errors(&self, source: &str) -> Vec<String> {
        self.readings
            .get(source)
            .into_iter()
            .flatten()
            .filter_map(|reading| {
                reading
                    .error
                    .as_ref()
                    .map(|error| format!("{}: {error}", reading.what))
            })
            .collect()
    }

    /// Opens or closes a row that has children. A failed read is tried again.
    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(row) = self.rows().into_iter().find(|row| row.id == id) else {
            return;
        };
        if !row.expandable {
            return;
        }
        if row.expanded {
            self.expanded.remove(id);
            self.keep_selection_on(id);
        } else {
            self.expanded.insert(id.to_owned());
            self.forget_failure(&row);
            self.fill(&row.source, cx);
        }
        cx.notify();
    }

    /// After a row closed, a selection below it moves to the row.
    fn keep_selection_on(&mut self, closed: &str) {
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.starts_with(&format!("{closed}{SEPARATOR}")))
        {
            self.selected = Some(closed.to_owned());
        }
    }

    fn forget_failure(&mut self, row: &Row) {
        let Some(tree) = self.trees.get_mut(&row.source) else {
            return;
        };
        match &row.node {
            Node::Source if matches!(tree.schemas, Some(Load::Failed(_))) => tree.schemas = None,
            Node::Tables(schema) if matches!(tree.tables.get(schema), Some(Load::Failed(_))) => {
                tree.tables.remove(schema);
            }
            Node::Table { schema, table, .. } => {
                let key = (schema.clone(), table.clone());
                if matches!(tree.details.get(&key), Some(Load::Failed(_))) {
                    tree.details.remove(&key);
                }
            }
            _ => {}
        }
    }

    // ----- results --------------------------------------------------------------------------

    /// The schemas of a data source were read. Results nobody waits for any more are dropped.
    pub(crate) fn schemas_loaded(
        &mut self,
        source: &str,
        result: Result<Vec<String>, String>,
        cx: &mut Context<Self>,
    ) {
        let request = SchemaRequest::Schemas {
            source: source.to_owned(),
        };
        if let Some(tree) = self.trees.get_mut(source)
            && matches!(tree.schemas, Some(Load::Loading))
        {
            let error = result.as_ref().err().cloned();
            tree.schemas = Some(finish(result));
            self.record(&request, source, error);
            self.fill(source, cx);
            self.keep_selection();
            cx.notify();
        }
    }

    /// The tables of a schema were read.
    pub(crate) fn tables_loaded(
        &mut self,
        source: &str,
        schema: &str,
        result: Result<Vec<TableEntry>, String>,
        cx: &mut Context<Self>,
    ) {
        let request = SchemaRequest::Tables {
            source: source.to_owned(),
            schema: schema.to_owned(),
        };
        if let Some(tree) = self.trees.get_mut(source)
            && matches!(tree.tables.get(schema), Some(Load::Loading))
        {
            let error = result.as_ref().err().cloned();
            tree.tables.insert(schema.to_owned(), finish(result));
            self.record(&request, source, error);
            self.fill(source, cx);
            self.keep_selection();
            cx.notify();
        }
    }

    /// The columns, keys and indexes of a table were read.
    pub(crate) fn details_loaded(
        &mut self,
        source: &str,
        schema: &str,
        table: &str,
        result: Result<TableDetails, String>,
        cx: &mut Context<Self>,
    ) {
        let key = (schema.to_owned(), table.to_owned());
        let request = SchemaRequest::Details {
            source: source.to_owned(),
            schema: schema.to_owned(),
            table: table.to_owned(),
        };
        if let Some(tree) = self.trees.get_mut(source)
            && matches!(tree.details.get(&key), Some(Load::Loading))
        {
            let error = result.as_ref().err().cloned();
            tree.details.insert(key, finish(result));
            self.record(&request, source, error);
            cx.notify();
        }
    }

    // ----- input ----------------------------------------------------------------------------

    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let rows = self.rows();
        let at = self
            .selected
            .as_ref()
            .and_then(|id| rows.iter().position(|row| &row.id == id));
        let next = match (at, down) {
            (None, _) => 0,
            (Some(at), true) => (at + 1).min(rows.len().saturating_sub(1)),
            (Some(at), false) => at.saturating_sub(1),
        };
        if let Some(row) = rows.get(next) {
            self.select_row(&row.id, cx);
        }
    }

    /// `Right` opens a closed row, else goes to its first child.
    fn right(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(at) = self
            .selected
            .as_ref()
            .and_then(|id| rows.iter().position(|row| &row.id == id))
        else {
            return;
        };
        let row = &rows[at];
        if row.expandable && !row.expanded {
            self.toggle(&row.id.clone(), cx);
        } else if row.expanded
            && let Some(child) = rows.get(at + 1).filter(|next| next.depth > row.depth)
        {
            self.select_row(&child.id.clone(), cx);
        }
    }

    /// `Left` closes an open row, else goes to its parent.
    fn left(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(at) = self
            .selected
            .as_ref()
            .and_then(|id| rows.iter().position(|row| &row.id == id))
        else {
            return;
        };
        let row = &rows[at];
        if row.expanded {
            self.toggle(&row.id.clone(), cx);
        } else if let Some(parent) = rows[..at].iter().rev().find(|up| up.depth < row.depth) {
            self.select_row(&parent.id.clone(), cx);
        }
    }

    /// `Alt+Insert`: a new table in the schema of the selected row, a new column of a selected
    /// table.
    fn new_in_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(row) = self.selected_row() else {
            return false;
        };
        let (schema, target) = match &row.node {
            Node::Schema(schema) | Node::Tables(schema) => (schema.clone(), NewTarget::Table),
            Node::Table {
                schema,
                table,
                is_view: false,
            } => (schema.clone(), NewTarget::Column(table.clone())),
            _ => return false,
        };
        cx.emit(DatabaseEvent::New {
            source: row.source,
            schema,
            target,
        });
        true
    }

    /// Opens the row in the table editor if it is a table or a view. Returns whether it was.
    fn open_table(&mut self, row: &Row, cx: &mut Context<Self>) -> bool {
        let Node::Table {
            schema,
            table,
            is_view,
        } = &row.node
        else {
            return false;
        };
        cx.emit(DatabaseEvent::OpenTable {
            source: row.source.clone(),
            schema: schema.clone(),
            table: table.clone(),
            is_view: *is_view,
        });
        true
    }

    fn selected_row(&self) -> Option<Row> {
        let selected = self.selected.as_ref()?;
        self.rows().into_iter().find(|row| &row.id == selected)
    }

    /// `F4` edits a data source, `Enter` opens or closes, `Delete` removes a data source,
    /// `Ctrl+F5` reads again, `Ctrl+C` copies the name, the arrow keys move.
    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let modifiers = event.keystroke.modifiers;
        if modifiers.alt && !modifiers.control && event.keystroke.key == "insert" {
            return self.new_in_selection(cx);
        }
        if modifiers.alt || modifiers.platform {
            return false;
        }
        if modifiers.control && modifiers.shift && event.keystroke.key == "f10" {
            let Some(row) = self.selected_row() else {
                return false;
            };
            cx.emit(DatabaseEvent::OpenConsole(row.source));
            return true;
        }
        if modifiers.control {
            return match event.keystroke.key.as_str() {
                "f5" => {
                    let Some(row) = self.selected_row() else {
                        return false;
                    };
                    self.refresh(&row.source, cx);
                    true
                }
                "q" => {
                    let Some(row) = self.selected_row() else {
                        return false;
                    };
                    let Node::Table {
                        schema,
                        table,
                        is_view,
                    } = row.node
                    else {
                        return false;
                    };
                    cx.emit(DatabaseEvent::Ddl {
                        source: row.source,
                        schema,
                        table,
                        is_view,
                        copy: false,
                    });
                    true
                }
                "d" => {
                    let Some(row) = self.selected_row() else {
                        return false;
                    };
                    let Node::Schema(schema) = row.node else {
                        return false;
                    };
                    cx.emit(DatabaseEvent::Compare {
                        source: row.source,
                        schema,
                    });
                    true
                }
                "c" => {
                    let Some(row) = self.selected_row() else {
                        return false;
                    };
                    cx.write_to_clipboard(ClipboardItem::new_string(row.label));
                    true
                }
                _ => false,
            };
        }
        match event.keystroke.key.as_str() {
            "up" => self.step(false, cx),
            "down" => self.step(true, cx),
            "right" => self.right(cx),
            "left" => self.left(cx),
            "enter" => {
                let Some(row) = self.selected_row() else {
                    return false;
                };
                if !self.open_table(&row, cx) {
                    self.toggle(&row.id, cx);
                }
            }
            "f4" => {
                let Some(row) = self.selected_row() else {
                    return false;
                };
                match row.node {
                    Node::Source => cx.emit(DatabaseEvent::Edit(row.source)),
                    _ if self.open_table(&row, cx) => {}
                    _ => return false,
                }
            }
            "delete" => {
                let Some(row) = self.selected_row() else {
                    return false;
                };
                if row.node == Node::Source {
                    cx.emit(DatabaseEvent::Remove(row.source));
                } else if let Some(object) = object_of(&row.node) {
                    cx.emit(DatabaseEvent::Structure {
                        source: row.source,
                        action: StructureAction::Drop,
                        object,
                    });
                } else {
                    return false;
                }
            }
            "f6" if modifiers.shift => {
                let Some(row) = self.selected_row() else {
                    return false;
                };
                let Some(object) = object_of(&row.node) else {
                    return false;
                };
                cx.emit(DatabaseEvent::Structure {
                    source: row.source,
                    action: StructureAction::Rename,
                    object,
                });
            }
            _ => return false,
        }
        true
    }

    fn render_row(&self, row: &Row, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let dark = self.theme.dark;
        let selected = self.selected.as_deref() == Some(row.id.as_str());
        let on_selection = selected && focused;
        let muted = color(if on_selection {
            ui.selection_foreground
        } else {
            ui.menu_disabled_foreground
        });
        let tint = if on_selection {
            color(ui.selection_foreground)
        } else if row.error {
            color(ui.menu_disabled_foreground)
        } else {
            color(ui.tree_foreground)
        };
        let id = row.id.clone();
        let source = row.source.clone();
        let name =
            (row.node != Node::Source && row.node != Node::Message).then(|| row.label.clone());
        let object = object_of(&row.node);
        let schema = match &row.node {
            Node::Schema(schema) | Node::Tables(schema) => Some(schema.clone()),
            _ => None,
        };
        let toggle_id = row.id.clone();
        let chevron: AnyElement = if row.expandable {
            div()
                .flex_none()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        this.select_row(&toggle_id, cx);
                        this.toggle(&toggle_id, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(icon(
                    if row.expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    },
                    SMALL_ICON_SIZE,
                    muted,
                ))
                .into_any_element()
        } else {
            div()
                .size(px(SMALL_ICON_SIZE))
                .flex_none()
                .into_any_element()
        };
        let mut line = div()
            .id(SharedString::from(format!("database-row-{}", row.id)))
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(4.0))
            .h(px(metrics::TREE_ROW_HEIGHT))
            .pl(px(4.0 + 16.0 * row.depth as f32))
            .pr(px(8.0))
            .whitespace_nowrap()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener({
                    let id = id.clone();
                    move |this, event: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        this.select_row(&id, cx);
                        if event.click_count >= 2 {
                            let opened = this
                                .rows()
                                .into_iter()
                                .find(|row| row.id == id)
                                .is_some_and(|row| this.open_table(&row, cx));
                            if !opened {
                                this.toggle(&id, cx);
                            }
                        }
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.select_row(&id, cx);
                    cx.emit(DatabaseEvent::Menu {
                        id: source.clone(),
                        name: name.clone(),
                        object: object.clone(),
                        schema: schema.clone(),
                        position: event.position,
                    });
                }),
            )
            .child(chevron);
        if let Some(glyph) = row.glyph.icon() {
            let glyph_color = if on_selection {
                color(ui.selection_foreground)
            } else {
                FileKind::Folder.color(dark)
            };
            line = line.child(icon(glyph, SMALL_ICON_SIZE, glyph_color));
        }
        line = line
            .text_color(tint)
            .child(SharedString::from(row.label.clone()));
        if !row.badge.is_empty() {
            line = line.child(
                div()
                    .px(px(4.0))
                    .rounded(px(3.0))
                    .text_color(muted)
                    .child(SharedString::from(row.badge.clone())),
            );
        }
        if !row.detail.is_empty() {
            line = line.child(
                div()
                    .text_color(muted)
                    .child(SharedString::from(row.detail.clone())),
            );
        }
        if selected {
            line = if focused {
                line.bg(color(ui.selection_background))
            } else {
                line.bg(color(ui.hover_background))
            };
        }
        line.into_any_element()
    }
}

/// The object of the database a row is, if it is one the structure can be changed of.
fn object_of(node: &Node) -> Option<phpr_db::Object> {
    match node {
        Node::Table {
            schema,
            table,
            is_view: false,
        } => Some(phpr_db::Object::Table {
            schema: schema.clone(),
            table: table.clone(),
        }),
        Node::Table {
            schema,
            table,
            is_view: true,
        } => Some(phpr_db::Object::View {
            schema: schema.clone(),
            view: table.clone(),
        }),
        Node::Column {
            schema,
            table,
            column,
        } => Some(phpr_db::Object::Column {
            schema: schema.clone(),
            table: table.clone(),
            column: column.clone(),
        }),
        Node::Index {
            schema,
            table,
            index,
        } => Some(phpr_db::Object::Index {
            schema: schema.clone(),
            table: table.clone(),
            index: index.clone(),
        }),
        _ => None,
    }
}

fn message(parent: &str, depth: usize, text: &str) -> Row {
    Row {
        id: child_id(parent, "message"),
        source: parent
            .split(SEPARATOR)
            .next()
            .unwrap_or_default()
            .to_owned(),
        node: Node::Message,
        depth,
        label: text.to_owned(),
        detail: String::new(),
        glyph: Glyph::None,
        expandable: false,
        expanded: false,
        badge: String::new(),
        error: false,
    }
}

fn failure(parent: &str, depth: usize, text: &str) -> Row {
    Row {
        error: true,
        ..message(parent, depth, text)
    }
}

fn finish<T>(result: Result<T, String>) -> Load<T> {
    match result {
        Ok(value) => Load::Ready(value),
        Err(text) => Load::Failed(text),
    }
}

impl Render for DatabaseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.theme.ui.clone();
        let focused = self.focus.contains_focused(window, cx);
        let hover = color(ui.hover_background);
        let plus = div()
            .id("database-add")
            .flex()
            .items_center()
            .justify_center()
            .size(px(22.0))
            .rounded(px(4.0))
            .hover(move |style| style.bg(hover))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, event: &MouseDownEvent, _window, cx| {
                    cx.emit(DatabaseEvent::Add(event.position));
                }),
            )
            .child("+");
        let rows: Vec<AnyElement> = self
            .rows()
            .iter()
            .map(|row| self.render_row(row, focused, cx))
            .collect();
        let mut list = div()
            .id("database-rows")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col();
        if rows.is_empty() {
            list = list.child(
                div()
                    .px(px(8.0))
                    .py(px(6.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("Create a data source with +"),
            );
        }
        div()
            .id("database-view")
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
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .h(px(28.0))
                    .px(px(6.0))
                    .child(plus),
            )
            .child(list.children(rows))
    }
}
