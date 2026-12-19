//! Comparing the structure of two schemas: which tables, columns, keys and indexes differ, and the
//! statements that make the second look like the first.

use std::collections::BTreeMap;

use crate::schema::{self, Column, Index, Key, KeyKind, TableDetails, TableKind};
use crate::{ColumnDef, Creation, DataSource, DbError, IndexDef, Kind, Password};

/// A table or view with everything that is compared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableSnapshot {
    /// Table or view.
    pub kind: TableKind,
    /// Columns, keys and indexes.
    pub details: TableDetails,
    /// The `CREATE` statement, to make the table elsewhere.
    pub ddl: String,
}

/// The structure of a schema as it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaSnapshot {
    /// The schema.
    pub schema: String,
    /// The kind of database, which decides how a migration is written.
    pub kind: Kind,
    /// The tables and views by name.
    pub tables: BTreeMap<String, TableSnapshot>,
}

/// One difference, from the point of view of `left` (the schema that is compared) against `right`
/// (the one that would be changed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Difference {
    /// A table or view that only `left` has.
    TableAdded(String),
    /// A table or view that only `right` has.
    TableRemoved(String),
    /// A table that is a view in the other schema, or the other way round.
    TableKindChanged(String),
    /// A column that only `left` has.
    ColumnAdded {
        /// The table.
        table: String,
        /// The column.
        column: String,
    },
    /// A column that only `right` has.
    ColumnRemoved {
        /// The table.
        table: String,
        /// The column.
        column: String,
    },
    /// A column of another type, null setting or default.
    ColumnChanged {
        /// The table.
        table: String,
        /// The column as `left` has it.
        left: Column,
        /// The column as `right` has it.
        right: Column,
    },
    /// An index that only `left` has.
    IndexAdded {
        /// The table.
        table: String,
        /// The index.
        index: String,
    },
    /// An index that only `right` has.
    IndexRemoved {
        /// The table.
        table: String,
        /// The index.
        index: String,
    },
    /// An index with other columns or another uniqueness.
    IndexChanged {
        /// The table.
        table: String,
        /// The index as `left` has it.
        left: Index,
    },
    /// The primary key or a foreign key differs (not migrated).
    KeyChanged {
        /// The table.
        table: String,
        /// What differs, for the message.
        what: String,
    },
}

impl Difference {
    /// A line for the list: `+` is in `left` only, `-` in `right` only, `~` differs.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Difference::TableAdded(table) => format!("+ table {table}"),
            Difference::TableRemoved(table) => format!("- table {table}"),
            Difference::TableKindChanged(table) => format!("~ {table}: table and view differ"),
            Difference::ColumnAdded { table, column } => format!("+ column {table}.{column}"),
            Difference::ColumnRemoved { table, column } => format!("- column {table}.{column}"),
            Difference::ColumnChanged { table, left, right } => format!(
                "~ column {table}.{}: {} \u{2192} {}",
                left.name,
                column_text(right),
                column_text(left)
            ),
            Difference::IndexAdded { table, index } => format!("+ index {table}.{index}"),
            Difference::IndexRemoved { table, index } => format!("- index {table}.{index}"),
            Difference::IndexChanged { table, left } => {
                format!("~ index {table}.{}", left.name)
            }
            Difference::KeyChanged { table, what } => format!("~ {table}: {what}"),
        }
    }
}

fn column_text(column: &Column) -> String {
    let mut text = column.data_type.clone();
    if !column.nullable {
        text.push_str(" NOT NULL");
    }
    if let Some(default) = &column.default {
        text.push_str(&format!(" DEFAULT {default}"));
    }
    text
}

