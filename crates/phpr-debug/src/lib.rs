//! PHP debugging (ADR 0007): a client for DBGp, the protocol Xdebug speaks. PHPR listens, Xdebug
//! connects, and a [`Session`] drives one request. UI-independent: the UI receives [`Event`]s over
//! a channel and sends [`Control`]s; nothing here blocks the caller.

mod connection;
mod error;
mod listener;
mod message;
mod packet;
mod path_map;
mod session;

pub use error::DebugError;
pub use listener::{Incoming, Listener, is_local_network};
pub use message::{Frame, Init, Location, Property, RequestInfo, Response, Status};
pub use path_map::{Mapping, PathMap, file_uri_to_path, path_to_file_uri};
pub use session::{Control, Event, LineBreakpoint, Session, SessionId, StackFrame};
