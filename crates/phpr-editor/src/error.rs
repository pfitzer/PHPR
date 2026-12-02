//! Error type for editing operations.

/// Errors returned by buffer and document operations.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    /// A character offset lies beyond the end of the text.
    #[error("offset {offset} is out of bounds (text has {len} chars)")]
    OffsetOutOfBounds {
        /// The offending offset.
        offset: usize,
        /// Length of the text in chars.
        len: usize,
    },
    /// A range has `start > end`.
    #[error("invalid range {start}..{end}")]
    InvalidRange {
        /// Range start.
        start: usize,
        /// Range end.
        end: usize,
    },
    /// A line index lies beyond the last line.
    #[error("line {line} is out of bounds (text has {len} lines)")]
    LineOutOfBounds {
        /// The offending line index.
        line: usize,
        /// Number of lines in the text.
        len: usize,
    },
    /// Two edits of one operation overlap.
    #[error("edits overlap")]
    OverlappingEdits,
}
