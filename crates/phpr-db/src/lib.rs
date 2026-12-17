//! Database access for the Database tool window: the settings of a data source and connections to
//! MariaDB, MySQL and SQLite. Everything here blocks, so callers run it off the UI thread (see
//! ADR 0011).

mod credentials;
mod error;
mod settings;

pub use credentials::{Keychain, MemoryStore, PasswordStore};
pub use error::DbError;
pub use settings::{DataSource, Kind, Password};

use std::time::Duration;

/// How long to wait for a server before giving up.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// What a successful connection says about the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    /// The product, for example `MariaDB`, `MySQL` or `SQLite`.
    pub product: String,
    /// The version the server reports.
    pub version: String,
}

/// Connects to `source` and asks the server for its version (`Test Connection`).
///
/// # Errors
/// If the settings are incomplete, the server cannot be reached or refuses the login.
pub fn test_connection(
    source: &DataSource,
    password: Option<&Password>,
) -> Result<ServerInfo, DbError> {
    source.validate()?;
    match source.kind {
        Kind::MariaDb | Kind::MySql => test_mysql(source, password),
        Kind::Sqlite => test_sqlite(source),
    }
}

fn test_mysql(source: &DataSource, password: Option<&Password>) -> Result<ServerInfo, DbError> {
    use mysql::prelude::Queryable as _;

    let options = mysql::OptsBuilder::new()
        .ip_or_hostname(Some(source.host.clone()))
        .tcp_port(source.port)
        .user(Some(source.user.clone()))
        .pass(password.map(|password| password.expose().to_owned()))
        .db_name((!source.database.is_empty()).then(|| source.database.clone()))
        .tcp_connect_timeout(Some(CONNECT_TIMEOUT))
        .read_timeout(Some(CONNECT_TIMEOUT))
        .write_timeout(Some(CONNECT_TIMEOUT));
    let mut connection = mysql::Conn::new(options).map_err(|err| DbError::Connect {
        message: err.to_string(),
    })?;
    let version: Option<String> =
        connection
            .query_first("SELECT VERSION()")
            .map_err(|err| DbError::Query {
                message: err.to_string(),
            })?;
    let version = version.unwrap_or_default();
    // MariaDB says so in its version string (`11.4.2-MariaDB`), MySQL does not.
    let product = if version.to_ascii_lowercase().contains("mariadb") {
        "MariaDB"
    } else {
        "MySQL"
    };
    Ok(ServerInfo {
        product: product.to_owned(),
        version,
    })
}

fn test_sqlite(source: &DataSource) -> Result<ServerInfo, DbError> {
    // The file must be there: a typo in the path must not silently create an empty database.
    let connection = rusqlite::Connection::open_with_flags(
        &source.database,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(|err| DbError::Connect {
        message: err.to_string(),
    })?;
    let version: String = connection
        .query_row("SELECT sqlite_version()", [], |row| row.get(0))
        .map_err(|err| DbError::Query {
            message: err.to_string(),
        })?;
    Ok(ServerInfo {
        product: "SQLite".to_owned(),
        version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sqlite_file(name: &str) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("phpr db {name} {}.sqlite", std::process::id()));
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY)")
            .unwrap();
        path
    }

    #[test]
    fn a_sqlite_file_connects_and_reports_its_version() {
        let path = sqlite_file("connect");
        let source = DataSource::sqlite("Local", path.to_str().unwrap());
        let info = test_connection(&source, None).unwrap();
        assert_eq!(info.product, "SQLite");
        assert!(info.version.starts_with('3'), "{}", info.version);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_missing_sqlite_file_is_an_error_and_is_not_created() {
        let path =
            std::env::temp_dir().join(format!("phpr db missing {}.sqlite", std::process::id()));
        let source = DataSource::sqlite("Local", path.to_str().unwrap());
        assert!(matches!(
            test_connection(&source, None),
            Err(DbError::Connect { .. })
        ));
        assert!(!path.exists());
    }

    #[test]
    fn incomplete_settings_are_refused_before_connecting() {
        let source = DataSource::sqlite("Local", "");
        assert!(matches!(
            test_connection(&source, None),
            Err(DbError::Invalid { .. })
        ));
        let mut server = DataSource::server(Kind::MySql, "Local");
        server.host.clear();
        assert!(matches!(
            test_connection(&server, None),
            Err(DbError::Invalid { .. })
        ));
    }

    #[test]
    fn a_server_that_is_not_there_gives_an_error_not_a_hang() {
        // Nothing listens on port 1 of the local host.
        let mut source = DataSource::server(Kind::MariaDb, "Nowhere");
        source.host = "127.0.0.1".to_owned();
        source.port = 1;
        source.user = "root".to_owned();
        assert!(matches!(
            test_connection(&source, None),
            Err(DbError::Connect { .. })
        ));
    }

    /// Runs against a real server named by `PHPR_TEST_MYSQL` (`host:port:user:password`).
    #[test]
    fn a_real_mysql_or_mariadb_server_answers_with_its_version() {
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
        let info = test_connection(&source, Some(&Password::new(*password))).unwrap();
        assert!(["MariaDB", "MySQL"].contains(&info.product.as_str()));
        // The product follows the version string, for example `11.4.2-MariaDB`.
        assert_eq!(
            info.version.to_ascii_lowercase().contains("mariadb"),
            info.product == "MariaDB",
            "{info:?}"
        );
        let wrong = test_connection(&source, Some(&Password::new("wrong password")));
        assert!(matches!(wrong, Err(DbError::Connect { .. })));
    }
}
