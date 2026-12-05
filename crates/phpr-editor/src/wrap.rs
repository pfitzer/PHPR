//! The visible rows of a document: folded lines are left out and, with soft wrap, long lines
//! take several rows.

use crate::{Buffer, Folds};

/// The part of a line shown in one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowSpan {
    /// The line.
    pub line: usize,
    /// First char of the line shown in the row.
    pub start: usize,
    /// Behind the last char shown in the row.
    pub end: usize,
    /// Whether this is the last row of its line.
    pub last: bool,
}

/// Where `line` is broken to fit into `width` columns: the char index each row starts at. A row
/// ends behind its last blank if it has one. Tab stops count from the start of the row.
#[must_use]
pub fn wrap_line(line: &str, width: usize, tab_width: usize) -> Vec<usize> {
    let width = width.max(1);
    let tab_width = tab_width.max(1);
    let advance = |c: char, column: usize| {
        if c == '\t' {
            tab_width - column % tab_width
        } else {
            1
        }
    };
    let chars: Vec<char> = line.chars().collect();
    let mut starts = vec![0];
    let (mut start, mut column) = (0, 0);
    // Behind the last blank of the row.
    let mut after_blank = None;
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        let next = column + advance(c, column);
        if next > width && index > start {
            start = after_blank.take().unwrap_or(index);
            starts.push(start);
            column = 0;
            index = start;
            continue;
        }
        column = next;
        index += 1;
        if c == ' ' || c == '\t' {
            after_blank = Some(index);
        }
    }
    starts
}

/// The rows of a document.
#[derive(Debug, Clone)]
pub struct Rows {
    folds: Folds,
    /// With soft wrap, for every line the starts of its rows (empty if hidden) and the first
    /// row of the line; one more entry holds the number of rows.
    wrapped: Option<(Vec<Vec<usize>>, Vec<usize>)>,
    lengths: usize,
}

impl Rows {
    /// The rows of `buffer`; with `wrap_width` lines are broken to that many columns.
    #[must_use]
    pub fn new(
        buffer: &Buffer,
        folds: &Folds,
        wrap_width: Option<usize>,
        tab_width: usize,
    ) -> Self {
        let lines = buffer.len_lines();
        let wrapped = wrap_width.map(|width| {
            let mut starts = Vec::with_capacity(lines);
            let mut first = Vec::with_capacity(lines + 1);
            let mut row = 0;
            for line in 0..lines {
                first.push(row);
                let breaks = if folds.is_hidden(line) {
                    Vec::new()
                } else {
                    wrap_line(
                        &buffer.line_text(line).unwrap_or_default(),
                        width,
                        tab_width,
                    )
                };
                row += breaks.len();
                starts.push(breaks);
            }
            first.push(row);
            (starts, first)
        });
        Self {
            folds: folds.clone(),
            wrapped,
            lengths: lines,
        }
    }

    /// Whether lines are wrapped.
    #[must_use]
    pub fn is_wrapped(&self) -> bool {
        self.wrapped.is_some()
    }

    /// The number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        match &self.wrapped {
            Some((_, first)) => first.last().copied().unwrap_or(0),
            None => self.folds.rows(self.lengths),
        }
    }

    /// Whether there is no row; a document always has at least one.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The row that shows the char `column` of `line`; a hidden line has the row of the header
    /// above it.
    #[must_use]
    pub fn row_of(&self, line: usize, column: usize) -> usize {
        let Some((starts, first)) = &self.wrapped else {
            return self.folds.row_of(line);
        };
        let line = line.min(self.lengths.saturating_sub(1));
        match starts.get(line) {
            Some(breaks) if !breaks.is_empty() => {
                first[line]
                    + breaks
                        .partition_point(|&start| start <= column)
                        .saturating_sub(1)
            }
            _ => first[line].saturating_sub(1),
        }
    }

    /// What `row` shows; rows behind the end give the last row.
    #[must_use]
    pub fn span(&self, buffer: &Buffer, row: usize) -> RowSpan {
        let row = row.min(self.len().saturating_sub(1));
        let length = |line: usize| buffer.line_len(line).unwrap_or(0);
        let Some((starts, first)) = &self.wrapped else {
            let line = self.folds.line_of(row);
            return RowSpan {
                line,
                start: 0,
                end: length(line),
                last: true,
            };
        };
        // The last line that starts at or before the row and has rows of its own.
        let mut line = first[..self.lengths]
            .partition_point(|&r| r <= row)
            .saturating_sub(1);
        while line > 0 && starts[line].is_empty() {
            line -= 1;
        }
        let index = row - first[line];
        let breaks = &starts[line];
        let start = breaks.get(index).copied().unwrap_or(0);
        let next = breaks.get(index + 1).copied();
        RowSpan {
            line,
            start,
            end: next.unwrap_or_else(|| length(line)),
            last: next.is_none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FoldRegion;

    #[test]
    fn breaks_behind_blanks_or_anywhere() {
        assert_eq!(wrap_line("", 4, 4), [0]);
        assert_eq!(wrap_line("abcd", 4, 4), [0]);
        assert_eq!(wrap_line("abcdefghij", 4, 4), [0, 4, 8]);
        assert_eq!(wrap_line("ab cd ef", 4, 4), [0, 3, 6]);
        assert_eq!(wrap_line("a\tbc", 4, 4), [0, 2]);
        assert_eq!(wrap_line("ab", 0, 4), [0, 1]);
    }

    #[test]
    fn maps_rows_with_wrapping_and_folding() {
        let buffer = Buffer::from_text("abcdef\nx\nhidden\nyz");
        let mut folds = Folds::default();
        folds.fold(FoldRegion { header: 1, last: 2 });
        let rows = Rows::new(&buffer, &folds, Some(4), 4);
        assert_eq!(rows.len(), 4);
        let spans: Vec<(usize, usize, usize, bool)> = (0..4)
            .map(|row| rows.span(&buffer, row))
            .map(|s| (s.line, s.start, s.end, s.last))
            .collect();
        assert_eq!(
            spans,
            [
                (0, 0, 4, false),
                (0, 4, 6, true),
                (1, 0, 1, true),
                (3, 0, 2, true)
            ]
        );
        assert_eq!(rows.row_of(0, 3), 0);
        assert_eq!(rows.row_of(0, 4), 1);
        assert_eq!(rows.row_of(0, 6), 1);
        assert_eq!(rows.row_of(2, 0), 2);
        assert_eq!(rows.row_of(3, 1), 3);
        let plain = Rows::new(&buffer, &folds, None, 4);
        assert_eq!((plain.len(), plain.span(&buffer, 2).line), (3, 3));
    }
}