/// Reads the structure of a schema (tables, views, their columns, keys and indexes, and the
/// `CREATE` statements).
///
/// # Errors
/// If the settings are incomplete or the server cannot be asked.
pub fn snapshot(
    source: &DataSource,
    password: Option<&Password>,
    schema_name: &str,
) -> Result<SchemaSnapshot, DbError> {
    let mut tables = BTreeMap::new();
    for entry in schema::tables(source, password, schema_name)? {
        let details = schema::table_details(source, password, schema_name, &entry.name)?;
        let ddl = schema::ddl(source, password, schema_name, &entry.name, entry.kind)?;
        tables.insert(
            entry.name,
            TableSnapshot {
                kind: entry.kind,
                details,
                ddl,
            },
        );
    }
    Ok(SchemaSnapshot {
        schema: schema_name.to_owned(),
        kind: source.kind,
        tables,
    })
}

fn same_column(left: &Column, right: &Column) -> bool {
    left.data_type.eq_ignore_ascii_case(&right.data_type)
        && left.nullable == right.nullable
        && left.default == right.default
}

fn key_text(key: &Key) -> String {
    match &key.kind {
        KeyKind::Primary => format!("primary key ({})", key.columns.join(", ")),
        KeyKind::Foreign { table, columns } => format!(
            "foreign key ({}) references {table} ({})",
            key.columns.join(", "),
            columns.join(", ")
        ),
    }
}

/// What differs between `left` and `right`, tables in name order.
#[must_use]
pub fn compare(left: &SchemaSnapshot, right: &SchemaSnapshot) -> Vec<Difference> {
    let mut found = Vec::new();
    for (name, table) in &left.tables {
        let Some(other) = right.tables.get(name) else {
            found.push(Difference::TableAdded(name.clone()));
            continue;
        };
        if table.kind != other.kind {
            found.push(Difference::TableKindChanged(name.clone()));
            continue;
        }
        compare_table(name, &table.details, &other.details, &mut found);
    }
    for name in right.tables.keys() {
        if !left.tables.contains_key(name) {
            found.push(Difference::TableRemoved(name.clone()));
        }
    }
    found
}

fn compare_table(
    name: &str,
    left: &TableDetails,
    right: &TableDetails,
    found: &mut Vec<Difference>,
) {
    let table = || name.to_owned();
    for column in &left.columns {
        match right.columns.iter().find(|other| other.name == column.name) {
            None => found.push(Difference::ColumnAdded {
                table: table(),
                column: column.name.clone(),
            }),
            Some(other) if !same_column(column, other) => found.push(Difference::ColumnChanged {
                table: table(),
                left: column.clone(),
                right: other.clone(),
            }),
            Some(_) => {}
        }
    }
    for column in &right.columns {
        if !left.columns.iter().any(|other| other.name == column.name) {
            found.push(Difference::ColumnRemoved {
                table: table(),
                column: column.name.clone(),
            });
        }
    }
    for index in &left.indexes {
        match right.indexes.iter().find(|other| other.name == index.name) {
            None => found.push(Difference::IndexAdded {
                table: table(),
                index: index.name.clone(),
            }),
            Some(other) if other.columns != index.columns || other.unique != index.unique => {
                found.push(Difference::IndexChanged {
                    table: table(),
                    left: index.clone(),
                });
            }
            Some(_) => {}
        }
    }
    for index in &right.indexes {
        if !left.indexes.iter().any(|other| other.name == index.name) {
            found.push(Difference::IndexRemoved {
                table: table(),
                index: index.name.clone(),
            });
        }
    }
    // Keys are compared as a whole: the same set of keys written the same way.
    let keys = |details: &TableDetails| {
        let mut texts: Vec<String> = details.keys.iter().map(key_text).collect();
        texts.sort();
        texts
    };
    let (left_keys, right_keys) = (keys(left), keys(right));
    if left_keys != right_keys {
        let what = if left_keys.iter().any(|key| key.starts_with("primary"))
            != right_keys.iter().any(|key| key.starts_with("primary"))
            || left_keys.first().filter(|k| k.starts_with("primary"))
                != right_keys.first().filter(|k| k.starts_with("primary"))
        {
            "the primary key differs"
        } else {
            "the foreign keys differ"
        };
        found.push(Difference::KeyChanged {
            table: table(),
            what: what.to_owned(),
        });
    }
}

