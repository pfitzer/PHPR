//! A language server child process and its connection.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use crate::connection::{Connection, Notification};
use crate::error::LspError;

/// How to start a language server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCommand {
    /// The executable.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// Additional environment variables.
    pub env: Vec<(String, String)>,
}

impl ServerCommand {
    /// A command without arguments.
    #[must_use]
    pub fn new(program: impl Into<PathBuf>) -> ServerCommand {
        ServerCommand {
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
        }
    }
}

/// A running server: the child process (if any) and the connection to it.
#[derive(Debug)]
pub struct ServerProcess {
    child: Option<Child>,
    connection: Arc<Connection>,
    notifications: Receiver<Notification>,
}

impl ServerProcess {
    /// Starts the server and connects to its standard streams. Its standard error is forwarded to
    /// the log.
    ///
    /// # Errors
    /// Returns [`LspError::Spawn`] if the process cannot be started.
    pub fn spawn(command: &ServerCommand) -> Result<ServerProcess, LspError> {
        let program = command.program.display().to_string();
        let spawn_error = |source| LspError::Spawn {
            program: program.clone(),
            source,
        };
        let mut process = Command::new(&command.program);
        process
            .args(&command.args)
            .envs(command.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: no console window for the server.
            process.creation_flags(0x0800_0000);
        }
        let mut child = process.spawn().map_err(spawn_error)?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            return Err(spawn_error(std::io::Error::other(
                "missing standard streams",
            )));
        };
        let name = command
            .program
            .file_name()
            .map_or_else(|| program.clone(), |n| n.to_string_lossy().into_owned());
        std::thread::Builder::new()
            .name("phpr-lsp-stderr".into())
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    tracing::debug!(server = %name, "{line}");
                }
            })?;
        let (connection, notifications) = Connection::new(stdout, stdin)?;
        Ok(ServerProcess {
            child: Some(child),
            connection,
            notifications,
        })
    }

    /// A server that is not a child process (streams of a test double or an embedded server).
    ///
    /// # Errors
    /// Returns an error if the reader thread cannot be started.
    pub fn from_streams<R, W>(reader: R, writer: W) -> Result<ServerProcess, LspError>
    where
        R: std::io::Read + Send + 'static,
        W: std::io::Write + Send + 'static,
    {
        let (connection, notifications) = Connection::new(reader, writer)?;
        Ok(ServerProcess {
            child: None,
            connection,
            notifications,
        })
    }

    /// The connection to the server.
    #[must_use]
    pub fn connection(&self) -> &Arc<Connection> {
        &self.connection
    }

    /// The notifications of the server.
    #[must_use]
    pub fn notifications(&self) -> &Receiver<Notification> {
        &self.notifications
    }

    /// Whether the server still runs and the connection is open.
    pub fn is_alive(&mut self) -> bool {
        if self.connection.is_closed() {
            return false;
        }
        match &mut self.child {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => true,
        }
    }

    /// Waits briefly for the process to exit on its own, then kills it.
    fn terminate(&mut self) {
        if let Some(mut child) = self.child.take() {
            for _ in 0..20 {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ServerProcess {
    fn drop(&mut self) {
        self.terminate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_program_is_a_spawn_error() {
        let err =
            ServerProcess::spawn(&ServerCommand::new("phpr-no-such-server-binary")).unwrap_err();
        assert!(matches!(err, LspError::Spawn { .. }), "{err}");
    }
}
