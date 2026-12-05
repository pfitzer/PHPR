//! The editable document: buffer + selections + undo/redo.

use std::ops::Range;

use crate::history::{Change, EditKind, Transaction};
use crate::{
    Buffer, EditError, History, LineEnding, Selection, Selections, normalize_line_endings,
};

/// One replacement of an edit operation; ranges of one operation must not overlap.
#[derive(Debug, Clone)]
struct Edit {
    range: Range<usize>,
    text: String,
    /// Whether the caret produced by this edit becomes the primary one.
    primary: bool,
}

impl Edit {
    fn is_noop(&self) -> bool {
        self.range.is_empty() && self.text.is_empty()
    }
}

/// A change of the document text as the syntax layer sees it: UTF-8 byte offsets, valid for the
/// text right before the change (changes are applied one after another).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextChange {
    /// The bytes `start..end` were replaced by `text`.
    Replace {
        /// First replaced byte.
        start: usize,
        /// End of the replaced bytes (exclusive).
        end: usize,
        /// The new text.
        text: String,
        /// Line of `start` and the byte column of `start` in it (before the change).
        start_at: (usize, usize),
        /// Line of `end` and the byte column of `end` in it (before the change).
        end_at: (usize, usize),
    },
    /// The whole text changed (e.g. the line endings were converted).
    Reset,
}

/// A text document with multiple carets, selections and undo/redo.
///
/// Editing methods apply to every selection at once (multi-caret editing) and are recorded in the
/// [`History`]. Consecutive typing and deletion is merged into one undo step; use
/// [`Document::transaction`] to group several operations into one step.
#[derive(Debug, Clone, Default)]
pub struct Document {
    buffer: Buffer,
    selections: Selections,
    history: History,
    depth: usize,
    pending: Option<Transaction>,
    /// Changes since the last [`Document::take_changes`]; `None` while tracking is off.
    changes: Option<Vec<TextChange>>,
    /// The history state that was last saved (see [`Document::mark_saved`]).
    saved: Option<u64>,
    /// Columns of a tab character; 0 stands for the default.
    tab_width: usize,
    /// The search for occurrences started with a word at a caret.
    pub(crate) whole_words: bool,
    /// The occurrences added one by one, each with the primary selection before it.
    pub(crate) added: Vec<(Selection, Selection)>,
}

