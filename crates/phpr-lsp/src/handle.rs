//! A language server on its own thread: the UI sends commands and collects answers without ever
//! blocking.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use phpr_editor::TextChange;

use crate::completion::CompletionList;
use crate::diagnostics::{Diagnostic, FileDiagnostics};
use crate::error::LspError;
use crate::navigation::Location;
use crate::server::LanguageServer;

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

/// The answer to a completion request.
pub type CompletionReply = Receiver<Result<CompletionList, LspError>>;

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
}

/// The handle of a language server that runs on its own thread. Commands are executed in the
/// order they were sent, so a request sees every change sent before it. Dropping the handle
/// stops the server.
#[derive(Debug)]
pub struct ServerHandle {
    commands: Option<Sender<Command>>,
    closing: Arc<AtomicBool>,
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
        server.cancel_start_on(Arc::clone(&closing));
        let thread = std::thread::Builder::new()
            .name("phpr-lsp-worker".into())
            .spawn(move || run(server, &inbox, &flag))?;
        Ok(ServerHandle {
            commands: Some(commands),
            closing,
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

fn run(mut server: LanguageServer, inbox: &Receiver<Command>, closing: &AtomicBool) {
    loop {
        match inbox.recv_timeout(IDLE_INTERVAL) {
            Ok(command) => execute(&mut server, command, closing),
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

fn execute(server: &mut LanguageServer, command: Command, closing: &AtomicBool) {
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
