//! Creating tables, columns and indexes: the definitions the dialog edits, the `CREATE`/`ALTER`
//! statements for them (quoted for the database, so that the dialog can preview them) and running
//! them.

use mysql::prelude::Queryable as _;

use crate::{DataSource, DbError, Kind, Password, connect_mysql};

/// A column of a table that is defined.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColumnDef {
    /// The name.
    pub name: String,
    /// The type as the database writes it: `INT`, `VARCHAR(255)`, `TEXT`.
    pub data_type: String,
    /// `NOT NULL`.
    pub not_null: bool,
    /// Part of the primary key.
    pub primary_key: bool,
    /// Counts up by itself (`AUTO_INCREMENT`, `AUTOINCREMENT`).
    pub auto_increment: bool,
    /// The default as an SQL expression (`0`, `'new'`, `CURRENT_TIMESTAMP`); empty for none.
    pub default: String,
}

/// An index that is defined.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexDef {
    /// The name.
    pub name: String,
    /// The columns, in order.
    pub columns: Vec<String>,
    /// `UNIQUE`.
    pub unique: bool,
}

/// What to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Creation {
    /// A table with its columns.
    Table {
        /// The schema.
        schema: String,
        /// The name.
        name: String,
        /// The columns.
        columns: Vec<ColumnDef>,
    },
    /// A column of an existing table.
    Column {
        /// The schema.
        schema: String,
        /// The table.
        table: String,
        /// The column.
        column: ColumnDef,
    },
    /// An index of an existing table.
    Index {
        /// The schema.
        schema: String,
        /// The table.
        table: String,
        /// The index.
        index: IndexDef,
    },
}

