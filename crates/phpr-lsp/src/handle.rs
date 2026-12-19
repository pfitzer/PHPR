//! A language server on its own thread: the UI sends commands and collects answers without ever
//! blocking.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use phpr_editor::TextChange;
use serde_json::Value;

use crate::completion::CompletionList;
use crate::diagnostics::{Diagnostic, FileDiagnostics};
use crate::error::LspError;
use crate::format::{CodeAction, FormatOptions};
use crate::hover::{Hover, SignatureHelp};
use crate::intentions::Intention;
use crate::navigation::{Highlight, Location};
use crate::rename::{PrepareRename, TextEdit, TextRange, WorkspaceEdit};
use crate::server::LanguageServer;
use crate::symbols::WorkspaceSymbol;

/// How long the server gets to answer a navigation request. The first answer of a big project
/// waits for the index of the server (about 44 s measured on a network share), so this is
/// generous; shutting down does not wait for it.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

/// How often the worker looks at the notifications of the server when it has nothing to do.
const IDLE_INTERVAL: Duration = Duration::from_millis(200);

/// The answer to a navigation request.
pub type NavigationReply = Receiver<Result<Vec<Location>, LspError>>;

/// The answer to a request for the problems of a document; `None` if there is nothing new.
pub type DiagnosticReply = Receiver<Result<Option<Vec<Diagnostic>>, LspError>>;

/// The answer to a request for the problems of the project.
pub type ProjectDiagnosticReply = Receiver<Result<Vec<FileDiagnostics>, LspError>>;
/// The answer to a workspace symbol request.
pub type SymbolReply = Receiver<Result<Vec<WorkspaceSymbol>, LspError>>;

/// The answer to a request for the places of a symbol in its document.
pub type HighlightReply = Receiver<Result<Vec<Highlight>, LspError>>;

/// The answer to the question whether a symbol can be renamed.
pub type PrepareRenameReply = Receiver<Result<Option<PrepareRename>, LspError>>;

/// The answer to a rename request.
pub type RenameReply = Receiver<Result<WorkspaceEdit, LspError>>;

/// The answer to a formatting request.
pub type FormatReply = Receiver<Result<Vec<TextEdit>, LspError>>;

/// The answer to a request for code actions.
pub type CodeActionReply = Receiver<Result<Vec<CodeAction>, LspError>>;

/// The answer to a request for the context actions at a caret or selection.
pub type IntentionReply = Receiver<Result<Vec<Intention>, LspError>>;

/// The answer to `codeAction/resolve`: the changes of the action, if the server has any.
pub type ResolveReply = Receiver<Result<Option<WorkspaceEdit>, LspError>>;

/// The answer to a request for the documentation of a symbol.
pub type HoverReply = Receiver<Result<Option<Hover>, LspError>>;

/// The answer to a request for the signatures of a call.
pub type SignatureReply = Receiver<Result<Option<SignatureHelp>, LspError>>;

/// The answer to a completion request.
pub type CompletionReply = Receiver<Result<CompletionList, LspError>>;

/// Asks a [`ServerHandle`] for workspace symbols from any thread; see
/// [`ServerHandle::symbol_requester`].
#[derive(Debug, Clone)]
pub struct SymbolRequester {
    commands: Option<Sender<Command>>,
    generation: Arc<AtomicU64>,
}

impl SymbolRequester {
    /// Asks for the symbols that match `query`. A newer request makes the answer of an older one
    /// empty: while the older one is still queued or waited for, it is dropped.
    #[must_use]
    pub fn request(&self, query: String) -> SymbolReply {
        let (reply, answer) = mpsc::channel();
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let command = Command::WorkspaceSymbols {
            query,
            generation,
            reply,
        };
        if let Some(commands) = &self.commands
            && commands.send(command).is_err()
        {
            tracing::warn!("the language server worker is gone");
        }
        answer
    }
}