impl Document {
    /// Creates an empty document.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a document from text with the caret at the start. The undo history is empty.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        Self {
            buffer: Buffer::from_text(text),
            ..Self::default()
        }
    }

    /// Sets how many columns a tab character takes.
    pub fn set_tab_width(&mut self, width: usize) {
        self.tab_width = width;
    }

    /// The columns a tab character takes.
    #[must_use]
    pub fn tab_width(&self) -> usize {
        if self.tab_width == 0 {
            crate::DEFAULT_TAB_WIDTH
        } else {
            self.tab_width
        }
    }

    /// Remembers the current text as the saved one. Typing after this starts a new undo step, and
    /// undoing back to this state makes the document unmodified again.
    pub fn mark_saved(&mut self) {
        self.saved = self.history.top_id();
        self.history.break_coalescing();
    }

    /// The identifier of the current text for a save that runs in the background, see
    /// [`Document::mark_saved_at`]. Typing after this call starts a new undo step.
    pub fn save_point(&mut self) -> Option<u64> {
        self.history.break_coalescing();
        self.history.top_id()
    }

    /// Records the text that [`Document::save_point`] identified as the saved one. Edits made since
    /// then keep the document modified.
    pub fn mark_saved_at(&mut self, point: Option<u64>) {
        self.saved = point;
    }

    /// Whether the text differs from what [`Document::mark_saved`] recorded (a new document counts
    /// as saved while it is unchanged).
    #[must_use]
    pub fn is_modified(&self) -> bool {
        self.saved != self.history.top_id()
    }

    /// Starts recording [`TextChange`]s. Call [`Document::take_changes`] regularly, the log grows
    /// until it is taken.
    pub fn track_changes(&mut self) {
        self.changes.get_or_insert_with(Vec::new);
    }

    /// The changes since the last call, in the order they were applied. Empty while tracking is
    /// off.
    pub fn take_changes(&mut self) -> Vec<TextChange> {
        self.changes
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// The line of a char offset and its byte column in that line.
    fn line_and_byte_column(&self, offset: usize) -> (usize, usize) {
        let Ok(position) = self.buffer.offset_to_position(offset) else {
            return (0, 0);
        };
        let line_start = self
            .buffer
            .line_start(position.line)
            .map_or(0, |start| self.buffer.char_to_byte(start));
        (position.line, self.buffer.char_to_byte(offset) - line_start)
    }

    /// Replaces a char range of the buffer and records the change.
    fn replace_in_buffer(&mut self, range: Range<usize>, text: &str) -> Result<(), EditError> {
        if self.changes.is_some() {
            let start = self.buffer.char_to_byte(range.start);
            let end = self.buffer.char_to_byte(range.end);
            let start_at = self.line_and_byte_column(range.start);
            let end_at = self.line_and_byte_column(range.end);
            self.buffer.replace(range, text)?;
            if let Some(changes) = &mut self.changes {
                changes.push(TextChange::Replace {
                    start,
                    end,
                    text: text.to_owned(),
                    start_at,
                    end_at,
                });
            }
            Ok(())
        } else {
            self.buffer.replace(range, text)
        }
    }

    /// The underlying buffer (read-only; all edits go through the document).
    #[must_use]
    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    /// The current selections.
    #[must_use]
    pub fn selections(&self) -> &Selections {
        &self.selections
    }

    /// The undo/redo history.
    #[must_use]
    pub fn history(&self) -> &History {
        &self.history
    }

    /// Replaces the selections (e.g. after caret movement or a mouse click). Offsets are clamped
    /// to the text. This ends the current typing run, so the next edit starts a new undo step.
    pub fn set_selections(&mut self, selections: Selections) {
        self.selections = selections.clamped(self.buffer.len_chars());
        self.history.break_coalescing();
        self.whole_words = false;
        self.added.clear();
    }

    /// Inserts `text` at every caret, replacing any selected text. Line breaks in `text` are
    /// converted to the document's line ending. The carets end up after the inserted text.
    ///
    /// A single typed character is recorded as typing (merged with adjacent typing into one undo
    /// step); a lone line break as a newline; anything longer (e.g. a paste) as its own step.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn insert_text(&mut self, text: &str) -> Result<(), EditError> {
        let text = normalize_line_endings(text, self.buffer.line_ending()).into_owned();
        let kind = classify(&text);
        let primary = self.selections.primary_index();
        let edits = self
            .selections
            .iter()
            .enumerate()
            .map(|(i, s)| Edit {
                range: s.range(),
                text: text.clone(),
                primary: i == primary,
            })
            .collect();
        self.apply_edits(edits, kind)
    }

    /// Inserts a line break (in the document's line ending) at every caret.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn insert_newline(&mut self) -> Result<(), EditError> {
        let ending = self.buffer.line_ending().as_str();
        self.insert_text(ending)
    }

    /// Backspace: deletes the selection, or the char before each caret (a `\r\n` pair counts as
    /// one char).
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn delete_backward(&mut self) -> Result<(), EditError> {
        let primary = self.selections.primary_index();
        let edits = self
            .selections
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let range = if !s.is_empty() {
                    s.range()
                } else {
                    let before = self.crlf_len_before(s.head);
                    s.head - before.min(s.head)..s.head
                };
                Edit {
                    range,
                    text: String::new(),
                    primary: i == primary,
                }
            })
            .collect();
        self.apply_edits(edits, EditKind::DeleteBackward)
    }

    /// Delete key: deletes the selection, or the char after each caret (a `\r\n` pair counts as
    /// one char).
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn delete_forward(&mut self) -> Result<(), EditError> {
        let primary = self.selections.primary_index();
        let edits = self
            .selections
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let range = if !s.is_empty() {
                    s.range()
                } else {
                    s.head..s.head + self.crlf_len_after(s.head)
                };
                Edit {
                    range,
                    text: String::new(),
                    primary: i == primary,
                }
            })
            .collect();
        self.apply_edits(edits, EditKind::DeleteForward)
    }

    /// Replaces several ranges at once (e.g. "Replace All"). The ranges refer to the current text
    /// and must not overlap. Carets are placed after each replacement. Recorded as one undo step.
    ///
    /// # Errors
    /// Returns an error if a range is invalid or ranges overlap; the document is then unchanged.
    pub fn replace_ranges(&mut self, edits: Vec<(Range<usize>, String)>) -> Result<(), EditError> {
        let last = edits.len().saturating_sub(1);
        let edits = edits
            .into_iter()
            .enumerate()
            .map(|(i, (range, text))| Edit {
                range,
                text,
                primary: i == last,
            })
            .collect();
        self.apply_edits(edits, EditKind::Other)
    }

    /// Applies non-overlapping replacements as one change and takes the selections afterwards
    /// from `after`, which sees the new text.
    pub(crate) fn apply_replacements(
        &mut self,
        edits: Vec<(Range<usize>, String)>,
        kind: EditKind,
        after: impl FnOnce(&Buffer) -> Selections,
    ) -> Result<(), EditError> {
        let edits: Vec<Edit> = edits
            .into_iter()
            .map(|(range, text)| Edit {
                range,
                text,
                primary: false,
            })
            .collect();
        // Moving a line past an equal one changes no text but still moves the carets.
        if edits.iter().all(Edit::is_noop) {
            let selections = after(&self.buffer);
            self.set_selections(selections);
            return Ok(());
        }
        self.apply_edits_selecting(edits, kind, |_, buffer| after(buffer))
    }

    /// Runs `f` and records all edits made inside as a single undo step.
    ///
    /// Transactions can be nested; only the outermost one creates an undo step.
    pub fn transaction<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.depth += 1;
        let result = f(self);
        self.depth -= 1;
        if self.depth == 0
            && let Some(mut txn) = self.pending.take()
        {
            txn.kind = EditKind::Other;
            self.history.record(txn);
        }
        result
    }

    /// Undoes the last undo step. Returns `false` if there is nothing to undo.
    ///
    /// # Errors
    /// Returns an error only if the history is inconsistent with the buffer (a bug).
    pub fn undo(&mut self) -> Result<bool, EditError> {
        let Some(txn) = self.history.take_undo() else {
            return Ok(false);
        };
        for change in txn.changes.iter().rev() {
            let end = change.start + change.inserted_chars;
            self.replace_in_buffer(change.start..end, &change.removed)?;
        }
        self.selections = txn.before.clamped(self.buffer.len_chars());
        self.history.restore_redo(txn);
        Ok(true)
    }

    /// Redoes the last undone step. Returns `false` if there is nothing to redo.
    ///
    /// # Errors
    /// Returns an error only if the history is inconsistent with the buffer (a bug).
    pub fn redo(&mut self) -> Result<bool, EditError> {
        let Some(txn) = self.history.take_redo() else {
            return Ok(false);
        };
        for change in &txn.changes {
            let end = change.start + change.removed_chars;
            self.replace_in_buffer(change.start..end, &change.inserted)?;
        }
        self.selections = txn.after.clamped(self.buffer.len_chars());
        self.history.restore_undo(txn);
        Ok(true)
    }

    /// Converts all line breaks to `ending` and makes it the document's line ending. Carets keep
    /// their line/column. Like changing the line separator in PhpStorm, this clears the undo
    /// history.
    pub fn convert_line_endings(&mut self, ending: LineEnding) {
        let positions: Vec<_> = self
            .selections
            .iter()
            .filter_map(|s| {
                let anchor = self.buffer.offset_to_position(s.anchor).ok()?;
                let head = self.buffer.offset_to_position(s.head).ok()?;
                Some((anchor, head))
            })
            .collect();
        self.buffer.convert_line_endings(ending);
        if let Some(changes) = &mut self.changes {
            changes.push(TextChange::Reset);
        }
        let items = positions
            .into_iter()
            .filter_map(|(anchor, head)| {
                let anchor = self.buffer.position_to_offset(anchor).ok()?;
                let head = self.buffer.position_to_offset(head).ok()?;
                Some(Selection::new(anchor, head))
            })
            .collect();
        self.selections = Selections::new(items, self.selections.primary_index());
        self.history.clear();
        self.pending = None;
        // The text changed and there is no history to compare with: always modified.
        self.saved = Some(u64::MAX);
    }

    /// Number of chars to delete backwards from `offset` (2 for `\r\n`, else 1, 0 at the start).
    fn crlf_len_before(&self, offset: usize) -> usize {
        match offset {
            0 => 0,
            1 => 1,
            _ if self.buffer.char_at(offset - 2) == Some('\r')
                && self.buffer.char_at(offset - 1) == Some('\n') =>
            {
                2
            }
            _ => 1,
        }
    }

    /// Number of chars to delete forwards from `offset` (2 for `\r\n`, else 1, 0 at the end).
    fn crlf_len_after(&self, offset: usize) -> usize {
        match self.buffer.char_at(offset) {
            None => 0,
            Some('\r') if self.buffer.char_at(offset + 1) == Some('\n') => 2,
            Some(_) => 1,
        }
    }

    fn apply_edits(&mut self, edits: Vec<Edit>, kind: EditKind) -> Result<(), EditError> {
        self.apply_edits_selecting(edits, kind, |edits, _| place_carets(edits))
    }

    fn apply_edits_selecting(
        &mut self,
        mut edits: Vec<Edit>,
        kind: EditKind,
        select: impl FnOnce(&[Edit], &Buffer) -> Selections,
    ) -> Result<(), EditError> {
        edits.sort_by_key(|e| (e.range.start, e.range.end));
        let edits = merge_deletions(edits)?;
        self.validate(&edits)?;
        if edits.iter().all(Edit::is_noop) {
            return Ok(());
        }

        let before = self.selections.clone();
        self.whole_words = false;
        self.added.clear();
        // Apply back to front so earlier offsets stay valid.
        let mut changes = Vec::with_capacity(edits.len());
        for edit in edits.iter().rev().filter(|e| !e.is_noop()) {
            let removed = self.buffer.slice(edit.range.clone())?;
            self.replace_in_buffer(edit.range.clone(), &edit.text)?;
            changes.push(Change::new(edit.range.start, removed, edit.text.clone()));
        }

        let after = select(&edits, &self.buffer).clamped(self.buffer.len_chars());
        self.selections = after.clone();
        self.record(Transaction {
            id: 0,
            changes,
            kind,
            before,
            after,
        });
        Ok(())
    }

    fn validate(&self, edits: &[Edit]) -> Result<(), EditError> {
        let len = self.buffer.len_chars();
        let mut previous_end = 0;
        for edit in edits {
            let Range { start, end } = edit.range;
            if start > end {
                return Err(EditError::InvalidRange { start, end });
            }
            if end > len {
                return Err(EditError::OffsetOutOfBounds { offset: end, len });
            }
            if start < previous_end {
                return Err(EditError::OverlappingEdits);
            }
            previous_end = end;
        }
        Ok(())
    }

    fn record(&mut self, txn: Transaction) {
        if self.depth == 0 {
            self.history.record(txn);
        } else if let Some(pending) = &mut self.pending {
            pending.changes.extend(txn.changes);
            pending.after = txn.after;
        } else {
            self.pending = Some(Transaction {
                id: 0,
                kind: EditKind::Other,
                ..txn
            });
        }
    }
}

