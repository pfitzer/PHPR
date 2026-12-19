//! Introspection: the schemas, tables, columns, keys and indexes of a data source, read from
//! `information_schema` (MariaDB, MySQL) or the `PRAGMA`s (SQLite). Every call opens its own
//! connection and blocks, so callers run it off the UI thread and drop the result if it is stale.

use mysql::prelude::Queryable as _;

use crate::{DataSource, DbError, Kind, Password, SchemaSelection, connect_mysql};

/// Schemas MariaDB and MySQL keep for themselves; they are not listed unless the data source
/// names one of them.
const SYSTEM_SCHEMAS: [&str; 4] = ["information_schema", "mysql", "performance_schema", "sys"];

/// The name SQLite gives the database of the opened file.
pub const SQLITE_SCHEMA: &str = "main";

/// Whether a table entry is a table or a view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableKind {
    /// A base table.
    Table,
    /// A view.
    View,
}

/// A table or a view of a schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableEntry {
    /// The name.
    pub name: String,
    /// Table or view.
    pub kind: TableKind,
}

/// A column of a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// The name.
    pub name: String,
    /// The type as the database writes it, for example `varchar(255)`.
    pub data_type: String,
    /// Whether `NULL` is allowed.
    pub nullable: bool,
    /// The default value as text, if there is one.
    pub default: Option<String>,
    /// Whether the column is part of the primary key.
    pub primary_key: bool,
    /// Whether the column is part of a foreign key.
    pub foreign_key: bool,
}

/// What a key is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyKind {
    /// The primary key.
    Primary,
    /// A foreign key to another table.
    Foreign {
        /// The table it points to (`schema.table` if that is another schema).
        table: String,
        /// The columns it points to.
        columns: Vec<String>,
    },
}

/// A primary or foreign key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    /// The name (`PRIMARY` for a primary key without a name of its own).
    pub name: String,
    /// The columns of this table.
    pub columns: Vec<String>,
    /// Primary or foreign.
    pub kind: KeyKind,
}

/// An index that is not the primary key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    /// The name.
    pub name: String,
    /// The columns, in order.
    pub columns: Vec<String>,
    /// Whether it enforces uniqueness.
    pub unique: bool,
}

/// Everything below a table in the tree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableDetails {
    /// The columns in table order.
    pub columns: Vec<Column>,
    /// The primary key and the foreign keys.
    pub keys: Vec<Key>,
    /// The other indexes.
    pub indexes: Vec<Index>,
}

fn query_error(err: impl std::fmt::Display) -> DbError {
    DbError::Query {
        message: err.to_string(),
    }
}