enum Command {
    Start,
    Open {
        path: PathBuf,
        text: String,
    },
    Change {
        path: PathBuf,
        changes: Vec<TextChange>,
        text: Option<String>,
    },
    Close {
        path: PathBuf,
    },
    Definition {
        path: PathBuf,
        line: u32,
        character: u32,
        reply: Sender<Result<Vec<Location>, LspError>>,
    },
    References {
        path: PathBuf,
        line: u32,
        character: u32,
        reply: Sender<Result<Vec<Location>, LspError>>,
    },
    Highlights {
        path: PathBuf,
        line: u32,
        character: u32,
        reply: Sender<Result<Vec<Highlight>, LspError>>,
    },
    PrepareRename {
        path: PathBuf,
        line: u32,
        character: u32,
        reply: Sender<Result<Option<PrepareRename>, LspError>>,
    },
    Rename {
        path: PathBuf,
        line: u32,
        character: u32,
        new_name: String,
        reply: Sender<Result<WorkspaceEdit, LspError>>,
    },
    Format {
        path: PathBuf,
        range: Option<TextRange>,
        options: FormatOptions,
        reply: Sender<Result<Vec<TextEdit>, LspError>>,
    },
    Intentions {
        path: PathBuf,
        range: TextRange,
        reply: Sender<Result<Vec<Intention>, LspError>>,
    },
    ResolveIntention {
        action: Value,
        reply: Sender<Result<Option<WorkspaceEdit>, LspError>>,
    },
    CodeActions {
        path: PathBuf,
        range: TextRange,
        kind: String,
        reply: Sender<Result<Vec<CodeAction>, LspError>>,
    },
    Hover {
        path: PathBuf,
        line: u32,
        character: u32,
        reply: Sender<Result<Option<Hover>, LspError>>,
    },
    Signature {
        path: PathBuf,
        line: u32,
        character: u32,
        reply: Sender<Result<Option<SignatureHelp>, LspError>>,
    },
    Completion {
        path: PathBuf,
        line: u32,
        character: u32,
        reply: Sender<Result<CompletionList, LspError>>,
    },
    Diagnostics {
        path: PathBuf,
        reply: Sender<Result<Option<Vec<Diagnostic>>, LspError>>,
    },
    WorkspaceDiagnostics {
        reply: Sender<Result<Vec<FileDiagnostics>, LspError>>,
    },
    WorkspaceSymbols {
        query: String,
        /// The number of this request among the symbol requests of the handle.
        generation: u64,
        reply: Sender<Result<Vec<WorkspaceSymbol>, LspError>>,
    },
}

/// The handle of a language server that runs on its own thread. Commands are executed in the
/// order they were sent, so a request sees every change sent before it. Dropping the handle
/// stops the server.
#[derive(Debug)]
pub struct ServerHandle {
    commands: Option<Sender<Command>>,
    closing: Arc<AtomicBool>,
    /// The number of the newest symbol request; older ones are not worth an answer.
    symbol_generation: Arc<AtomicU64>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ServerHandle {
    /// Moves `server` to a new thread. The server is started by the first command.
    ///
    /// # Errors
    /// Returns an error if the thread cannot be started.
    pub fn spawn(mut server: LanguageServer) -> std::io::Result<ServerHandle> {
        let (commands, inbox) = mpsc::channel();
        let closing = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&closing);
        let symbol_generation = Arc::new(AtomicU64::new(0));
        let latest = Arc::clone(&symbol_generation);
        server.cancel_start_on(Arc::clone(&closing));
        let thread = std::thread::Builder::new()
            .name("phpr-lsp-worker".into())
            .spawn(move || run(server, &inbox, &flag, &latest))?;
        Ok(ServerHandle {
            commands: Some(commands),
            closing,
            symbol_generation,
            thread: Some(thread),
        })
    }

