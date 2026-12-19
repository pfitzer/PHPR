//! The SQL console: one connection that stays open, statements run one after the other with their
//! results, a manual transaction mode and cancelling a running statement from another thread.
//! Everything blocks (callers run it off the UI thread).

use std::ops::Range;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mysql::prelude::Queryable as _;

use crate::{Cell, DataSource, DbError, Kind, Password, connect_mysql};

/// How many rows of one result are kept; the rest is read and dropped (and said so).
pub const RESULT_ROW_LIMIT: usize = 1000;

/// The result of one statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A statement that returns rows.
    Rows {
        /// The column names.
        columns: Vec<String>,
        /// The first `RESULT_ROW_LIMIT` rows.
        rows: Vec<Vec<Cell>>,
        /// How many rows the statement returned in all.
        total: u64,
    },
    /// A statement that changes data or structure.
    Affected {
        /// The number of rows it changed.
        rows: u64,
    },
}

/// A statement that was run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementResult {
    /// The text of the statement.
    pub sql: String,
    /// What it did.
    pub outcome: Outcome,
    /// How long it took.
    pub elapsed: Duration,
}

/// What running a text of statements did: the results up to the first error.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunReport {
    /// The statements that succeeded, in order (a statement with several result sets has one entry
    /// for each).
    pub results: Vec<StatementResult>,
    /// The statement that failed and why; the ones after it were not run.
    pub error: Option<(String, DbError)>,
}

/// The byte ranges of the statements of a text, without the delimiter, the white space around them
/// and the comments between them. A `;` inside a string, a quoted name or a comment does not end a
/// statement.
#[must_use]
pub fn statement_ranges(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut ranges = Vec::new();
    let mut start: Option<usize> = None;
    let mut at = 0;
    let mut last_code = 0;
    let finish = |ranges: &mut Vec<Range<usize>>, start: &mut Option<usize>, end: usize| {
        if let Some(from) = start.take()
            && end > from
        {
            ranges.push(from..end);
        }
    };
    while at < bytes.len() {
        let byte = bytes[at];
        match byte {
            b'\'' | b'"' | b'`' => {
                start.get_or_insert(at);
                at = skip_quoted(bytes, at);
                last_code = at;
            }
            b'-' if bytes.get(at + 1) == Some(&b'-')
                && bytes
                    .get(at + 2)
                    .is_none_or(|next| next.is_ascii_whitespace()) =>
            {
                at = skip_line(bytes, at);
            }
            b'#' => at = skip_line(bytes, at),
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                let end = text[at + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |i| at + 2 + i + 2);
                // `/*! ... */` and `/*+ ... */` are code for the server; the others are comments.
                if matches!(bytes.get(at + 2), Some(b'!' | b'+')) {
                    start.get_or_insert(at);
                    last_code = end;
                }
                at = end;
            }
            b';' => {
                finish(&mut ranges, &mut start, last_code);
                at += 1;
            }
            _ if byte.is_ascii_whitespace() => at += 1,
            _ => {
                start.get_or_insert(at);
                at += 1;
                last_code = at;
            }
        }
    }
    finish(&mut ranges, &mut start, last_code);
    ranges
}

