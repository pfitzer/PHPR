//! Errors of the project layer.

use std::path::PathBuf;

/// Failure to open a project or to read from the file system.
#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    /// The path is not a directory.
    #[error("{0}: not a directory")]
    NotADirectory(PathBuf),
    /// A file system operation failed.
    #[error("{path}: {source}")]
    Io {
        /// The path of the failed operation.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The file watcher could not be created or used.
    #[error("file watcher: {0}")]
    Watch(#[from] notify::Error),
}
