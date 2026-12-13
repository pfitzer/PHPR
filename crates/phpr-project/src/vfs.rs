//! The virtual file system the project reads through, so tests and later remote or archive
//! sources can replace the operating system.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::ProjectError;

/// The kind of a directory entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file (or anything that is not a directory).
    File,
    /// A directory (symbolic links to directories count as directories).
    Directory,
}

/// An entry of a directory listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    /// The file name.
    pub name: String,
    /// The full path.
    pub path: PathBuf,
    /// Whether it is a file or a directory.
    pub kind: EntryKind,
    /// The size in bytes; 0 for a directory.
    pub size: u64,
    /// When it was last changed, if the file system tells.
    pub modified: Option<SystemTime>,
}

/// Read access to a file system.
pub trait Vfs: Send + Sync {
    /// Lists a directory (unsorted).
    ///
    /// # Errors
    /// Returns an error if the directory cannot be read.
    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntry>, ProjectError>;

    /// Whether `path` is a directory.
    fn is_dir(&self, path: &Path) -> bool;

    /// The text of a file, if it exists and is readable as UTF-8 (used for ignore files).
    fn read_to_string(&self, path: &Path) -> Option<String>;
}

/// The operating system's file system.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsFs;

impl Vfs for OsFs {
    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntry>, ProjectError> {
        let io = |source| ProjectError::Io {
            path: path.to_owned(),
            source,
        };
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(path).map_err(io)? {
            let entry = entry.map_err(io)?;
            let path = entry.path();
            // `metadata` follows links; a broken link is listed as a file.
            let meta = std::fs::metadata(&path).ok();
            let kind = if meta.as_ref().is_some_and(std::fs::Metadata::is_dir) {
                EntryKind::Directory
            } else {
                EntryKind::File
            };
            entries.push(DirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                path,
                kind,
                size: meta
                    .as_ref()
                    .filter(|meta| meta.is_file())
                    .map_or(0, std::fs::Metadata::len),
                modified: meta.and_then(|meta| meta.modified().ok()),
            });
        }
        Ok(entries)
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn read_to_string(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
}
