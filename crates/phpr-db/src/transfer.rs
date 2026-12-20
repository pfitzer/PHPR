//! Moving table data in and out: export as CSV, TSV, JSON or SQL with options per format, and
//! import of a CSV file in one transaction. Everything blocks (callers run it off the UI thread).

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;

use crate::data::{
    Cell, Change, TableQuery, apply_changes, quote, select_all_sql, stream_rows, table_ref,
};
use crate::schema::{TableKind, ddl, table_details};
use crate::{DataSource, DbError, Kind, Password};

/// How many rows one multi-row `INSERT` holds at most.
const MULTI_ROW_BATCH: usize = 100;

/// How data is written to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// Comma separated values with a header line.
    Csv,
    /// Tab separated values with a header line.
    Tsv,
    /// A JSON array of objects or of arrays ([`JsonOptions`]).
    Json,
    /// SQL statements: `INSERT`s and/or the `CREATE TABLE` ([`SqlOptions`]).
    Sql,
}

impl Format {
    /// All formats in the order the export dialog lists them.
    pub const ALL: [Format; 4] = [Format::Csv, Format::Tsv, Format::Json, Format::Sql];

    /// The format a file name asks for by its extension (`.csv`, `.tsv`, `.json`, `.sql`); CSV for
    /// anything else.
    #[must_use]
    pub fn of_file_name(name: &str) -> Format {
        match name
            .rsplit('.')
            .next()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("tsv" | "tab") => Format::Tsv,
            Some("json") => Format::Json,
            Some("sql") => Format::Sql,
            _ => Format::Csv,
        }
    }

    /// A name for messages and the dialog.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Format::Csv => "CSV",
            Format::Tsv => "TSV",
            Format::Json => "JSON",
            Format::Sql => "SQL",
        }
    }

    /// The extension of a file in this format, without the dot.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Format::Csv => "csv",
            Format::Tsv => "tsv",
            Format::Json => "json",
            Format::Sql => "sql",
        }
    }
}

/// What a SQL export writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SqlOptions {
    /// `INSERT` statements with the data.
    pub inserts: bool,
    /// The `CREATE TABLE` statement (the structure, as the table's DDL).
    pub create_table: bool,
    /// `DROP TABLE IF EXISTS` before the `CREATE TABLE` (only with `create_table`).
    pub drop_table: bool,
    /// Name the columns in the `INSERT`.
    pub column_list: bool,
    /// One `INSERT` for up to 100 rows instead of one per row.
    pub multi_row: bool,
    /// Write the table name with its schema (`schema`.`table`).
    pub qualified_name: bool,
}

impl Default for SqlOptions {
    fn default() -> Self {
        SqlOptions {
            inserts: true,
            create_table: false,
            drop_table: false,
            column_list: true,
            multi_row: false,
            qualified_name: false,
        }
    }
}

/// What a JSON export writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonOptions {
    /// Every row is an array of values instead of an object with the column names.
    pub rows_as_arrays: bool,
    /// Numbers and booleans are written as such where the column type allows it; everything else
    /// (and every value if this is off) is a string. `NULL` is always `null`.
    pub typed_values: bool,
    /// One row per line and spaces after `:` and `,`; otherwise everything on one line.
    pub pretty: bool,
}

impl Default for JsonOptions {
    fn default() -> Self {
        JsonOptions {
            rows_as_arrays: false,
            typed_values: true,
            pretty: true,
        }
    }
}

/// The options of every format; the one of the chosen format counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExportOptions {
    /// For [`Format::Sql`].
    pub sql: SqlOptions,
    /// For [`Format::Json`].
    pub json: JsonOptions,
}

/// What a value of a column is written as where the type allows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Number,
    Bool,
    Text,
}

fn class_of(data_type: &str) -> Class {
    let lower = data_type.to_ascii_lowercase();
    let word = lower
        .split('(')
        .next()
        .and_then(|head| head.split_whitespace().next())
        .unwrap_or_default();
    match word {
        "bool" | "boolean" => Class::Bool,
        "int" | "integer" | "tinyint" | "smallint" | "mediumint" | "bigint" | "float"
        | "double" | "real" | "decimal" | "numeric" | "dec" | "fixed" => Class::Number,
        _ => Class::Text,
    }
}

