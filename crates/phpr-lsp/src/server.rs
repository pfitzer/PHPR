//! The supervised language server of a project: starts it, restarts it after a crash and keeps
//! the open documents in sync.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use phpr_editor::TextChange;
use serde_json::Value;

use crate::client::LanguageClient;
use crate::completion::{CompletionList, parse_completion};
use crate::connection::{Notification, PendingRequest};
use crate::error::LspError;
use crate::navigation::{Location, parse_locations, position_params};
use crate::process::{ServerCommand, ServerProcess};
use crate::sync::{DocumentSync, Outgoing};
use crate::uri::path_to_uri;

/// How many restarts are allowed within [`RESTART_WINDOW`].
const MAX_RESTARTS: usize = 3;

/// The window in which restarts are counted.
const RESTART_WINDOW: Duration = Duration::from_secs(60);

/// Starts a server process. Boxed so that tests can start doubles instead of programs.
pub type Launcher = Box<dyn FnMut() -> Result<ServerProcess, LspError> + Send>;

/// The language server of one project. Methods block while they talk to the server, so call
/// them from a background thread, never from the UI thread.
pub struct LanguageServer {
    launcher: Launcher,
    root: PathBuf,
    initialization_options: Value,
    client: Option<LanguageClient>,
    sync: DocumentSync,
    starts: VecDeque<Instant>,
    /// Set when the server is being stopped: a start in progress is given up.
    closing: Arc<AtomicBool>,
}

impl LanguageServer {
    /// A server that is started from `command`. Nothing runs until [`LanguageServer::start`] or
    /// the first request.
    #[must_use]
    pub fn new(command: ServerCommand, root: &Path) -> LanguageServer {
        LanguageServer::with_launcher(Box::new(move || ServerProcess::spawn(&command)), root)
    }

