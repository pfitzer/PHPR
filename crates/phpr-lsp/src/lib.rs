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
pub mod error;
mod framing;
pub mod handle;
pub mod navigation;
mod paths;
pub mod process;
pub mod server;
pub mod sync;
pub mod uri;
mod wsl;

pub use capabilities::{ServerCapabilities, SyncKind, client_capabilities};
pub use client::LanguageClient;
pub use completion::{AdditionalEdit, CompletionItem, CompletionList};
pub use connection::{Connection, Notification, PendingRequest, ResponseError};
pub use error::LspError;
pub use handle::{CompletionReply, NavigationReply, ServerHandle};
pub use navigation::Location;
pub use process::{ServerCommand, ServerProcess};
pub use server::{LanguageServer, Launcher};
pub use sync::{DocumentSync, Outgoing};
pub use uri::{path_to_uri, uri_to_path};
pub use wsl::{InstallError, install_backend};
