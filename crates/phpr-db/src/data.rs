//! Table data: pages of rows with a filter and a sort order, the number of rows, changes applied
//! in one transaction and the export as CSV. Everything blocks (callers run it off the UI thread).

use std::io::Write;

use mysql::prelude::Queryable as _;

use crate::{DataSource, DbError, Kind, Password, connect_mysql};

/// What is read of a table: which rows and in which order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableQuery {
    /// The schema of the table (`main` for SQLite).
    pub schema: String,
    /// The table or view.
    pub table: String,
    /// The text of a `WHERE` clause without the keyword; empty for all rows.
    pub filter: String,
    /// The column to sort by.
    pub order: Option<Order>,
}

/// A sort order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    /// The column.
    pub column: String,
    /// Largest first.
    pub descending: bool,
}

/// The value of a cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    /// `NULL`.
    Null,
    /// Text, numbers and dates as the database writes them.
    Text(String),
    /// Binary data that is not text, with its size in bytes.
    Binary(usize),
}

impl Cell {
    /// The text of a cell as it is copied and exported: empty for `NULL`.
    #[must_use]
    pub fn to_text(&self) -> String {
        match self {
            Cell::Null => String::new(),
            Cell::Text(text) => text.clone(),
            Cell::Binary(size) => format!("<binary {size} bytes>"),
        }
    }
}

/// A page of rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    /// The column names.
    pub columns: Vec<String>,
    /// The rows, each with one cell per column.
    pub rows: Vec<Vec<Cell>>,
}

/// A change of a table, as the data editor collects them until `Submit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Sets columns of the row with this key.
    Update {
        /// The columns of the primary key and their values before the change.
        key: Vec<(String, Cell)>,
        /// The columns to change and their new values.
        set: Vec<(String, Cell)>,
    },
    /// Adds a row; columns that are not named get their default.
    Insert {
        /// The columns and their values.
        values: Vec<(String, Cell)>,
    },
    /// Removes the row with this key.
    Delete {
        /// The columns of the primary key and their values.
        key: Vec<(String, Cell)>,
    },
}

fn query_error(err: impl std::fmt::Display) -> DbError {
    DbError::Query {
        message: err.to_string(),
    }
}

/// A name as an identifier of the database: quoted, with the quote doubled.
pub(crate) fn quote(kind: Kind, name: &str) -> String {
    match kind {
        Kind::Sqlite => format!("\"{}\"", name.replace('"', "\"\"")),
        Kind::MariaDb | Kind::MySql => format!("`{}`", name.replace('`', "``")),
    }
}

pub(crate) fn table_ref(kind: Kind, schema: &str, table: &str) -> String {
    match kind {
        Kind::Sqlite => quote(kind, table),
        Kind::MariaDb | Kind::MySql => format!("{}.{}", quote(kind, schema), quote(kind, table)),
    }
}

/// `WHERE (filter)` and `ORDER BY column`, or nothing.
fn clauses(kind: Kind, query: &TableQuery) -> String {
    let mut sql = String::new();
    let filter = query.filter.trim();
    if !filter.is_empty() {
        sql.push_str(" WHERE (");
        sql.push_str(filter);
        sql.push(')');
    }
    if let Some(order) = &query.order {
        sql.push_str(" ORDER BY ");
        sql.push_str(&quote(kind, &order.column));
        if order.descending {
            sql.push_str(" DESC");
        }
    }
    sql
}

/// `SELECT *` with the filter and the order of the query, without paging.
pub(crate) fn select_all_sql(kind: Kind, query: &TableQuery) -> String {
    select_sql(kind, query, 0, None)
}

fn select_sql(kind: Kind, query: &TableQuery, offset: u64, limit: Option<u32>) -> String {
    let mut sql = format!(
        "SELECT * FROM {}{}",
        table_ref(kind, &query.schema, &query.table),
        clauses(kind, query)
    );
    if let Some(limit) = limit {
        sql.push_str(&format!(" LIMIT {limit} OFFSET {offset}"));
    }
    sql
}

