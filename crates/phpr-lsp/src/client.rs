//! A server that completed the `initialize` handshake.

use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use serde_json::{Value, json};

use crate::capabilities::{ServerCapabilities, client_capabilities};
use crate::connection::{Notification, PendingRequest};
use crate::error::LspError;
use crate::process::ServerProcess;
use crate::uri::path_to_uri;

/// How long the `initialize` answer may take. Servers index in the background but answer
/// `initialize` quickly; a server that does not is broken.
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(60);

/// How long the server gets to answer `shutdown`.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// A connected, initialized language server.
#[derive(Debug)]
pub struct LanguageClient {
    process: ServerProcess,
    capabilities: ServerCapabilities,
}

impl LanguageClient {
    /// Performs `initialize`/`initialized` for the project at `root`. Gives up as soon as
    /// `keep_waiting` returns `false`.
    ///
    /// # Errors
    /// Returns an error if the server does not answer, answers with an error, or the
    /// connection breaks.
    pub fn initialize(
        process: ServerProcess,
        root: &Path,
        initialization_options: Value,
        process_id: Option<u32>,
        root_uri: Option<&str>,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<LanguageClient, LspError> {
        let uri = root_uri.map_or_else(|| path_to_uri(root), str::to_owned);
        let name = root.file_name().map_or_else(
            || "project".to_owned(),
            |n| n.to_string_lossy().into_owned(),
        );
        let params = json!({
            "processId": process_id,
            "clientInfo": {"name": "PHPR", "version": env!("CARGO_PKG_VERSION")},
            "rootUri": uri,
            "workspaceFolders": [{"uri": uri, "name": name}],
            "capabilities": client_capabilities(),
            "initializationOptions": initialization_options,
        });
        let result = process
            .connection()
            .request("initialize", params)?
            .wait_while(INITIALIZE_TIMEOUT, keep_waiting)?;
        let capabilities = ServerCapabilities::from_initialize_result(&result);
        process.connection().notify("initialized", json!({}))?;
        Ok(LanguageClient {
            process,
            capabilities,
        })
    }

    /// The capabilities the server announced.
    #[must_use]
    pub fn capabilities(&self) -> &ServerCapabilities {
        &self.capabilities
    }

    /// Sends a request.
    ///
    /// # Errors
    /// Returns an error if the connection is closed.
    pub fn request(&self, method: &str, params: Value) -> Result<PendingRequest, LspError> {
        self.process.connection().request(method, params)
    }

    /// Sends a notification.
    ///
    /// # Errors
    /// Returns an error if the connection is closed.
    pub fn notify(&self, method: &str, params: Value) -> Result<(), LspError> {
        self.process.connection().notify(method, params)
    }

    /// The notifications of the server (diagnostics, log messages, progress).
    #[must_use]
    pub fn notifications(&self) -> &Receiver<Notification> {
        self.process.notifications()
    }

    /// Whether the server still runs.
    pub fn is_alive(&mut self) -> bool {
        self.process.is_alive()
    }

    /// Asks the server to shut down (`shutdown`, `exit`); the process is killed if it does not
    /// follow. Errors are ignored: the server is gone either way.
    pub fn shutdown(self) {
        let connection = self.process.connection();
        if connection
            .request("shutdown", Value::Null)
            .and_then(|pending| pending.wait(SHUTDOWN_TIMEOUT))
            .is_ok()
        {
            let _ = connection.notify("exit", Value::Null);
        }
        // Dropping the process waits briefly for the exit and kills it otherwise.
    }
}
