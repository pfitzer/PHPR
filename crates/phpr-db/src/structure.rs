//! Changing the structure of existing objects: dropping, truncating and renaming tables, views,
//! columns and indexes. The statements are built here (quoted for the database) so that the dialog
//! can show them before they run.

use mysql::prelude::Queryable as _;

use crate::{DataSource, DbError, Kind, Password, connect_mysql};

/// An object of a schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Object {
    /// A table.
    Table {
        /// The schema.
        schema: String,
        /// The table.
        table: String,
    },
    /// A view.
    View {
        /// The schema.
        schema: String,
        /// The view.
        view: String,
    },
    /// A column of a table.
    Column {
        /// The schema.
        schema: String,
        /// The table.
        table: String,
        /// The column.
        column: String,
    },
    /// An index of a table.
    Index {
        /// The schema.
        schema: String,
        /// The table.
        table: String,
        /// The index.
        index: String,
    },
}

impl Object {
    /// What it is called in a dialog: `table customer`, `column customer.email`.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Object::Table { table, .. } => format!("table {table}"),
            Object::View { view, .. } => format!("view {view}"),
            Object::Column { table, column, .. } => format!("column {table}.{column}"),
            Object::Index { table, index, .. } => format!("index {index} of {table}"),
        }
    }

    /// The name of the object itself.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Object::Table { table, .. } => table,
            Object::View { view, .. } => view,
            Object::Column { column, .. } => column,
            Object::Index { index, .. } => index,
        }
    }
}

/// What to do with an object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Remove it.
    Drop(Object),
    /// Remove all rows of a table.
    Truncate(Object),
    /// Give it another name.
    Rename(Object, String),
    /// Copy a table with its rows under another name (`schema.name` for another schema of a
    /// server). SQLite copies the columns and rows but not the keys and indexes.
    Copy(Object, String),
}

fn quote(kind: Kind, name: &str) -> String {
    match kind {
        Kind::Sqlite => format!("\"{}\"", name.replace('"', "\"\"")),
        Kind::MariaDb | Kind::MySql => format!("`{}`", name.replace('`', "``")),
    }
}

fn qualified(kind: Kind, schema: &str, name: &str) -> String {
    match kind {
        Kind::Sqlite => quote(kind, name),
        Kind::MariaDb | Kind::MySql => format!("{}.{}", quote(kind, schema), quote(kind, name)),
    }
}

fn invalid(message: &str) -> DbError {
    DbError::Invalid {
        message: message.to_owned(),
    }
}

/// Whether the database can rename this kind of object.
#[must_use]
pub fn can_rename(kind: Kind, object: &Object) -> bool {
    match object {
        Object::Table { .. } | Object::Column { .. } => true,
        // SQLite has no statement to rename a view or an index.
        Object::View { .. } | Object::Index { .. } => kind != Kind::Sqlite,
    }
}

/// The statements that do `change`, in the order they run.
///
/// # Errors
/// If the database cannot do it (`TRUNCATE` of a view, renaming a view in SQLite) or the new name
/// is empty or the same.
pub fn statements(kind: Kind, change: &Change) -> Result<Vec<String>, DbError> {
    let sqlite = kind == Kind::Sqlite;
    match change {
        Change::Drop(object) => Ok(vec![match object {
            Object::Table { schema, table } => {
                format!("DROP TABLE {}", qualified(kind, schema, table))
            }
            Object::View { schema, view } => format!("DROP VIEW {}", qualified(kind, schema, view)),
            Object::Column {
                schema,
                table,
                column,
            } => format!(
                "ALTER TABLE {} DROP COLUMN {}",
                qualified(kind, schema, table),
                quote(kind, column)
            ),
            Object::Index {
                schema,
                table,
                index,
            } => {
                if sqlite {
                    format!("DROP INDEX {}", quote(kind, index))
                } else {
                    format!(
                        "DROP INDEX {} ON {}",
                        quote(kind, index),
                        qualified(kind, schema, table)
                    )
                }
            }
        }]),
        Change::Truncate(Object::Table { schema, table }) => Ok(vec![if sqlite {
            // SQLite has no `TRUNCATE`.
            format!("DELETE FROM {}", quote(kind, table))
        } else {
            format!("TRUNCATE TABLE {}", qualified(kind, schema, table))
        }]),
        Change::Truncate(_) => Err(invalid("Only a table can be truncated")),
        Change::Copy(Object::Table { schema, table }, name) => {
            let name = name.trim();
            if name.is_empty() {
                return Err(invalid("The name of the copy is empty"));
            }
            let (target_schema, target) = match name.split_once('.') {
                Some((other, target)) if !sqlite => (other.trim(), target.trim()),
                _ => (schema.as_str(), name),
            };
            if target.is_empty() {
                return Err(invalid("The name of the copy is empty"));
            }
            if target_schema == schema && target == table {
                return Err(invalid("The copy needs another name than the table"));
            }
            let (from, to) = (
                qualified(kind, schema, table),
                qualified(kind, target_schema, target),
            );
            Ok(if sqlite {
                vec![format!("CREATE TABLE {to} AS SELECT * FROM {from}")]
            } else {
                vec![
                    format!("CREATE TABLE {to} LIKE {from}"),
                    format!("INSERT INTO {to} SELECT * FROM {from}"),
                ]
            })
        }
        Change::Copy(..) => Err(invalid("Only a table can be copied")),
        Change::Rename(object, new_name) => {
            let new_name = new_name.trim();
            if new_name.is_empty() {
                return Err(invalid("The new name is empty"));
            }
            if new_name == object.name() {
                return Err(invalid("The new name is the old one"));
            }
            if !can_rename(kind, object) {
                return Err(invalid("This database cannot rename that"));
            }
            Ok(vec![match object {
                Object::Table { schema, table }
                | Object::View {
                    schema,
                    view: table,
                } => {
                    if sqlite {
                        format!(
                            "ALTER TABLE {} RENAME TO {}",
                            quote(kind, table),
                            quote(kind, new_name)
                        )
                    } else {
                        format!(
                            "RENAME TABLE {} TO {}",
                            qualified(kind, schema, table),
                            qualified(kind, schema, new_name)
                        )
                    }
                }
                Object::Column {
                    schema,
                    table,
                    column,
                } => format!(
                    "ALTER TABLE {} RENAME COLUMN {} TO {}",
                    qualified(kind, schema, table),
                    quote(kind, column),
                    quote(kind, new_name)
                ),
                Object::Index {
                    schema,
                    table,
                    index,
                } => format!(
                    "ALTER TABLE {} RENAME INDEX {} TO {}",
                    qualified(kind, schema, table),
                    quote(kind, index),
                    quote(kind, new_name)
                ),
            }])
        }
    }
}

