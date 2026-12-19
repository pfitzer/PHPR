//! The settings of a data source (what `Data Sources and Drivers` edits) and the password that is
//! kept apart from them.

use std::fmt;

use crate::DbError;

/// The databases PHPR can connect to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// MariaDB.
    MariaDb,
    /// MySQL.
    MySql,
    /// An SQLite database file.
    Sqlite,
}

impl Kind {
    /// The name in the UI.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Kind::MariaDb => "MariaDB",
            Kind::MySql => "MySQL",
            Kind::Sqlite => "SQLite",
        }
    }

    /// The port the server listens on by default (none for a file).
    #[must_use]
    pub fn default_port(self) -> Option<u16> {
        match self {
            Kind::MariaDb | Kind::MySql => Some(3306),
            Kind::Sqlite => None,
        }
    }

    /// A short name for the settings file.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Kind::MariaDb => "mariadb",
            Kind::MySql => "mysql",
            Kind::Sqlite => "sqlite",
        }
    }

    /// The kind with this settings name.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Kind> {
        [Kind::MariaDb, Kind::MySql, Kind::Sqlite]
            .into_iter()
            .find(|kind| kind.id() == id)
    }

    /// Whether the data source is a server (host, port, user) and not a file.
    #[must_use]
    pub fn is_server(self) -> bool {
        self != Kind::Sqlite
    }
}

/// A password. It is not shown by `Debug` and not part of the settings.
#[derive(Clone, PartialEq, Eq)]
pub struct Password(String);

impl Password {
    /// Wraps a password.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Password {
        Password(text.into())
    }

    /// The password itself, for handing it to a driver.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(<hidden>)")
    }
}

/// A new id for a data source: the time and a counter, so that two made in the same instant differ.
fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    format!(
        "{nanos:x}-{:x}-{:x}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// How much of a schema the tree reads: the names of the tables, their columns, or everything
/// (keys and indexes as well).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IntrospectionLevel {
    /// Level 1: schemas and the names of tables and views.
    Names,
    /// Level 2: and the columns of a table.
    Columns,
    /// Level 3: and the keys and indexes.
    #[default]
    Everything,
}

impl IntrospectionLevel {
    /// The level of a number (1 to 3); anything else is the full level.
    #[must_use]
    pub fn from_number(number: u8) -> IntrospectionLevel {
        match number {
            1 => IntrospectionLevel::Names,
            2 => IntrospectionLevel::Columns,
            _ => IntrospectionLevel::Everything,
        }
    }

    /// The number of the level.
    #[must_use]
    pub fn number(self) -> u8 {
        match self {
            IntrospectionLevel::Names => 1,
            IntrospectionLevel::Columns => 2,
            IntrospectionLevel::Everything => 3,
        }
    }
}

/// Which schemas of a server a data source shows (the `Schemas` tab).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaSelection {
    /// `All schemas`, the system schemas included.
    pub all: bool,
    /// `Default schema`: the database of the data source, or all but the system schemas if it
    /// names none.
    pub default: bool,
    /// Schemas chosen by name, in addition.
    pub names: Vec<String>,
}

impl Default for SchemaSelection {
    fn default() -> SchemaSelection {
        SchemaSelection {
            all: false,
            default: true,
            names: Vec::new(),
        }
    }
}

/// The settings of one data source, without the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataSource {
    /// Tells the data source apart; it names the password in the keychain and survives renaming.
    pub id: String,
    /// The name in the tree.
    pub name: String,
    /// The kind of database.
    pub kind: Kind,
    /// The host of a server.
    pub host: String,
    /// The port of a server.
    pub port: u16,
    /// The user of a server.
    pub user: String,
    /// The database of a server (may be empty), or the path of the SQLite file.
    pub database: String,
    /// The WSL distribution the server runs in, for a data source of a project there: if
    /// `localhost` does not reach the server, the address of the distribution is tried.
    pub wsl_distribution: Option<String>,
    /// The schemas the tree shows.
    pub schemas: SchemaSelection,
    /// How much of them the tree reads.
    pub introspection: IntrospectionLevel,
}

impl DataSource {
    /// A server on the local host with the default port.
    #[must_use]
    pub fn server(kind: Kind, name: &str) -> DataSource {
        DataSource {
            id: new_id(),
            name: name.to_owned(),
            kind,
            host: "localhost".to_owned(),
            port: kind.default_port().unwrap_or_default(),
            user: String::new(),
            database: String::new(),
            wsl_distribution: None,
            schemas: SchemaSelection::default(),
            introspection: IntrospectionLevel::default(),
        }
    }

    /// An SQLite database file.
    #[must_use]
    pub fn sqlite(name: &str, path: &str) -> DataSource {
        DataSource {
            id: new_id(),
            name: name.to_owned(),
            kind: Kind::Sqlite,
            host: String::new(),
            port: 0,
            user: String::new(),
            database: path.to_owned(),
            wsl_distribution: None,
            schemas: SchemaSelection::default(),
            introspection: IntrospectionLevel::default(),
        }
    }

    /// Checks that everything needed to connect is there.
    ///
    /// # Errors
    /// [`DbError::Invalid`] naming the first thing that is missing.
    pub fn validate(&self) -> Result<(), DbError> {
        let missing = |what: &str| DbError::Invalid {
            message: format!("{what} is missing"),
        };
        if self.kind.is_server() {
            if self.host.trim().is_empty() {
                return Err(missing("The host"));
            }
            if self.port == 0 {
                return Err(missing("The port"));
            }
        } else if self.database.trim().is_empty() {
            return Err(missing("The file"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_never_printed() {
        let password = Password::new("secret");
        assert_eq!(format!("{password:?}"), "Password(<hidden>)");
        assert_eq!(password.expose(), "secret");
    }

    #[test]
    fn kinds_have_settings_names_and_data_sources_have_distinct_ids() {
        for kind in [Kind::MariaDb, Kind::MySql, Kind::Sqlite] {
            assert_eq!(Kind::from_id(kind.id()), Some(kind));
        }
        assert_eq!(Kind::from_id("oracle"), None);
        assert_ne!(
            DataSource::server(Kind::MySql, "a").id,
            DataSource::server(Kind::MySql, "a").id
        );
    }

    #[test]
    fn servers_start_with_the_default_port_and_files_have_none() {
        assert_eq!(DataSource::server(Kind::MariaDb, "a").port, 3306);
        assert_eq!(Kind::Sqlite.default_port(), None);
        assert_eq!(Kind::MySql.label(), "MySQL");
    }
}