fn invalid(message: &str) -> DbError {
    DbError::Invalid {
        message: message.to_owned(),
    }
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

/// `name TYPE NOT NULL DEFAULT x AUTO_INCREMENT`. In SQLite a lone integer primary key is written
/// inline (`INTEGER PRIMARY KEY AUTOINCREMENT`), which is the only way it counts up.
fn column_sql(kind: Kind, column: &ColumnDef, inline_key: bool) -> Result<String, DbError> {
    let name = column.name.trim();
    let data_type = column.data_type.trim();
    if name.is_empty() {
        return Err(invalid("A column has no name"));
    }
    if data_type.is_empty() {
        return Err(invalid(&format!("The column {name} has no type")));
    }
    let mut sql = format!("{} {data_type}", quote(kind, name));
    if column.not_null && !(inline_key && kind == Kind::Sqlite) {
        sql.push_str(" NOT NULL");
    }
    if inline_key && kind == Kind::Sqlite {
        sql.push_str(" PRIMARY KEY");
        if column.auto_increment {
            sql.push_str(" AUTOINCREMENT");
        }
    }
    let default = column.default.trim();
    if !default.is_empty() {
        sql.push_str(&format!(" DEFAULT {default}"));
    }
    if column.auto_increment && kind != Kind::Sqlite {
        sql.push_str(" AUTO_INCREMENT");
    }
    Ok(sql)
}

/// The statements that create `creation`, in the order they run.
///
/// # Errors
/// If a name or a type is missing, a name is used twice, or the database cannot do what is
/// asked (an `AUTOINCREMENT` column that is not the only primary key in SQLite).
pub fn statements(kind: Kind, creation: &Creation) -> Result<Vec<String>, DbError> {
    match creation {
        Creation::Table {
            schema,
            name,
            columns,
        } => {
            let name = name.trim();
            if name.is_empty() {
                return Err(invalid("The table has no name"));
            }
            if columns.is_empty() {
                return Err(invalid("The table has no columns"));
            }
            let mut seen: Vec<String> = Vec::new();
            for column in columns {
                let lower = column.name.trim().to_lowercase();
                if seen.contains(&lower) {
                    return Err(invalid(&format!(
                        "The column {} is there twice",
                        column.name.trim()
                    )));
                }
                seen.push(lower);
            }
            let keys: Vec<&ColumnDef> = columns.iter().filter(|c| c.primary_key).collect();
            let autos = columns.iter().filter(|c| c.auto_increment).count();
            if autos > 1 {
                return Err(invalid("Only one column can count up by itself"));
            }
            if autos == 1 && keys.len() != 1 {
                return Err(invalid(
                    "A column that counts up by itself must be the only primary key",
                ));
            }
            let inline = kind == Kind::Sqlite && keys.len() == 1;
            if kind == Kind::Sqlite && autos == 1 && !keys[0].auto_increment {
                return Err(invalid(
                    "In SQLite only the primary key can count up by itself",
                ));
            }
            if kind == Kind::Sqlite
                && autos == 1
                && !keys[0].data_type.trim().eq_ignore_ascii_case("integer")
            {
                return Err(invalid(
                    "In SQLite a column that counts up must be of type INTEGER",
                ));
            }
            let mut lines = Vec::new();
            for column in columns {
                lines.push(format!(
                    "  {}",
                    column_sql(kind, column, inline && column.primary_key)?
                ));
            }
            if !keys.is_empty() && !inline {
                let names: Vec<String> = keys
                    .iter()
                    .map(|column| quote(kind, column.name.trim()))
                    .collect();
                lines.push(format!("  PRIMARY KEY ({})", names.join(", ")));
            }
            Ok(vec![format!(
                "CREATE TABLE {} (\n{}\n)",
                qualified(kind, schema, name),
                lines.join(",\n")
            )])
        }
        Creation::Column {
            schema,
            table,
            column,
        } => {
            if column.primary_key {
                return Err(invalid("A primary key cannot be added with a column"));
            }
            if column.auto_increment && kind == Kind::Sqlite {
                return Err(invalid(
                    "SQLite cannot add a column that counts up by itself",
                ));
            }
            Ok(vec![format!(
                "ALTER TABLE {} ADD COLUMN {}",
                qualified(kind, schema, table),
                column_sql(kind, column, false)?
            )])
        }
        Creation::Index {
            schema,
            table,
            index,
        } => {
            let name = index.name.trim();
            if name.is_empty() {
                return Err(invalid("The index has no name"));
            }
            let columns: Vec<String> = index
                .columns
                .iter()
                .map(|column| column.trim())
                .filter(|column| !column.is_empty())
                .map(|column| quote(kind, column))
                .collect();
            if columns.is_empty() {
                return Err(invalid("The index has no columns"));
            }
            let unique = if index.unique { "UNIQUE " } else { "" };
            Ok(vec![match kind {
                Kind::Sqlite => format!(
                    "CREATE {unique}INDEX {} ON {} ({})",
                    quote(kind, name),
                    quote(kind, table),
                    columns.join(", ")
                ),
                Kind::MariaDb | Kind::MySql => format!(
                    "CREATE {unique}INDEX {} ON {} ({})",
                    quote(kind, name),
                    qualified(kind, schema, table),
                    columns.join(", ")
                ),
            }])
        }
    }
}

/// Runs the statements of `creation`. SQLite runs them in a transaction.
///
/// # Errors
/// If the definition is not valid or the database refuses it.
pub fn create(
    source: &DataSource,
    password: Option<&Password>,
    creation: &Creation,
) -> Result<(), DbError> {
    source.validate()?;
    let statements = statements(source.kind, creation)?;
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

    fn column(name: &str, data_type: &str) -> ColumnDef {
        ColumnDef {
            name: name.to_owned(),
            data_type: data_type.to_owned(),
            ..ColumnDef::default()
        }
    }

    fn shop() -> Creation {
        Creation::Table {
            schema: "shop".to_owned(),
            name: "order".to_owned(),
            columns: vec![
                ColumnDef {
                    primary_key: true,
                    auto_increment: true,
                    not_null: true,
                    ..column("id", "INTEGER")
                },
                ColumnDef {
                    not_null: true,
                    default: "'new'".to_owned(),
                    ..column("state", "VARCHAR(20)")
                },
                column("note", "TEXT"),
            ],
        }
    }

    #[test]
    fn a_table_is_written_for_each_database() {
        let mysql = statements(Kind::MariaDb, &shop()).unwrap();
        assert_eq!(
            mysql[0],
            "CREATE TABLE `shop`.`order` (\n  `id` INTEGER NOT NULL AUTO_INCREMENT,\n  `state` VARCHAR(20) NOT NULL DEFAULT 'new',\n  `note` TEXT,\n  PRIMARY KEY (`id`)\n)"
        );
        let sqlite = statements(Kind::Sqlite, &shop()).unwrap();
        assert_eq!(
            sqlite[0],
            "CREATE TABLE \"order\" (\n  \"id\" INTEGER PRIMARY KEY AUTOINCREMENT,\n  \"state\" VARCHAR(20) NOT NULL DEFAULT 'new',\n  \"note\" TEXT\n)"
        );
    }

    #[test]
    fn a_composite_key_is_a_clause() {
        let creation = Creation::Table {
            schema: "s".to_owned(),
            name: "link".to_owned(),
            columns: vec![
                ColumnDef {
                    primary_key: true,
                    ..column("a", "INT")
                },
                ColumnDef {
                    primary_key: true,
                    ..column("b", "INT")
                },
            ],
        };
        let sql = &statements(Kind::Sqlite, &creation).unwrap()[0];
        assert!(sql.contains("PRIMARY KEY (\"a\", \"b\")"), "{sql}");
    }

    #[test]
    fn wrong_definitions_are_refused_with_the_reason() {
        let table = |columns: Vec<ColumnDef>, name: &str| Creation::Table {
            schema: "s".to_owned(),
            name: name.to_owned(),
            columns,
        };
        let error =
            |creation: Creation| statements(Kind::MySql, &creation).unwrap_err().to_string();
        assert!(error(table(vec![column("a", "INT")], " ")).contains("no name"));
        assert!(error(table(Vec::new(), "t")).contains("no columns"));
        assert!(error(table(vec![column("a", "")], "t")).contains("no type"));
        assert!(error(table(vec![column("a", "INT"), column("A", "INT")], "t")).contains("twice"));
        let auto_without_key = ColumnDef {
            auto_increment: true,
            ..column("a", "INT")
        };
        assert!(error(table(vec![auto_without_key], "t")).contains("only primary key"));
    }

    #[test]
    fn columns_and_indexes_are_added_to_a_table() {
        let add = Creation::Column {
            schema: "shop".to_owned(),
            table: "order".to_owned(),
            column: ColumnDef {
                default: "0".to_owned(),
                not_null: true,
                ..column("total", "INT")
            },
        };
        assert_eq!(
            statements(Kind::MySql, &add).unwrap(),
            ["ALTER TABLE `shop`.`order` ADD COLUMN `total` INT NOT NULL DEFAULT 0"]
        );
        let index = Creation::Index {
            schema: "shop".to_owned(),
            table: "order".to_owned(),
            index: IndexDef {
                name: "by_state".to_owned(),
                columns: vec!["state".to_owned(), " total ".to_owned(), String::new()],
                unique: true,
            },
        };
        assert_eq!(
            statements(Kind::Sqlite, &index).unwrap(),
            ["CREATE UNIQUE INDEX \"by_state\" ON \"order\" (\"state\", \"total\")"]
        );
        assert!(
            statements(
                Kind::Sqlite,
                &Creation::Index {
                    schema: "s".to_owned(),
                    table: "t".to_owned(),
                    index: IndexDef::default()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn a_sqlite_table_with_a_counting_key_and_an_index_is_created_and_used() {
        let path = std::env::temp_dir().join(format!("phpr create {}.sqlite", std::process::id()));
        std::fs::remove_file(&path).ok();
        rusqlite::Connection::open(&path).unwrap();
        let source = DataSource::sqlite("Test", path.to_str().unwrap());
        create(&source, None, &shop()).unwrap();
        create(
            &source,
            None,
            &Creation::Column {
                schema: "main".to_owned(),
                table: "order".to_owned(),
                column: column("total", "INT"),
            },
        )
        .unwrap();
        create(
            &source,
            None,
            &Creation::Index {
                schema: "main".to_owned(),
                table: "order".to_owned(),
                index: IndexDef {
                    name: "by_state".to_owned(),
                    columns: vec!["state".to_owned()],
                    unique: false,
                },
            },
        )
        .unwrap();
        {
            let connection = rusqlite::Connection::open(&path).unwrap();
            connection
                .execute_batch("INSERT INTO \"order\" (note) VALUES ('a'), ('b')")
                .unwrap();
            let ids: i64 = connection
                .query_row("SELECT MAX(id) FROM \"order\"", [], |row| row.get(0))
                .unwrap();
            assert_eq!(ids, 2, "the key counts up by itself");
            let state: String = connection
                .query_row("SELECT state FROM \"order\" WHERE id = 1", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(state, "new");
        }
        // The same table twice is refused and leaves everything as it was.
        assert!(matches!(
            create(&source, None, &shop()),
            Err(DbError::Query { .. })
        ));
        std::fs::remove_file(path).unwrap();
    }
}
