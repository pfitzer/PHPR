//! Error type of the settings store.

use std::path::PathBuf;

/// Errors returned when saving settings or resolving the settings location.
///
/// Loading never fails: unreadable or corrupt files fall back to defaults (see
/// [`crate::LoadOutcome`]).
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// No per-user configuration directory could be determined.
    #[error("cannot determine the configuration directory (set PHPR_CONFIG_DIR)")]
    NoConfigDir,
    /// Reading or writing a file failed.
    #[error("{action} {path}: {source}")]
    Io {
        /// What was attempted (`create directory`, `write`, ...).
        action: &'static str,
        /// The file or directory involved.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The settings could not be serialized.
    #[error("failed to serialize the settings: {0}")]
    Serialize(#[from] serde_json::Error),
}
