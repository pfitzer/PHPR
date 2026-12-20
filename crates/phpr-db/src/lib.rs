//! Database access for the Database tool window: the settings of a data source and connections to
//! MariaDB, MySQL and SQLite. Everything here blocks, so callers run it off the UI thread (see
//! ADR 0011).

mod compare;
mod console;
mod create;
mod credentials;
mod data;
mod diagram;
mod error;
mod schema;
mod settings;
mod structure;
mod tools;
mod transfer;

pub use compare::{
    Difference, SchemaSnapshot, TableSnapshot, compare as compare_schemas,
    migration as migration_script, snapshot as schema_snapshot,
};
pub use console::{
    Console, Outcome, RESULT_ROW_LIMIT, RunReport, StatementResult, statement_at, statement_ranges,
};
pub use create::{
    ColumnDef, Creation, IndexDef, create as apply_creation, statements as creation_statements,
};
pub use credentials::{Keychain, MemoryStore, PasswordStore};
pub use data::{
    Cell, Change, Order, Page, TableQuery, apply_changes, count_rows, export_csv, read_page,
};
pub use diagram::{
    BoxRow, Diagram, HEADER_HEIGHT, Link, MAX_ROWS, ROW_HEIGHT, TableBox, layout as diagram_layout,
    svg as diagram_svg,
};
pub use error::DbError;
pub use schema::{
    Column, Index, Key, KeyKind, SQLITE_SCHEMA, TableDetails, TableEntry, TableKind, ddl, schemas,
    server_schemas, table_columns, table_details, tables,
};
pub use settings::{DataSource, IntrospectionLevel, Kind, Password, SchemaSelection};
pub use structure::{
    Change as StructureChange, Object, apply as apply_structure, can_rename,
    statements as structure_statements,
};
pub use tools::{ToolCommand, ToolMode, ToolOptions, command as tool_command, default_program};
pub use transfer::{
    ExportOptions, Format, JsonOptions, SqlOptions, export, import_rows, map_columns, parse_csv,
};

use std::net::{IpAddr, ToSocketAddrs as _};
use std::time::Duration;

/// How long to wait for a server before giving up.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long one address of a host that has several gets: the next one is tried after it.
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(3);

/// The addresses of `host`, IPv4 first and each once (as the JDBC drivers of PhpStorm prefer
/// IPv4). `localhost` is both `::1` and `127.0.0.1`; a server that listens on one of them must
/// not fail because the other does not answer.
fn addresses(host: &str, port: u16) -> Result<Vec<IpAddr>, DbError> {
    let found = (host, port)
        .to_socket_addrs()
        .map_err(|err| DbError::Connect {
            message: format!("cannot find the host '{host}': {err}"),
        })?;
    Ok(ipv4_first(found.map(|address| address.ip()).collect()))
}

fn ipv4_first(mut found: Vec<IpAddr>) -> Vec<IpAddr> {
    let mut seen = Vec::new();
    found.retain(|ip| {
        let new = !seen.contains(ip);
        seen.push(*ip);
        new
    });
    // A stable sort keeps the order the system gave within each family.
    found.sort_by_key(|ip| ip.is_ipv6());
    found
}

/// Whether the server was not reached, so that another address may do: no connection, or no
/// answer in time. Anything else came from a server (a login, a protocol error).
fn unreachable(err: &mysql::Error) -> bool {
    matches!(
        err,
        mysql::Error::IoError(_)
            | mysql::Error::DriverError(
                mysql::DriverError::ConnectTimeout | mysql::DriverError::CouldNotConnect(_)
            )
    )
}

/// Whether `host` is this system: where a published port of a container or of a WSL distribution
/// shows up.
fn is_local_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

/// The IPv4 addresses in the output of `hostname -I` (only Windows asks WSL).
#[cfg(any(windows, test))]
fn parse_addresses(output: &str) -> Vec<IpAddr> {
    output
        .split_whitespace()
        .filter_map(|word| word.parse::<IpAddr>().ok())
        .filter(IpAddr::is_ipv4)
        .collect()
}

