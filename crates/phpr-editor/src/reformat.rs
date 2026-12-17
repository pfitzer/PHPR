//! Replacing the text of a document by a reformatted version of it while the carets stay where
//! they were as far as possible.

use std::ops::Range;
use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

use crate::history::EditKind;
use crate::{Document, EditError, Selection, Selections, normalize_line_endings};

/// How long the comparison of the old and the new text may search for the smallest difference.
const DEADLINE: Duration = Duration::from_millis(500);

/// One replaced piece: the chars of the old text and how many chars take their place.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Piece {
    old: Range<usize>,
    inserted: usize,
}

/// The lines of `text` with their line breaks.
fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// The char offset at which each line starts, and the end of the text as the last entry.
fn line_starts(lines: &[&str]) -> Vec<usize> {
    let mut starts = Vec::with_capacity(lines.len() + 1);
    let mut at = 0;
    starts.push(at);
    for line in lines {
        at += line.chars().count();
        starts.push(at);
    }
    starts
}

/// The replacements that turn `old` into `new`, line by line, from top to bottom.
fn line_edits(old: &str, new: &str) -> (Vec<(Range<usize>, String)>, Vec<Piece>) {
    let (old_lines, new_lines) = (lines(old), lines(new));
    let (old_starts, new_starts) = (line_starts(&old_lines), line_starts(&new_lines));
    let deadline = Some(Instant::now() + DEADLINE);
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut merge: Option<(Range<usize>, Range<usize>)> = None;
    let mut flush = |merge: &mut Option<(Range<usize>, Range<usize>)>| {
        if let Some((from, to)) = merge.take() {
            let old_range = old_starts[from.start]..old_starts[from.end];
            let text: String = new_lines[to.clone()].concat();
            pieces.push(Piece {
                old: old_range.clone(),
                inserted: new_starts[to.end] - new_starts[to.start],
            });
            edits.push((old_range, text));
        }
    };
    for op in capture_diff_slices_deadline(Algorithm::Myers, &old_lines, &new_lines, deadline) {
        if matches!(op, DiffOp::Equal { .. }) {
            flush(&mut merge);
            continue;
        }
        let (from, to) = (op.old_range(), op.new_range());
        merge = Some(match merge.take() {
            Some((f, t)) => (f.start..from.end, t.start..to.end),
            None => (from, to),
        });
    }
    flush(&mut merge);
    (edits, pieces)
}

/// Where the offset `at` of the old text is in the new one.
fn map_offset(pieces: &[Piece], at: usize) -> usize {
    let mut shift: isize = 0;
    for piece in pieces {
        if at < piece.old.start {
            break;
        }
        let start = piece.old.start.saturating_add_signed(shift);
        if at < piece.old.end || (at == piece.old.end && piece.old.is_empty()) {
            // Inside a replaced piece: keep the distance from its start, as far as it reaches.
            return start + (at - piece.old.start).min(piece.inserted);
        }
        shift += piece.inserted.cast_signed() - (piece.old.end - piece.old.start).cast_signed();
    }
    at.saturating_add_signed(shift)
}

fn map_selections(pieces: &[Piece], old: &Selections) -> Selections {
    let items = old
        .iter()
        .map(|s| Selection::new(map_offset(pieces, s.anchor), map_offset(pieces, s.head)))
        .collect();
    Selections::new(items, old.primary_index())
}

impl Document {
    /// Replaces the text with `text`, changing only the lines that differ, as one undo step. The
    /// carets and selections move with the text around them. Line breaks of `text` are brought
    /// to the line ending of the document.
    ///
    /// # Errors
    /// Returns an error if the replacements cannot be applied; the document is then unchanged.
    pub fn replace_text_keeping_carets(&mut self, text: &str) -> Result<(), EditError> {
        let new = normalize_line_endings(text, self.buffer().line_ending());
        let old = self.buffer().text();
        if old == new {
            return Ok(());
        }
        let (edits, pieces) = line_edits(&old, &new);
        let before = self.selections().clone();
        self.apply_replacements(edits, EditKind::Other, |_| map_selections(&pieces, &before))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(text: &str, caret: usize) -> Document {
        let mut document = Document::from_text(text);
        document.set_selections(Selections::caret(caret));
        document
    }

    #[test]
    fn only_the_changed_lines_are_replaced_and_the_caret_follows() {
        let mut doc = document("a\nb  \nc\nd\n", 8);
        // The caret is on `d` (offset 8 is the start of line `d`).
        assert_eq!(doc.replace_text_keeping_carets("a\nb\nc\nd\n"), Ok(()));
        assert_eq!(doc.buffer().text(), "a\nb\nc\nd\n");
        assert_eq!(doc.selections().primary().head, 6);
    }

    #[test]
    fn a_caret_inside_a_changed_line_stays_close_to_its_start() {
        let mut doc = document("x\n  foo();\n", 6);
        assert_eq!(doc.replace_text_keeping_carets("x\n    foo();\n"), Ok(()));
        assert_eq!(doc.selections().primary().head, 6);
        assert_eq!(doc.buffer().text(), "x\n    foo();\n");
    }

    #[test]
    fn everything_is_one_undo_step() {
        let mut doc = document("a\nb \nc\nd \n", 0);
        assert_eq!(doc.replace_text_keeping_carets("a\nb\nc\nd\n"), Ok(()));
        assert_eq!(doc.undo(), Ok(true));
        assert_eq!(doc.buffer().text(), "a\nb \nc\nd \n");
    }

    #[test]
    fn line_breaks_follow_the_document() {
        let mut doc = document("a\r\nb \r\n", 0);
        assert_eq!(doc.replace_text_keeping_carets("a\nb\n"), Ok(()));
        assert_eq!(doc.buffer().text(), "a\r\nb\r\n");
    }

    #[test]
    fn the_same_text_changes_nothing() {
        let mut doc = document("a\nb\n", 2);
        assert_eq!(doc.replace_text_keeping_carets("a\nb\n"), Ok(()));
        assert_eq!(doc.undo(), Ok(false));
    }

    #[test]
    fn selections_keep_both_ends() {
        let mut doc = Document::from_text("a\nb \nc\n");
        doc.set_selections(Selections::single(Selection::new(5, 0)));
        assert_eq!(doc.replace_text_keeping_carets("a\nb\nc\n"), Ok(()));
        let selection = doc.selections().primary();
        assert_eq!((selection.anchor, selection.head), (4, 0));
    }
}
