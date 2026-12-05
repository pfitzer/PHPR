//! Folded regions: which lines are hidden and how lines map to the visible rows.

use crate::TextChange;

/// A region that can be folded: the line `header` stays visible, the lines after it up to
/// `last` are hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FoldRegion {
    /// The line that stays.
    pub header: usize,
    /// The last hidden line.
    pub last: usize,
}

impl FoldRegion {
    fn hides(self, line: usize) -> bool {
        self.header < line && line <= self.last
    }
}

/// The folded regions of a document.
#[derive(Debug, Clone, Default)]
pub struct Folds {
    /// Sorted by header, at most one per header.
    folded: Vec<FoldRegion>,
}

impl Folds {
    /// Whether nothing is folded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.folded.is_empty()
    }

    /// The folded regions.
    #[must_use]
    pub fn regions(&self) -> &[FoldRegion] {
        &self.folded
    }

    /// Whether the region starting at `header` is folded.
    #[must_use]
    pub fn is_folded(&self, header: usize) -> bool {
        self.folded.iter().any(|r| r.header == header)
    }

    /// Folds a region; a region without hidden lines is ignored.
    pub fn fold(&mut self, region: FoldRegion) {
        if region.last <= region.header {
            return;
        }
        self.unfold(region.header);
        self.folded.push(region);
        self.folded.sort_unstable();
    }

    /// Unfolds the region starting at `header`.
    pub fn unfold(&mut self, header: usize) {
        self.folded.retain(|r| r.header != header);
    }

    /// Unfolds everything.
    pub fn clear(&mut self) {
        self.folded.clear();
    }

    /// Unfolds whatever hides `line`.
    pub fn reveal(&mut self, line: usize) {
        self.folded.retain(|r| !r.hides(line));
    }

    /// Whether `line` is hidden.
    #[must_use]
    pub fn is_hidden(&self, line: usize) -> bool {
        self.folded.iter().any(|r| r.hides(line))
    }

    /// The hidden line runs, merged and in order, as `(first, last)`.
    fn hidden(&self) -> Vec<(usize, usize)> {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for region in &self.folded {
            let (first, last) = (region.header + 1, region.last);
            match runs.last_mut() {
                Some(run) if first <= run.1 + 1 => run.1 = run.1.max(last),
                _ => runs.push((first, last)),
            }
        }
        runs
    }

    /// The number of visible rows of a document with `lines` lines.
    #[must_use]
    pub fn rows(&self, lines: usize) -> usize {
        let hidden: usize = self
            .hidden()
            .into_iter()
            .map(|(first, last)| (last + 1).min(lines).saturating_sub(first))
            .sum();
        lines - hidden
    }

    /// The row of `line`; a hidden line has the row of the header above it.
    #[must_use]
    pub fn row_of(&self, line: usize) -> usize {
        let mut row = line;
        for (first, last) in self.hidden() {
            if line > last {
                row -= last + 1 - first;
            } else if line >= first {
                return row - (line - first) - 1;
            }
        }
        row
    }

    /// The line shown in `row`.
    #[must_use]
    pub fn line_of(&self, row: usize) -> usize {
        let mut line = row;
        for (first, last) in self.hidden() {
            if line >= first {
                line += last + 1 - first;
            }
        }
        line
    }

    /// Keeps the regions on their text after a change; a change inside a folded region or its
    /// header's line break unfolds it.
    pub fn apply_change(&mut self, change: &TextChange) {
        let TextChange::Replace {
            start_at,
            end_at,
            text,
            ..
        } = change
        else {
            self.clear();
            return;
        };
        let (first, last) = (start_at.0, end_at.0);
        let added = text.matches('\n').count();
        let removed = last - first;
        self.folded.retain_mut(|region| {
            let on_header = first == region.header && last == region.header && added == 0;
            if on_header || first > region.last {
                true
            } else if last < region.header {
                region.header = region.header - removed + added;
                region.last = region.last - removed + added;
                true
            } else {
                false
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folds(regions: &[(usize, usize)]) -> Folds {
        let mut folds = Folds::default();
        for &(header, last) in regions {
            folds.fold(FoldRegion { header, last });
        }
        folds
    }

    #[test]
    fn maps_lines_and_rows() {
        // Lines 2..=4 and 7 are hidden; the nested region adds nothing.
        let folds = folds(&[(6, 7), (1, 4), (2, 3)]);
        assert_eq!(folds.rows(10), 6);
        let visible: Vec<usize> = (0..6).map(|row| folds.line_of(row)).collect();
        assert_eq!(visible, [0, 1, 5, 6, 8, 9]);
        for (row, &line) in visible.iter().enumerate() {
            assert_eq!(folds.row_of(line), row, "line {line}");
            assert!(!folds.is_hidden(line));
        }
        assert_eq!(folds.row_of(3), 1);
        assert_eq!(folds.row_of(7), 3);
    }

    #[test]
    fn reveal_unfolds_all_around_a_line() {
        let mut folds = folds(&[(1, 8), (3, 5), (9, 10)]);
        folds.reveal(4);
        assert_eq!(
            folds.regions(),
            [FoldRegion {
                header: 9,
                last: 10
            }]
        );
        folds.fold(FoldRegion { header: 2, last: 2 });
        assert!(!folds.is_folded(2));
    }

    #[test]
    fn changes_move_or_open_regions() {
        let change = |from: usize, to: usize, text: &str| TextChange::Replace {
            start: 0,
            end: 0,
            text: text.to_owned(),
            start_at: (from, 0),
            end_at: (to, 0),
        };
        let after = |change: TextChange| {
            let mut folds = folds(&[(5, 8)]);
            folds.apply_change(&change);
            folds.regions().first().map(|r| (r.header, r.last))
        };
        assert_eq!(after(change(1, 1, "a\n")), Some((6, 9)));
        assert_eq!(after(change(1, 3, "")), Some((3, 6)));
        assert_eq!(after(change(5, 5, "x")), Some((5, 8)));
        assert_eq!(after(change(9, 9, "x\n")), Some((5, 8)));
        assert_eq!(after(change(6, 6, "x")), None);
        assert_eq!(after(change(5, 5, "\n")), None);
    }
}
