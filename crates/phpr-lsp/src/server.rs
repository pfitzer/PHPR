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

use crate::backend::TypeScriptBackend;
use crate::client::LanguageClient;
use crate::completion::{CompletionList, parse_completion};
use crate::connection::{Notification, PendingRequest};
use crate::diagnostics::{
    Diagnostic, FileDiagnostics, document_diagnostic_params, parse_document_report,
    parse_workspace_report, workspace_diagnostic_params,
};
use crate::error::LspError;
use crate::format::{
    CodeAction, FormatOptions, code_action_params, formatting_params, parse_formatting,
    range_formatting_params,
};
use crate::hover::{Hover, SignatureHelp, parse_hover, parse_signature_help};
use crate::intentions::{Intention, intention_params, parse_intentions, parse_resolved};
use crate::navigation::{
    Highlight, Location, parse_highlights, parse_locations, position_params, references_params,
};
use crate::paths::Paths;
use crate::process::{ServerCommand, ServerProcess};
use crate::rename::{
    PrepareRename, TextEdit, TextRange, WorkspaceEdit, parse_prepare_rename, parse_workspace_edit,
    rename_params,
};
use crate::symbols::{WorkspaceSymbol, parse_workspace_symbols, workspace_symbol_params};
use crate::sync::{DocumentSync, Outgoing};
use phpr_project::{
    Bundle, Location as CodeLocation, Program, install_bundle_in_wsl, install_in_wsl,
};
use phpr_settings::{Backend, IntelligenceSettings};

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
    paths: Paths,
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
            paths: Paths::Same,
        }
    }

    /// The server for the project at `root` as the settings ask for it: on this system, or, for
    /// a project in a WSL distribution, inside that distribution. `install_dir` holds the
    /// bundled backends. Nothing is started or installed yet.
    ///
    /// # Errors
    /// As [`crate::backend::resolve`]; for WSL also if the Linux build is missing.
    pub fn for_project(
        settings: &IntelligenceSettings,
        install_dir: &Path,
        root: &Path,
    ) -> Result<LanguageServer, LspError> {
        let CodeLocation::Wsl(project) = CodeLocation::of(root) else {
            let command = crate::backend::resolve(settings, install_dir)?;
            return Ok(LanguageServer::new(command, root));
        };
        let distro = project.distro().to_owned();
        let folder = project.linux_path().to_owned();
        // `wsl.exe` runs the program in the distribution, with the project as directory.
        let inside = move |program: String, args: Vec<String>| {
            let mut command = ServerCommand::new("wsl.exe");
            command.args = ["-d", &distro, "--cd", &folder, "--exec"]
                .map(str::to_owned)
                .to_vec();
            command.args.push(program);
            command.args.extend(args);
            command
        };
        let launcher: Launcher = match settings.backend {
            Backend::Phpantom => {
                let binary = install_dir.join(crate::backend::LINUX_BINARY_NAME);
                if !binary.is_file() {
                    return Err(LspError::BackendNotFound(binary));
                }
                let distro = project.distro().to_owned();
                Box::new(move || {
                    // Installs on the worker thread, the first time and after updates.
                    let backend = Program {
                        folder: "backend",
                        name: "phpantom_lsp",
                    };
                    let installed = install_in_wsl(&distro, &backend, &binary, None)?;
                    ServerProcess::spawn(&inside(installed, Vec::new()))
                })
            }
            // A custom command names a program of the distribution.
            Backend::Custom => {
                let (program, args) = settings
                    .command
                    .split_first()
                    .ok_or(LspError::EmptyCommand)?;
                let command = inside(program.clone(), args.to_vec());
                Box::new(move || ServerProcess::spawn(&command))
            }
        };
        let mut server = LanguageServer::with_launcher(launcher, root);
        server.paths = Paths::Wsl(project);
        Ok(server)
    }

    /// The server for JavaScript and TypeScript files from `backend` (see
    /// [`crate::backend::resolve_typescript`]): on this system, or, for a project in a WSL
    /// distribution, inside that distribution. Nothing is started yet.
    #[must_use]
    pub fn for_typescript(backend: &TypeScriptBackend, root: &Path) -> LanguageServer {
        let CodeLocation::Wsl(project) = CodeLocation::of(root) else {
            return LanguageServer::new(backend.command.clone(), root);
        };
        let distro = project.distro().to_owned();
        let folder = project.linux_path().to_owned();
        let command = backend.command.clone();
        let install = backend.install.clone();
        let launcher: Launcher = Box::new(move || {
            // The bundled Linux build is installed on the worker thread, the first time and
            // after updates.
            let program = match &install {
                Some(dir) => install_typescript(&distro, dir)?,
                None => command.program.to_string_lossy().into_owned(),
            };
            let mut wsl = ServerCommand::new("wsl.exe");
            wsl.args = ["-d", &distro, "--cd", &folder, "--exec"]
                .map(str::to_owned)
                .to_vec();
            wsl.args.push(program);
            wsl.args.extend(command.args.iter().cloned());
            ServerProcess::spawn(&wsl)
        });
        let mut server = LanguageServer::with_launcher(launcher, root);
        server.paths = Paths::Wsl(project);
        server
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
            self.paths.process_id(),
            self.paths.uri(&self.root).as_deref(),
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
        let paths = self.paths.clone();
        let Some(uri) = paths.uri(path) else {
            return Ok(Vec::new());
        };
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().definition {
            return Ok(Vec::new());
        }
        let params = position_params(&uri, line, character);
        let answer = client
            .request("textDocument/definition", params)?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_locations(&answer, |uri| paths.path(uri)))
    }

    /// The usages of the symbol at a position (without its declaration). Empty if the server
    /// does not support references.
    ///
    /// # Errors
    /// As [`definition`](Self::definition).
    pub fn references(
        &mut self,
        path: &Path,
        line: u32,
        character: u32,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Vec<Location>, LspError> {
        let paths = self.paths.clone();
        let Some(uri) = paths.uri(path) else {
            return Ok(Vec::new());
        };
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().references {
            return Ok(Vec::new());
        }
        let params = references_params(&uri, line, character);
        let answer = client
            .request("textDocument/references", params)?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_locations(&answer, |uri| paths.path(uri)))
    }

    /// The problems of a document, `None` if the server has nothing new or does not offer
    /// diagnostics.
    ///
    /// # Errors
    /// As [`definition`](Self::definition).
    pub fn diagnostics(
        &mut self,
        path: &Path,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Option<Vec<Diagnostic>>, LspError> {
        let paths = self.paths.clone();
        let Some(uri) = paths.uri(path) else {
            return Ok(None);
        };
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().diagnostics {
            return Ok(None);
        }
        let answer = client
            .request("textDocument/diagnostic", document_diagnostic_params(&uri))?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_document_report(&answer))
    }

    /// The problems of the files of the project. Empty if the server cannot tell.
    ///
    /// # Errors
    /// As [`definition`](Self::definition).
    pub fn workspace_diagnostics(
        &mut self,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Vec<FileDiagnostics>, LspError> {
        let paths = self.paths.clone();
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().workspace_diagnostics {
            return Ok(Vec::new());
        }
        let answer = client
            .request("workspace/diagnostic", workspace_diagnostic_params())?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_workspace_report(&answer, |uri| paths.path(uri)))
    }

    /// The symbols of the project whose name matches `query` as the server sees it. Empty if the
    /// server does not support workspace symbols.
    ///
    /// # Errors
    /// As [`definition`](Self::definition).
    pub fn workspace_symbols(
        &mut self,
        query: &str,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Vec<WorkspaceSymbol>, LspError> {
        let paths = self.paths.clone();
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().workspace_symbol {
            return Ok(Vec::new());
        }
        let answer = client
            .request("workspace/symbol", workspace_symbol_params(query))?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_workspace_symbols(&answer, |uri| paths.path(uri)))
    }

    /// The places in the document where the symbol at a position occurs. Empty if the server
    /// does not support highlights.
    ///
    /// # Errors
    /// As [`definition`](Self::definition).
    pub fn document_highlights(
        &mut self,
        path: &Path,
        line: u32,
        character: u32,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Vec<Highlight>, LspError> {
        let Some(uri) = self.paths.uri(path) else {
            return Ok(Vec::new());
        };
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().document_highlight {
            return Ok(Vec::new());
        }
        let answer = client
            .request(
                "textDocument/documentHighlight",
                position_params(&uri, line, character),
            )?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_highlights(&answer))
    }

    /// Whether the symbol at a position can be renamed, and under which name it is known;
    /// `None` if it cannot (or the server does not rename).
    ///
    /// # Errors
    /// As [`definition`](Self::definition); an error answer of the server (it says why the
    /// symbol cannot be renamed) is [`LspError::Server`].
    pub fn prepare_rename(
        &mut self,
        path: &Path,
        line: u32,
        character: u32,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Option<PrepareRename>, LspError> {
        let Some(uri) = self.paths.uri(path) else {
            return Ok(None);
        };
        let (client, _) = self.ensure_running()?;
        let capabilities = client.capabilities();
        if !capabilities.rename {
            return Ok(None);
        }
        if !capabilities.rename_prepare {
            return Ok(Some(PrepareRename {
                range: None,
                placeholder: None,
            }));
        }
        let answer = client
            .request(
                "textDocument/prepareRename",
                position_params(&uri, line, character),
            )?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_prepare_rename(&answer))
    }

    /// The changes that rename the symbol at a position to `new_name`. Empty if the server does
    /// not rename.
    ///
    /// # Errors
    /// As [`prepare_rename`](Self::prepare_rename): the server refuses a name it does not like.
    pub fn rename(
        &mut self,
        path: &Path,
        line: u32,
        character: u32,
        new_name: &str,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<WorkspaceEdit, LspError> {
        let paths = self.paths.clone();
        let Some(uri) = paths.uri(path) else {
            return Ok(WorkspaceEdit::default());
        };
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().rename {
            return Ok(WorkspaceEdit::default());
        }
        let answer = client
            .request(
                "textDocument/rename",
                rename_params(&uri, line, character, new_name),
            )?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_workspace_edit(&answer, |uri| paths.path(uri)))
    }

    /// The edits that format the document at `path`, or only `range` of it. Empty if the server
    /// does not format (that way) or has nothing to change.
    ///
    /// # Errors
    /// As [`definition`](Self::definition).
    pub fn format(
        &mut self,
        path: &Path,
        range: Option<TextRange>,
        options: FormatOptions,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Vec<TextEdit>, LspError> {
        let Some(uri) = self.paths.uri(path) else {
            return Ok(Vec::new());
        };
        let (client, _) = self.ensure_running()?;
        let capabilities = client.capabilities();
        let (method, params, supported) = match range {
            Some(range) => (
                "textDocument/rangeFormatting",
                range_formatting_params(&uri, range, options),
                capabilities.range_formatting,
            ),
            None => (
                "textDocument/formatting",
                formatting_params(&uri, options),
                capabilities.formatting,
            ),
        };
        if !supported {
            return Ok(Vec::new());
        }
        let answer = client
            .request(method, params)?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_formatting(&answer))
    }

    /// The code actions of one `kind` on `range` of the document at `path` that carry their
    /// changes. Empty if the server has none.
    ///
    /// # Errors
    /// As [`definition`](Self::definition).
    pub fn code_actions(
        &mut self,
        path: &Path,
        range: TextRange,
        kind: &str,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Vec<CodeAction>, LspError> {
        let paths = self.paths.clone();
        let Some(uri) = paths.uri(path) else {
            return Ok(Vec::new());
        };
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().code_action {
            return Ok(Vec::new());
        }
        let answer = client
            .request(
                "textDocument/codeAction",
                code_action_params(&uri, range, kind),
            )?
            .wait_while(timeout, &keep_waiting)?;
        // Actions that come without their changes (the client announces `resolveSupport`) are
        // resolved here; the ones that cannot be are left out.
        let mut actions = Vec::new();
        for intention in parse_intentions(&answer, |uri| paths.path(uri)) {
            let edit = match (intention.edit, intention.unresolved) {
                (Some(edit), _) => edit,
                (None, Some(raw)) => match self.resolve_intention(&raw, timeout, &keep_waiting)? {
                    Some(edit) => edit,
                    None => continue,
                },
                (None, None) => continue,
            };
            actions.push(CodeAction {
                title: intention.title,
                edit,
            });
        }
        Ok(actions)
    }

    /// Every context action on `range` of the document at `path`: quick fixes and refactorings.
    /// Empty if the server has none.
    ///
    /// # Errors
    /// As [`definition`](Self::definition).
    pub fn intentions(
        &mut self,
        path: &Path,
        range: TextRange,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Vec<Intention>, LspError> {
        let paths = self.paths.clone();
        let Some(uri) = paths.uri(path) else {
            return Ok(Vec::new());
        };
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().code_action {
            return Ok(Vec::new());
        }
        let answer = client
            .request("textDocument/codeAction", intention_params(&uri, range))?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_intentions(&answer, |uri| paths.path(uri)))
    }

    /// The changes of an action that came without them (`codeAction/resolve`); `None` if the
    /// server has none.
    ///
    /// # Errors
    /// As [`definition`](Self::definition).
    pub fn resolve_intention(
        &mut self,
        action: &serde_json::Value,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Option<WorkspaceEdit>, LspError> {
        let paths = self.paths.clone();
        let (client, _) = self.ensure_running()?;
        let answer = client
            .request("codeAction/resolve", action.clone())?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_resolved(&answer, |uri| paths.path(uri)))
    }

    /// The documentation of the symbol at a position; `None` if the server has none.
    ///
    /// # Errors
    /// As [`definition`](Self::definition).
    pub fn hover(
        &mut self,
        path: &Path,
        line: u32,
        character: u32,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Option<Hover>, LspError> {
        let Some(uri) = self.paths.uri(path) else {
            return Ok(None);
        };
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().hover {
            return Ok(None);
        }
        let answer = client
            .request("textDocument/hover", position_params(&uri, line, character))?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_hover(&answer))
    }

    /// The signatures of the call the position is in; `None` if it is in none.
    ///
    /// # Errors
    /// As [`definition`](Self::definition).
    pub fn signature_help(
        &mut self,
        path: &Path,
        line: u32,
        character: u32,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Option<SignatureHelp>, LspError> {
        let Some(uri) = self.paths.uri(path) else {
            return Ok(None);
        };
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().signature_help {
            return Ok(None);
        }
        let answer = client
            .request(
                "textDocument/signatureHelp",
                position_params(&uri, line, character),
            )?
            .wait_while(timeout, keep_waiting)?;
        Ok(parse_signature_help(&answer))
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
        let Some(uri) = self.paths.uri(path) else {
            return Ok(CompletionList::default());
        };
        let (client, _) = self.ensure_running()?;
        if !client.capabilities().completion {
            return Ok(CompletionList::default());
        }
        let params = position_params(&uri, line, character);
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
        let Some(uri) = self.paths.uri(path) else {
            return Ok(());
        };
        let outgoing = self.sync.open(&uri, text);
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
        let Some(uri) = self.paths.uri(path) else {
            return Ok(());
        };
        let outgoing = self.sync.change(&uri, changes, current_text);
        self.deliver(outgoing)
    }

    /// An open document was saved.
    ///
    /// # Errors
    /// Returns an error if the server cannot be reached.
    pub fn document_saved(&mut self, path: &Path) -> Result<(), LspError> {
        let Some(uri) = self.paths.uri(path) else {
            return Ok(());
        };
        let outgoing = self.sync.save(&uri);
        self.deliver(outgoing)
    }

    /// A document was closed in the editor.
    ///
    /// # Errors
    /// Returns an error if the server cannot be reached.
    pub fn close_document(&mut self, path: &Path) -> Result<(), LspError> {
        let Some(uri) = self.paths.uri(path) else {
            return Ok(());
        };
        let outgoing = self.sync.close(&uri);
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

/// Installs the Linux build of the bundled TypeScript from `dir` into the distribution and
/// returns the path of its program there.
fn install_typescript(distro: &str, dir: &Path) -> Result<String, LspError> {
    let tag = std::fs::read_to_string(dir.join("VERSION"))
        .map_err(|_| LspError::BackendNotFound(dir.join("VERSION")))?;
    let bundle = Bundle {
        folder: "typescript",
        tag: tag.trim(),
        program: "tsc",
    };
    Ok(install_bundle_in_wsl(distro, &bundle, dir, None)?)
}