    fn send(&self, command: Command) {
        if let Some(commands) = &self.commands
            && commands.send(command).is_err()
        {
            tracing::warn!("the language server worker is gone");
        }
    }

    /// Starts the server now instead of with the first request.
    pub fn start(&self) {
        self.send(Command::Start);
    }

    /// A document was opened.
    pub fn open(&self, path: PathBuf, text: String) {
        self.send(Command::Open { path, text });
    }

    /// An open document changed. `text` is the full current text, needed only if the changes
    /// contain a reset; callers may leave it out for large documents.
    pub fn change(&self, path: PathBuf, changes: Vec<TextChange>, text: Option<String>) {
        self.send(Command::Change {
            path,
            changes,
            text,
        });
    }

    /// A document was closed.
    pub fn close(&self, path: PathBuf) {
        self.send(Command::Close { path });
    }

    /// Asks for the declaration of the symbol at a position (zero-based line, UTF-16 column).
    #[must_use]
    pub fn definition(&self, path: PathBuf, line: u32, character: u32) -> NavigationReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::Definition {
            path,
            line,
            character,
            reply,
        });
        answer
    }

    /// Asks for the usages of the symbol at a position (zero-based line, UTF-16 column).
    #[must_use]
    pub fn references(&self, path: PathBuf, line: u32, character: u32) -> NavigationReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::References {
            path,
            line,
            character,
            reply,
        });
        answer
    }

    /// Asks for the problems of a document.
    #[must_use]
    pub fn diagnostics(&self, path: PathBuf) -> DiagnosticReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::Diagnostics { path, reply });
        answer
    }

    /// Asks for the problems of the files of the project.
    #[must_use]
    pub fn workspace_diagnostics(&self) -> ProjectDiagnosticReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::WorkspaceDiagnostics { reply });
        answer
    }

    /// Asks for the symbols of the project that match `query`. A newer call makes the answer of
    /// an older one empty: while the older one is still queued or waited for, it is dropped.
    #[must_use]
    pub fn workspace_symbols(&self, query: String) -> SymbolReply {
        self.symbol_requester().request(query)
    }

    /// A copy that only asks for workspace symbols, for a search that runs on another thread. It
    /// does not keep the server alive: after the handle is dropped, requests are not answered.
    #[must_use]
    pub fn symbol_requester(&self) -> SymbolRequester {
        SymbolRequester {
            commands: self.commands.clone(),
            generation: Arc::clone(&self.symbol_generation),
        }
    }

    /// Asks where the symbol at a position occurs in its document (zero-based line, UTF-16
    /// column).
    #[must_use]
    pub fn document_highlights(&self, path: PathBuf, line: u32, character: u32) -> HighlightReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::Highlights {
            path,
            line,
            character,
            reply,
        });
        answer
    }

    /// Asks whether the symbol at a position can be renamed (zero-based line, UTF-16 column).
    #[must_use]
    pub fn prepare_rename(&self, path: PathBuf, line: u32, character: u32) -> PrepareRenameReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::PrepareRename {
            path,
            line,
            character,
            reply,
        });
        answer
    }

    /// Asks for the changes that rename the symbol at a position.
    #[must_use]
    pub fn rename(
        &self,
        path: PathBuf,
        line: u32,
        character: u32,
        new_name: String,
    ) -> RenameReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::Rename {
            path,
            line,
            character,
            new_name,
            reply,
        });
        answer
    }

    /// Asks for the edits that format a document, or only `range` of it.
    #[must_use]
    pub fn format(
        &self,
        path: PathBuf,
        range: Option<TextRange>,
        options: FormatOptions,
    ) -> FormatReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::Format {
            path,
            range,
            options,
            reply,
        });
        answer
    }

    /// Asks for every context action on `range` (a caret is an empty range).
    #[must_use]
    pub fn intentions(&self, path: PathBuf, range: TextRange) -> IntentionReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::Intentions { path, range, reply });
        answer
    }

    /// Asks for the changes of an action that came without them (`codeAction/resolve`).
    #[must_use]
    pub fn resolve_intention(&self, action: Value) -> ResolveReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::ResolveIntention { action, reply });
        answer
    }

    /// Asks for the code actions of one kind (for example `source.organizeImports`) on `range`.
    #[must_use]
    pub fn code_actions(&self, path: PathBuf, range: TextRange, kind: String) -> CodeActionReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::CodeActions {
            path,
            range,
            kind,
            reply,
        });
        answer
    }

    /// Asks for the documentation of the symbol at a position (zero-based line, UTF-16 column).
    #[must_use]
    pub fn hover(&self, path: PathBuf, line: u32, character: u32) -> HoverReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::Hover {
            path,
            line,
            character,
            reply,
        });
        answer
    }

    /// Asks for the signatures of the call at a position (zero-based line, UTF-16 column).
    #[must_use]
    pub fn signature_help(&self, path: PathBuf, line: u32, character: u32) -> SignatureReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::Signature {
            path,
            line,
            character,
            reply,
        });
        answer
    }

    /// Asks for the suggestions at a position (zero-based line, UTF-16 column).
    #[must_use]
    pub fn completion(&self, path: PathBuf, line: u32, character: u32) -> CompletionReply {
        let (reply, answer) = mpsc::channel();
        self.send(Command::Completion {
            path,
            line,
            character,
            reply,
        });
        answer
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        // Closing the channel ends the worker, which shuts the server down; a request that is
        // still waiting for an answer is given up.
        self.closing.store(true, Ordering::SeqCst);
        self.commands = None;
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::warn!("the language server worker panicked");
        }
    }
}

