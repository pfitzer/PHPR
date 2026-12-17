//! Terminal sessions (ADR 0005): a shell runs in a pseudo terminal (`portable-pty`), its output
//! is kept as a screen by `alacritty_terminal`. UI-independent: the UI takes [`Screen`]
//! snapshots and sends input. Nothing here blocks on the shell.

mod catalog;
mod keys;
mod session;
mod shell;

pub use catalog::{
    Choice, Installed, Launch, Section, detect, docker_section, docker_shell, menu, shell_for,
    start_shell,
};
pub use keys::{Key, encode_key};
pub use session::{Cell, CellColor, Screen, ScrollPosition, Session, TerminalError};
pub use shell::{Shell, default_shell};
