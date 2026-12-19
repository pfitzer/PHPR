//! Moving table data in and out: export as CSV, TSV, JSON or SQL inserts, and import of a CSV file
//! in one transaction. Everything blocks (callers run it off the UI thread).

use std::io::Write;

use crate::data::{Cell, Change, TableQuery, apply_changes, quote, select_all_sql, stream_rows};
use crate::{DataSource, DbError, Password};

/// How data is written to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Comma separated values with a header line.
    Csv,
    /// Tab separated values with a header line.
    Tsv,
    /// A JSON array of objects; every value is a string, `NULL` is `null`.
    Json,
    /// `INSERT` statements for the table.
    SqlInserts,
}

impl Format {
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
            Some("sql") => Format::SqlInserts,
            _ => Format::Csv,
        }
    }

    /// A name for messages.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Format::Csv => "CSV",
            Format::Tsv => "TSV",
            Format::Json => "JSON",
            Format::SqlInserts => "SQL inserts",
        }
    }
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

fn sql_literal(cell: &Cell) -> String {
    match cell {
        // Binary data is not read (only its size), so it cannot be written.
        Cell::Null | Cell::Binary(_) => "NULL".to_owned(),
        Cell::Text(text) => format!("'{}'", text.replace('\'', "''")),
    }
}

/// Writes all rows the query matches in `format` and returns their number.
///
/// # Errors
/// If the table cannot be read or `out` cannot be written.
pub fn export(
    source: &DataSource,
    password: Option<&Password>,
    query: &TableQuery,
    format: Format,
    out: &mut dyn Write,
) -> Result<u64, DbError> {
    let sql = select_all_sql(source.kind, query);
    let out = std::cell::RefCell::new(out);
    let names = std::cell::RefCell::new(Vec::<String>::new());
    let mut count = 0_u64;
    let io_error = |err: std::io::Error| DbError::Query {
        message: format!("cannot write the file: {err}"),
    };
    let target = crate::data::table_ref(source.kind, &query.schema, &query.table);
    stream_rows(
        source,
        password,
        &sql,
        |found| {
            let mut out = out.borrow_mut();
            let result = match format {
                Format::Csv => {
                    let line: Vec<String> = found.iter().map(|name| csv_field(name)).collect();
                    writeln!(out, "{}", line.join(","))
                }
                Format::Tsv => {
                    let line: Vec<String> = found.iter().map(|name| tsv_field(name)).collect();
                    writeln!(out, "{}", line.join("\t"))
                }
                Format::Json => write!(out, "["),
                Format::SqlInserts => Ok(()),
            };
            *names.borrow_mut() = found;
            result.map_err(io_error)
        },
        |row| {
            let mut out = out.borrow_mut();
            let names = names.borrow();
            let result = match format {
                Format::Csv => {
                    let line: Vec<String> =
                        row.iter().map(|cell| csv_field(&cell.to_text())).collect();
                    writeln!(out, "{}", line.join(","))
                }
                Format::Tsv => {
                    let line: Vec<String> =
                        row.iter().map(|cell| tsv_field(&cell.to_text())).collect();
                    writeln!(out, "{}", line.join("\t"))
                }
                Format::Json => {
                    let fields: Vec<String> = names
                        .iter()
                        .zip(&row)
                        .map(|(name, cell)| {
                            let value = match cell {
                                Cell::Null => "null".to_owned(),
                                other => json_string(&other.to_text()),
                            };
                            format!("{}: {value}", json_string(name))
                        })
                        .collect();
                    let comma = if count == 0 { "\n" } else { ",\n" };
                    write!(out, "{comma}  {{{}}}", fields.join(", "))
                }
                Format::SqlInserts => {
                    let columns: Vec<String> =
                        names.iter().map(|name| quote(source.kind, name)).collect();
                    let values: Vec<String> = row.iter().map(sql_literal).collect();
                    writeln!(
                        out,
                        "INSERT INTO {target} ({}) VALUES ({});",
                        columns.join(", "),
                        values.join(", ")
                    )
                }
            };
            count += 1;
            result.map_err(io_error)
        },
    )?;
    if format == Format::Json {
        let mut out = out.borrow_mut();
        let end = if count == 0 { "]\n" } else { "\n]\n" };
        write!(out, "{end}").map_err(io_error)?;
    }
    Ok(count)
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
        assert_eq!(Format::of_file_name("dump.sql"), Format::SqlInserts);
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

    fn exported(source: &DataSource, format: Format) -> String {
        let mut out = Vec::new();
        export(source, None, &query(), format, &mut out).unwrap();
        String::from_utf8(out).unwrap()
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
            json.starts_with("[\n  {\"id\": \"1\", \"note\": \"plain\"},\n"),
            "{json}"
        );
        assert!(json.contains("{\"id\": \"3\", \"note\": null}"), "{json}");
        assert!(json.contains("\"note\": \"a, \\\"b\\\"\""), "{json}");
        assert!(json.ends_with("\n]\n"));
        let sql = exported(&source, Format::SqlInserts);
        assert!(
            sql.starts_with("INSERT INTO \"t\" (\"id\", \"note\") VALUES ('1', 'plain');\n"),
            "{sql}"
        );
        assert!(sql.contains("VALUES ('3', NULL);"), "{sql}");
        assert!(sql.contains("VALUES ('4', 'it''s');"), "{sql}");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn an_empty_table_is_an_empty_json_array() {
        let (path, source) = database("empty");
        let mut query = query();
        query.filter = "id > 100".to_owned();
        let mut out = Vec::new();
        assert_eq!(
            export(&source, None, &query, Format::Json, &mut out).unwrap(),
            0
        );
        assert_eq!(String::from_utf8(out).unwrap(), "[]\n");
        std::fs::remove_file(path).unwrap();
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
