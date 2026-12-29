//! Text buffer, selections, undo/redo and the editor model.
//!
//! This crate is UI-independent. All offsets are measured in Unicode scalar values (`char`s),
//! never bytes, and columns are `char` columns. Grapheme-cluster aware caret movement and visual
//! (tab-expanded) columns are the responsibility of the layers above.
//!
//! The main entry point is [`Document`], which combines a [`Buffer`], a set of [`Selections`]
//! (multiple carets, column selection) and an undo/redo [`History`] with transaction grouping.

mod brackets;
mod buffer;
mod carets;
mod changes;
mod comment;
mod doc_comment;
mod document;
mod error;
mod folding;
mod history;
mod layout;
mod line_ending;
mod lines;
mod movement;
mod reformat;
mod selection;
mod typing;
mod wrap;

/// Name of this crate, used in diagnostics and log targets.
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

pub use buffer::{Buffer, Position};
pub use carets::GridPoint;
pub use changes::{
    ChangeKind, DiffRow, Hunk, diff_rows, line_changes, partial_text, replaced_text, rollback,
    unified_rows, whitespace_lines,
};
pub use comment::CommentLanguage;
pub use document::{Document, TextChange};
pub use error::EditError;
pub use folding::{FoldRegion, Folds};
pub use history::History;
pub use layout::{
    DEFAULT_TAB_WIDTH, LineSlice, Scroll, char_at_visual_column, gutter_digits, slice_line,
    visual_column,
};
pub use line_ending::{LineEnding, normalize_line_endings};
pub use lines::LineBlock;
pub use movement::Movement;
pub use selection::{Selection, Selections};
pub use typing::IndentStyle;
pub use wrap::{RowSpan, Rows, wrap_line};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_matches_package() {
        assert_eq!(CRATE_NAME, "phpr-editor");
    }
}
