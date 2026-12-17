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

/// The settings of one data source, without the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataSource {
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
}

impl DataSource {
    /// A server on the local host with the default port.
    #[must_use]
    pub fn server(kind: Kind, name: &str) -> DataSource {
        DataSource {
            name: name.to_owned(),
            kind,
            host: "localhost".to_owned(),
            port: kind.default_port().unwrap_or_default(),
            user: String::new(),
            database: String::new(),
        }
    }

    /// An SQLite database file.
    #[must_use]
    pub fn sqlite(name: &str, path: &str) -> DataSource {
        DataSource {
            name: name.to_owned(),
            kind: Kind::Sqlite,
            host: String::new(),
            port: 0,
            user: String::new(),
            database: path.to_owned(),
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
    fn servers_start_with_the_default_port_and_files_have_none() {
        assert_eq!(DataSource::server(Kind::MariaDb, "a").port, 3306);
        assert_eq!(Kind::Sqlite.default_port(), None);
        assert_eq!(Kind::MySql.label(), "MySQL");
    }
}
