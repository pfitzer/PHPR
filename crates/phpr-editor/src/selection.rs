//! Selections and multiple carets.

use std::ops::Range;

use crate::{Buffer, EditError, Position};

/// A single selection: `anchor` is where it started, `head` is the moving end (the caret).
/// A selection with `anchor == head` is a plain caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Selection {
    /// Fixed end of the selection (char offset).
    pub anchor: usize,
    /// Moving end of the selection and caret position (char offset).
    pub head: usize,
}

impl Selection {
    /// Creates a selection.
    #[must_use]
    pub const fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head }
    }

    /// Creates an empty selection (a caret) at `offset`.
    #[must_use]
    pub const fn caret(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
        }
    }

    /// Lower bound of the selected range.
    #[must_use]
    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    /// Upper bound of the selected range (exclusive).
    #[must_use]
    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    /// Whether nothing is selected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// The selected char range.
    #[must_use]
    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    /// Whether the head is before the anchor.
    #[must_use]
    pub fn is_reversed(&self) -> bool {
        self.head < self.anchor
    }
}

/// A non-empty, sorted set of non-overlapping selections with one primary selection.
///
/// The invariants are established by every constructor and mutator: selections are ordered by
/// position, overlapping selections and carets that touch another selection are merged, and the
/// set is never empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selections {
    items: Vec<Selection>,
    primary: usize,
}

impl Default for Selections {
    fn default() -> Self {
        Self::caret(0)
    }
}

impl Selections {
    /// A single caret at `offset`.
    #[must_use]
    pub fn caret(offset: usize) -> Self {
        Self {
            items: vec![Selection::caret(offset)],
            primary: 0,
        }
    }

    /// A single selection.
    #[must_use]
    pub fn single(selection: Selection) -> Self {
        Self {
            items: vec![selection],
            primary: 0,
        }
    }

    /// Builds a normalized set. `primary` indexes into `items`; an out-of-range index selects the
    /// last item. An empty `items` yields a caret at offset 0.
    #[must_use]
    pub fn new(items: Vec<Selection>, primary: usize) -> Self {
        if items.is_empty() {
            return Self::default();
        }
        let primary = primary.min(items.len() - 1);
        let tagged = items
            .into_iter()
            .enumerate()
            .map(|(i, s)| (s, i == primary))
            .collect();
        Self::from_tagged(tagged)
    }

    /// Builds one caret per offset; the last offset becomes the primary caret.
    #[must_use]
    pub fn carets(offsets: impl IntoIterator<Item = usize>) -> Self {
        let items: Vec<Selection> = offsets.into_iter().map(Selection::caret).collect();
        let primary = items.len().saturating_sub(1);
        Self::new(items, primary)
    }

    /// Creates a column (block) selection spanning the lines between `anchor` and `head`, one
    /// selection per line, using the columns of both positions. Columns beyond the end of a line
    /// are clamped to that line's end, so short lines get a caret at their end. The primary
    /// selection is on the `head` line.
    ///
    /// # Errors
    /// Returns an error if a line is out of bounds.
    pub fn column(buffer: &Buffer, anchor: Position, head: Position) -> Result<Self, EditError> {
        let first = anchor.line.min(head.line);
        let last = anchor.line.max(head.line);
        let mut items = Vec::with_capacity(last - first + 1);
        for line in first..=last {
            let range = buffer.line_range(line)?;
            let len = range.end - range.start;
            items.push(Selection::new(
                range.start + anchor.column.min(len),
                range.start + head.column.min(len),
            ));
        }
        Ok(Self::new(items, head.line - first))
    }

    /// Adds a selection and makes it the primary one (like Alt+Click in PhpStorm).
    pub fn add(&mut self, selection: Selection) {
        let mut tagged: Vec<(Selection, bool)> = self.items.iter().map(|&s| (s, false)).collect();
        tagged.push((selection, true));
        *self = Self::from_tagged(tagged);
    }

    /// Number of selections (always >= 1).
    #[must_use]
    #[allow(
        clippy::len_without_is_empty,
        reason = "a Selections set is never empty"
    )]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// The selections in document order.
    #[must_use]
    pub fn as_slice(&self) -> &[Selection] {
        &self.items
    }

    /// Iterates over the selections in document order.
    pub fn iter(&self) -> impl Iterator<Item = &Selection> {
        self.items.iter()
    }

    /// The primary selection.
    #[must_use]
    pub fn primary(&self) -> Selection {
        self.items[self.primary]
    }

    /// Index of the primary selection in [`Selections::as_slice`].
    #[must_use]
    pub fn primary_index(&self) -> usize {
        self.primary
    }

    /// Whether any selection is non-empty.
    #[must_use]
    pub fn has_selection(&self) -> bool {
        self.items.iter().any(|s| !s.is_empty())
    }

    /// Returns a copy with every offset clamped to `0..=len`.
    #[must_use]
    pub fn clamped(&self, len: usize) -> Self {
        let tagged = self
            .items
            .iter()
            .enumerate()
            .map(|(i, s)| {
                (
                    Selection::new(s.anchor.min(len), s.head.min(len)),
                    i == self.primary,
                )
            })
            .collect();
        Self::from_tagged(tagged)
    }

    /// Sorts, merges overlapping selections and keeps track of the primary one.
    fn from_tagged(mut tagged: Vec<(Selection, bool)>) -> Self {
        tagged.sort_by_key(|(s, _)| (s.start(), s.end()));
        let mut items: Vec<Selection> = Vec::with_capacity(tagged.len());
        let mut primary = 0;
        for (sel, is_primary) in tagged {
            let merged = match items.last_mut() {
                Some(last) if touches(last, &sel) => {
                    // The merged selection keeps the direction of the primary one, else of the
                    // first.
                    let reversed = if is_primary {
                        sel.is_reversed()
                    } else {
                        last.is_reversed()
                    };
                    let (start, end) = (last.start().min(sel.start()), last.end().max(sel.end()));
                    *last = if reversed {
                        Selection::new(end, start)
                    } else {
                        Selection::new(start, end)
                    };
                    true
                }
                _ => false,
            };
            if !merged {
                items.push(sel);
            }
            if is_primary {
                primary = items.len() - 1;
            }
        }
        Self { items, primary }
    }
}