/// Runs the statements of `change`. SQLite runs them in a transaction; a statement that fails
/// leaves the object as it was (DDL of MariaDB and MySQL commits by itself, and each change here
/// is one statement).
///
/// # Errors
/// If the change is not possible or the database refuses it.
pub fn apply(
    source: &DataSource,
    password: Option<&Password>,
    change: &Change,
) -> Result<(), DbError> {
    source.validate()?;
    let statements = statements(source.kind, change)?;
    let failed = |err: &dyn std::fmt::Display| DbError::Query {
        message: err.to_string(),
    };
    match source.kind {
        Kind::Sqlite => {
            let mut connection = rusqlite::Connection::open_with_flags(
                &source.database,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_URI,
            )
            .map_err(|err| DbError::Connect {
                message: err.to_string(),
            })?;
            let transaction = connection.transaction().map_err(|err| failed(&err))?;
            for sql in &statements {
                transaction.execute_batch(sql).map_err(|err| failed(&err))?;
            }
            transaction.commit().map_err(|err| failed(&err))
        }
        Kind::MariaDb | Kind::MySql => {
            let mut connection = connect_mysql(source, password)?;
            for sql in &statements {
                connection.query_drop(sql).map_err(|err| failed(&err))?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Object {
        Object::Table {
            schema: "shop".to_owned(),
            table: "order".to_owned(),
        }
    }

    fn column() -> Object {
        Object::Column {
            schema: "shop".to_owned(),
            table: "order".to_owned(),
            column: "note".to_owned(),
        }
    }

    fn index() -> Object {
        Object::Index {
            schema: "shop".to_owned(),
            table: "order".to_owned(),
            index: "by_note".to_owned(),
        }
    }

    #[test]
    fn statements_are_quoted_for_each_database() {
        let drop = |kind, object| statements(kind, &Change::Drop(object)).unwrap();
        assert_eq!(drop(Kind::MySql, table()), ["DROP TABLE `shop`.`order`"]);
        assert_eq!(drop(Kind::Sqlite, table()), ["DROP TABLE \"order\""]);
        assert_eq!(
            drop(Kind::MariaDb, column()),
            ["ALTER TABLE `shop`.`order` DROP COLUMN `note`"]
        );
        assert_eq!(
            drop(Kind::MariaDb, index()),
            ["DROP INDEX `by_note` ON `shop`.`order`"]
        );
        assert_eq!(drop(Kind::Sqlite, index()), ["DROP INDEX \"by_note\""]);
        // A name with a quote cannot break out.
        let tricky = Object::Table {
            schema: "a`b".to_owned(),
            table: "c`; DROP TABLE x; --".to_owned(),
        };
        assert_eq!(
            drop(Kind::MySql, tricky),
            ["DROP TABLE `a``b`.`c``; DROP TABLE x; --`"]
        );
    }

    #[test]
    fn a_table_is_copied_with_its_structure_where_the_database_can() {
        let copy = |kind, name: &str| statements(kind, &Change::Copy(table(), name.to_owned()));
        assert_eq!(
            copy(Kind::MySql, "order_copy").unwrap(),
            [
                "CREATE TABLE `shop`.`order_copy` LIKE `shop`.`order`",
                "INSERT INTO `shop`.`order_copy` SELECT * FROM `shop`.`order`"
            ]
        );
        assert_eq!(
            copy(Kind::MariaDb, "archive.order").unwrap()[0],
            "CREATE TABLE `archive`.`order` LIKE `shop`.`order`"
        );
        assert_eq!(
            copy(Kind::Sqlite, "order_copy").unwrap(),
            ["CREATE TABLE \"order_copy\" AS SELECT * FROM \"order\""]
        );
        assert!(copy(Kind::MySql, "order").is_err());
        assert!(copy(Kind::MySql, " ").is_err());
        assert!(statements(Kind::MySql, &Change::Copy(column(), "x".to_owned())).is_err());
    }

    #[test]
    fn truncate_is_a_delete_in_sqlite_and_only_for_tables() {
        assert_eq!(
            statements(Kind::MySql, &Change::Truncate(table())).unwrap(),
            ["TRUNCATE TABLE `shop`.`order`"]
        );
        assert_eq!(
            statements(Kind::Sqlite, &Change::Truncate(table())).unwrap(),
            ["DELETE FROM \"order\""]
        );
        assert!(statements(Kind::MySql, &Change::Truncate(column())).is_err());
    }

    #[test]
    fn renames_use_the_statement_the_database_has() {
        let rename =
            |kind, object, name: &str| statements(kind, &Change::Rename(object, name.to_owned()));
        assert_eq!(
            rename(Kind::MySql, table(), "orders").unwrap(),
            ["RENAME TABLE `shop`.`order` TO `shop`.`orders`"]
        );
        assert_eq!(
            rename(Kind::Sqlite, table(), "orders").unwrap(),
            ["ALTER TABLE \"order\" RENAME TO \"orders\""]
        );
        assert_eq!(
            rename(Kind::Sqlite, column(), "comment").unwrap(),
            ["ALTER TABLE \"order\" RENAME COLUMN \"note\" TO \"comment\""]
        );
        assert_eq!(
            rename(Kind::MariaDb, index(), "by_comment").unwrap(),
            ["ALTER TABLE `shop`.`order` RENAME INDEX `by_note` TO `by_comment`"]
        );
        // SQLite cannot rename an index, and names must be new.
        assert!(rename(Kind::Sqlite, index(), "x").is_err());
        assert!(!can_rename(Kind::Sqlite, &index()));
        assert!(rename(Kind::MySql, table(), "  ").is_err());
        assert!(rename(Kind::MySql, table(), "order").is_err());
    }

    fn database(name: &str) -> (std::path::PathBuf, DataSource) {
        let path = std::env::temp_dir().join(format!(
            "phpr structure {name} {}.sqlite",
            std::process::id()
        ));
        std::fs::remove_file(&path).ok();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE person (id INTEGER PRIMARY KEY, name TEXT, note TEXT);
                 CREATE INDEX person_name ON person (name);
                 INSERT INTO person (name) VALUES ('a'), ('b');",
            )
            .unwrap();
        let source = DataSource::sqlite("Test", path.to_str().unwrap());
        (path, source)
    }

    fn object(table: &str) -> Object {
        Object::Table {
            schema: "main".to_owned(),
            table: table.to_owned(),
        }
    }

    #[test]
    fn sqlite_objects_are_renamed_truncated_and_dropped() {
        let (path, source) = database("apply");
        let count = |sql: &str| -> i64 {
            rusqlite::Connection::open(&path)
                .unwrap()
                .query_row(sql, [], |row| row.get(0))
                .unwrap()
        };
        apply(
            &source,
            None,
            &Change::Rename(object("person"), "people".to_owned()),
        )
        .unwrap();
        assert_eq!(count("SELECT COUNT(*) FROM people"), 2);
        let note = Object::Column {
            schema: "main".to_owned(),
            table: "people".to_owned(),
            column: "note".to_owned(),
        };
        apply(
            &source,
            None,
            &Change::Rename(note.clone(), "comment".to_owned()),
        )
        .unwrap();
        assert_eq!(count("SELECT COUNT(comment) FROM people"), 0);
        let comment = Object::Column {
            schema: "main".to_owned(),
            table: "people".to_owned(),
            column: "comment".to_owned(),
        };
        apply(&source, None, &Change::Drop(comment)).unwrap();
        apply(&source, None, &Change::Truncate(object("people"))).unwrap();
        assert_eq!(count("SELECT COUNT(*) FROM people"), 0);
        apply(&source, None, &Change::Drop(object("people"))).unwrap();
        assert_eq!(
            count(
                "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE 'people%' OR name = 'person_name'"
            ),
            0,
            "the index went with the table"
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_failing_change_leaves_the_object_as_it_was() {
        let (path, source) = database("fail");
        let result = apply(&source, None, &Change::Drop(object("nowhere")));
        assert!(matches!(result, Err(DbError::Query { .. })));
        let result = apply(
            &source,
            None,
            &Change::Rename(object("person"), "person_name".to_owned()),
        );
        // An index of that name exists: SQLite refuses, and `person` is still there.
        assert!(result.is_err());
        let rows: i64 = rusqlite::Connection::open(&path)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM person", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 2);
        std::fs::remove_file(path).unwrap();
    }
}