/// How long to wait for `wsl.exe` to tell the address of a distribution (it may have to start it).
#[cfg(windows)]
const WSL_ASK_LIMIT: Duration = Duration::from_secs(15);

/// The addresses of a WSL distribution as seen from Windows, from `hostname -I` in it. Empty if it
/// cannot be told.
#[cfg(windows)]
fn wsl_addresses(distribution: &str) -> Vec<IpAddr> {
    use std::io::Read as _;
    use std::os::windows::process::CommandExt as _;
    use std::process::{Command, Stdio};

    // CREATE_NO_WINDOW
    let spawned = Command::new("wsl.exe")
        .args(["-d", distribution, "-e", "hostname", "-I"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000)
        .spawn();
    let Ok(mut child) = spawned else {
        return Vec::new();
    };
    let Some(mut stdout) = child.stdout.take() else {
        return Vec::new();
    };
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        stdout.read_to_string(&mut text).ok();
        text
    });
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => break,
            Ok(None) if started.elapsed() >= WSL_ASK_LIMIT => {
                child.kill().ok();
                child.wait().ok();
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    parse_addresses(&reader.join().unwrap_or_default())
}

#[cfg(not(windows))]
fn wsl_addresses(_distribution: &str) -> Vec<IpAddr> {
    Vec::new()
}

/// One try to connect to `ip`.
fn connect_address(
    source: &DataSource,
    password: Option<&Password>,
    ip: IpAddr,
    timeout: Duration,
) -> Result<mysql::Conn, mysql::Error> {
    let options = mysql::OptsBuilder::new()
        .ip_or_hostname(Some(ip.to_string()))
        .tcp_port(source.port)
        .user(Some(source.user.clone()))
        .pass(password.map(|password| password.expose().to_owned()))
        .db_name((!source.database.is_empty()).then(|| source.database.clone()))
        .tcp_connect_timeout(Some(timeout))
        .read_timeout(Some(CONNECT_TIMEOUT))
        .write_timeout(Some(CONNECT_TIMEOUT));
    mysql::Conn::new(options)
}

/// Opens a connection, trying the addresses of the host one after the other. The error of the
/// first address is the one reported if none answers. A data source of a WSL project that is
/// on `localhost` tries the address of the distribution last: `localhost` only reaches it if
/// WSL forwards its ports.
fn connect_mysql(source: &DataSource, password: Option<&Password>) -> Result<mysql::Conn, DbError> {
    connect_mysql_with(source, password, wsl_addresses)
}

