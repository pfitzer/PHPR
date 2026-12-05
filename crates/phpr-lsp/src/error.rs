//! Errors of the language server client.

use std::path::PathBuf;

use crate::connection::ResponseError;

/// Everything that can go wrong while talking to a language server.
#[derive(Debug, thiserror::Error)]
pub enum LspError {
    /// The backend could not be installed into the WSL distribution.
    #[error(transparent)]
    Install(#[from] phpr_project::InstallError),
    /// The server process could not be started.
    #[error("cannot start the language server `{program}`: {source}")]
    Spawn {
        /// The program that was started.
        program: String,
        /// The underlying error.
        source: std::io::Error,
    },
    /// Reading from or writing to the server failed.
    #[error("i/o error talking to the language server: {0}")]
    Io(#[from] std::io::Error),
    /// A message was not valid JSON.
    #[error("invalid JSON from the language server: {0}")]
    Json(#[from] serde_json::Error),
    /// The server violated the protocol (bad header, oversized message, bad response).
    #[error("language server protocol violation: {0}")]
    Protocol(String),
    /// The server answered a request with an error.
    #[error("the language server returned an error: {0}")]
    Server(ResponseError),
    /// The server did not answer in time; the request was cancelled.
    #[error("the language server did not answer in time")]
    Timeout,
    /// The caller stopped waiting (the language server is being shut down); the request was
    /// cancelled.
    #[error("the request to the language server was cancelled")]
    Cancelled,
    /// The connection to the server is closed (the server exited or crashed).
    #[error("the connection to the language server is closed")]
    Closed,
    /// The server crashed too often in a short time and is not restarted any more.
    #[error("the language server crashed {0} times in a row and is disabled")]
    RestartLimit(usize),
    /// The configured backend binary does not exist.
    #[error("the language server backend was not found at {}", .0.display())]
    BackendNotFound(PathBuf),
    /// The settings select a custom backend but give no command.
    #[error("a custom language server backend needs a command in the settings")]
    EmptyCommand,
}
