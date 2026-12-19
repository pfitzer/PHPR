//! The command lines of the programs that dump and restore databases: `mysqldump` and `mysql` for
//! MariaDB and MySQL, `sqlite3` for SQLite. Built here so that the dialog can show them; the
//! password goes into the environment of the program, never into its arguments.

use crate::{DataSource, DbError, Kind, Password};

/// Dump a database to a file, or restore it from one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolMode {
    /// Write the database to a file.
    Dump,
    /// Read a file into the database.
    Restore,
}

/// What the dialog asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOptions {
    /// The program; empty for the default of the kind of database (found on the `PATH`).
    pub executable: String,
    /// The file to write or read.
    pub file: String,
    /// The database; empty for all databases of the server when dumping.
    pub database: String,
    /// More arguments as typed, split at white space (quotes group).
    pub extra: String,
}

/// A program with its arguments and environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCommand {
    /// The program.
    pub program: String,
    /// The arguments.
    pub args: Vec<String>,
    /// Environment variables for the program (the password).
    pub env: Vec<(String, String)>,
}

impl ToolCommand {
    /// The command line as shown to the maintainer: the password is not in it.
    #[must_use]
    pub fn display(&self) -> String {
        let mut text = quote_word(&self.program);
        for arg in &self.args {
            text.push(' ');
            text.push_str(&quote_word(arg));
        }
        text
    }
}

fn quote_word(word: &str) -> String {
    if word.is_empty() || word.contains([' ', '"', '\'', '\t']) {
        format!("\"{}\"", word.replace('"', "\\\""))
    } else {
        word.to_owned()
    }
}

/// Splits `text` at white space; `"..."` and `'...'` keep what is inside together.
#[must_use]
pub(crate) fn split_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in text.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, c) => word.push(c),
        }
    }
    if started || !word.is_empty() {
        words.push(word);
    }
    words
}

/// The program that does `mode` for `kind` when none is named.
#[must_use]
pub fn default_program(kind: Kind, mode: ToolMode) -> &'static str {
    match (kind, mode) {
        (Kind::Sqlite, _) => "sqlite3",
        (_, ToolMode::Dump) => "mysqldump",
        (_, ToolMode::Restore) => "mysql",
    }
}