fn open_sqlite(source: &DataSource, write: bool) -> Result<rusqlite::Connection, DbError> {
    let access = if write {
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    rusqlite::Connection::open_with_flags(
        &source.database,
        access | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(|err| DbError::Connect {
        message: err.to_string(),
    })
}

fn mysql_cell(value: &mysql::Value) -> Cell {
    match value {
        mysql::Value::NULL => Cell::Null,
        mysql::Value::Bytes(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => Cell::Text(text.to_owned()),
            Err(_) => Cell::Binary(bytes.len()),
        },
        other => Cell::Text(other.as_sql(true).trim_matches('\'').to_owned()),
    }
}

fn sqlite_cell(value: rusqlite::types::ValueRef<'_>) -> Cell {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Null => Cell::Null,
        ValueRef::Integer(number) => Cell::Text(number.to_string()),
        ValueRef::Real(number) => Cell::Text(number.to_string()),
        ValueRef::Text(bytes) => Cell::Text(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => Cell::Binary(bytes.len()),
    }
}

/// Feeds the rows of a query to `each`, one at a time, so that the whole table never is in memory.
pub(crate) fn stream_rows(
    source: &DataSource,
    password: Option<&Password>,
    sql: &str,
    mut columns: impl FnMut(Vec<String>) -> Result<(), DbError>,
    mut each: impl FnMut(Vec<Cell>) -> Result<(), DbError>,
) -> Result<(), DbError> {
    source.validate()?;
    match source.kind {
        Kind::Sqlite => {
            let connection = open_sqlite(source, false)?;
            let mut statement = connection.prepare(sql).map_err(query_error)?;
            columns(statement.column_names().map(str::to_owned).collect())?;
            let count = statement.column_count();
            let mut rows = statement.query([]).map_err(query_error)?;
            while let Some(row) = rows.next().map_err(query_error)? {
                let mut cells = Vec::with_capacity(count);
                for index in 0..count {
                    cells.push(sqlite_cell(row.get_ref(index).map_err(query_error)?));
                }
                each(cells)?;
            }
        }
        Kind::MariaDb | Kind::MySql => {
            let mut connection = connect_mysql(source, password)?;
            let mut result = connection.query_iter(sql).map_err(query_error)?;
            columns(
                result
                    .columns()
                    .as_ref()
                    .iter()
                    .map(|column| column.name_str().into_owned())
                    .collect(),
            )?;
            for row in result.by_ref() {
                let row = row.map_err(query_error)?;
                each(
                    (0..row.len())
                        .map(|index| row.as_ref(index).map_or(Cell::Null, mysql_cell))
                        .collect(),
                )?;
            }
        }
    }
    Ok(())
}

/// Reads `limit` rows from `offset` on.
///
/// # Errors
/// If the table cannot be read, for example because the filter is not valid SQL.
pub fn read_page(
    source: &DataSource,
    password: Option<&Password>,
    query: &TableQuery,
    offset: u64,
    limit: u32,
) -> Result<Page, DbError> {
    let sql = select_sql(source.kind, query, offset, Some(limit));
    let mut page = Page::default();
    let names = std::cell::RefCell::new(Vec::new());
    let rows = std::cell::RefCell::new(Vec::new());
    stream_rows(
        source,
        password,
        &sql,
        |found| {
            *names.borrow_mut() = found;
            Ok(())
        },
        |row| {
            rows.borrow_mut().push(row);
            Ok(())
        },
    )?;
    page.columns = names.into_inner();
    page.rows = rows.into_inner();
    Ok(page)
}

/// The number of rows the query matches (without paging).
///
/// # Errors
/// If the table cannot be read.
pub fn count_rows(
    source: &DataSource,
    password: Option<&Password>,
    query: &TableQuery,
) -> Result<u64, DbError> {
    let sql = format!(
        "SELECT COUNT(*) FROM {}{}",
        table_ref(source.kind, &query.schema, &query.table),
        // The order does not change the count and a view may not allow it.
        clauses(
            source.kind,
            &TableQuery {
                order: None,
                ..query.clone()
            }
        )
    );
    let mut count = 0_u64;
    stream_rows(
        source,
        password,
        &sql,
        |_| Ok(()),
        |row| {
            count = match row.first() {
                Some(Cell::Text(text)) => text.parse().unwrap_or(0),
                _ => 0,
            };
            Ok(())
        },
    )?;
    Ok(count)
}

/// One field of a CSV file: quoted when it holds the separator, a quote or a line break.
fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// Writes all rows the query matches as CSV (a header line, `NULL` as an empty field) and returns
/// their number.
///
/// # Errors
/// If the table cannot be read or `out` cannot be written.
pub fn export_csv(
    source: &DataSource,
    password: Option<&Password>,
    query: &TableQuery,
    out: &mut dyn Write,
) -> Result<u64, DbError> {
    let sql = select_sql(source.kind, query, 0, None);
    let out = std::cell::RefCell::new(out);
    let mut count = 0_u64;
    let io_error = |err: std::io::Error| DbError::Query {
        message: format!("cannot write the file: {err}"),
    };
    stream_rows(
        source,
        password,
        &sql,
        |names| {
            let line: Vec<String> = names.iter().map(|name| csv_field(name)).collect();
            writeln!(out.borrow_mut(), "{}", line.join(",")).map_err(io_error)
        },
        |row| {
            let line: Vec<String> = row.iter().map(|cell| csv_field(&cell.to_text())).collect();
            count += 1;
            writeln!(out.borrow_mut(), "{}", line.join(",")).map_err(io_error)
        },
    )?;
    Ok(count)
}

/// The statement of a change and its values.
fn statement(kind: Kind, schema: &str, table: &str, change: &Change) -> (String, Vec<Cell>) {
    let target = table_ref(kind, schema, table);
    let mut values = Vec::new();
    let sql = match change {
        Change::Update { key, set } => {
            let assignments: Vec<String> = set
                .iter()
                .map(|(column, value)| {
                    values.push(value.clone());
                    format!("{} = ?", quote(kind, column))
                })
                .collect();
            format!(
                "UPDATE {target} SET {} WHERE {}",
                assignments.join(", "),
                key_condition(kind, key, &mut values)
            )
        }
        Change::Insert { values: columns } if columns.is_empty() => match kind {
            Kind::Sqlite => format!("INSERT INTO {target} DEFAULT VALUES"),
            Kind::MariaDb | Kind::MySql => format!("INSERT INTO {target} () VALUES ()"),
        },
        Change::Insert { values: columns } => {
            let names: Vec<String> = columns
                .iter()
                .map(|(column, value)| {
                    values.push(value.clone());
                    quote(kind, column)
                })
                .collect();
            let marks = vec!["?"; names.len()].join(", ");
            format!(
                "INSERT INTO {target} ({}) VALUES ({marks})",
                names.join(", ")
            )
        }
        Change::Delete { key } => format!(
            "DELETE FROM {target} WHERE {}",
            key_condition(kind, key, &mut values)
        ),
    };
    (sql, values)
}

/// `a = ? AND b IS NULL`, pushing the values that need a mark.
fn key_condition(kind: Kind, key: &[(String, Cell)], values: &mut Vec<Cell>) -> String {
    key.iter()
        .map(|(column, value)| {
            if *value == Cell::Null {
                format!("{} IS NULL", quote(kind, column))
            } else {
                values.push(value.clone());
                format!("{} = ?", quote(kind, column))
            }
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// Refuses changes that could touch the wrong rows or binary data.
fn check(changes: &[Change]) -> Result<(), DbError> {
    let invalid = |message: &str| DbError::Invalid {
        message: message.to_owned(),
    };
    for change in changes {
        let (key, cells): (&[(String, Cell)], Vec<&Cell>) = match change {
            Change::Update { key, set } => (key, set.iter().map(|(_, cell)| cell).collect()),
            Change::Insert { values } => (&[], values.iter().map(|(_, cell)| cell).collect()),
            Change::Delete { key } => (key, Vec::new()),
        };
        if !matches!(change, Change::Insert { .. }) && key.is_empty() {
            return Err(invalid(
                "The table has no primary key, its rows cannot be changed",
            ));
        }
        if let Change::Update { set, .. } = change
            && set.is_empty()
        {
            return Err(invalid("A change without a column"));
        }
        if key
            .iter()
            .map(|(_, cell)| cell)
            .chain(cells)
            .any(|cell| matches!(cell, Cell::Binary(_)))
        {
            return Err(invalid("Binary data cannot be edited"));
        }
    }
    Ok(())
}

/// Applies the changes in one transaction: if one fails, nothing is written. A change of an
/// existing row that finds no row (it was removed meanwhile) fails too. Returns the number of
/// changed rows.
///
/// # Errors
/// If a change is not valid, the server refuses it (a constraint, a type) or the database cannot
/// be written.
pub fn apply_changes(
    source: &DataSource,
    password: Option<&Password>,
    schema: &str,
    table: &str,
    changes: &[Change],
) -> Result<u64, DbError> {
    source.validate()?;
    check(changes)?;
    let statements: Vec<(String, Vec<Cell>, bool)> = changes
        .iter()
        .map(|change| {
            let (sql, values) = statement(source.kind, schema, table, change);
            (sql, values, !matches!(change, Change::Insert { .. }))
        })
        .collect();
    match source.kind {
        Kind::Sqlite => {
            let mut connection = open_sqlite(source, true)?;
            let transaction = connection.transaction().map_err(query_error)?;
            let mut total = 0_u64;
            for (sql, values, existing) in &statements {
                let params = values.iter().map(|cell| match cell {
                    Cell::Text(text) => rusqlite::types::Value::Text(text.clone()),
                    _ => rusqlite::types::Value::Null,
                });
                let affected = transaction
                    .execute(sql, rusqlite::params_from_iter(params))
                    .map_err(query_error)?;
                if *existing && affected != 1 {
                    return Err(stale());
                }
                total += affected as u64;
            }
            transaction.commit().map_err(query_error)?;
            Ok(total)
        }
        Kind::MariaDb | Kind::MySql => {
            let mut connection = connect_mysql(source, password)?;
            let mut transaction = connection
                .start_transaction(mysql::TxOpts::default())
                .map_err(query_error)?;
            let mut total = 0_u64;
            for (sql, values, _) in &statements {
                let params: Vec<mysql::Value> = values
                    .iter()
                    .map(|cell| match cell {
                        Cell::Text(text) => mysql::Value::Bytes(text.clone().into_bytes()),
                        _ => mysql::Value::NULL,
                    })
                    .collect();
                transaction.exec_drop(sql, params).map_err(query_error)?;
                let affected = transaction.affected_rows();
                // An update to the same values affects no row; more than one is a wrong key.
                if affected > 1 {
                    return Err(stale());
                }
                total += affected;
            }
            transaction.commit().map_err(query_error)?;
            Ok(total)
        }
    }
}

fn stale() -> DbError {
    DbError::Query {
        message: "The row was changed or removed meanwhile, or its key is not unique".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database(name: &str, sql: &str) -> (std::path::PathBuf, DataSource) {
        let path =
            std::env::temp_dir().join(format!("phpr data {name} {}.sqlite", std::process::id()));
        std::fs::remove_file(&path).ok();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
        let source = DataSource::sqlite("Test", path.to_str().unwrap());
        (path, source)
    }

    fn people() -> String {
        let mut sql = String::from(
            "CREATE TABLE person (id INTEGER PRIMARY KEY, name TEXT NOT NULL, age INTEGER, photo BLOB);",
        );
        for id in 1..=25 {
            sql.push_str(&format!(
                "INSERT INTO person (id, name, age) VALUES ({id}, 'Person {id:02}', {});",
                if id % 5 == 0 {
                    "NULL".to_owned()
                } else {
                    (20 + id).to_string()
                }
            ));
        }
        sql.push_str("UPDATE person SET photo = x'0001ff' WHERE id = 1;");
        sql
    }

    fn query() -> TableQuery {
        TableQuery {
            schema: "main".to_owned(),
            table: "person".to_owned(),
            ..TableQuery::default()
        }
    }

    fn text(value: &str) -> Cell {
        Cell::Text(value.to_owned())
    }

    #[test]
    fn a_page_has_the_columns_and_the_rows_from_the_offset() {
        let (path, source) = database("page", &people());
        let page = read_page(&source, None, &query(), 10, 5).unwrap();
        assert_eq!(page.columns, ["id", "name", "age", "photo"]);
        assert_eq!(page.rows.len(), 5);
        assert_eq!(page.rows[0][0], text("11"));
        assert_eq!(page.rows[0][1], text("Person 11"));
        assert_eq!(count_rows(&source, None, &query()).unwrap(), 25);
        let last = read_page(&source, None, &query(), 20, 100).unwrap();
        assert_eq!(last.rows.len(), 5, "the last page is short");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn null_text_and_binary_cells_are_told_apart() {
        let (path, source) = database("cells", &people());
        let page = read_page(&source, None, &query(), 0, 5).unwrap();
        assert_eq!(page.rows[0][3], Cell::Binary(3));
        assert_eq!(page.rows[1][3], Cell::Null);
        assert_eq!(page.rows[4][2], Cell::Null, "id 5 has no age");
        assert_eq!(Cell::Null.to_text(), "");
        assert_eq!(Cell::Binary(3).to_text(), "<binary 3 bytes>");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_filter_and_the_order_apply_to_the_page_and_the_count() {
        let (path, source) = database("filter", &people());
        let mut wanted = query();
        wanted.filter = "age > 40 OR name = 'Person 01'".to_owned();
        wanted.order = Some(Order {
            column: "name".to_owned(),
            descending: true,
        });
        let page = read_page(&source, None, &wanted, 0, 100).unwrap();
        let names: Vec<_> = page.rows.iter().map(|row| row[1].to_text()).collect();
        assert_eq!(names.first().map(String::as_str), Some("Person 24"));
        assert_eq!(names.last().map(String::as_str), Some("Person 01"));
        assert_eq!(
            count_rows(&source, None, &wanted).unwrap(),
            page.rows.len() as u64
        );
        // Not valid SQL is the database's error, not a panic.
        wanted.filter = "age >".to_owned();
        assert!(matches!(
            read_page(&source, None, &wanted, 0, 10),
            Err(DbError::Query { .. })
        ));
        // A column name with a quote cannot break out of the statement.
        let mut tricky = query();
        tricky.order = Some(Order {
            column: "id\"; DROP TABLE person; --".to_owned(),
            descending: false,
        });
        // SQLite takes an unknown quoted name as a string: no error, but nothing was injected.
        read_page(&source, None, &tricky, 0, 10).ok();
        assert_eq!(count_rows(&source, None, &query()).unwrap(), 25);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn changes_are_written_in_one_transaction() {
        let (path, source) = database("changes", &people());
        let written = apply_changes(
            &source,
            None,
            "main",
            "person",
            &[
                Change::Update {
                    key: vec![("id".to_owned(), text("2"))],
                    set: vec![
                        ("name".to_owned(), text("Renamed")),
                        ("age".to_owned(), Cell::Null),
                    ],
                },
                Change::Insert {
                    values: vec![
                        ("id".to_owned(), text("100")),
                        ("name".to_owned(), text("New")),
                    ],
                },
                Change::Delete {
                    key: vec![("id".to_owned(), text("3"))],
                },
            ],
        )
        .unwrap();
        assert_eq!(written, 3);
        let page = read_page(&source, None, &query(), 0, 100).unwrap();
        assert_eq!(page.rows[1][1], text("Renamed"));
        assert_eq!(page.rows[1][2], Cell::Null);
        assert!(!page.rows.iter().any(|row| row[0] == text("3")));
        assert_eq!(page.rows.last().unwrap()[1], text("New"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_failing_change_leaves_nothing_half_written() {
        let (path, source) = database("rollback", &people());
        let result = apply_changes(
            &source,
            None,
            "main",
            "person",
            &[
                Change::Update {
                    key: vec![("id".to_owned(), text("2"))],
                    set: vec![("name".to_owned(), text("Changed"))],
                },
                // The name must not be NULL.
                Change::Insert {
                    values: vec![
                        ("id".to_owned(), text("200")),
                        ("name".to_owned(), Cell::Null),
                    ],
                },
            ],
        );
        assert!(matches!(result, Err(DbError::Query { .. })));
        let page = read_page(&source, None, &query(), 1, 1).unwrap();
        assert_eq!(
            page.rows[0][1],
            text("Person 02"),
            "the first change was rolled back"
        );
        assert_eq!(count_rows(&source, None, &query()).unwrap(), 25);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_row_that_is_gone_fails_the_whole_submit() {
        let (path, source) = database("gone", &people());
        let result = apply_changes(
            &source,
            None,
            "main",
            "person",
            &[
                Change::Insert {
                    values: vec![
                        ("id".to_owned(), text("300")),
                        ("name".to_owned(), text("X")),
                    ],
                },
                Change::Delete {
                    key: vec![("id".to_owned(), text("999"))],
                },
            ],
        );
        assert!(result.is_err());
        assert_eq!(count_rows(&source, None, &query()).unwrap(), 25);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn changes_without_a_key_or_with_binary_data_are_refused() {
        let (path, source) = database("refused", &people());
        for change in [
            Change::Delete { key: Vec::new() },
            Change::Update {
                key: vec![("id".to_owned(), text("1"))],
                set: vec![("photo".to_owned(), Cell::Binary(3))],
            },
            Change::Update {
                key: vec![("id".to_owned(), text("1"))],
                set: Vec::new(),
            },
        ] {
            assert!(matches!(
                apply_changes(&source, None, "main", "person", &[change]),
                Err(DbError::Invalid { .. })
            ));
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_csv_has_a_header_quotes_where_needed_and_empty_nulls() {
        let (path, source) = database(
            "csv",
            "CREATE TABLE t (id INTEGER PRIMARY KEY, note TEXT);
             INSERT INTO t VALUES (1, 'plain'), (2, 'a, \"b\"'), (3, NULL), (4, 'two
lines');",
        );
        let mut out = Vec::new();
        let wanted = TableQuery {
            schema: "main".to_owned(),
            table: "t".to_owned(),
            ..TableQuery::default()
        };
        assert_eq!(export_csv(&source, None, &wanted, &mut out).unwrap(), 4);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "id,note\n1,plain\n2,\"a, \"\"b\"\"\"\n3,\n4,\"two\nlines\"\n"
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn identifiers_are_quoted_per_database() {
        assert_eq!(quote(Kind::MySql, "a`b"), "`a``b`");
        assert_eq!(quote(Kind::Sqlite, "a\"b"), "\"a\"\"b\"");
        assert_eq!(table_ref(Kind::MariaDb, "shop", "order"), "`shop`.`order`");
        assert_eq!(table_ref(Kind::Sqlite, "main", "order"), "\"order\"");
    }

    #[test]
    fn statements_use_marks_and_is_null_for_keys() {
        let (sql, values) = statement(
            Kind::MySql,
            "shop",
            "t",
            &Change::Update {
                key: vec![("a".to_owned(), text("1")), ("b".to_owned(), Cell::Null)],
                set: vec![("c".to_owned(), text("x"))],
            },
        );
        assert_eq!(
            sql,
            "UPDATE `shop`.`t` SET `c` = ? WHERE `a` = ? AND `b` IS NULL"
        );
        assert_eq!(values, [text("x"), text("1")]);
    }
}