fn column_def(column: &Column) -> ColumnDef {
    ColumnDef {
        name: column.name.clone(),
        data_type: column.data_type.clone(),
        not_null: !column.nullable,
        primary_key: false,
        auto_increment: false,
        default: column.default.clone().unwrap_or_default(),
    }
}

/// Puts the schema of the target into the first line of a `CREATE TABLE` statement that has none.
fn with_schema(kind: Kind, schema: &str, ddl: &str) -> String {
    if kind == Kind::Sqlite {
        return ddl.to_owned();
    }
    // `CREATE TABLE `name` (...` becomes `CREATE TABLE `schema`.`name` (...`.
    for prefix in ["CREATE TABLE ", "CREATE VIEW ", "CREATE ALGORITHM"] {
        if let Some(rest) = ddl.strip_prefix(prefix)
            && prefix != "CREATE ALGORITHM"
        {
            let quoted = format!("`{}`.", schema.replace('`', "``"));
            return format!("{prefix}{quoted}{rest}");
        }
    }
    ddl.to_owned()
}

/// The statements that make `right` (in the schema `target`) look like `left`. What would destroy
/// data (dropping a table, a column, an index) and what the database cannot do is written as a
/// comment, for the maintainer to decide.
#[must_use]
pub fn migration(
    kind: Kind,
    target: &str,
    left: &SchemaSnapshot,
    differences: &[Difference],
) -> Vec<String> {
    let mut script = Vec::new();
    let quote = |name: &str| match kind {
        Kind::Sqlite => format!("\"{}\"", name.replace('"', "\"\"")),
        Kind::MariaDb | Kind::MySql => format!("`{}`", name.replace('`', "``")),
    };
    let qualified = |name: &str| match kind {
        Kind::Sqlite => quote(name),
        Kind::MariaDb | Kind::MySql => format!("{}.{}", quote(target), quote(name)),
    };
    for difference in differences {
        match difference {
            Difference::TableAdded(table) => {
                if let Some(snapshot) = left.tables.get(table) {
                    script
                        .push(with_schema(kind, target, snapshot.ddl.trim_end_matches(';')) + ";");
                }
            }
            Difference::TableRemoved(table) => {
                script.push(format!("-- DROP TABLE {};", qualified(table)));
            }
            Difference::TableKindChanged(table) => {
                script.push(format!(
                    "-- {table} is a table in one schema and a view in the other"
                ));
            }
            Difference::ColumnAdded { table, column } => {
                if let Some(found) = left
                    .tables
                    .get(table)
                    .and_then(|t| t.details.columns.iter().find(|c| &c.name == column))
                    && let Ok(statements) = crate::create::statements(
                        kind,
                        &Creation::Column {
                            schema: target.to_owned(),
                            table: table.clone(),
                            column: column_def(found),
                        },
                    )
                {
                    script.extend(statements.into_iter().map(|sql| format!("{sql};")));
                }
            }
            Difference::ColumnRemoved { table, column } => {
                script.push(format!(
                    "-- ALTER TABLE {} DROP COLUMN {};",
                    qualified(table),
                    quote(column)
                ));
            }
            Difference::ColumnChanged {
                table,
                left: column,
                ..
            } => {
                if kind == Kind::Sqlite {
                    script.push(format!(
                        "-- SQLite cannot change the column {table}.{} ({})",
                        column.name,
                        column_text(column)
                    ));
                } else {
                    let mut sql = format!(
                        "ALTER TABLE {} MODIFY COLUMN {} {}",
                        qualified(table),
                        quote(&column.name),
                        column.data_type
                    );
                    if !column.nullable {
                        sql.push_str(" NOT NULL");
                    }
                    if let Some(default) = &column.default {
                        sql.push_str(&format!(" DEFAULT {default}"));
                    }
                    script.push(format!("{sql};"));
                }
            }
            Difference::IndexAdded { table, index } => {
                if let Some(found) = left
                    .tables
                    .get(table)
                    .and_then(|t| t.details.indexes.iter().find(|i| &i.name == index))
                {
                    script.extend(create_index(kind, target, table, found));
                }
            }
            Difference::IndexRemoved { table, index } => {
                let sql = match kind {
                    Kind::Sqlite => format!("DROP INDEX {}", quote(index)),
                    _ => format!("DROP INDEX {} ON {}", quote(index), qualified(table)),
                };
                script.push(format!("-- {sql};"));
            }
            Difference::IndexChanged { table, left: index } => {
                let drop = match kind {
                    Kind::Sqlite => format!("DROP INDEX {}", quote(&index.name)),
                    _ => format!("DROP INDEX {} ON {}", quote(&index.name), qualified(table)),
                };
                script.push(format!("{drop};"));
                script.extend(create_index(kind, target, table, index));
            }
            Difference::KeyChanged { table, what } => {
                script.push(format!("-- {table}: {what}; change it by hand"));
            }
        }
    }
    script
}

