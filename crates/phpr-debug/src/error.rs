//! Errors of the debugging crate.

use std::io;
use std::net::SocketAddr;

/// Why debugging failed.
#[derive(Debug, thiserror::Error)]
pub enum DebugError {
    /// The listener could not be started, for example because the port is taken.
    #[error("cannot listen on {addr}: {source}")]
    Listen {
        /// The address that was tried.
        addr: SocketAddr,
        /// The operating system's reason.
        source: io::Error,
    },
    /// Reading from or writing to the connection failed.
    #[error("connection failed: {0}")]
    Io(#[from] io::Error),
    /// The bytes are not a DBGp packet.
    #[error("invalid DBGp packet: {0}")]
    Packet(String),
    /// The packet's XML is not a DBGp message.
    #[error("invalid DBGp message: {0}")]
    Message(String),
    /// Xdebug refused a command.
    #[error("Xdebug reports error {code}: {message}")]
    Remote {
        /// DBGp error code.
        code: u32,
        /// Xdebug's explanation.
        message: String,
    },
    /// The connection ended.
    #[error("the debug session has ended")]
    Closed,
}
