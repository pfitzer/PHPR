//! Finding databases a project talks to, so that a data source can be offered: the settings in
//! `.env`, the database services of the Compose file and the running database containers. Nothing
//! here connects to a database or stores a password: the maintainer chooses what becomes a data
//! source.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::docker::{Docker, DockerError};

/// The kind of database found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatabaseKind {
    /// MariaDB.
    MariaDb,
    /// MySQL (and Percona).
    MySql,
    /// An SQLite file.
    Sqlite,
}

/// A database that was found, with how to reach it from this system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseCandidate {
    /// Where it was found, for the menu: `.env`, `Compose service db`, `container erp-db-1`.
    pub origin: String,
    /// A name for the data source.
    pub name: String,
    /// The kind.
    pub kind: DatabaseKind,
    /// The host (`localhost` for a published port); empty for a file.
    pub host: String,
    /// The port; 0 for a file.
    pub port: u16,
    /// The user (empty for a file).
    pub user: String,
    /// The password if the source states one; the maintainer sees it in the dialog.
    pub password: String,
    /// The database, or the path of the SQLite file.
    pub database: String,
}

/// What a search found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Detection {
    /// The databases, without doubles.
    pub candidates: Vec<DatabaseCandidate>,
    /// Why a source of candidates could not be asked (Docker not running, ...), for the log.
    pub problems: Vec<String>,
}

/// The value of a line `KEY=value` of an environment file: without `export`, quotes and a trailing
/// comment of an unquoted value.
fn parse_env(text: &str) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let value = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..]
                .split_once(quote)
                .map_or(&value[1..], |(inside, _)| inside),
            _ => value.split(" #").next().unwrap_or_default().trim(),
        };
        values.insert(key.trim().to_owned(), value.to_owned());
    }
    values
}

/// Undoes `%40`-style escapes of a part of a URL.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && let Some(code) = text.get(at + 1..at + 3)
            && let Ok(byte) = u8::from_str_radix(code, 16)
        {
            out.push(byte);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `mysql://user:password@host:3306/database?serverVersion=mariadb-11`.
fn from_url(url: &str) -> Option<DatabaseCandidate> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme.starts_with("sqlite") {
        let path = rest.trim_start_matches('/');
        // `sqlite:///%kernel.project_dir%/var/data.db` names a place only the framework knows.
        if path.is_empty() || path.contains('%') || path.contains("${") {
            return None;
        }
        let path = if rest.starts_with('/') {
            // `sqlite:////abs/path` is `/abs/path`, `sqlite:///relative` is relative.
            if let Some(absolute) = rest.strip_prefix("//") {
                format!("/{}", absolute.trim_start_matches('/'))
            } else {
                path.to_owned()
            }
        } else {
            path.to_owned()
        };
        return Some(DatabaseCandidate {
            origin: ".env DATABASE_URL".to_owned(),
            name: path.rsplit('/').next().unwrap_or(&path).to_owned(),
            kind: DatabaseKind::Sqlite,
            host: String::new(),
            port: 0,
            user: String::new(),
            password: String::new(),
            database: path,
        });
    }
    let mariadb_scheme = scheme == "mariadb";
    if scheme != "mysql" && !mariadb_scheme {
        return None;
    }
    let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (credentials, location) = rest.rsplit_once('@').unwrap_or(("", rest));
    let (location, database) = location.split_once('/').unwrap_or((location, ""));
    let (user, password) = credentials.split_once(':').unwrap_or((credentials, ""));
    let (host, port) = match location.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => (host, port.parse().ok()?),
        _ => (location, 3306),
    };
    let mariadb = mariadb_scheme || query.to_ascii_lowercase().contains("mariadb");
    Some(DatabaseCandidate {
        origin: ".env DATABASE_URL".to_owned(),
        name: percent_decode(database),
        kind: if mariadb {
            DatabaseKind::MariaDb
        } else {
            DatabaseKind::MySql
        },
        host: if host.is_empty() { "localhost" } else { host }.to_owned(),
        port,
        user: percent_decode(user),
        password: percent_decode(password),
        database: percent_decode(database),
    })
}