fn run(
    mut server: LanguageServer,
    inbox: &Receiver<Command>,
    closing: &AtomicBool,
    latest_symbols: &AtomicU64,
) {
    loop {
        match inbox.recv_timeout(IDLE_INTERVAL) {
            Ok(command) => execute(&mut server, command, closing, latest_symbols),
            // Copies of the sender (see `SymbolRequester`) keep the channel open, so an idle
            // worker also ends when the handle is being dropped.
            Err(RecvTimeoutError::Timeout) if closing.load(Ordering::SeqCst) => break,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        drain_notifications(&server);
    }
    server.shutdown();
}

/// The notifications (diagnostics, progress, log messages) are not used yet; they are read so
/// that they do not pile up.
fn drain_notifications(server: &LanguageServer) {
    if let Some(notifications) = server.notifications() {
        while let Ok(notification) = notifications.try_recv() {
            tracing::trace!(method = %notification.method, "language server notification");
        }
    }
}

fn execute(
    server: &mut LanguageServer,
    command: Command,
    closing: &AtomicBool,
    latest_symbols: &AtomicU64,
) {
    match command {
        Command::Start => {
            if let Err(err) = server.start() {
                tracing::warn!(%err, "cannot start the language server");
            }
        }
        Command::Open { path, text } => {
            if let Err(err) = server.open_document(&path, &text) {
                tracing::warn!(%err, path = %path.display(), "cannot send the document to the language server");
            }
        }
        Command::Change {
            path,
            changes,
            text,
        } => {
            let result = server.document_changed(&path, &changes, || text.unwrap_or_default());
            if let Err(err) = result {
                tracing::warn!(%err, path = %path.display(), "cannot send the change to the language server");
            }
        }
        Command::Close { path } => {
            if let Err(err) = server.close_document(&path) {
                tracing::debug!(%err, path = %path.display(), "cannot close the document on the language server");
            }
        }
        Command::Definition {
            path,
            line,
            character,
            reply,
        } => {
            let result = server.definition(&path, line, character, REQUEST_TIMEOUT, || {
                !closing.load(Ordering::SeqCst)
            });
            // The receiver is gone if the user moved on.
            let _ = reply.send(result);
        }
        Command::References {
            path,
            line,
            character,
            reply,
        } => {
            let result = server.references(&path, line, character, REQUEST_TIMEOUT, || {
                !closing.load(Ordering::SeqCst)
            });
            let _ = reply.send(result);
        }
        Command::Diagnostics { path, reply } => {
            let result =
                server.diagnostics(&path, REQUEST_TIMEOUT, || !closing.load(Ordering::SeqCst));
            let _ = reply.send(result);
        }
        Command::WorkspaceDiagnostics { reply } => {
            let result =
                server.workspace_diagnostics(REQUEST_TIMEOUT, || !closing.load(Ordering::SeqCst));
            let _ = reply.send(result);
        }
        Command::WorkspaceSymbols {
            query,
            generation,
            reply,
        } => {
            let current = || latest_symbols.load(Ordering::SeqCst) == generation;
            let result = if current() {
                server.workspace_symbols(&query, REQUEST_TIMEOUT, || {
                    !closing.load(Ordering::SeqCst) && current()
                })
            } else {
                Ok(Vec::new())
            };
            // A newer query overtook this one: its answer is of no use.
            let result = match result {
                Err(LspError::Cancelled) if !current() => Ok(Vec::new()),
                result => result,
            };
            let _ = reply.send(result);
        }
        Command::Highlights {
            path,
            line,
            character,
            reply,
        } => {
            let result =
                server.document_highlights(&path, line, character, REQUEST_TIMEOUT, || {
                    !closing.load(Ordering::SeqCst)
                });
            let _ = reply.send(result);
        }
        Command::PrepareRename {
            path,
            line,
            character,
            reply,
        } => {
            let result = server.prepare_rename(&path, line, character, REQUEST_TIMEOUT, || {
                !closing.load(Ordering::SeqCst)
            });
            let _ = reply.send(result);
        }
        Command::Rename {
            path,
            line,
            character,
            new_name,
            reply,
        } => {
            let result = server.rename(&path, line, character, &new_name, REQUEST_TIMEOUT, || {
                !closing.load(Ordering::SeqCst)
            });
            let _ = reply.send(result);
        }
        Command::Format {
            path,
            range,
            options,
            reply,
        } => {
            let result = server.format(&path, range, options, REQUEST_TIMEOUT, || {
                !closing.load(Ordering::SeqCst)
            });
            let _ = reply.send(result);
        }
        Command::Intentions { path, range, reply } => {
            let result = server.intentions(&path, range, REQUEST_TIMEOUT, || {
                !closing.load(Ordering::SeqCst)
            });
            let _ = reply.send(result);
        }
        Command::ResolveIntention { action, reply } => {
            let result = server
                .resolve_intention(&action, REQUEST_TIMEOUT, || !closing.load(Ordering::SeqCst));
            let _ = reply.send(result);
        }
        Command::CodeActions {
            path,
            range,
            kind,
            reply,
        } => {
            let result = server.code_actions(&path, range, &kind, REQUEST_TIMEOUT, || {
                !closing.load(Ordering::SeqCst)
            });
            let _ = reply.send(result);
        }
        Command::Hover {
            path,
            line,
            character,
            reply,
        } => {
            let result = server.hover(&path, line, character, REQUEST_TIMEOUT, || {
                !closing.load(Ordering::SeqCst)
            });
            let _ = reply.send(result);
        }
        Command::Signature {
            path,
            line,
            character,
            reply,
        } => {
            let result = server.signature_help(&path, line, character, REQUEST_TIMEOUT, || {
                !closing.load(Ordering::SeqCst)
            });
            let _ = reply.send(result);
        }
        Command::Completion {
            path,
            line,
            character,
            reply,
        } => {
            let result = server.completion(&path, line, character, REQUEST_TIMEOUT, || {
                !closing.load(Ordering::SeqCst)
            });
            let _ = reply.send(result);
        }
    }
}