    /// A server started by `launcher`.
    #[must_use]
    pub fn with_launcher(launcher: Launcher, root: &Path) -> LanguageServer {
        LanguageServer {
            launcher,
            root: root.to_owned(),
            initialization_options: Value::Null,
            client: None,
            sync: DocumentSync::new(),
            starts: VecDeque::new(),
            closing: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Gives up a start that is in progress once `closing` is set.
    pub(crate) fn cancel_start_on(&mut self, closing: Arc<AtomicBool>) {
        self.closing = closing;
    }

    /// Sets the `initializationOptions` sent to the server (before it is started).
    pub fn set_initialization_options(&mut self, options: Value) {
        self.initialization_options = options;
    }

    /// Starts the server if it does not run.
    ///
    /// # Errors
    /// Returns an error if the server cannot be started or crashed too often.
    pub fn start(&mut self) -> Result<(), LspError> {
        self.ensure_running().map(|_| ())
    }

    /// Whether the server runs.
    pub fn is_running(&mut self) -> bool {
        self.client.as_mut().is_some_and(LanguageClient::is_alive)
    }

    /// The client, started or restarted as needed. The flag tells whether a (re)start happened
    /// in this call; a restart re-sends all open documents.
    fn ensure_running(&mut self) -> Result<(&LanguageClient, bool), LspError> {
        let alive = self.client.as_mut().is_some_and(LanguageClient::is_alive);
        if !alive {
            self.client = None;
            self.launch()?;
        }
        match &self.client {
            Some(client) => Ok((client, !alive)),
            None => Err(LspError::Closed),
        }
    }

    fn launch(&mut self) -> Result<(), LspError> {
        let now = Instant::now();
        while self
            .starts
            .front()
            .is_some_and(|&t| now.duration_since(t) > RESTART_WINDOW)
        {
            self.starts.pop_front();
        }
        if self.starts.len() > MAX_RESTARTS {
            return Err(LspError::RestartLimit(self.starts.len()));
        }
        self.starts.push_back(now);
        let process = (self.launcher)()?;
        let closing = Arc::clone(&self.closing);
        let client = LanguageClient::initialize(
            process,
            &self.root,
            self.initialization_options.clone(),
            move || !closing.load(Ordering::SeqCst),
        )?;
        self.sync.set_kind(client.capabilities().sync);
        for outgoing in self.sync.reopen_all() {
            client.notify(outgoing.method, outgoing.params)?;
        }
        tracing::info!(root = %self.root.display(), "language server started");
        self.client = Some(client);
        Ok(())
    }

    /// Sends a request, starting the server if necessary.
    ///
    /// # Errors
    /// Returns an error if the server cannot be reached.
    pub fn request(&mut self, method: &str, params: Value) -> Result<PendingRequest, LspError> {
        self.ensure_running()?.0.request(method, params)
    }

    /// The declarations of the symbol at a position (zero-based line, UTF-16 column). Empty if the
    /// server does not support the request.
    ///
    /// # Errors
    /// Returns an error if the server cannot be reached, does not answer in `timeout`, answers
    /// with an error, or `keep_waiting` turns false while waiting.
    pub fn definition(
        &mut self,
        path: &Path,
        line: u32,
        character: u32,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Vec<Location>, LspError> {
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().definition {
            return Ok(Vec::new());
        }
        let params = position_params(path, line, character);
        let answer = client
            .request("textDocument/definition", params)?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_locations(&answer))
    }

    /// The suggestions at a position. Empty if the server does not support completion.
    ///
    /// # Errors
    /// As [`definition`](Self::definition).
    pub fn completion(
        &mut self,
        path: &Path,
        line: u32,
        character: u32,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<CompletionList, LspError> {
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().completion {
            return Ok(CompletionList::default());
        }
        let params = position_params(path, line, character);
        let answer = client
            .request("textDocument/completion", params)?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_completion(&answer))
    }

    /// The capabilities of the running server.
    #[must_use]
    pub fn capabilities(&self) -> Option<&crate::capabilities::ServerCapabilities> {
        self.client.as_ref().map(LanguageClient::capabilities)
    }

    /// The notifications of the running server, if one runs.
    #[must_use]
    pub fn notifications(&self) -> Option<&Receiver<Notification>> {
        self.client.as_ref().map(LanguageClient::notifications)
    }

    /// Sends `outgoing` unless the server was (re)started to do so: a restart already sent the
    /// current state of every open document.
    fn deliver(&mut self, outgoing: Option<Outgoing>) -> Result<(), LspError> {
        let Some(outgoing) = outgoing else {
            return Ok(());
        };
        let (client, started) = self.ensure_running()?;
        if started {
            Ok(())
        } else {
            client.notify(outgoing.method, outgoing.params)
        }
    }

    /// A document was opened in the editor.
    ///
    /// # Errors
    /// Returns an error if the server cannot be reached; the document stays tracked and is sent
    /// when the server starts.
    pub fn open_document(&mut self, path: &Path, text: &str) -> Result<(), LspError> {
        let outgoing = self.sync.open(&path_to_uri(path), text);
        self.deliver(Some(outgoing))
    }

    /// An open document changed. `current_text` is called only if the full text must be sent.
    ///
    /// # Errors
    /// Returns an error if the server cannot be reached.
    pub fn document_changed(
        &mut self,
        path: &Path,
        changes: &[TextChange],
        current_text: impl FnOnce() -> String,
    ) -> Result<(), LspError> {
        let outgoing = self.sync.change(&path_to_uri(path), changes, current_text);
        self.deliver(outgoing)
    }

    /// An open document was saved.
    ///
    /// # Errors
    /// Returns an error if the server cannot be reached.
    pub fn document_saved(&mut self, path: &Path) -> Result<(), LspError> {
        let outgoing = self.sync.save(&path_to_uri(path));
        self.deliver(outgoing)
    }

    /// A document was closed in the editor.
    ///
    /// # Errors
    /// Returns an error if the server cannot be reached.
    pub fn close_document(&mut self, path: &Path) -> Result<(), LspError> {
        let outgoing = self.sync.close(&path_to_uri(path));
        self.deliver(outgoing)
    }

    /// Stops the server (if it runs). The open documents stay tracked.
    pub fn shutdown(&mut self) {
        if let Some(client) = self.client.take() {
            client.shutdown();
        }
    }
}

impl std::fmt::Debug for LanguageServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanguageServer")
            .field("root", &self.root)
            .field("running", &self.client.is_some())
            .finish_non_exhaustive()
    }
}