/// Whether the text is a number as JSON (and SQL) writes it.
fn is_json_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut at = usize::from(bytes.first() == Some(&b'-'));
    let digits = |from: usize| {
        bytes[from..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    match bytes.get(at) {
        Some(b'0') => at += 1,
        Some(b'1'..=b'9') => at += digits(at),
        _ => return false,
    }
    if bytes.get(at) == Some(&b'.') {
        let fraction = digits(at + 1);
        if fraction == 0 {
            return false;
        }
        at += 1 + fraction;
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        at += 1;
        if matches!(bytes.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        let exponent = digits(at);
        if exponent == 0 {
            return false;
        }
        at += exponent;
    }
    at == bytes.len()
}

fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

fn tsv_field(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_value(cell: &Cell, class: Class, typed: bool) -> String {
    match cell {
        Cell::Null => "null".to_owned(),
        // Binary data is not read (only its size), so it cannot be written.
        Cell::Binary(_) => "null".to_owned(),
        Cell::Text(text) => match class {
            Class::Number if typed && is_json_number(text) => text.clone(),
            Class::Bool if typed && matches!(text.as_str(), "1" | "true") => "true".to_owned(),
            Class::Bool if typed && matches!(text.as_str(), "0" | "false") => "false".to_owned(),
            _ => json_string(text),
        },
    }
}

fn sql_literal(kind: Kind, cell: &Cell, class: Class) -> String {
    match cell {
        // Binary data is not read (only its size), so it cannot be written.
        Cell::Null | Cell::Binary(_) => "NULL".to_owned(),
        Cell::Text(text) => match class {
            Class::Number if is_json_number(text) => text.clone(),
            Class::Bool if matches!(text.as_str(), "0" | "1") => text.clone(),
            _ => {
                let escaped = text.replace('\'', "''");
                // MariaDB and MySQL read a backslash as an escape.
                let escaped = match kind {
                    Kind::MariaDb | Kind::MySql => escaped.replace('\\', "\\\\"),
                    Kind::Sqlite => escaped,
                };
                format!("'{escaped}'")
            }
        },
    }
}

fn io_error(err: std::io::Error) -> DbError {
    DbError::Query {
        message: format!("cannot write the file: {err}"),
    }
}

/// What the streaming of the rows needs to remember between the rows.
struct State<'a> {
    out: &'a mut dyn Write,
    names: Vec<String>,
    classes: Vec<Class>,
    /// `INSERT INTO t (a, b) VALUES`, once the columns are known.
    insert_head: String,
    count: u64,
    /// Rows in the open multi-row `INSERT`.
    batch: usize,
}

/// Writes all rows the query matches in `format` and returns their number (0 for a SQL export of
/// the structure only).
///
/// # Errors
/// If the table cannot be read or `out` cannot be written, or if a SQL export writes neither
/// `INSERT`s nor the `CREATE TABLE`.
pub fn export(
    source: &DataSource,
    password: Option<&Password>,
    query: &TableQuery,
    format: Format,
    options: &ExportOptions,
    out: &mut dyn Write,
) -> Result<u64, DbError> {
    let sql_options = options.sql;
    let json = options.json;
    let is_sql = format == Format::Sql;
    if is_sql && !sql_options.inserts && !sql_options.create_table {
        return Err(DbError::Invalid {
            message: "Choose INSERT statements, the CREATE TABLE statement or both".to_owned(),
        });
    }
    let wants_types =
        (format == Format::Json && json.typed_values) || (is_sql && sql_options.inserts);
    // A view or an unreadable table is written with strings only.
    let types: HashMap<String, Class> = if wants_types {
        table_details(source, password, &query.schema, &query.table)
            .map(|details| {
                details
                    .columns
                    .into_iter()
                    .map(|column| (column.name, class_of(&column.data_type)))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        HashMap::new()
    };
    let target = if sql_options.qualified_name {
        table_ref(source.kind, &query.schema, &query.table)
    } else {
        quote(source.kind, &query.table)
    };
    if is_sql && sql_options.create_table {
        let statement = ddl(
            source,
            password,
            &query.schema,
            &query.table,
            TableKind::Table,
        )?;
        if sql_options.drop_table {
            writeln!(out, "DROP TABLE IF EXISTS {target};").map_err(io_error)?;
        }
        writeln!(out, "{statement}").map_err(io_error)?;
        if sql_options.inserts {
            writeln!(out).map_err(io_error)?;
        }
    }
    if is_sql && !sql_options.inserts {
        return Ok(0);
    }
    let sql = select_all_sql(source.kind, query);
    let state = RefCell::new(State {
        out,
        names: Vec::new(),
        classes: Vec::new(),
        insert_head: String::new(),
        count: 0,
        batch: 0,
    });
    stream_rows(
        source,
        password,
        &sql,
        |found| {
            let mut state = state.borrow_mut();
            let result = match format {
                Format::Csv => {
                    let line: Vec<String> = found.iter().map(|name| csv_field(name)).collect();
                    writeln!(state.out, "{}", line.join(","))
                }
                Format::Tsv => {
                    let line: Vec<String> = found.iter().map(|name| tsv_field(name)).collect();
                    writeln!(state.out, "{}", line.join("\t"))
                }
                Format::Json => write!(state.out, "["),
                Format::Sql => Ok(()),
            };
            state.classes = found
                .iter()
                .map(|name| types.get(name).copied().unwrap_or(Class::Text))
                .collect();
            state.insert_head = if sql_options.column_list {
                let columns: Vec<String> =
                    found.iter().map(|name| quote(source.kind, name)).collect();
                format!("INSERT INTO {target} ({}) VALUES", columns.join(", "))
            } else {
                format!("INSERT INTO {target} VALUES")
            };
            state.names = found;
            result.map_err(io_error)
        },
        |row| {
            let mut state = state.borrow_mut();
            let state = &mut *state;
            let first = state.count == 0;
            let result = match format {
                Format::Csv => {
                    let line: Vec<String> =
                        row.iter().map(|cell| csv_field(&cell.to_text())).collect();
                    writeln!(state.out, "{}", line.join(","))
                }
                Format::Tsv => {
                    let line: Vec<String> =
                        row.iter().map(|cell| tsv_field(&cell.to_text())).collect();
                    writeln!(state.out, "{}", line.join("\t"))
                }
                Format::Json => {
                    let (colon, comma) = if json.pretty {
                        (": ", ", ")
                    } else {
                        (":", ",")
                    };
                    let values = row
                        .iter()
                        .zip(&state.classes)
                        .map(|(cell, class)| json_value(cell, *class, json.typed_values));
                    let item = if json.rows_as_arrays {
                        format!("[{}]", values.collect::<Vec<_>>().join(comma))
                    } else {
                        let fields: Vec<String> = state
                            .names
                            .iter()
                            .zip(values)
                            .map(|(name, value)| format!("{}{colon}{value}", json_string(name)))
                            .collect();
                        format!("{{{}}}", fields.join(comma))
                    };
                    match (json.pretty, first) {
                        (true, true) => write!(state.out, "\n  {item}"),
                        (true, false) => write!(state.out, ",\n  {item}"),
                        (false, true) => write!(state.out, "{item}"),
                        (false, false) => write!(state.out, ",{item}"),
                    }
                }
                Format::Sql => {
                    let values: Vec<String> = row
                        .iter()
                        .zip(&state.classes)
                        .map(|(cell, class)| sql_literal(source.kind, cell, *class))
                        .collect();
                    let tuple = format!("({})", values.join(", "));
                    if sql_options.multi_row {
                        let lead = if state.batch == 0 {
                            format!("{}\n  ", state.insert_head)
                        } else {
                            ",\n  ".to_owned()
                        };
                        state.batch += 1;
                        let closed = state.batch == MULTI_ROW_BATCH;
                        if closed {
                            state.batch = 0;
                        }
                        write!(
                            state.out,
                            "{lead}{tuple}{}",
                            if closed { ";\n" } else { "" }
                        )
                    } else {
                        writeln!(state.out, "{} {tuple};", state.insert_head)
                    }
                }
            };
            state.count += 1;
            result.map_err(io_error)
        },
    )?;
    let state = state.into_inner();
    match format {
        Format::Json => {
            let end = if state.count == 0 || !json.pretty {
                "]\n"
            } else {
                "\n]\n"
            };
            write!(state.out, "{end}").map_err(io_error)?;
        }
        Format::Sql if state.batch > 0 => {
            writeln!(state.out, ";").map_err(io_error)?;
        }
        _ => {}
    }
    Ok(state.count)
}

/// The rows of a CSV text (`delimiter` between fields; `"` quotes a field that holds the delimiter,
/// a quote (doubled) or a line break). A final empty line is not a row.
#[must_use]
pub fn parse_csv(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => {
                quoted = true;
                started = true;
            }
            c if c == delimiter => {
                row.push(std::mem::take(&mut field));
                started = true;
            }
            '\r' => {}
            '\n' => {
                if started || !field.is_empty() || !row.is_empty() {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                started = false;
            }
            c => {
                field.push(c);
                started = true;
            }
        }
    }
    if started || !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// Which column of the file goes to which column of the table: by the names of the header (case
/// does not matter), or by position without a header. Columns of the file that match nothing are
/// left out.
#[must_use]
pub fn map_columns(
    first_row: &[String],
    table_columns: &[String],
    has_header: bool,
) -> Vec<(usize, String)> {
    if has_header {
        first_row
            .iter()
            .enumerate()
            .filter_map(|(at, name)| {
                table_columns
                    .iter()
                    .find(|column| column.eq_ignore_ascii_case(name.trim()))
                    .map(|column| (at, column.clone()))
            })
            .collect()
    } else {
        table_columns
            .iter()
            .take(first_row.len())
            .enumerate()
            .map(|(at, column)| (at, column.clone()))
            .collect()
    }
}

/// Inserts the rows in one transaction: if one fails nothing is written. An empty field is `NULL`.
/// Returns the number of rows.
///
/// # Errors
/// If the table refuses a row (a constraint, a type) or the database cannot be written.
pub fn import_rows(
    source: &DataSource,
    password: Option<&Password>,
    schema: &str,
    table: &str,
    mapping: &[(usize, String)],
    rows: &[Vec<String>],
) -> Result<u64, DbError> {
    if mapping.is_empty() {
        return Err(DbError::Invalid {
            message: "No column of the file matches a column of the table".to_owned(),
        });
    }
    let changes: Vec<Change> = rows
        .iter()
        .map(|row| Change::Insert {
            values: mapping
                .iter()
                .map(|(at, column)| {
                    let value = row.get(*at).map_or("", String::as_str);
                    (
                        column.clone(),
                        if value.is_empty() {
                            Cell::Null
                        } else {
                            Cell::Text(value.to_owned())
                        },
                    )
                })
                .collect(),
        })
        .collect();
    apply_changes(source, password, schema, table, &changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_format_follows_the_file_extension() {
        assert_eq!(Format::of_file_name("a.CSV"), Format::Csv);
        assert_eq!(Format::of_file_name("a.tsv"), Format::Tsv);
        assert_eq!(Format::of_file_name("dump.json"), Format::Json);
        assert_eq!(Format::of_file_name("dump.sql"), Format::Sql);
        assert_eq!(Format::of_file_name("noextension"), Format::Csv);
    }

    #[test]
    fn csv_is_parsed_with_quotes_line_breaks_and_a_bom() {
        let text =
            "\u{feff}id,note\r\n1,plain\r\n2,\"a, \"\"b\"\"\"\r\n3,\"two\nlines\"\r\n4,\r\n\r\n";
        let rows = parse_csv(text, ',');
        assert_eq!(rows.len(), 5, "{rows:?}");
        assert_eq!(rows[0], ["id", "note"]);
        assert_eq!(rows[2], ["2", "a, \"b\""]);
        assert_eq!(rows[3], ["3", "two\nlines"]);
        assert_eq!(rows[4], ["4", ""]);
        assert!(parse_csv("", ',').is_empty());
        assert_eq!(parse_csv("a;b\n1;2", ';')[1], ["1", "2"]);
    }

    #[test]
    fn columns_are_mapped_by_name_or_by_position() {
        let table: Vec<String> = ["id", "Name", "age"].map(str::to_owned).to_vec();
        let header: Vec<String> = ["NAME", "extra", "id"].map(str::to_owned).to_vec();
        assert_eq!(
            map_columns(&header, &table, true),
            [(0, "Name".to_owned()), (2, "id".to_owned())]
        );
        let first: Vec<String> = ["1", "x"].map(str::to_owned).to_vec();
        assert_eq!(
            map_columns(&first, &table, false),
            [(0, "id".to_owned()), (1, "Name".to_owned())]
        );
    }

    fn database(name: &str) -> (std::path::PathBuf, DataSource) {
        let path = std::env::temp_dir().join(format!(
            "phpr transfer {name} {}.sqlite",
            std::process::id()
        ));
        std::fs::remove_file(&path).ok();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE t (id INTEGER PRIMARY KEY, note TEXT);
                 INSERT INTO t VALUES (1, 'plain'), (2, 'a, \"b\"'), (3, NULL), (4, 'it''s');",
            )
            .unwrap();
        let source = DataSource::sqlite("Test", path.to_str().unwrap());
        (path, source)
    }

    fn query() -> TableQuery {
        TableQuery {
            schema: "main".to_owned(),
            table: "t".to_owned(),
            ..TableQuery::default()
        }
    }

    fn exported_with(source: &DataSource, format: Format, options: &ExportOptions) -> String {
        let mut out = Vec::new();
        export(source, None, &query(), format, options, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    fn exported(source: &DataSource, format: Format) -> String {
        exported_with(source, format, &ExportOptions::default())
    }

    fn sql(options: SqlOptions) -> ExportOptions {
        ExportOptions {
            sql: options,
            ..ExportOptions::default()
        }
    }

    fn json(options: JsonOptions) -> ExportOptions {
        ExportOptions {
            json: options,
            ..ExportOptions::default()
        }
    }

    #[test]
    fn every_format_writes_the_rows() {
        let (path, source) = database("formats");
        assert_eq!(
            exported(&source, Format::Csv),
            "id,note\n1,plain\n2,\"a, \"\"b\"\"\"\n3,\n4,it's\n"
        );
        assert_eq!(
            exported(&source, Format::Tsv),
            "id\tnote\n1\tplain\n2\ta, \"b\"\n3\t\n4\tit's\n"
        );
        let json = exported(&source, Format::Json);
        assert!(
            json.starts_with("[\n  {\"id\": 1, \"note\": \"plain\"},\n"),
            "{json}"
        );
        assert!(json.contains("{\"id\": 3, \"note\": null}"), "{json}");
        assert!(json.contains("\"note\": \"a, \\\"b\\\"\""), "{json}");
        assert!(json.ends_with("\n]\n"));
        let sql = exported(&source, Format::Sql);
        assert!(
            sql.starts_with("INSERT INTO \"t\" (\"id\", \"note\") VALUES (1, 'plain');\n"),
            "{sql}"
        );
        assert!(sql.contains("VALUES (3, NULL);"), "{sql}");
        assert!(sql.contains("VALUES (4, 'it''s');"), "{sql}");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn an_empty_table_is_an_empty_json_array() {
        let (path, source) = database("empty");
        let mut query = query();
        query.filter = "id > 100".to_owned();
        let mut out = Vec::new();
        assert_eq!(
            export(
                &source,
                None,
                &query,
                Format::Json,
                &ExportOptions::default(),
                &mut out
            )
            .unwrap(),
            0
        );
        assert_eq!(String::from_utf8(out).unwrap(), "[]\n");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn json_options_decide_the_shape_and_the_types() {
        let (path, source) = database("json");
        let strings = exported_with(
            &source,
            Format::Json,
            &json(JsonOptions {
                typed_values: false,
                ..JsonOptions::default()
            }),
        );
        assert!(
            strings.contains("{\"id\": \"1\", \"note\": \"plain\"}"),
            "{strings}"
        );
        let compact = exported_with(
            &source,
            Format::Json,
            &json(JsonOptions {
                pretty: false,
                ..JsonOptions::default()
            }),
        );
        assert!(
            compact.starts_with("[{\"id\":1,\"note\":\"plain\"},{\"id\":2,"),
            "{compact}"
        );
        assert!(
            compact.ends_with("}]\n") && compact.lines().count() == 1,
            "{compact}"
        );
        let arrays = exported_with(
            &source,
            Format::Json,
            &json(JsonOptions {
                rows_as_arrays: true,
                ..JsonOptions::default()
            }),
        );
        assert!(
            arrays.starts_with("[\n  [1, \"plain\"],\n  [2, "),
            "{arrays}"
        );
        assert!(arrays.contains("  [3, null]"), "{arrays}");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn json_numbers_are_checked_before_they_are_written_bare() {
        for number in ["0", "-1", "12", "1.5", "-0.25", "1e5", "2.5E-3"] {
            assert!(is_json_number(number), "{number}");
        }
        for text in ["", "-", "01", "+1", ".5", "1.", "1e", "0x10", "NaN", "1 2"] {
            assert!(!is_json_number(text), "{text}");
        }
        assert_eq!(class_of("int(11) unsigned"), Class::Number);
        assert_eq!(class_of("DECIMAL(10,2)"), Class::Number);
        assert_eq!(class_of("boolean"), Class::Bool);
        assert_eq!(class_of("varchar(20)"), Class::Text);
        assert_eq!(
            json_value(&Cell::Text("1".to_owned()), Class::Bool, true),
            "true"
        );
        assert_eq!(
            json_value(&Cell::Text("007".to_owned()), Class::Number, true),
            "\"007\""
        );
    }

    #[test]
    fn sql_options_decide_what_is_written() {
        let (path, source) = database("sql");
        let only_data = exported_with(
            &source,
            Format::Sql,
            &sql(SqlOptions {
                column_list: false,
                ..SqlOptions::default()
            }),
        );
        assert!(
            only_data.starts_with("INSERT INTO \"t\" VALUES (1, 'plain');\n"),
            "{only_data}"
        );
        assert!(!only_data.contains("CREATE"));
        let structure = exported_with(
            &source,
            Format::Sql,
            &sql(SqlOptions {
                inserts: false,
                create_table: true,
                drop_table: true,
                ..SqlOptions::default()
            }),
        );
        assert!(
            structure.starts_with("DROP TABLE IF EXISTS \"t\";\nCREATE TABLE t"),
            "{structure}"
        );
        assert!(
            structure.trim_end().ends_with(';') && !structure.contains("INSERT"),
            "{structure}"
        );
        let both = exported_with(
            &source,
            Format::Sql,
            &sql(SqlOptions {
                create_table: true,
                ..SqlOptions::default()
            }),
        );
        assert!(both.starts_with("CREATE TABLE t"), "{both}");
        assert!(!both.contains("DROP"), "{both}");
        assert!(both.contains(";\n\nINSERT INTO"), "{both}");
        let multi = exported_with(
            &source,
            Format::Sql,
            &sql(SqlOptions {
                multi_row: true,
                ..SqlOptions::default()
            }),
        );
        assert_eq!(
            multi,
            "INSERT INTO \"t\" (\"id\", \"note\") VALUES\n  (1, 'plain'),\n  (2, 'a, \"b\"'),\n  (3, NULL),\n  (4, 'it''s');\n"
        );
        let qualified = exported_with(
            &source,
            Format::Sql,
            &sql(SqlOptions {
                qualified_name: true,
                ..SqlOptions::default()
            }),
        );
        assert!(
            qualified.starts_with("INSERT INTO \"t\" ("),
            "SQLite has no schema in the name: {qualified}"
        );
        let mut out = Vec::new();
        let nothing = SqlOptions {
            inserts: false,
            ..SqlOptions::default()
        };
        assert!(
            export(
                &source,
                None,
                &query(),
                Format::Sql,
                &sql(nothing),
                &mut out
            )
            .is_err()
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn multi_row_inserts_are_closed_every_hundred_rows() {
        let (path, source) = database("batch");
        let rows: Vec<String> = (10..260).map(|id| format!("({id}, 'n{id}')")).collect();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(&format!("INSERT INTO t VALUES {}", rows.join(", ")))
            .unwrap();
        let text = exported_with(
            &source,
            Format::Sql,
            &sql(SqlOptions {
                multi_row: true,
                ..SqlOptions::default()
            }),
        );
        assert_eq!(
            text.matches("INSERT INTO").count(),
            3,
            "254 rows, 100 per statement"
        );
        assert_eq!(text.matches(";\n").count(), 3);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_sql_export_restores_the_table_in_an_empty_database() {
        let (path, source) = database("restore");
        let dump = exported_with(
            &source,
            Format::Sql,
            &sql(SqlOptions {
                create_table: true,
                drop_table: true,
                multi_row: true,
                ..SqlOptions::default()
            }),
        );
        let target =
            std::env::temp_dir().join(format!("phpr restore {}.sqlite", std::process::id()));
        std::fs::remove_file(&target).ok();
        let rows = |file: &std::path::Path| -> Vec<(i64, Option<String>)> {
            let connection = rusqlite::Connection::open(file).unwrap();
            let mut statement = connection
                .prepare("SELECT id, note FROM t ORDER BY id")
                .unwrap();
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        rusqlite::Connection::open(&target)
            .unwrap()
            .execute_batch(&dump)
            .unwrap();
        assert_eq!(rows(&target), rows(&path));
        assert_eq!(rows(&target).len(), 4);
        // The dump can be run again over the restored table.
        rusqlite::Connection::open(&target)
            .unwrap()
            .execute_batch(&dump)
            .unwrap();
        assert_eq!(rows(&target), rows(&path));
        std::fs::remove_file(target).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn mysql_literals_escape_the_backslash() {
        let cell = Cell::Text("a\\b'c".to_owned());
        assert_eq!(sql_literal(Kind::MySql, &cell, Class::Text), "'a\\\\b''c'");
        assert_eq!(sql_literal(Kind::Sqlite, &cell, Class::Text), "'a\\b''c'");
    }

    #[test]
    fn what_is_exported_can_be_imported_again() {
        let (path, source) = database("roundtrip");
        let csv = exported(&source, Format::Csv);
        let rows = parse_csv(&csv, ',');
        let mapping = map_columns(&rows[0], &["id".to_owned(), "note".to_owned()], true);
        // Into a table of the same shape.
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE copy (id INTEGER PRIMARY KEY, note TEXT)")
            .unwrap();
        let written = import_rows(&source, None, "main", "copy", &mapping, &rows[1..]).unwrap();
        assert_eq!(written, 4);
        let back: Vec<(i64, Option<String>)> = {
            let connection = rusqlite::Connection::open(&path).unwrap();
            let mut statement = connection
                .prepare("SELECT id, note FROM copy ORDER BY id")
                .unwrap();
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        assert_eq!(
            back,
            [
                (1, Some("plain".to_owned())),
                (2, Some("a, \"b\"".to_owned())),
                (3, None),
                (4, Some("it's".to_owned())),
            ]
        );
        // A failing row writes nothing.
        let bad = vec![
            vec!["10".to_owned(), "ok".to_owned()],
            vec!["1".to_owned(), "duplicate key".to_owned()],
        ];
        assert!(import_rows(&source, None, "main", "copy", &mapping, &bad).is_err());
        let count: i64 = rusqlite::Connection::open(&path)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM copy", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 4);
        assert!(import_rows(&source, None, "main", "copy", &[], &bad).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