/// Chooses the undo-coalescing kind for inserted text.
fn classify(text: &str) -> EditKind {
    if matches!(text, "\n" | "\r\n" | "\r") {
        EditKind::Newline
    } else if text.chars().count() == 1 {
        EditKind::Typing
    } else {
        EditKind::Other
    }
}

/// Merges pure deletions that overlap or touch (e.g. backspace with adjacent carets).
/// Overlapping edits that insert text are an error.
fn merge_deletions(edits: Vec<Edit>) -> Result<Vec<Edit>, EditError> {
    let mut out: Vec<Edit> = Vec::with_capacity(edits.len());
    for edit in edits {
        if let Some(last) = out.last_mut() {
            let both_delete = last.text.is_empty() && edit.text.is_empty();
            if edit.range.start < last.range.end && !both_delete {
                return Err(EditError::OverlappingEdits);
            }
            if edit.range.start <= last.range.end && both_delete {
                last.range.end = last.range.end.max(edit.range.end);
                last.primary |= edit.primary;
                continue;
            }
        }
        out.push(edit);
    }
    Ok(out)
}

/// Computes the carets after applying `edits` (sorted, non-overlapping): one caret behind the
/// inserted text of every edit, in the coordinates of the edited text.
fn place_carets(edits: &[Edit]) -> Selections {
    let mut carets = Vec::with_capacity(edits.len());
    let mut primary = 0;
    let (mut removed_before, mut inserted_before) = (0, 0);
    for (i, edit) in edits.iter().enumerate() {
        let inserted = edit.text.chars().count();
        carets.push(Selection::caret(
            edit.range.start - removed_before + inserted_before + inserted,
        ));
        if edit.primary {
            primary = i;
        }
        removed_before += edit.range.end - edit.range.start;
        inserted_before += inserted;
    }
    Selections::new(carets, primary)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Applies recorded changes to a copy of the old text, as the syntax worker does.
    fn replay(old: &str, changes: &[TextChange], new: &str) -> String {
        let mut text = old.to_owned();
        for change in changes {
            match change {
                TextChange::Replace {
                    start,
                    end,
                    text: t,
                    ..
                } => text.replace_range(*start..*end, t),
                TextChange::Reset => return new.to_owned(),
            }
        }
        text
    }

    #[test]
    fn changes_are_not_recorded_unless_tracking() {
        let mut doc = Document::from_text("abc");
        doc.insert_text("x").expect("insert");
        assert!(doc.take_changes().is_empty());
    }

    #[test]
    fn recorded_changes_reproduce_the_text_with_multibyte_chars() {
        let old = "a\u{e9}b\n\u{20ac}c\n\u{1f600}d";
        let mut doc = Document::from_text(old);
        doc.track_changes();
        doc.set_selections(Selections::carets([2, 5, 9]));
        doc.insert_text("\u{e4}\u{e4}").expect("multi caret insert");
        doc.delete_backward().expect("backspace");
        doc.replace_ranges(vec![(0..1, "XY".to_owned()), (3..5, String::new())])
            .expect("replace");
        let changes = doc.take_changes();
        assert!(!changes.is_empty());
        assert_eq!(
            replay(old, &changes, &doc.buffer().text()),
            doc.buffer().text()
        );
        // Undo and redo are changes too.
        let after = doc.buffer().text();
        doc.undo().expect("undo");
        doc.undo().expect("undo");
        let undone = doc.buffer().text();
        assert_eq!(replay(&after, &doc.take_changes(), &undone), undone);
        doc.redo().expect("redo");
        let redone = doc.buffer().text();
        assert_eq!(replay(&undone, &doc.take_changes(), &redone), redone);
        assert!(doc.take_changes().is_empty());
    }

    #[test]
    fn changes_carry_line_and_byte_column() {
        let mut doc = Document::from_text("ab\n\u{e9}cd\nef");
        doc.track_changes();
        // Replace "d\ne" (line 1 byte column 4 to line 2 byte column 1).
        doc.replace_ranges(vec![(5..8, "X".to_owned())])
            .expect("replace");
        assert_eq!(
            doc.take_changes(),
            vec![TextChange::Replace {
                start: 6,
                end: 9,
                text: "X".to_owned(),
                start_at: (1, 3),
                end_at: (2, 1),
            }]
        );
    }

    #[test]
    fn a_saved_document_is_unmodified_until_it_changes() {
        let mut doc = Document::from_text("abc");
        assert!(!doc.is_modified());
        doc.set_selections(Selections::caret(3));
        doc.insert_text("d").expect("insert");
        assert!(doc.is_modified());
        doc.mark_saved();
        assert!(!doc.is_modified());
        // Typing after a save is a new step even though it continues the previous one.
        doc.insert_text("e").expect("insert");
        assert!(doc.is_modified());
        doc.undo().expect("undo");
        assert!(!doc.is_modified());
        doc.redo().expect("redo");
        assert!(doc.is_modified());
        doc.undo().expect("undo");
        // A different edit at the same history depth is not the saved state.
        doc.insert_text("X").expect("insert");
        assert!(doc.is_modified());
        doc.undo().expect("undo");
        doc.undo().expect("undo");
        assert!(doc.is_modified(), "undoing past the save point is a change");
        doc.redo().expect("redo");
        assert!(!doc.is_modified());
    }

    #[test]
    fn edits_during_a_background_save_stay_modified() {
        let mut doc = Document::from_text("a");
        doc.set_selections(Selections::caret(1));
        doc.insert_text("b").expect("insert");
        let point = doc.save_point();
        doc.insert_text("c").expect("typed while saving");
        doc.mark_saved_at(point);
        assert!(doc.is_modified());
        doc.undo().expect("undo");
        assert!(!doc.is_modified(), "back at the saved text");
    }

    #[test]
    fn converting_line_endings_marks_the_document_modified() {
        let mut doc = Document::from_text("a\nb");
        doc.mark_saved();
        doc.convert_line_endings(LineEnding::CrLf);
        assert!(doc.is_modified());
    }

    #[test]
    fn converting_line_endings_resets() {
        let mut doc = Document::from_text("a\nb");
        doc.track_changes();
        doc.convert_line_endings(LineEnding::CrLf);
        assert_eq!(doc.take_changes(), vec![TextChange::Reset]);
    }
    use crate::Position;

    fn doc_with_carets(text: &str, carets: &[usize]) -> Document {
        let mut doc = Document::from_text(text);
        doc.set_selections(Selections::carets(carets.iter().copied()));
        doc
    }

    fn type_str(doc: &mut Document, text: &str) {
        for c in text.chars() {
            doc.insert_text(&c.to_string()).unwrap();
        }
    }

    fn caret_offsets(doc: &Document) -> Vec<usize> {
        doc.selections().iter().map(|s| s.head).collect()
    }

    #[test]
    fn types_text_and_moves_caret() {
        let mut doc = Document::new();
        type_str(&mut doc, "abc");
        assert_eq!(doc.buffer().text(), "abc");
        assert_eq!(caret_offsets(&doc), [3]);
    }

    #[test]
    fn typing_replaces_selection() {
        let mut doc = Document::from_text("hello world");
        doc.set_selections(Selections::single(Selection::new(6, 11)));
        doc.insert_text("x").unwrap();
        assert_eq!(doc.buffer().text(), "hello x");
        assert_eq!(caret_offsets(&doc), [7]);
    }

    #[test]
    fn multi_caret_typing_inserts_everywhere() {
        let mut doc = doc_with_carets("a\nb\nc", &[1, 3, 5]);
        doc.insert_text("!").unwrap();
        assert_eq!(doc.buffer().text(), "a!\nb!\nc!");
        assert_eq!(caret_offsets(&doc), [2, 5, 8]);
        doc.insert_text("?").unwrap();
        assert_eq!(doc.buffer().text(), "a!?\nb!?\nc!?");
    }

    #[test]
    fn column_selection_typing_replaces_block() {
        let mut doc = Document::from_text("abcd\nabcd\nabcd");
        let sels =
            Selections::column(doc.buffer(), Position::new(0, 1), Position::new(2, 3)).unwrap();
        doc.set_selections(sels);
        doc.insert_text("-").unwrap();
        assert_eq!(doc.buffer().text(), "a-d\na-d\na-d");
    }

    #[test]
    fn backspace_with_multiple_carets() {
        let mut doc = doc_with_carets("abc\ndef", &[0, 2, 6]);
        doc.delete_backward().unwrap();
        assert_eq!(doc.buffer().text(), "ac\ndf");
        assert_eq!(caret_offsets(&doc), [0, 1, 4]);
    }

    #[test]
    fn backspace_with_adjacent_carets_merges() {
        let mut doc = doc_with_carets("abcd", &[2, 3]);
        doc.delete_backward().unwrap();
        assert_eq!(doc.buffer().text(), "ad");
        assert_eq!(caret_offsets(&doc), [1]);
    }

    #[test]
    fn delete_forward_removes_selection_or_next_char() {
        let mut doc = doc_with_carets("abc", &[0]);
        doc.delete_forward().unwrap();
        assert_eq!(doc.buffer().text(), "bc");
        doc.set_selections(Selections::single(Selection::new(0, 2)));
        doc.delete_forward().unwrap();
        assert_eq!(doc.buffer().text(), "");
        doc.delete_forward().unwrap();
        assert_eq!(doc.buffer().text(), "");
    }

    #[test]
    fn crlf_is_deleted_as_one_unit() {
        let mut doc = doc_with_carets("a\r\nb", &[3]);
        doc.delete_backward().unwrap();
        assert_eq!(doc.buffer().text(), "ab");
        let mut doc = doc_with_carets("a\r\nb", &[1]);
        doc.delete_forward().unwrap();
        assert_eq!(doc.buffer().text(), "ab");
    }

    #[test]
    fn inserted_line_breaks_follow_document_line_ending() {
        let mut doc = Document::from_text("a\r\nb\r\n");
        doc.set_selections(Selections::caret(1));
        doc.insert_text("x\ny\rz").unwrap();
        assert_eq!(doc.buffer().text(), "ax\r\ny\r\nz\r\nb\r\n");
        doc.insert_newline().unwrap();
        assert!(doc.buffer().text().contains("z\r\n\r\n"));
    }

    #[test]
    fn typing_run_is_one_undo_step() {
        let mut doc = Document::from_text("x");
        doc.set_selections(Selections::caret(1));
        type_str(&mut doc, "abc");
        assert_eq!(doc.history().undo_len(), 1);
        assert!(doc.undo().unwrap());
        assert_eq!(doc.buffer().text(), "x");
        assert_eq!(caret_offsets(&doc), [1]);
        assert!(doc.redo().unwrap());
        assert_eq!(doc.buffer().text(), "xabc");
        assert_eq!(caret_offsets(&doc), [4]);
    }

    #[test]
    fn moving_the_caret_starts_a_new_undo_step() {
        let mut doc = Document::new();
        type_str(&mut doc, "ab");
        doc.set_selections(Selections::caret(0));
        type_str(&mut doc, "cd");
        assert_eq!(doc.history().undo_len(), 2);
        doc.undo().unwrap();
        assert_eq!(doc.buffer().text(), "ab");
        doc.undo().unwrap();
        assert_eq!(doc.buffer().text(), "");
    }

    #[test]
    fn newline_and_paste_are_separate_steps() {
        let mut doc = Document::new();
        type_str(&mut doc, "ab");
        doc.insert_newline().unwrap();
        type_str(&mut doc, "cd");
        doc.insert_text("pasted text").unwrap();
        assert_eq!(doc.history().undo_len(), 4);
    }

    #[test]
    fn backspace_run_is_one_undo_step() {
        let mut doc = Document::from_text("abcd");
        doc.set_selections(Selections::caret(4));
        doc.delete_backward().unwrap();
        doc.delete_backward().unwrap();
        assert_eq!(doc.buffer().text(), "ab");
        assert_eq!(doc.history().undo_len(), 1);
        doc.undo().unwrap();
        assert_eq!(doc.buffer().text(), "abcd");
        assert_eq!(caret_offsets(&doc), [4]);
    }

    #[test]
    fn undo_restores_multi_caret_edit() {
        let mut doc = doc_with_carets("a\nb\nc", &[1, 3, 5]);
        let before = doc.selections().clone();
        doc.insert_text("!!").unwrap();
        assert!(doc.undo().unwrap());
        assert_eq!(doc.buffer().text(), "a\nb\nc");
        assert_eq!(doc.selections(), &before);
    }

    #[test]
    fn transaction_groups_edits_into_one_step() {
        let mut doc = Document::new();
        doc.transaction(|d| {
            type_str(d, "abc");
            d.insert_newline().unwrap();
            d.transaction(|d| type_str(d, "def"));
        });
        assert_eq!(doc.buffer().text(), "abc\ndef");
        assert_eq!(doc.history().undo_len(), 1);
        doc.undo().unwrap();
        assert_eq!(doc.buffer().text(), "");
        doc.redo().unwrap();
        assert_eq!(doc.buffer().text(), "abc\ndef");
        assert_eq!(caret_offsets(&doc), [7]);
    }

    #[test]
    fn empty_transaction_records_nothing() {
        let mut doc = Document::new();
        doc.transaction(|_| {});
        assert!(!doc.history().can_undo());
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut doc = Document::new();
        type_str(&mut doc, "a");
        doc.undo().unwrap();
        assert!(doc.history().can_redo());
        type_str(&mut doc, "b");
        assert!(!doc.history().can_redo());
        assert!(!doc.redo().unwrap());
    }

    #[test]
    fn undo_on_empty_history_is_a_noop() {
        let mut doc = Document::from_text("abc");
        assert!(!doc.undo().unwrap());
        assert_eq!(doc.buffer().text(), "abc");
    }

    #[test]
    fn replace_ranges_is_one_undo_step() {
        let mut doc = Document::from_text("foo bar foo");
        doc.replace_ranges(vec![(0..3, "x".to_owned()), (8..11, "yy".to_owned())])
            .unwrap();
        assert_eq!(doc.buffer().text(), "x bar yy");
        assert_eq!(caret_offsets(&doc), [1, 8]);
        doc.undo().unwrap();
        assert_eq!(doc.buffer().text(), "foo bar foo");
    }

    #[test]
    fn overlapping_replacements_are_rejected_without_changes() {
        let mut doc = Document::from_text("abcdef");
        let result = doc.replace_ranges(vec![(0..4, "x".to_owned()), (2..5, "y".to_owned())]);
        assert_eq!(result, Err(EditError::OverlappingEdits));
        assert_eq!(doc.buffer().text(), "abcdef");
        assert!(!doc.history().can_undo());
        let result = doc.replace_ranges(vec![(0..99, String::new())]);
        assert_eq!(
            result,
            Err(EditError::OffsetOutOfBounds { offset: 99, len: 6 })
        );
    }

    #[test]
    fn converting_line_endings_keeps_carets_and_clears_history() {
        let mut doc = Document::from_text("ab\r\ncd\r\nef");
        doc.set_selections(Selections::caret(5)); // line 1, column 1 (between "c" and "d")
        type_str(&mut doc, "x");
        doc.convert_line_endings(LineEnding::Lf);
        assert_eq!(doc.buffer().text(), "ab\ncxd\nef");
        assert_eq!(
            doc.buffer()
                .offset_to_position(doc.selections().primary().head),
            Ok(Position::new(1, 2))
        );
        assert!(!doc.history().can_undo());
        assert_eq!(doc.buffer().line_ending(), LineEnding::Lf);
    }

    #[test]
    fn set_selections_clamps_offsets() {
        let mut doc = Document::from_text("abc");
        doc.set_selections(Selections::carets([2, 99]));
        assert_eq!(caret_offsets(&doc), [2, 3]);
    }
}
