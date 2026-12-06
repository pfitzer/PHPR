//! Error type of the syntax layer.

/// Errors returned by parsing and highlighting.
#[derive(Debug, thiserror::Error)]
pub enum SyntaxError {
    /// A grammar is incompatible with the tree-sitter runtime.
    #[error("failed to load a grammar: {0}")]
    Language(#[from] tree_sitter::LanguageError),
    /// The highlight query could not be compiled.
    #[error("failed to compile the highlight query: {0}")]
    Query(#[from] tree_sitter::QueryError),
    /// The ranges of an embedded language are invalid.
    #[error("invalid ranges for an embedded language: {0}")]
    Ranges(#[from] tree_sitter::IncludedRangesError),
    /// The parser did not produce a tree.
    #[error("the parser did not produce a syntax tree")]
    Parse,
    /// An edit refers to offsets outside the text or inside a UTF-8 sequence.
    #[error("invalid edit {start}..{end}: {reason}")]
    InvalidEdit {
        /// Start byte offset of the edit.
        start: usize,
        /// End byte offset (exclusive) of the replaced range.
        end: usize,
        /// Why the edit was rejected.
        reason: &'static str,
    },
    /// A requested byte range is outside the text or inverted.
    #[error("invalid range {start}..{end} for a text of {len} bytes")]
    InvalidRange {
        /// Start byte offset.
        start: usize,
        /// End byte offset (exclusive).
        end: usize,
        /// Length of the text in bytes.
        len: usize,
    },
    /// The background worker has stopped.
    #[error("the syntax worker has stopped")]
    WorkerStopped,
}