fn open_sqlite(source: &DataSource) -> Result<rusqlite::Connection, DbError> {
    rusqlite::Connection::open_with_flags(
        &source.database,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(|err| DbError::Connect {
        message: err.to_string(),
    })
}

/// A name as an SQLite identifier: quoted, with quotes doubled.
fn sqlite_identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn is_system_schema(name: &str) -> bool {
    SYSTEM_SCHEMAS
        .iter()
        .any(|system| system.eq_ignore_ascii_case(name))
}

/// Which of the schemas of the server the selection shows, in the server's order. `database` is
/// the database of the data source (the default schema).
#[must_use]
pub(crate) fn choose_schemas(
    selection: &SchemaSelection,
    database: &str,
    all: &[String],
) -> Vec<String> {
    let mut chosen: Vec<String> = all
        .iter()
        .filter(|name| {
            selection.all
                || selection.names.contains(name)
                || (selection.default
                    && if database.is_empty() {
                        !is_system_schema(name)
                    } else {
                        name.as_str() == database
                    })
        })
        .cloned()
        .collect();
    // The database of the data source is shown even if the server does not list it.
    if selection.default && !database.is_empty() && !chosen.iter().any(|name| name == database) {
        chosen.insert(0, database.to_owned());
    }
    chosen
}

/// All schemas of the server, system schemas included (the list of the `Schemas` tab). SQLite has
/// `main` only.
///
/// # Errors
/// If the settings are incomplete or the server cannot be asked.
pub fn server_schemas(
    source: &DataSource,
    password: Option<&Password>,
) -> Result<Vec<String>, DbError> {
    source.validate()?;
    match source.kind {
        Kind::Sqlite => {
            open_sqlite(source)?;
            Ok(vec![SQLITE_SCHEMA.to_owned()])
        }
        Kind::MariaDb | Kind::MySql => {
            let mut connection = connect_mysql(source, password)?;
            connection
                .query("SELECT SCHEMA_NAME FROM information_schema.SCHEMATA ORDER BY SCHEMA_NAME")
                .map_err(query_error)
        }
    }
}

/// The schemas to show: what the data source's selection says. Without a choice beyond the
/// default schema and a database named in the data source that is that database, and the server is
/// not asked. SQLite has `main` only.
///
/// # Errors
/// If the settings are incomplete or the server cannot be asked.
pub fn schemas(source: &DataSource, password: Option<&Password>) -> Result<Vec<String>, DbError> {
    let selection = &source.schemas;
    if source.kind.is_server()
        && selection.default
        && !selection.all
        && selection.names.is_empty()
        && !source.database.is_empty()
    {
        source.validate()?;
        return Ok(vec![source.database.clone()]);
    }
    let all = server_schemas(source, password)?;
    if source.kind == Kind::Sqlite {
        return Ok(all);
    }
    Ok(choose_schemas(selection, &source.database, &all))
}

/// The tables and views of a schema, by name.
///
/// # Errors
/// If the settings are incomplete or the server cannot be asked.
pub fn tables(
    source: &DataSource,
    password: Option<&Password>,
    schema: &str,
) -> Result<Vec<TableEntry>, DbError> {
    source.validate()?;
    match source.kind {
        Kind::Sqlite => {
            let connection = open_sqlite(source)?;
            let mut statement = connection
                .prepare(
                    "SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') \
                     AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name COLLATE NOCASE",
                )
                .map_err(query_error)?;
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(query_error)?;
            rows.map(|row| {
                let (name, kind) = row.map_err(query_error)?;
                Ok(TableEntry {
                    name,
                    kind: table_kind(&kind),
                })
            })
            .collect()
        }
        Kind::MariaDb | Kind::MySql => {
            let mut connection = connect_mysql(source, password)?;
            let rows: Vec<(String, String)> = connection
                .exec(
                    "SELECT TABLE_NAME, TABLE_TYPE FROM information_schema.TABLES \
                     WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME",
                    (schema,),
                )
                .map_err(query_error)?;
            Ok(rows
                .into_iter()
                .map(|(name, kind)| TableEntry {
                    name,
                    kind: table_kind(&kind),
                })
                .collect())
        }
    }
}

/// `VIEW` and `SYSTEM VIEW` are views, everything else a table.
fn table_kind(kind: &str) -> TableKind {
    if kind.to_ascii_lowercase().contains("view") {
        TableKind::View
    } else {
        TableKind::Table
    }
}

/// The `CREATE` statement of a table or view; for SQLite also the statements of its indexes. Ends
/// with `;`.
///
/// # Errors
/// If the settings are incomplete, the server cannot be asked or there is no such object.
pub fn ddl(
    source: &DataSource,
    password: Option<&Password>,
    schema: &str,
    table: &str,
    kind: TableKind,
) -> Result<String, DbError> {
    source.validate()?;
    let mut text = match source.kind {
        Kind::Sqlite => {
            let connection = open_sqlite(source)?;
            let mut statement = connection
                .prepare(
                    "SELECT sql FROM sqlite_master WHERE tbl_name = ?1 AND sql IS NOT NULL                      ORDER BY CASE WHEN name = ?1 THEN 0 ELSE 1 END, type, name",
                )
                .map_err(query_error)?;
            let found = statement
                .query_map([table], |row| row.get::<_, String>(0))
                .map_err(query_error)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(query_error)?;
            if found.is_empty() {
                return Err(DbError::Query {
                    message: format!("There is no table or view {table}"),
                });
            }
            found
                .into_iter()
                .map(|sql| format!("{};", sql.trim().trim_end_matches(';')))
                .collect::<Vec<_>>()
                .join(
                    "

",
                )
        }
        Kind::MariaDb | Kind::MySql => {
            let mut connection = connect_mysql(source, password)?;
            let word = match kind {
                TableKind::Table => "TABLE",
                TableKind::View => "VIEW",
            };
            let quoted = |name: &str| format!("`{}`", name.replace('`', "``"));
            let row: Option<mysql::Row> = connection
                .query_first(format!(
                    "SHOW CREATE {word} {}.{}",
                    quoted(schema),
                    quoted(table)
                ))
                .map_err(query_error)?;
            // The second column is the statement for tables and views alike.
            let sql: Option<String> = row.and_then(|row| row.get(1));
            let sql = sql.ok_or_else(|| DbError::Query {
                message: format!("There is no {} {schema}.{table}", word.to_lowercase()),
            })?;
            format!("{};", sql.trim().trim_end_matches(';'))
        }
    };
    if !text.ends_with(';') {
        text.push(';');
    }
    Ok(text)
}

/// The columns, keys and indexes of a table.
///
/// # Errors
/// If the settings are incomplete or the server cannot be asked.
pub fn table_details(
    source: &DataSource,
    password: Option<&Password>,
    schema: &str,
    table: &str,
) -> Result<TableDetails, DbError> {
    details_of(source, password, schema, table, true)
}

/// The columns of a table only (introspection level 2): the keys and indexes are not read, so
/// the columns are not marked as key columns.
///
/// # Errors
/// If the settings are incomplete or the server cannot be asked.
pub fn table_columns(
    source: &DataSource,
    password: Option<&Password>,
    schema: &str,
    table: &str,
) -> Result<TableDetails, DbError> {
    details_of(source, password, schema, table, false)
}

fn details_of(
    source: &DataSource,
    password: Option<&Password>,
    schema: &str,
    table: &str,
    full: bool,
) -> Result<TableDetails, DbError> {
    source.validate()?;
    let mut details = match source.kind {
        Kind::Sqlite => sqlite_details(&open_sqlite(source)?, table, full)?,
        Kind::MariaDb | Kind::MySql => {
            mysql_details(&mut connect_mysql(source, password)?, schema, table, full)?
        }
    };
    mark_key_columns(&mut details);
    Ok(details)
}

/// Sets `primary_key` and `foreign_key` of the columns from the keys.
fn mark_key_columns(details: &mut TableDetails) {
    for key in &details.keys {
        for name in &key.columns {
            if let Some(column) = details.columns.iter_mut().find(|c| &c.name == name) {
                match key.kind {
                    KeyKind::Primary => column.primary_key = true,
                    KeyKind::Foreign { .. } => column.foreign_key = true,
                }
            }
        }
    }
}

type ColumnRow = (String, String, String, Option<String>);
type KeyRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn mysql_details(
    connection: &mut mysql::Conn,
    schema: &str,
    table: &str,
    full: bool,
) -> Result<TableDetails, DbError> {
    let columns: Vec<ColumnRow> = connection
        .exec(
            "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT \
             FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
             ORDER BY ORDINAL_POSITION",
            (schema, table),
        )
        .map_err(query_error)?;
    if !full {
        return Ok(TableDetails {
            columns: columns
                .into_iter()
                .map(|(name, data_type, nullable, default)| Column {
                    name,
                    data_type,
                    nullable: nullable.eq_ignore_ascii_case("YES"),
                    default,
                    primary_key: false,
                    foreign_key: false,
                })
                .collect(),
            keys: Vec::new(),
            indexes: Vec::new(),
        });
    }
    let key_rows: Vec<KeyRow> = connection
        .exec(
            "SELECT CONSTRAINT_NAME, COLUMN_NAME, REFERENCED_TABLE_SCHEMA, \
             REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME \
             FROM information_schema.KEY_COLUMN_USAGE WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
             ORDER BY CONSTRAINT_NAME, ORDINAL_POSITION",
            (schema, table),
        )
        .map_err(query_error)?;
    let index_rows: Vec<(String, i64, Option<String>)> = connection
        .exec(
            "SELECT INDEX_NAME, NON_UNIQUE, COLUMN_NAME FROM information_schema.STATISTICS \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY INDEX_NAME, SEQ_IN_INDEX",
            (schema, table),
        )
        .map_err(query_error)?;
    Ok(TableDetails {
        columns: columns
            .into_iter()
            .map(|(name, data_type, nullable, default)| Column {
                name,
                data_type,
                nullable: nullable.eq_ignore_ascii_case("YES"),
                default,
                primary_key: false,
                foreign_key: false,
            })
            .collect(),
        keys: mysql_keys(key_rows, schema),
        indexes: mysql_indexes(index_rows),
    })
}

/// Groups the rows of `KEY_COLUMN_USAGE` (ordered by constraint) into keys. Rows without a
/// referenced table are unique constraints, which are listed as indexes, except `PRIMARY`.
fn mysql_keys(rows: Vec<KeyRow>, schema: &str) -> Vec<Key> {
    let mut keys: Vec<Key> = Vec::new();
    for (name, column, ref_schema, ref_table, ref_column) in rows {
        let kind = match (name.as_str(), ref_table) {
            ("PRIMARY", _) => KeyKind::Primary,
            (_, Some(table)) => KeyKind::Foreign {
                table: match ref_schema {
                    Some(other) if other != schema => format!("{other}.{table}"),
                    _ => table,
                },
                columns: ref_column.into_iter().collect(),
            },
            _ => continue,
        };
        match keys.iter_mut().find(|key| key.name == name) {
            Some(key) => {
                key.columns.push(column);
                if let (KeyKind::Foreign { columns, .. }, KeyKind::Foreign { columns: more, .. }) =
                    (&mut key.kind, kind)
                {
                    columns.extend(more);
                }
            }
            None => keys.push(Key {
                name,
                columns: vec![column],
                kind,
            }),
        }
    }
    // The primary key comes first, then the foreign keys by name.
    keys.sort_by_key(|key| key.kind != KeyKind::Primary);
    keys
}

/// Groups the rows of `STATISTICS` (ordered by index) into indexes, without `PRIMARY`.
fn mysql_indexes(rows: Vec<(String, i64, Option<String>)>) -> Vec<Index> {
    let mut indexes: Vec<Index> = Vec::new();
    for (name, non_unique, column) in rows {
        if name == "PRIMARY" {
            continue;
        }
        // A functional index has no column name.
        let column = column.unwrap_or_default();
        match indexes.iter_mut().find(|index| index.name == name) {
            Some(index) => index.columns.push(column),
            None => indexes.push(Index {
                name,
                columns: vec![column],
                unique: non_unique == 0,
            }),
        }
    }
    indexes
}

fn sqlite_details(
    connection: &rusqlite::Connection,
    table: &str,
    full: bool,
) -> Result<TableDetails, DbError> {
    let quoted = sqlite_identifier(table);
    let mut columns = Vec::new();
    let mut primary: Vec<(i64, String)> = Vec::new();
    {
        let mut statement = connection
            .prepare(&format!("PRAGMA table_info({quoted})"))
            .map_err(query_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            })
            .map_err(query_error)?;
        for row in rows {
            let (name, data_type, not_null, default, pk) = row.map_err(query_error)?;
            if pk > 0 {
                primary.push((pk, name.clone()));
            }
            columns.push(Column {
                name,
                data_type,
                nullable: not_null == 0 && pk == 0,
                default,
                primary_key: false,
                foreign_key: false,
            });
        }
    }
    if !full {
        return Ok(TableDetails {
            columns,
            keys: Vec::new(),
            indexes: Vec::new(),
        });
    }
    primary.sort();
    let mut keys = Vec::new();
    if !primary.is_empty() {
        keys.push(Key {
            name: "PRIMARY".to_owned(),
            columns: primary.into_iter().map(|(_, name)| name).collect(),
            kind: KeyKind::Primary,
        });
    }
    keys.extend(sqlite_foreign_keys(connection, &quoted)?);
    Ok(TableDetails {
        columns,
        keys,
        indexes: sqlite_indexes(connection, &quoted)?,
    })
}