/// The database the settings of a `.env` file (Laravel's `DB_*`, Symfony's `DATABASE_URL`) name.
#[must_use]
pub fn candidates_from_env(text: &str) -> Vec<DatabaseCandidate> {
    let values = parse_env(text);
    let mut found = Vec::new();
    if let Some(candidate) = values.get("DATABASE_URL").and_then(|url| from_url(url)) {
        found.push(candidate);
    }
    let get = |key: &str| values.get(key).map_or("", String::as_str);
    let connection = get("DB_CONNECTION").to_ascii_lowercase();
    let known = ["mysql", "mariadb", "sqlite"].contains(&connection.as_str());
    if known || (connection.is_empty() && values.contains_key("DB_HOST")) {
        if connection == "sqlite" {
            let path = get("DB_DATABASE");
            if !path.is_empty() && !path.contains("${") {
                found.push(DatabaseCandidate {
                    origin: ".env".to_owned(),
                    name: path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned(),
                    kind: DatabaseKind::Sqlite,
                    host: String::new(),
                    port: 0,
                    user: String::new(),
                    password: String::new(),
                    database: path.to_owned(),
                });
            }
        } else if !get("DB_HOST").contains("${") {
            let host = if get("DB_HOST").is_empty() {
                "localhost"
            } else {
                get("DB_HOST")
            };
            let database = get("DB_DATABASE");
            found.push(DatabaseCandidate {
                origin: ".env".to_owned(),
                name: if database.is_empty() {
                    format!("@{host}")
                } else {
                    format!("{database}@{host}")
                },
                kind: if connection == "mariadb" {
                    DatabaseKind::MariaDb
                } else {
                    DatabaseKind::MySql
                },
                host: host.to_owned(),
                port: get("DB_PORT").parse().unwrap_or(3306),
                user: get("DB_USERNAME").to_owned(),
                password: get("DB_PASSWORD").to_owned(),
                database: database.to_owned(),
            });
        }
    }
    found
}

/// The kind of database an image is, `None` for other images: the last part of the name (without
/// registry, namespace and tag) is `mariadb`, `mysql` or `percona`, optionally with a suffix.
fn kind_of_image(image: &str) -> Option<DatabaseKind> {
    let name = image.rsplit('/').next()?.split([':', '@']).next()?;
    let name = name.to_ascii_lowercase();
    if name.contains("exporter") || name.contains("admin") || name.contains("proxy") {
        return None;
    }
    if name.starts_with("mariadb") {
        Some(DatabaseKind::MariaDb)
    } else if name.starts_with("mysql") || name.starts_with("percona") {
        Some(DatabaseKind::MySql)
    } else {
        None
    }
}

/// The user, password and database an image takes from its environment variables.
fn credentials(env: &BTreeMap<String, String>) -> (String, String, String) {
    let get = |names: [&str; 2]| {
        names
            .iter()
            .find_map(|name| env.get(*name))
            .cloned()
            .unwrap_or_default()
    };
    let database = get(["MARIADB_DATABASE", "MYSQL_DATABASE"]);
    let user = get(["MARIADB_USER", "MYSQL_USER"]);
    if user.is_empty() {
        (
            "root".to_owned(),
            get(["MARIADB_ROOT_PASSWORD", "MYSQL_ROOT_PASSWORD"]),
            database,
        )
    } else {
        (user, get(["MARIADB_PASSWORD", "MYSQL_PASSWORD"]), database)
    }
}

/// The host a published address means from this system.
fn host_of(ip: &str) -> String {
    match ip {
        "" | "0.0.0.0" | "::" | "127.0.0.1" | "::1" => "localhost".to_owned(),
        other => other.to_owned(),
    }
}

/// The database services of the output of `docker compose config --format json` that publish the
/// port of the database.
#[must_use]
pub fn candidates_from_compose(json: &str) -> Vec<DatabaseCandidate> {
    let Ok(config) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(services) = config.get("services").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (name, service) in services {
        let Some(kind) = service
            .get("image")
            .and_then(Value::as_str)
            .and_then(kind_of_image)
        else {
            continue;
        };
        let env: BTreeMap<String, String> = match service.get("environment") {
            Some(Value::Object(map)) => map
                .iter()
                .map(|(key, value)| {
                    (
                        key.clone(),
                        value
                            .as_str()
                            .map_or_else(|| value.to_string(), str::to_owned),
                    )
                })
                .collect(),
            Some(Value::Array(list)) => list
                .iter()
                .filter_map(Value::as_str)
                .filter_map(|entry| entry.split_once('='))
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect(),
            _ => BTreeMap::new(),
        };
        let (user, password, database) = credentials(&env);
        let published = service
            .get("ports")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|port| port.get("target").and_then(Value::as_u64) == Some(3306));
        let Some(published) = published else {
            continue;
        };
        let port = published.get("published").and_then(|value| {
            value
                .as_str()
                .and_then(|text| text.parse::<u16>().ok())
                .or_else(|| value.as_u64().and_then(|number| u16::try_from(number).ok()))
        });
        let Some(port) = port else {
            continue;
        };
        found.push(DatabaseCandidate {
            origin: format!("Compose service {name}"),
            name: name.clone(),
            kind,
            host: host_of(
                published
                    .get("host_ip")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
            port,
            user,
            password,
            database,
        });
    }
    found
}

