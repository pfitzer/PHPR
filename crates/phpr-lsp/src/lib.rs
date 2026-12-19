//! Language Server Protocol client of PHPR (ADR 0002): JSON-RPC transport, process supervision,
//! document synchronization and the choice of the backend.
//!
//! The crate is blocking and thread based: a reader thread per connection, requests return a
//! [`PendingRequest`] that is waited for on a background thread. Nothing here may run on the UI
//! thread.

pub mod backend;
pub mod capabilities;
pub mod client;
pub mod completion;
pub mod connection;
pub mod diagnostics;
pub mod error;
pub mod format;
mod framing;
pub mod handle;
pub mod hover;
pub mod intentions;
pub mod navigation;
mod paths;
pub mod process;
pub mod rename;
pub mod server;
pub mod servers;
pub mod symbols;
pub mod sync;
pub mod uri;

pub use capabilities::{ServerCapabilities, SyncKind, client_capabilities};
pub use client::LanguageClient;
pub use completion::{AdditionalEdit, CompletionItem, CompletionList};
pub use connection::{Connection, Notification, PendingRequest, ResponseError};
pub use diagnostics::{Diagnostic, FileDiagnostics, Severity};
pub use error::LspError;
pub use format::{CodeAction, FormatOptions, ORGANIZE_IMPORTS};
pub use handle::{
    CodeActionReply, CompletionReply, DiagnosticReply, FormatReply, HighlightReply, HoverReply,
    IntentionReply, NavigationReply, PrepareRenameReply, ProjectDiagnosticReply, RenameReply,
    ResolveReply, ServerHandle, SignatureReply, SymbolReply, SymbolRequester,
};
pub use hover::{Hover, Parameter, Signature, SignatureHelp};
pub use intentions::Intention;
pub use navigation::{Highlight, Location};
pub use phpr_project::InstallError;
pub use process::{ServerCommand, ServerProcess};
pub use rename::{
    FileEdits, PrepareRename, TextEdit, TextRange, WorkspaceEdit, apply_edits, char_edits,
};
pub use server::{LanguageServer, Launcher};
pub use servers::{ServerKind, ServerSet};
pub use symbols::{SymbolKind, WorkspaceSymbol};
pub use sync::{DocumentSync, Outgoing};
pub use uri::{path_to_uri, uri_to_path};