fn create_index(kind: Kind, schema: &str, table: &str, index: &Index) -> Vec<String> {
    crate::create::statements(
        kind,
        &Creation::Index {
            schema: schema.to_owned(),
            table: table.to_owned(),
            index: IndexDef {
                name: index.name.clone(),
                columns: index.columns.clone(),
                unique: index.unique,
            },
        },
    )
    .map(|statements| {
        statements
            .into_iter()
            .map(|sql| format!("{sql};"))
            .collect()
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, data_type: &str, nullable: bool) -> Column {
        Column {
            name: name.to_owned(),
            data_type: data_type.to_owned(),
            nullable,
            default: None,
            primary_key: false,
            foreign_key: false,
        }
    }

    fn table(columns: Vec<Column>, indexes: Vec<Index>, keys: Vec<Key>) -> TableSnapshot {
        TableSnapshot {
            kind: TableKind::Table,
            details: TableDetails {
                columns,
                keys,
                indexes,
            },
            ddl: "CREATE TABLE `t` (`id` INT)".to_owned(),
        }
    }

    fn schema(name: &str, tables: &[(&str, TableSnapshot)]) -> SchemaSnapshot {
        SchemaSnapshot {
            schema: name.to_owned(),
            kind: Kind::MariaDb,
            tables: tables
                .iter()
                .map(|(table, snapshot)| ((*table).to_owned(), snapshot.clone()))
                .collect(),
        }
    }

    fn primary(columns: &[&str]) -> Key {
        Key {
            name: "PRIMARY".to_owned(),
            columns: columns.iter().map(|c| (*c).to_owned()).collect(),
            kind: KeyKind::Primary,
        }
    }

    fn by_name(columns: &[&str], unique: bool) -> Index {
        Index {
            name: "by_name".to_owned(),
            columns: columns.iter().map(|c| (*c).to_owned()).collect(),
            unique,
        }
    }

    #[test]
    fn identical_schemas_have_no_differences() {
        let t = table(
            vec![column("id", "int", false)],
            vec![by_name(&["id"], false)],
            vec![primary(&["id"])],
        );
        let a = schema("a", &[("t", t.clone())]);
        let b = schema("b", &[("t", t)]);
        assert!(compare(&a, &b).is_empty());
    }

    #[test]
    fn tables_columns_indexes_and_keys_that_differ_are_found() {
        let left = schema(
            "dev",
            &[
                (
                    "customer",
                    table(
                        vec![
                            column("id", "int", false),
                            column("email", "varchar(255)", false),
                            column("phone", "varchar(20)", true),
                        ],
                        vec![by_name(&["email"], true)],
                        vec![primary(&["id"])],
                    ),
                ),
                (
                    "only_dev",
                    table(vec![column("id", "int", false)], vec![], vec![]),
                ),
            ],
        );
        let right = schema(
            "live",
            &[
                (
                    "customer",
                    table(
                        vec![
                            column("id", "int", false),
                            column("email", "varchar(100)", false),
                            column("fax", "varchar(20)", true),
                        ],
                        vec![by_name(&["email"], false)],
                        vec![primary(&["id", "email"])],
                    ),
                ),
                (
                    "only_live",
                    table(vec![column("id", "int", false)], vec![], vec![]),
                ),
            ],
        );
        let lines: Vec<String> = compare(&left, &right)
            .iter()
            .map(Difference::describe)
            .collect();
        assert_eq!(
            lines,
            [
                "~ column customer.email: varchar(100) NOT NULL \u{2192} varchar(255) NOT NULL",
                "+ column customer.phone",
                "- column customer.fax",
                "~ index customer.by_name",
                "~ customer: the primary key differs",
                "+ table only_dev",
                "- table only_live",
            ]
        );
    }

    #[test]
    fn the_migration_makes_the_second_schema_like_the_first_and_comments_what_destroys() {
        let left = schema(
            "dev",
            &[
                (
                    "customer",
                    table(
                        vec![
                            column("id", "int", false),
                            column("phone", "varchar(20)", true),
                        ],
                        vec![by_name(&["phone"], false)],
                        vec![primary(&["id"])],
                    ),
                ),
                (
                    "only_dev",
                    table(vec![column("id", "int", false)], vec![], vec![]),
                ),
            ],
        );
        let right = schema(
            "live",
            &[
                (
                    "customer",
                    table(
                        vec![column("id", "bigint", false), column("fax", "text", true)],
                        vec![],
                        vec![primary(&["id"])],
                    ),
                ),
                (
                    "only_live",
                    table(vec![column("id", "int", false)], vec![], vec![]),
                ),
            ],
        );
        let script = migration(Kind::MariaDb, "live", &left, &compare(&left, &right));
        assert_eq!(
            script,
            [
                "ALTER TABLE `live`.`customer` MODIFY COLUMN `id` int NOT NULL;",
                "ALTER TABLE `live`.`customer` ADD COLUMN `phone` varchar(20);",
                "-- ALTER TABLE `live`.`customer` DROP COLUMN `fax`;",
                "CREATE INDEX `by_name` ON `live`.`customer` (`phone`);",
                "CREATE TABLE `live`.`t` (`id` INT);",
                "-- DROP TABLE `live`.`only_live`;",
            ]
        );
    }

    #[test]
    fn sqlite_schemas_are_read_and_compared() {
        let make = |name: &str, sql: &str| {
            let path = std::env::temp_dir()
                .join(format!("phpr compare {name} {}.sqlite", std::process::id()));
            std::fs::remove_file(&path).ok();
            rusqlite::Connection::open(&path)
                .unwrap()
                .execute_batch(sql)
                .unwrap();
            (DataSource::sqlite(name, path.to_str().unwrap()), path)
        };
        let (a, path_a) = make(
            "a",
            "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL); CREATE INDEX t_name ON t (name);",
        );
        let (b, path_b) = make(
            "b",
            "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT); CREATE TABLE extra (x INT);",
        );
        let left = snapshot(&a, None, "main").unwrap();
        let right = snapshot(&b, None, "main").unwrap();
        let lines: Vec<String> = compare(&left, &right)
            .iter()
            .map(Difference::describe)
            .collect();
        assert_eq!(
            lines,
            [
                "~ column t.name: TEXT \u{2192} TEXT NOT NULL",
                "+ index t.t_name",
                "- table extra",
            ]
        );
        let script = migration(Kind::Sqlite, "main", &left, &compare(&left, &right));
        assert!(
            script[0].starts_with("-- SQLite cannot change the column t.name"),
            "{script:?}"
        );
        assert_eq!(script[1], "CREATE INDEX \"t_name\" ON \"t\" (\"name\");");
        assert_eq!(script[2], "-- DROP TABLE \"extra\";");
        std::fs::remove_file(path_a).unwrap();
        std::fs::remove_file(path_b).unwrap();
    }
}