/// The running database containers of the output of `docker inspect`, that publish the port of
/// the database.
#[must_use]
pub fn candidates_from_inspect(json: &str) -> Vec<DatabaseCandidate> {
    let Ok(Value::Array(containers)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for container in &containers {
        let Some(kind) = container
            .pointer("/Config/Image")
            .and_then(Value::as_str)
            .and_then(kind_of_image)
        else {
            continue;
        };
        let name = container
            .get("Name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim_start_matches('/')
            .to_owned();
        let env: BTreeMap<String, String> = container
            .pointer("/Config/Env")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(|entry| entry.split_once('='))
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        let (user, password, database) = credentials(&env);
        let binding = container
            .pointer("/NetworkSettings/Ports/3306~1tcp")
            .and_then(Value::as_array)
            .and_then(|bindings| bindings.first());
        let Some(binding) = binding else {
            continue;
        };
        let Some(port) = binding
            .get("HostPort")
            .and_then(Value::as_str)
            .and_then(|text| text.parse::<u16>().ok())
        else {
            continue;
        };
        found.push(DatabaseCandidate {
            origin: format!("container {name}"),
            name,
            kind,
            host: host_of(
                binding
                    .get("HostIp")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
            port,
            user,
            password,
            database,
        });
    }
    found
}

/// A host in `.env` that is the name of a Compose service or a container (`DB_HOST=db`) is not
/// reachable from this system, but the published port of that service is: the candidate takes
/// the host and port of the other.
fn resolve_service_hosts(
    env: Vec<DatabaseCandidate>,
    others: &[DatabaseCandidate],
) -> Vec<DatabaseCandidate> {
    env.into_iter()
        .map(|mut candidate| {
            let named = |other: &&DatabaseCandidate| {
                other.name == candidate.host
                    || other.origin == format!("Compose service {}", candidate.host)
            };
            if candidate.kind != DatabaseKind::Sqlite
                && let Some(other) = others.iter().find(named)
            {
                candidate.host.clone_from(&other.host);
                candidate.port = other.port;
            }
            candidate
        })
        .collect()
}

/// Looks for databases of the project in `root`: its `.env`, its Compose file and the running
/// containers (through the `docker` that serves the folder: the one of the WSL distribution for
/// a project there). Blocks; Docker may take a few seconds. A source that cannot be asked is
/// left out and named in `problems`.
#[must_use]
pub fn detect_databases(root: &Path) -> Detection {
    detect_databases_with(root, &Docker::for_directory(root))
}

/// [`detect_databases`] with the given `docker`.
#[must_use]
pub fn detect_databases_with(root: &Path, docker: &Docker) -> Detection {
    let mut detection = Detection::default();
    let env_text = std::fs::read_to_string(root.join(".env")).ok();
    let mut docker_found = Vec::new();
    match docker.compose_config(root) {
        Ok(json) => docker_found.extend(candidates_from_compose(&json)),
        // No Compose file is not a problem.
        Err(DockerError::NoCompose { .. }) => {}
        Err(err) => detection.problems.push(err.to_string()),
    }
    match docker.running_inspect() {
        Ok(json) => docker_found.extend(candidates_from_inspect(&json)),
        Err(err) => detection.problems.push(err.to_string()),
    }
    // The same database as a service and as its container once: the container's name is the
    // clearer one, and it is the one that runs.
    let mut unique: Vec<DatabaseCandidate> = Vec::new();
    for candidate in docker_found.into_iter().rev() {
        let same = |other: &DatabaseCandidate| {
            other.host == candidate.host && other.port == candidate.port
        };
        if !unique.iter().any(same) {
            unique.push(candidate);
        }
    }
    unique.reverse();
    let env = env_text
        .map(|text| candidates_from_env(&text))
        .unwrap_or_default();
    let mut all = resolve_service_hosts(env, &unique);
    for candidate in unique {
        let same = |other: &DatabaseCandidate| {
            other.kind != DatabaseKind::Sqlite
                && other.host == candidate.host
                && other.port == candidate.port
        };
        // What `.env` says about the same server wins: it names the project's database.
        if !all.iter().any(same) {
            all.push(candidate);
        }
    }
    detection.candidates = all;
    detection
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laravel_settings_become_a_candidate() {
        let found = candidates_from_env(
            "APP_ENV=local\nDB_CONNECTION=mysql\nDB_HOST=127.0.0.1\nDB_PORT=3307\nDB_DATABASE=\"shop\"\nDB_USERNAME=app # the user\nDB_PASSWORD='s3 cret'\n",
        );
        assert_eq!(found.len(), 1);
        let candidate = &found[0];
        assert_eq!(candidate.kind, DatabaseKind::MySql);
        assert_eq!(
            (candidate.host.as_str(), candidate.port),
            ("127.0.0.1", 3307)
        );
        assert_eq!(
            (candidate.user.as_str(), candidate.password.as_str()),
            ("app", "s3 cret")
        );
        assert_eq!(candidate.database, "shop");
        assert_eq!(candidate.name, "shop@127.0.0.1");
    }

    #[test]
    fn other_databases_and_placeholders_are_not_offered() {
        assert!(candidates_from_env("DB_CONNECTION=pgsql\nDB_HOST=db\n").is_empty());
        assert!(candidates_from_env("DB_CONNECTION=mysql\nDB_HOST=${DB_HOST_IN}\n").is_empty());
        assert!(candidates_from_env("").is_empty());
        // A missing connection with a host is MySQL, as in a minimal `.env`.
        assert_eq!(candidates_from_env("DB_HOST=db\n").len(), 1);
    }

    #[test]
    fn sqlite_in_env_is_a_file() {
        let found = candidates_from_env("DB_CONNECTION=sqlite\nDB_DATABASE=/var/www/db.sqlite\n");
        assert_eq!(found[0].kind, DatabaseKind::Sqlite);
        assert_eq!(found[0].database, "/var/www/db.sqlite");
        assert_eq!(found[0].name, "db.sqlite");
    }

    #[test]
    fn a_database_url_is_taken_apart() {
        let found = candidates_from_env(
            "DATABASE_URL=\"mysql://app:p%40ss@db.local:3307/shop?serverVersion=mariadb-11.4\"\n",
        );
        let candidate = &found[0];
        assert_eq!(candidate.kind, DatabaseKind::MariaDb);
        assert_eq!(
            (candidate.host.as_str(), candidate.port),
            ("db.local", 3307)
        );
        assert_eq!(
            (candidate.user.as_str(), candidate.password.as_str()),
            ("app", "p@ss")
        );
        assert_eq!(candidate.database, "shop");
        let default_port = from_url("mysql://root@localhost/app").unwrap();
        assert_eq!(default_port.port, 3306);
        assert!(from_url("postgresql://u:p@h/db").is_none());
        assert!(from_url("sqlite:///%kernel.project_dir%/var/data.db").is_none());
        assert_eq!(
            from_url("sqlite:////var/data/app.db").unwrap().database,
            "/var/data/app.db"
        );
    }

    const COMPOSE: &str = r#"{
        "name": "erp",
        "services": {
            "web": {"image": "php:8.3-apache", "ports": [{"target": 80, "published": "8080"}]},
            "db": {
                "image": "mariadb:11.4",
                "environment": {"MARIADB_ROOT_PASSWORD": "root", "MARIADB_DATABASE": "app_db"},
                "ports": [{"mode": "ingress", "target": 3306, "published": "3307", "protocol": "tcp"}]
            },
            "cache": {"image": "redis:7", "ports": [{"target": 6379, "published": "6379"}]},
            "hidden": {"image": "mysql:8", "ports": []},
            "pma": {"image": "phpmyadmin:5", "ports": [{"target": 3306, "published": "1"}]}
        }
    }"#;

    #[test]
    fn compose_services_that_publish_the_database_port_are_found() {
        let found = candidates_from_compose(COMPOSE);
        assert_eq!(found.len(), 1, "{found:?}");
        let db = &found[0];
        assert_eq!(db.origin, "Compose service db");
        assert_eq!((db.host.as_str(), db.port), ("localhost", 3307));
        // No user: the root account with its password.
        assert_eq!(
            (db.user.as_str(), db.password.as_str(), db.database.as_str()),
            ("root", "root", "app_db")
        );
        assert_eq!(db.kind, DatabaseKind::MariaDb);
        assert!(candidates_from_compose("not json").is_empty());
    }

    #[test]
    fn running_containers_are_found_by_their_image_and_published_port() {
        let json = r#"[
            {"Name": "/erp-db-1", "Config": {"Image": "mysql:8.4",
                "Env": ["PATH=/usr/bin", "MYSQL_USER=app", "MYSQL_PASSWORD=pw", "MYSQL_DATABASE=shop"]},
             "NetworkSettings": {"Ports": {"3306/tcp": [{"HostIp": "0.0.0.0", "HostPort": "3308"}], "33060/tcp": null}}},
            {"Name": "/erp-unpublished", "Config": {"Image": "mariadb", "Env": []},
             "NetworkSettings": {"Ports": {"3306/tcp": null}}},
            {"Name": "/erp-redis", "Config": {"Image": "redis", "Env": []},
             "NetworkSettings": {"Ports": {"6379/tcp": [{"HostIp": "", "HostPort": "6379"}]}}}
        ]"#;
        let found = candidates_from_inspect(json);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].name, "erp-db-1");
        assert_eq!(found[0].kind, DatabaseKind::MySql);
        assert_eq!((found[0].host.as_str(), found[0].port), ("localhost", 3308));
        assert_eq!(
            (found[0].user.as_str(), found[0].password.as_str()),
            ("app", "pw")
        );
    }

    #[test]
    fn images_are_told_apart_by_their_last_name() {
        assert_eq!(kind_of_image("mariadb:11"), Some(DatabaseKind::MariaDb));
        assert_eq!(
            kind_of_image("docker.io/library/mysql:8"),
            Some(DatabaseKind::MySql)
        );
        assert_eq!(
            kind_of_image("percona/percona-server:8.0"),
            Some(DatabaseKind::MySql)
        );
        assert_eq!(
            kind_of_image("ghcr.io/bitnami/mariadb@sha256:abc"),
            Some(DatabaseKind::MariaDb)
        );
        assert_eq!(kind_of_image("phpmyadmin"), None);
        assert_eq!(kind_of_image("prom/mysqld-exporter"), None);
        assert_eq!(kind_of_image("redis"), None);
    }

    #[test]
    fn a_host_that_is_a_service_name_takes_the_published_port() {
        let env = candidates_from_env(
            "DB_CONNECTION=mysql\nDB_HOST=db\nDB_PORT=3306\nDB_DATABASE=app_db\nDB_USERNAME=u\nDB_PASSWORD=p\n",
        );
        let resolved = resolve_service_hosts(env, &candidates_from_compose(COMPOSE));
        assert_eq!(
            (resolved[0].host.as_str(), resolved[0].port),
            ("localhost", 3307)
        );
        // What `.env` says about the user stays.
        assert_eq!(resolved[0].user, "u");
        // A real host is left alone.
        let other = candidates_from_env("DB_CONNECTION=mysql\nDB_HOST=10.0.0.5\n");
        assert_eq!(
            resolve_service_hosts(other, &candidates_from_compose(COMPOSE))[0].host,
            "10.0.0.5"
        );
    }

    #[test]
    fn a_folder_without_anything_has_no_candidates_and_a_missing_docker_is_a_problem() {
        let dir = std::env::temp_dir().join(format!("phpr databases {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let docker = Docker::local().with_program("phpr-no-such-docker");
        let detection = detect_databases_with(&dir, &docker);
        assert!(detection.candidates.is_empty(), "{detection:?}");
        assert!(!detection.problems.is_empty());
        // `.env` alone is enough.
        std::fs::write(
            dir.join(".env"),
            "DB_CONNECTION=mysql
DB_HOST=127.0.0.1
DB_DATABASE=shop
",
        )
        .unwrap();
        let detection = detect_databases_with(&dir, &docker);
        assert_eq!(detection.candidates.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