/// The index after the closing quote of the string or name that starts at `at`.
fn skip_quoted(bytes: &[u8], at: usize) -> usize {
    let quote = bytes[at];
    let mut index = at + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' if quote != b'`' => index += 2,
            found if found == quote => {
                // A doubled quote is a quote in the text.
                if bytes.get(index + 1) == Some(&quote) {
                    index += 2;
                } else {
                    return index + 1;
                }
            }
            _ => index += 1,
        }
    }
    bytes.len()
}

fn skip_line(bytes: &[u8], at: usize) -> usize {
    bytes[at..]
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(bytes.len(), |i| at + i + 1)
}

/// The statement the caret (a byte offset) is in or right behind: what `Execute` runs without a
/// selection. Between two statements it is the one before; before the first it is the first.
#[must_use]
pub fn statement_at(text: &str, caret: usize) -> Option<Range<usize>> {
    let ranges = statement_ranges(text);
    let bytes = text.as_bytes();
    // The delimiter belongs to the statement it ends, if nothing but white space is in between.
    let reaches = |range: &Range<usize>| {
        let mut end = range.end;
        while end < bytes.len() && bytes[end].is_ascii_whitespace() && end < caret {
            end += 1;
        }
        if bytes.get(end) == Some(&b';') {
            end + 1
        } else {
            range.end
        }
    };
    ranges
        .iter()
        .find(|range| range.start <= caret && caret <= reaches(range))
        .or_else(|| ranges.iter().rev().find(|range| range.end <= caret))
        .or_else(|| ranges.first())
        .cloned()
}

enum Connection {
    Mysql(mysql::Conn),
    Sqlite(rusqlite::Connection),
}

struct Inner {
    connection: Connection,
    manual: bool,
}

/// How to stop a running statement from another thread.
enum Cancel {
    Mysql {
        source: Box<DataSource>,
        password: Option<Password>,
        thread: u32,
    },
    Sqlite(rusqlite::InterruptHandle),
}

/// A connection for the SQL console.
pub struct Console {
    inner: Mutex<Inner>,
    cancel: Cancel,
}

fn query_error(err: impl std::fmt::Display) -> DbError {
    DbError::Query {
        message: err.to_string(),
    }
}

fn row_cells_sqlite(row: &rusqlite::Row<'_>, count: usize) -> Result<Vec<Cell>, DbError> {
    use rusqlite::types::ValueRef;
    (0..count)
        .map(|index| {
            Ok(match row.get_ref(index).map_err(query_error)? {
                ValueRef::Null => Cell::Null,
                ValueRef::Integer(number) => Cell::Text(number.to_string()),
                ValueRef::Real(number) => Cell::Text(number.to_string()),
                ValueRef::Text(bytes) => Cell::Text(String::from_utf8_lossy(bytes).into_owned()),
                ValueRef::Blob(bytes) => Cell::Binary(bytes.len()),
            })
        })
        .collect()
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

impl Console {
    /// Opens the connection of a console.
    ///
    /// # Errors
    /// If the settings are incomplete, the server cannot be reached or refuses the login.
    pub fn open(source: &DataSource, password: Option<&Password>) -> Result<Console, DbError> {
        source.validate()?;
        match source.kind {
            Kind::Sqlite => {
                let connection = rusqlite::Connection::open_with_flags(
                    &source.database,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
                        | rusqlite::OpenFlags::SQLITE_OPEN_URI,
                )
                .map_err(|err| DbError::Connect {
                    message: err.to_string(),
                })?;
                let cancel = Cancel::Sqlite(connection.get_interrupt_handle());
                Ok(Console {
                    inner: Mutex::new(Inner {
                        connection: Connection::Sqlite(connection),
                        manual: false,
                    }),
                    cancel,
                })
            }
            Kind::MariaDb | Kind::MySql => {
                let connection = connect_mysql(source, password)?;
                let cancel = Cancel::Mysql {
                    source: Box::new(source.clone()),
                    password: password.cloned(),
                    thread: connection.connection_id(),
                };
                Ok(Console {
                    inner: Mutex::new(Inner {
                        connection: Connection::Mysql(connection),
                        manual: false,
                    }),
                    cancel,
                })
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // A statement that panicked left nothing half-done that matters here.
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether the console is in the manual transaction mode.
    #[must_use]
    pub fn is_manual(&self) -> bool {
        self.lock().manual
    }

    /// Runs every statement of `text` in order and stops at the first that fails.
    pub fn run(&self, text: &str) -> RunReport {
        let mut inner = self.lock();
        let mut report = RunReport::default();
        for range in statement_ranges(text) {
            let sql = text[range].to_owned();
            let started = Instant::now();
            match inner.run_one(&sql) {
                Ok(outcomes) => {
                    let elapsed = started.elapsed();
                    for outcome in outcomes {
                        report.results.push(StatementResult {
                            sql: sql.clone(),
                            outcome,
                            elapsed,
                        });
                    }
                }
                Err(err) => {
                    report.error = Some((sql, err));
                    break;
                }
            }
        }
        report
    }

    /// Switches between `Auto` (every statement is committed) and `Manual` (statements form a
    /// transaction until `commit` or `rollback`).
    ///
    /// # Errors
    /// If the database refuses; an open transaction is committed when switching to `Auto`.
    pub fn set_manual(&self, manual: bool) -> Result<(), DbError> {
        let mut inner = self.lock();
        if inner.manual == manual {
            return Ok(());
        }
        if manual {
            inner.begin()?;
        } else {
            inner.finish("COMMIT")?;
        }
        inner.manual = manual;
        Ok(())
    }

    /// Writes the transaction and starts the next one (in the manual mode).
    ///
    /// # Errors
    /// If the database refuses.
    pub fn commit(&self) -> Result<(), DbError> {
        self.end_transaction("COMMIT")
    }

    /// Throws the transaction away and starts the next one (in the manual mode).
    ///
    /// # Errors
    /// If the database refuses.
    pub fn rollback(&self) -> Result<(), DbError> {
        self.end_transaction("ROLLBACK")
    }

    fn end_transaction(&self, statement: &str) -> Result<(), DbError> {
        let mut inner = self.lock();
        inner.finish(statement)?;
        if inner.manual {
            inner.begin()?;
        }
        Ok(())
    }

    /// Stops the statement that is running, if there is one. Does not wait for the console.
    ///
    /// # Errors
    /// If the server cannot be asked to stop it.
    pub fn cancel(&self) -> Result<(), DbError> {
        match &self.cancel {
            Cancel::Sqlite(handle) => {
                handle.interrupt();
                Ok(())
            }
            Cancel::Mysql {
                source,
                password,
                thread,
            } => {
                let mut other = connect_mysql(source, password.as_ref())?;
                other
                    .query_drop(format!("KILL QUERY {thread}"))
                    .map_err(query_error)
            }
        }
    }
}

impl Inner {
    fn begin(&mut self) -> Result<(), DbError> {
        match &mut self.connection {
            Connection::Mysql(connection) => connection
                .query_drop("START TRANSACTION")
                .map_err(query_error),
            Connection::Sqlite(connection) => {
                connection.execute_batch("BEGIN").map_err(query_error)
            }
        }
    }

    fn finish(&mut self, statement: &str) -> Result<(), DbError> {
        match &mut self.connection {
            Connection::Mysql(connection) => connection.query_drop(statement).map_err(query_error),
            Connection::Sqlite(connection) => {
                // Without a transaction there is nothing to end.
                if connection.is_autocommit() {
                    return Ok(());
                }
                connection.execute_batch(statement).map_err(query_error)
            }
        }
    }

    fn run_one(&mut self, sql: &str) -> Result<Vec<Outcome>, DbError> {
        match &mut self.connection {
            Connection::Sqlite(connection) => {
                let mut statement = connection.prepare(sql).map_err(query_error)?;
                let count = statement.column_count();
                if count == 0 {
                    let rows = statement.execute([]).map_err(query_error)?;
                    return Ok(vec![Outcome::Affected { rows: rows as u64 }]);
                }
                let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
                let mut found = Vec::new();
                let mut total = 0_u64;
                let mut rows = statement.query([]).map_err(query_error)?;
                while let Some(row) = rows.next().map_err(query_error)? {
                    total += 1;
                    if found.len() < RESULT_ROW_LIMIT {
                        found.push(row_cells_sqlite(row, count)?);
                    }
                }
                Ok(vec![Outcome::Rows {
                    columns,
                    rows: found,
                    total,
                }])
            }
            Connection::Mysql(connection) => {
                let mut result = connection.query_iter(sql).map_err(query_error)?;
                let mut outcomes = Vec::new();
                while let Some(set) = result.iter() {
                    let columns: Vec<String> = set
                        .columns()
                        .as_ref()
                        .iter()
                        .map(|column| column.name_str().into_owned())
                        .collect();
                    if columns.is_empty() {
                        outcomes.push(Outcome::Affected {
                            rows: set.affected_rows(),
                        });
                        continue;
                    }
                    let mut found = Vec::new();
                    let mut total = 0_u64;
                    for row in set {
                        let row = row.map_err(query_error)?;
                        total += 1;
                        if found.len() < RESULT_ROW_LIMIT {
                            found.push(
                                (0..row.len())
                                    .map(|index| row.as_ref(index).map_or(Cell::Null, mysql_cell))
                                    .collect(),
                            );
                        }
                    }
                    outcomes.push(Outcome::Rows {
                        columns,
                        rows: found,
                        total,
                    });
                }
                Ok(outcomes)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts<'a>(text: &'a str, ranges: &[Range<usize>]) -> Vec<&'a str> {
        ranges.iter().map(|range| &text[range.clone()]).collect()
    }

    #[test]
    fn statements_are_split_at_semicolons_outside_strings_names_and_comments() {
        let text = "SELECT 'a;b', \"c;d\", `e;f` FROM t; -- not; this\n\
                    /* nor; this */ UPDATE t SET x = 'it''s; ok' WHERE y = 1;\n\
                    # one more; comment\n\
                    DELETE FROM t";
        let found = texts(text, &statement_ranges(text));
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(found[0], "SELECT 'a;b', \"c;d\", `e;f` FROM t");
        assert!(
            found[1].starts_with("UPDATE t SET x = 'it''s; ok'"),
            "{found:?}"
        );
        assert_eq!(found[2], "DELETE FROM t");
    }

    #[test]
    fn empty_statements_and_comments_alone_are_not_statements() {
        let text = ";;  -- nothing\n /* really */ ;\n";
        assert!(statement_ranges(text).is_empty());
        assert!(statement_ranges("").is_empty());
        let hint = "SELECT /*+ INDEX(t i) */ 1;";
        assert_eq!(
            texts(hint, &statement_ranges(hint)),
            ["SELECT /*+ INDEX(t i) */ 1"]
        );
    }

    #[test]
    fn the_statement_at_the_caret_is_the_one_it_is_in_or_right_behind() {
        let text = "SELECT 1;\n\nSELECT 2;\n\nSELECT 3";
        let at = |caret: usize| statement_at(text, caret).map(|range| &text[range]);
        assert_eq!(at(0), Some("SELECT 1"));
        assert_eq!(at(5), Some("SELECT 1"));
        // Right behind the semicolon, and on the white space after it.
        assert_eq!(at(9), Some("SELECT 1"));
        assert_eq!(at(10), Some("SELECT 1"));
        assert_eq!(at(11), Some("SELECT 2"));
        assert_eq!(at(21), Some("SELECT 2"));
        assert_eq!(at(text.len()), Some("SELECT 3"));
        assert_eq!(statement_at("  ", 1), None);
        // Before the first statement: the first.
        assert_eq!(statement_at("\n\nSELECT 1", 0), Some(2..10));
    }

    fn console(name: &str) -> (std::path::PathBuf, Console) {
        let path =
            std::env::temp_dir().join(format!("phpr console {name} {}.sqlite", std::process::id()));
        std::fs::remove_file(&path).ok();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT)")
            .unwrap();
        let console =
            Console::open(&DataSource::sqlite("Test", path.to_str().unwrap()), None).unwrap();
        (path, console)
    }

    fn rows_of(path: &std::path::Path) -> i64 {
        rusqlite::Connection::open(path)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn statements_run_in_order_with_their_results() {
        let (path, console) = console("run");
        let report = console.run(
            "INSERT INTO t (name) VALUES ('a'), ('b');\nSELECT id, name FROM t ORDER BY id; SELECT 1 AS one",
        );
        assert!(report.error.is_none(), "{report:?}");
        assert_eq!(report.results.len(), 3);
        assert_eq!(report.results[0].outcome, Outcome::Affected { rows: 2 });
        let Outcome::Rows {
            columns,
            rows,
            total,
        } = &report.results[1].outcome
        else {
            panic!("rows expected");
        };
        assert_eq!(columns, &["id", "name"]);
        assert_eq!((rows.len(), *total), (2, 2));
        assert_eq!(rows[1][1], Cell::Text("b".to_owned()));
        drop(console);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_failing_statement_stops_the_rest_and_keeps_the_results_before_it() {
        let (path, console) = console("error");
        let report = console.run("INSERT INTO t (name) VALUES ('a'); SELECT * FROM nowhere; INSERT INTO t (name) VALUES ('c')");
        assert_eq!(report.results.len(), 1);
        let (sql, err) = report.error.expect("an error");
        assert_eq!(sql, "SELECT * FROM nowhere");
        assert!(matches!(err, DbError::Query { .. }));
        assert_eq!(
            rows_of(&path),
            1,
            "the statement after the error did not run"
        );
        drop(console);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_long_result_is_cut_and_counted() {
        let (path, console) = console("limit");
        let report = console.run(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2500) SELECT i FROM n",
        );
        let Outcome::Rows { rows, total, .. } = &report.results[0].outcome else {
            panic!("rows expected");
        };
        assert_eq!((rows.len(), *total), (RESULT_ROW_LIMIT, 2500));
        drop(console);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn manual_mode_keeps_changes_until_commit_and_throws_them_away_on_rollback() {
        let (path, console) = console("manual");
        console.set_manual(true).unwrap();
        assert!(console.is_manual());
        console.run("INSERT INTO t (name) VALUES ('kept')");
        // The data is not written yet, as another connection sees it.
        assert_eq!(rows_of(&path), 0);
        console.commit().unwrap();
        assert_eq!(rows_of(&path), 1);
        console.run("INSERT INTO t (name) VALUES ('lost')");
        console.rollback().unwrap();
        assert_eq!(rows_of(&path), 1);
        // Back to `Auto`: an open transaction is written, and statements write at once.
        console.run("INSERT INTO t (name) VALUES ('also kept')");
        console.set_manual(false).unwrap();
        assert_eq!(rows_of(&path), 2);
        console.run("INSERT INTO t (name) VALUES ('at once')");
        assert_eq!(rows_of(&path), 3);
        drop(console);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_running_statement_can_be_cancelled_from_another_thread() {
        let (path, console) = console("cancel");
        let console = std::sync::Arc::new(console);
        let runner = std::sync::Arc::clone(&console);
        let started = Instant::now();
        let handle = std::thread::spawn(move || {
            // An endless query.
            runner.run(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT COUNT(*) FROM n",
            )
        });
        std::thread::sleep(Duration::from_millis(300));
        console.cancel().unwrap();
        let report = handle.join().unwrap();
        assert!(report.error.is_some(), "{report:?}");
        assert!(started.elapsed() < Duration::from_secs(20));
        // The console is usable afterwards.
        assert!(console.run("SELECT 1").error.is_none());
        drop(console);
        std::fs::remove_file(path).unwrap();
    }
}