fn connect_mysql_with(
    source: &DataSource,
    password: Option<&Password>,
    wsl: impl Fn(&str) -> Vec<IpAddr>,
) -> Result<mysql::Conn, DbError> {
    let candidates = addresses(&source.host, source.port)?;
    let distribution = source
        .wsl_distribution
        .as_deref()
        .filter(|_| is_local_host(&source.host));
    let timeout = if candidates.len() > 1 || distribution.is_some() {
        ATTEMPT_TIMEOUT
    } else {
        CONNECT_TIMEOUT
    };
    let mut first = None;
    let mut tried = Vec::new();
    for ip in candidates {
        match connect_address(source, password, ip, timeout) {
            Ok(connection) => return Ok(connection),
            Err(err) if unreachable(&err) => {
                first.get_or_insert(err);
            }
            Err(err) => {
                return Err(DbError::Connect {
                    message: err.to_string(),
                });
            }
        }
        tried.push(ip);
    }
    if let Some(distribution) = distribution {
        for ip in wsl(distribution) {
            if tried.contains(&ip) {
                continue;
            }
            match connect_address(source, password, ip, timeout) {
                Ok(connection) => return Ok(connection),
                Err(err) if unreachable(&err) => {
                    first.get_or_insert(err);
                }
                Err(err) => {
                    return Err(DbError::Connect {
                        message: err.to_string(),
                    });
                }
            }
        }
    }
    Err(DbError::Connect {
        message: first.map_or_else(|| "no address".to_owned(), |err| err.to_string()),
    })
}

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

    let mut connection = connect_mysql(source, password)?;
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

    #[test]
    fn addresses_are_ipv4_first_and_once() {
        let v6: IpAddr = "::1".parse().unwrap();
        let v4: IpAddr = "127.0.0.1".parse().unwrap();
        let other: IpAddr = "10.0.0.2".parse().unwrap();
        assert_eq!(ipv4_first(vec![v6, v4, v6, other, v4]), [v4, other, v6]);
        assert_eq!(ipv4_first(Vec::new()), Vec::<IpAddr>::new());
    }

    #[test]
    fn only_a_missing_connection_lets_another_address_try() {
        let io = mysql::Error::IoError(std::io::Error::other("reset"));
        assert!(unreachable(&io));
        assert!(unreachable(&mysql::Error::DriverError(
            mysql::DriverError::ConnectTimeout
        )));
        assert!(unreachable(&mysql::Error::DriverError(
            mysql::DriverError::CouldNotConnect(None)
        )));
        assert!(!unreachable(&mysql::Error::DriverError(
            mysql::DriverError::PacketOutOfSync
        )));
    }

    #[test]
    fn the_address_of_a_distribution_is_tried_when_localhost_does_not_answer() {
        // Nothing listens on the loopback address `127.0.0.1`, but on `127.0.0.2`: that stands in
        // for the address of the WSL distribution.
        let listener = std::net::TcpListener::bind("127.0.0.2:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || listener.accept().is_ok());
        let mut source = DataSource::server(Kind::MariaDb, "Wsl");
        source.port = port;
        source.user = "root".to_owned();
        source.wsl_distribution = Some("Ubuntu".to_owned());
        let asked = std::cell::RefCell::new(Vec::new());
        let result = connect_mysql_with(&source, None, |distribution| {
            asked.borrow_mut().push(distribution.to_owned());
            vec!["127.0.0.2".parse().unwrap()]
        });
        assert!(result.is_err(), "the stand-in is not a server");
        assert!(
            server.join().unwrap(),
            "the distribution's address was never tried"
        );
        assert_eq!(asked.into_inner(), ["Ubuntu"]);
    }

    #[test]
    fn without_a_distribution_or_for_another_host_wsl_is_not_asked() {
        let mut source = DataSource::server(Kind::MariaDb, "Local");
        source.port = 1;
        source.user = "root".to_owned();
        let asked = std::cell::Cell::new(false);
        let _ = connect_mysql_with(&source, None, |_| {
            asked.set(true);
            Vec::new()
        });
        assert!(!asked.get());
        source.wsl_distribution = Some("Ubuntu".to_owned());
        source.host = "10.255.255.1".to_owned();
        source.port = 1;
        // A host that is not this system is not what a distribution forwards.
        assert!(!is_local_host(&source.host));
    }

    #[test]
    fn the_addresses_of_hostname_dash_i_are_read() {
        assert_eq!(
            parse_addresses("172.20.10.5 172.17.0.1 fd00::1 \n"),
            [
                "172.20.10.5".parse::<IpAddr>().unwrap(),
                "172.17.0.1".parse().unwrap()
            ]
        );
        assert!(parse_addresses("").is_empty());
        assert!(is_local_host("LocalHost") && is_local_host("::1") && !is_local_host("db"));
    }

    /// `localhost` is `::1` and `127.0.0.1`: a server on the IPv4 address is reached, whatever the
    /// system tries first.
    #[test]
    fn localhost_reaches_a_server_that_listens_on_ipv4_only() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || listener.accept().is_ok());
        let mut source = DataSource::server(Kind::MariaDb, "Local");
        source.host = "localhost".to_owned();
        source.port = port;
        source.user = "root".to_owned();
        // The stand-in closes the connection: no login, but it was reached.
        assert!(test_connection(&source, None).is_err());
        assert!(
            server.join().unwrap(),
            "the listener on 127.0.0.1 was never reached"
        );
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
