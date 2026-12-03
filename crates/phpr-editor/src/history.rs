//! Undo/redo history with transaction grouping and typing coalescing.

use std::collections::VecDeque;

use crate::Selections;

/// Default maximum number of undo steps kept.
pub(crate) const DEFAULT_LIMIT: usize = 1000;

/// What kind of user action produced a transaction. Used to decide whether consecutive
/// transactions are merged into one undo step (like consecutive typing in PhpStorm).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditKind {
    /// Typing a single character.
    Typing,
    /// Backspace.
    DeleteBackward,
    /// Delete key.
    DeleteForward,
    /// Inserting a line break.
    Newline,
    /// Everything else (paste, replace, grouped edits). Never merged.
    Other,
}

impl EditKind {
    /// Whether consecutive transactions of this kind may be merged.
    const fn coalesces(self) -> bool {
        matches!(
            self,
            Self::Typing | Self::DeleteBackward | Self::DeleteForward
        )
    }
}

/// One replacement applied to the buffer: `removed` (read from the buffer before the edit) was
/// replaced by `inserted` at char offset `start`. The offset is valid for the buffer state right
/// before this change was applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) start: usize,
    pub(crate) removed: String,
    pub(crate) removed_chars: usize,
    pub(crate) inserted: String,
    pub(crate) inserted_chars: usize,
}

impl Change {
    pub(crate) fn new(start: usize, removed: String, inserted: String) -> Self {
        let removed_chars = removed.chars().count();
        let inserted_chars = inserted.chars().count();
        Self {
            start,
            removed,
            removed_chars,
            inserted,
            inserted_chars,
        }
    }
}

/// An undo step: a group of changes applied in order, plus the selections before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Transaction {
    /// Identifies the step; assigned when it is recorded (merged steps keep the first id).
    pub(crate) id: u64,
    pub(crate) changes: Vec<Change>,
    pub(crate) kind: EditKind,
    pub(crate) before: Selections,
    pub(crate) after: Selections,
}

/// Undo/redo stacks.
///
/// Consecutive transactions of a coalescing kind (typing, backspace, delete) are merged into one
/// undo step as long as each continues exactly where the previous one left the carets and
/// [`History::break_coalescing`] was not called in between (the document does this whenever the
/// selection is changed from outside, e.g. by moving the caret).
#[derive(Debug, Clone)]
pub struct History {
    undo: VecDeque<Transaction>,
    redo: Vec<Transaction>,
    limit: usize,
    break_next: bool,
    next_id: u64,
}

impl Default for History {
    fn default() -> Self {
        Self::with_limit(DEFAULT_LIMIT)
    }
}

impl History {
    /// Creates a history keeping at most `limit` undo steps (at least 1).
    #[must_use]
    pub fn with_limit(limit: usize) -> Self {
        Self {
            undo: VecDeque::new(),
            redo: Vec::new(),
            limit: limit.max(1),
            break_next: false,
            next_id: 1,
        }
    }

    /// Whether there is something to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is something to redo.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Number of undo steps.
    #[must_use]
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// Number of redo steps.
    #[must_use]
    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// The id of the newest undo step, which identifies the current state of the text.
    #[must_use]
    pub fn top_id(&self) -> Option<u64> {
        self.undo.back().map(|txn| txn.id)
    }

    /// Prevents the next recorded transaction from merging into the previous undo step.
    pub fn break_coalescing(&mut self) {
        self.break_next = true;
    }

    /// Removes all undo and redo steps.
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.break_next = false;
    }

    /// Records a new transaction, merging it into the previous step if possible. Clears redo.
    pub(crate) fn record(&mut self, mut txn: Transaction) {
        self.redo.clear();
        txn.id = self.next_id;
        self.next_id += 1;
        let merge = !self.break_next
            && txn.kind.coalesces()
            && self
                .undo
                .back()
                .is_some_and(|last| last.kind == txn.kind && last.after == txn.before);
        self.break_next = false;
        if merge && let Some(last) = self.undo.back_mut() {
            last.changes.extend(txn.changes);
            last.after = txn.after;
            return;
        }
        self.undo.push_back(txn);
        while self.undo.len() > self.limit {
            self.undo.pop_front();
        }
    }

    pub(crate) fn take_undo(&mut self) -> Option<Transaction> {
        self.undo.pop_back()
    }

    pub(crate) fn take_redo(&mut self) -> Option<Transaction> {
        self.redo.pop()
    }

    /// Puts a transaction back on the undo stack after a redo (keeps the redo stack).
    pub(crate) fn restore_undo(&mut self, txn: Transaction) {
        self.undo.push_back(txn);
        self.break_next = true;
    }

    /// Puts a transaction on the redo stack after an undo.
    pub(crate) fn restore_redo(&mut self, txn: Transaction) {
        self.redo.push(txn);
        self.break_next = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn txn(kind: EditKind, before: usize, after: usize) -> Transaction {
        Transaction {
            id: 0,
            changes: vec![Change::new(before, String::new(), "x".to_owned())],
            kind,
            before: Selections::caret(before),
            after: Selections::caret(after),
        }
    }

    #[test]
    fn consecutive_typing_is_merged() {
        let mut h = History::default();
        h.record(txn(EditKind::Typing, 0, 1));
        h.record(txn(EditKind::Typing, 1, 2));
        h.record(txn(EditKind::Typing, 2, 3));
        assert_eq!(h.undo_len(), 1);
        let merged = h.take_undo();
        assert_eq!(merged.map(|t| t.changes.len()), Some(3));
    }

    #[test]
    fn typing_not_merged_when_caret_moved() {
        let mut h = History::default();
        h.record(txn(EditKind::Typing, 0, 1));
        h.record(txn(EditKind::Typing, 5, 6));
        assert_eq!(h.undo_len(), 2);
    }

    #[test]
    fn break_coalescing_splits_steps() {
        let mut h = History::default();
        h.record(txn(EditKind::Typing, 0, 1));
        h.break_coalescing();
        h.record(txn(EditKind::Typing, 1, 2));
        assert_eq!(h.undo_len(), 2);
    }

    #[test]
    fn different_kinds_and_other_are_not_merged() {
        let mut h = History::default();
        h.record(txn(EditKind::Typing, 0, 1));
        h.record(txn(EditKind::DeleteBackward, 1, 0));
        h.record(txn(EditKind::Other, 0, 1));
        h.record(txn(EditKind::Other, 1, 2));
        h.record(txn(EditKind::Newline, 2, 3));
        h.record(txn(EditKind::Newline, 3, 4));
        assert_eq!(h.undo_len(), 6);
    }

    #[test]
    fn recording_clears_redo() {
        let mut h = History::default();
        h.record(txn(EditKind::Other, 0, 1));
        let t = h.take_undo().unwrap();
        h.restore_redo(t);
        assert!(h.can_redo());
        h.record(txn(EditKind::Other, 0, 1));
        assert!(!h.can_redo());
    }

    #[test]
    fn limit_drops_oldest_steps() {
        let mut h = History::with_limit(2);
        for i in 0..5 {
            h.record(txn(EditKind::Other, i, i + 1));
        }
        assert_eq!(h.undo_len(), 2);
        assert_eq!(h.take_undo().map(|t| t.before), Some(Selections::caret(4)));
        assert_eq!(h.take_undo().map(|t| t.before), Some(Selections::caret(3)));
        assert!(h.take_undo().is_none());
    }
}