/// The command that dumps or restores.
///
/// # Errors
/// If the file is not named, or SQLite has no database file.
pub fn command(
    source: &DataSource,
    password: Option<&Password>,
    mode: ToolMode,
    options: &ToolOptions,
) -> Result<ToolCommand, DbError> {
    let file = options.file.trim();
    if file.is_empty() {
        return Err(DbError::Invalid {
            message: "The file is not named".to_owned(),
        });
    }
    // The tools take `/` on every system.
    let file = file.replace('\\', "/");
    let program = if options.executable.trim().is_empty() {
        default_program(source.kind, mode).to_owned()
    } else {
        options.executable.trim().to_owned()
    };
    let extra = split_words(&options.extra);
    let database = options.database.trim();
    match source.kind {
        Kind::Sqlite => {
            source.validate()?;
            let script = match mode {
                ToolMode::Dump => [format!(".output {file}"), ".dump".to_owned()].to_vec(),
                ToolMode::Restore => [format!(".read {file}")].to_vec(),
            };
            let mut args = extra;
            args.push(source.database.clone());
            args.extend(script);
            Ok(ToolCommand {
                program,
                args,
                env: Vec::new(),
            })
        }
        Kind::MariaDb | Kind::MySql => {
            source.validate()?;
            let mut args = vec![
                "--protocol=TCP".to_owned(),
                format!("--host={}", source.host),
                format!("--port={}", source.port),
            ];
            if !source.user.is_empty() {
                args.push(format!("--user={}", source.user));
            }
            args.extend(extra);
            match mode {
                ToolMode::Dump => {
                    args.push(format!("--result-file={file}"));
                    if database.is_empty() {
                        args.push("--all-databases".to_owned());
                    } else {
                        args.push(database.to_owned());
                    }
                }
                ToolMode::Restore => {
                    if !database.is_empty() {
                        args.push(database.to_owned());
                    }
                    args.push(format!("--execute=source {file}"));
                }
            }
            Ok(ToolCommand {
                program,
                args,
                env: password
                    .map(|password| vec![("MYSQL_PWD".to_owned(), password.expose().to_owned())])
                    .unwrap_or_default(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(file: &str, database: &str, extra: &str) -> ToolOptions {
        ToolOptions {
            executable: String::new(),
            file: file.to_owned(),
            database: database.to_owned(),
            extra: extra.to_owned(),
        }
    }

    fn server() -> DataSource {
        let mut source = DataSource::server(Kind::MariaDb, "Local");
        source.port = 3307;
        source.user = "root".to_owned();
        source
    }

    #[test]
    fn a_dump_of_a_server_uses_tcp_and_a_result_file() {
        let password = Password::new("s3cret");
        let dump = command(
            &server(),
            Some(&password),
            ToolMode::Dump,
            &options(
                "C:\\backup\\app db.sql",
                "app_db",
                "--single-transaction --routines",
            ),
        )
        .unwrap();
        assert_eq!(dump.program, "mysqldump");
        assert_eq!(
            dump.args,
            [
                "--protocol=TCP",
                "--host=localhost",
                "--port=3307",
                "--user=root",
                "--single-transaction",
                "--routines",
                "--result-file=C:/backup/app db.sql",
                "app_db"
            ]
        );
        // The password is in the environment, not in the arguments or what is shown.
        assert_eq!(dump.env, [("MYSQL_PWD".to_owned(), "s3cret".to_owned())]);
        assert!(!dump.display().contains("s3cret"));
        assert!(
            dump.display()
                .contains("\"--result-file=C:/backup/app db.sql\""),
            "{}",
            dump.display()
        );
    }

    #[test]
    fn without_a_database_everything_is_dumped_and_a_restore_sources_the_file() {
        let all = command(&server(), None, ToolMode::Dump, &options("a.sql", " ", "")).unwrap();
        assert!(all.args.contains(&"--all-databases".to_owned()));
        assert!(all.env.is_empty());
        let restore = command(
            &server(),
            None,
            ToolMode::Restore,
            &options("a.sql", "app_db", ""),
        )
        .unwrap();
        assert_eq!(restore.program, "mysql");
        assert_eq!(
            &restore.args[restore.args.len() - 2..],
            ["app_db", "--execute=source a.sql"]
        );
    }

    #[test]
    fn sqlite_uses_dot_commands_and_a_named_program_wins() {
        let source = DataSource::sqlite("File", "C:/data/app.db");
        let dump = command(&source, None, ToolMode::Dump, &options("out.sql", "", "")).unwrap();
        assert_eq!(dump.program, "sqlite3");
        assert_eq!(dump.args, ["C:/data/app.db", ".output out.sql", ".dump"]);
        let mut chosen = options("in.sql", "", "-batch");
        chosen.executable = "C:\\tools\\sqlite3.exe".to_owned();
        let restore = command(&source, None, ToolMode::Restore, &chosen).unwrap();
        assert_eq!(restore.program, "C:\\tools\\sqlite3.exe");
        assert_eq!(restore.args, ["-batch", "C:/data/app.db", ".read in.sql"]);
    }

    #[test]
    fn a_missing_file_is_refused_and_words_are_split_with_quotes() {
        assert!(matches!(
            command(&server(), None, ToolMode::Dump, &options(" ", "", "")),
            Err(DbError::Invalid { .. })
        ));
        assert_eq!(
            split_words("--a  \"b c\" 'd e'  f=\"g h\" \"\""),
            ["--a", "b c", "d e", "f=g h", ""]
        );
        assert!(split_words("   ").is_empty());
    }
}