fn sqlite_foreign_keys(
    connection: &rusqlite::Connection,
    quoted: &str,
) -> Result<Vec<Key>, DbError> {
    let mut statement = connection
        .prepare(&format!("PRAGMA foreign_key_list({quoted})"))
        .map_err(query_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })
        .map_err(query_error)?;
    // Rows of one key share the id and are in column order.
    let mut keys: Vec<(i64, Key)> = Vec::new();
    for row in rows {
        let (id, table, from, to) = row.map_err(query_error)?;
        match keys.iter_mut().find(|(known, _)| *known == id) {
            Some((_, key)) => {
                key.columns.push(from);
                if let KeyKind::Foreign { columns, .. } = &mut key.kind {
                    columns.extend(to);
                }
            }
            None => keys.push((
                id,
                Key {
                    name: format!("{}_{}_fk", quoted.trim_matches('"'), from),
                    columns: vec![from],
                    kind: KeyKind::Foreign {
                        table,
                        columns: to.into_iter().collect(),
                    },
                },
            )),
        }
    }
    Ok(keys.into_iter().map(|(_, key)| key).collect())
}

fn sqlite_indexes(connection: &rusqlite::Connection, quoted: &str) -> Result<Vec<Index>, DbError> {
    let mut statement = connection
        .prepare(&format!("PRAGMA index_list({quoted})"))
        .map_err(query_error)?;
    let listed = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(query_error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(query_error)?;
    let mut indexes = Vec::new();
    for (name, unique, origin) in listed {
        // `pk` is the automatic index of the primary key, shown as the key.
        if origin == "pk" {
            continue;
        }
        let mut info = connection
            .prepare(&format!("PRAGMA index_info({})", sqlite_identifier(&name)))
            .map_err(query_error)?;
        let columns = info
            .query_map([], |row| row.get::<_, Option<String>>(2))
            .map_err(query_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(query_error)?
            .into_iter()
            .map(Option::unwrap_or_default)
            .collect();
        indexes.push(Index {
            name,
            columns,
            unique: unique != 0,
        });
    }
    indexes.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(indexes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database(name: &str, sql: &str) -> (std::path::PathBuf, DataSource) {
        let path =
            std::env::temp_dir().join(format!("phpr schema {name} {}.sqlite", std::process::id()));
        std::fs::remove_file(&path).ok();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
        let source = DataSource::sqlite("Test", path.to_str().unwrap());
        (path, source)
    }

    const SHOP: &str = "
        CREATE TABLE customer (id INTEGER PRIMARY KEY, email TEXT NOT NULL, note TEXT DEFAULT 'none');
        CREATE UNIQUE INDEX customer_email ON customer (email);
        CREATE TABLE \"order item\" (
            order_id INTEGER NOT NULL, line INTEGER NOT NULL, customer_id INTEGER REFERENCES customer (id),
            PRIMARY KEY (order_id, line));
        CREATE INDEX item_customer ON \"order item\" (customer_id, line);
        CREATE VIEW customer_mail AS SELECT email FROM customer;";

    #[test]
    fn sqlite_has_one_schema_main() {
        let (path, source) = database("schemas", SHOP);
        assert_eq!(schemas(&source, None).unwrap(), ["main"]);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn tables_and_views_are_listed_by_name() {
        let (path, source) = database("tables", SHOP);
        let found = tables(&source, None, "main").unwrap();
        let names: Vec<_> = found.iter().map(|t| (t.name.as_str(), t.kind)).collect();
        assert_eq!(
            names,
            [
                ("customer", TableKind::Table),
                ("customer_mail", TableKind::View),
                ("order item", TableKind::Table),
            ]
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn columns_carry_type_null_default_and_key_marks() {
        let (path, source) = database("columns", SHOP);
        let details = table_details(&source, None, "main", "customer").unwrap();
        let email = &details.columns[1];
        assert_eq!(
            (email.name.as_str(), email.data_type.as_str()),
            ("email", "TEXT")
        );
        assert!(!email.nullable);
        assert!(details.columns[0].primary_key);
        assert!(!details.columns[0].nullable);
        assert_eq!(details.columns[2].default.as_deref(), Some("'none'"));
        assert!(details.columns[2].nullable);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn keys_and_indexes_of_a_table_with_a_name_that_needs_quoting() {
        let (path, source) = database("keys", SHOP);
        let details = table_details(&source, None, "main", "order item").unwrap();
        assert_eq!(details.keys.len(), 2);
        assert_eq!(details.keys[0].kind, KeyKind::Primary);
        assert_eq!(details.keys[0].columns, ["order_id", "line"]);
        assert_eq!(
            details.keys[1].kind,
            KeyKind::Foreign {
                table: "customer".to_owned(),
                columns: vec!["id".to_owned()]
            }
        );
        assert!(details.columns[0].primary_key && details.columns[1].primary_key);
        assert!(details.columns[2].foreign_key && !details.columns[2].primary_key);
        // The automatic index of the primary key is the key, not an index.
        assert_eq!(
            details.indexes,
            [Index {
                name: "item_customer".to_owned(),
                columns: vec!["customer_id".to_owned(), "line".to_owned()],
                unique: false,
            }]
        );
        let customer = table_details(&source, None, "main", "customer").unwrap();
        assert_eq!(customer.indexes.len(), 1);
        assert!(customer.indexes[0].unique);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_missing_file_is_an_error_not_an_empty_schema() {
        let path =
            std::env::temp_dir().join(format!("phpr schema gone {}.sqlite", std::process::id()));
        let source = DataSource::sqlite("Gone", path.to_str().unwrap());
        assert!(matches!(
            schemas(&source, None),
            Err(DbError::Connect { .. })
        ));
        assert!(!path.exists());
    }

    #[test]
    fn mysql_rows_become_keys_and_indexes() {
        let row = |name: &str, column: &str, table: Option<&str>, to: Option<&str>| -> KeyRow {
            (
                name.to_owned(),
                column.to_owned(),
                table.map(|_| "shop".to_owned()),
                table.map(str::to_owned),
                to.map(str::to_owned),
            )
        };
        let keys = mysql_keys(
            vec![
                row("fk_b", "a", Some("b"), Some("x")),
                row("fk_b", "c", Some("b"), Some("y")),
                row("PRIMARY", "id", None, None),
                row("unique_email", "email", None, None),
            ],
            "shop",
        );
        assert_eq!(keys.len(), 2, "a unique constraint is an index");
        assert_eq!(keys[0].kind, KeyKind::Primary);
        assert_eq!(keys[1].columns, ["a", "c"]);
        assert_eq!(
            keys[1].kind,
            KeyKind::Foreign {
                table: "b".to_owned(),
                columns: vec!["x".to_owned(), "y".to_owned()]
            }
        );
        let indexes = mysql_indexes(vec![
            ("PRIMARY".to_owned(), 0, Some("id".to_owned())),
            ("by_name".to_owned(), 1, Some("last".to_owned())),
            ("by_name".to_owned(), 1, Some("first".to_owned())),
        ]);
        assert_eq!(indexes.len(), 1);
        assert_eq!(indexes[0].columns, ["last", "first"]);
        assert!(!indexes[0].unique);
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn the_selection_picks_schemas_in_the_servers_order() {
        let all = names(&["app_db", "information_schema", "mysql", "other", "shop"]);
        // The default: the database of the data source, or all but the system schemas.
        let default = SchemaSelection::default();
        assert_eq!(choose_schemas(&default, "shop", &all), ["shop"]);
        assert_eq!(
            choose_schemas(&default, "", &all),
            ["app_db", "other", "shop"]
        );
        // More by name, also a system schema.
        let more = SchemaSelection {
            names: names(&["information_schema", "app_db"]),
            ..SchemaSelection::default()
        };
        assert_eq!(
            choose_schemas(&more, "shop", &all),
            ["app_db", "information_schema", "shop"]
        );
        // Without the default schema.
        let only = SchemaSelection {
            default: false,
            names: names(&["other"]),
            all: false,
        };
        assert_eq!(choose_schemas(&only, "shop", &all), ["other"]);
        // All schemas, the system ones too; nothing selected shows nothing.
        let everything = SchemaSelection {
            all: true,
            ..SchemaSelection::default()
        };
        assert_eq!(choose_schemas(&everything, "shop", &all), all);
        let nothing = SchemaSelection {
            default: false,
            ..SchemaSelection::default()
        };
        assert!(choose_schemas(&nothing, "shop", &all).is_empty());
    }

    #[test]
    fn the_database_of_the_data_source_is_shown_even_if_the_server_does_not_list_it() {
        let selection = SchemaSelection::default();
        assert_eq!(
            choose_schemas(&selection, "hidden", &names(&["a", "b"])),
            ["hidden"]
        );
    }

    #[test]
    fn a_data_source_with_a_database_and_the_default_does_not_ask_the_server() {
        // Nothing listens on port 1: the answer must come without a connection.
        let mut source = DataSource::server(Kind::MariaDb, "Offline");
        source.port = 1;
        source.user = "root".to_owned();
        source.database = "shop".to_owned();
        assert_eq!(schemas(&source, None).unwrap(), ["shop"]);
        // With another schema chosen the server has to be asked.
        source.schemas.names = names(&["other"]);
        assert!(matches!(
            schemas(&source, None),
            Err(DbError::Connect { .. })
        ));
    }

    #[test]
    fn the_ddl_of_a_sqlite_table_includes_its_indexes_and_a_view_is_found_too() {
        let (path, source) = database("ddl", SHOP);
        let table = ddl(&source, None, "main", "customer", TableKind::Table).unwrap();
        assert!(table.starts_with("CREATE TABLE customer"), "{table}");
        assert!(
            table.contains("CREATE UNIQUE INDEX customer_email"),
            "{table}"
        );
        assert!(table.ends_with(';'));
        assert_eq!(table.matches(";;").count(), 0);
        let view = ddl(&source, None, "main", "customer_mail", TableKind::View).unwrap();
        assert!(view.starts_with("CREATE VIEW customer_mail"), "{view}");
        assert!(matches!(
            ddl(&source, None, "main", "missing", TableKind::Table),
            Err(DbError::Query { .. })
        ));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_columns_alone_are_read_without_keys_and_indexes() {
        let (path, source) = database("columns-only", SHOP);
        let details = table_columns(&source, None, "main", "customer").unwrap();
        assert_eq!(details.columns.len(), 3);
        assert!(details.keys.is_empty() && details.indexes.is_empty());
        assert!(!details.columns[0].primary_key);
        let full = table_details(&source, None, "main", "customer").unwrap();
        assert!(full.columns[0].primary_key && !full.indexes.is_empty());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn views_are_recognized_by_their_type() {
        assert_eq!(table_kind("BASE TABLE"), TableKind::Table);
        assert_eq!(table_kind("VIEW"), TableKind::View);
        assert_eq!(table_kind("SYSTEM VIEW"), TableKind::View);
        assert_eq!(table_kind("view"), TableKind::View);
    }

    /// Runs against a real server named by `PHPR_TEST_MYSQL` (`host:port:user:password`).
    #[test]
    fn a_real_server_lists_a_schema_with_its_tables() {
        let Ok(spec) = std::env::var("PHPR_TEST_MYSQL") else {
            return;
        };
        let parts: Vec<&str> = spec.splitn(4, ':').collect();
        let [host, port, user, password] = parts.as_slice() else {
            panic!("PHPR_TEST_MYSQL is host:port:user:password");
        };
        let mut source = DataSource::server(Kind::MySql, "Test");
        source.host = (*host).to_owned();
        source.port = port.parse().unwrap();
        source.user = (*user).to_owned();
        let password = Password::new(*password);
        let found = schemas(&source, Some(&password)).unwrap();
        assert!(!found.iter().any(|name| name == "information_schema"));
        for schema in found.iter().take(3) {
            for table in tables(&source, Some(&password), schema)
                .unwrap()
                .iter()
                .take(3)
            {
                let details = table_details(&source, Some(&password), schema, &table.name).unwrap();
                if table.kind == TableKind::Table {
                    assert!(!details.columns.is_empty(), "{schema}.{}", table.name);
                }
            }
        }
    }
}