/// Whether `b` (which starts at or after `a`) overlaps `a`, or is a caret/selection that touches
/// it with at least one of them being empty.
fn touches(a: &Selection, b: &Selection) -> bool {
    b.start() < a.end() || (b.start() == a.end() && (a.is_empty() || b.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offsets(sels: &Selections) -> Vec<(usize, usize)> {
        sels.iter().map(|s| (s.anchor, s.head)).collect()
    }

    #[test]
    fn selection_accessors() {
        let s = Selection::new(5, 2);
        assert_eq!((s.start(), s.end()), (2, 5));
        assert!(s.is_reversed());
        assert!(!s.is_empty());
        assert_eq!(s.range(), 2..5);
        assert!(Selection::caret(3).is_empty());
    }

    #[test]
    fn new_sorts_and_keeps_primary() {
        let sels = Selections::new(vec![Selection::caret(9), Selection::caret(1)], 0);
        assert_eq!(offsets(&sels), [(1, 1), (9, 9)]);
        assert_eq!(sels.primary(), Selection::caret(9));
    }

    #[test]
    fn empty_input_gives_caret_at_zero() {
        assert_eq!(Selections::new(vec![], 0), Selections::caret(0));
    }

    #[test]
    fn overlapping_selections_are_merged() {
        let sels = Selections::new(vec![Selection::new(0, 5), Selection::new(3, 8)], 1);
        assert_eq!(offsets(&sels), [(0, 8)]);
        assert_eq!(sels.primary_index(), 0);
    }

    #[test]
    fn duplicate_carets_are_merged() {
        let sels = Selections::carets([4, 4, 7]);
        assert_eq!(offsets(&sels), [(4, 4), (7, 7)]);
        assert_eq!(sels.primary(), Selection::caret(7));
    }

    #[test]
    fn touching_non_empty_selections_stay_separate() {
        let sels = Selections::new(vec![Selection::new(0, 2), Selection::new(2, 4)], 0);
        assert_eq!(sels.len(), 2);
    }

    #[test]
    fn caret_touching_selection_is_absorbed() {
        let sels = Selections::new(vec![Selection::new(0, 2), Selection::caret(2)], 1);
        assert_eq!(offsets(&sels), [(0, 2)]);
    }

    #[test]
    fn add_makes_new_selection_primary() {
        let mut sels = Selections::caret(0);
        sels.add(Selection::caret(10));
        sels.add(Selection::caret(5));
        assert_eq!(offsets(&sels), [(0, 0), (5, 5), (10, 10)]);
        assert_eq!(sels.primary(), Selection::caret(5));
    }

    #[test]
    fn merging_keeps_primary_direction() {
        let sels = Selections::new(vec![Selection::new(0, 5), Selection::new(6, 3)], 1);
        assert_eq!(offsets(&sels), [(6, 0)]);
    }

    #[test]
    fn clamped_limits_offsets() {
        let sels = Selections::new(vec![Selection::new(2, 50), Selection::caret(99)], 1);
        assert_eq!(offsets(&sels.clamped(10)), [(2, 10)]);
    }

    #[test]
    fn column_selection_spans_lines() {
        let buf = Buffer::from_text("abcdef\nab\nabcdef\n");
        let sels = Selections::column(&buf, Position::new(0, 1), Position::new(2, 4)).unwrap();
        // Line 0: 1..4, line 1 is shorter than column 1..4: clamped to 2 chars -> (8, 9)?
        // Offsets: line0 starts at 0, line1 at 7, line2 at 10.
        assert_eq!(offsets(&sels), [(1, 4), (8, 9), (11, 14)]);
        assert_eq!(sels.primary_index(), 2);
    }

    #[test]
    fn column_selection_upwards_and_reversed() {
        let buf = Buffer::from_text("abcd\nabcd\nabcd");
        let sels = Selections::column(&buf, Position::new(2, 3), Position::new(0, 1)).unwrap();
        assert_eq!(offsets(&sels), [(3, 1), (8, 6), (13, 11)]);
        assert_eq!(sels.primary_index(), 0);
    }

    #[test]
    fn column_selection_with_equal_columns_gives_carets() {
        let buf = Buffer::from_text("abc\nabc");
        let sels = Selections::column(&buf, Position::new(0, 2), Position::new(1, 2)).unwrap();
        assert_eq!(offsets(&sels), [(2, 2), (6, 6)]);
        assert!(!sels.has_selection());
    }

    #[test]
    fn column_selection_rejects_bad_line() {
        let buf = Buffer::from_text("abc");
        assert!(Selections::column(&buf, Position::new(0, 0), Position::new(3, 0)).is_err());
    }
}
