//! The syntax color cache of the editor view: colors per line, kept in step with edits while the
//! syntax worker computes the new ones.

use std::collections::HashMap;
use std::ops::Range;

use phpr_editor::TextChange;
use phpr_syntax::{HighlightGroup, HighlightSpan};

/// Colors of one line: byte ranges relative to the line start.
pub(super) type LineSpans = Vec<(Range<usize>, HighlightGroup)>;

/// Cached colors of the lines that were shown.
#[derive(Debug, Default)]
pub(super) struct LineCache {
    lines: HashMap<usize, LineSpans>,
}

/// More lines than this are never cached; the cache starts over (cheap, the visible lines are
/// requested again).
const MAX_CACHED_LINES: usize = 20_000;

impl LineCache {
    /// Whether the colors of every line of `lines` are known.
    pub(super) fn contains_all(&self, lines: Range<usize>) -> bool {
        lines.into_iter().all(|line| self.lines.contains_key(&line))
    }

    /// The cached colors of a line.
    pub(super) fn get(&self, line: usize) -> Option<&LineSpans> {
        self.lines.get(&line)
    }

    /// Forgets everything.
    pub(super) fn clear(&mut self) {
        self.lines.clear();
    }

    /// Stores the colors of `lines` from the spans of a response. `line_bytes(line)` gives the
    /// absolute byte range of a line (without its line break). Spans that cross lines are split.
    pub(super) fn fill(
        &mut self,
        lines: Range<usize>,
        line_bytes: impl Fn(usize) -> Range<usize>,
        spans: &[HighlightSpan],
    ) {
        if self.lines.len() > MAX_CACHED_LINES {
            self.lines.clear();
        }
        for line in lines {
            let bytes = line_bytes(line);
            // Spans are sorted and do not overlap: find the first one that can touch the line.
            let first = spans.partition_point(|span| span.range.end <= bytes.start);
            let mut entry = LineSpans::new();
            for span in &spans[first..] {
                if span.range.start >= bytes.end {
                    break;
                }
                let start = span.range.start.max(bytes.start) - bytes.start;
                let end = span.range.end.min(bytes.end) - bytes.start;
                if start < end {
                    entry.push((start..end, span.group));
                }
            }
            self.lines.insert(line, entry);
        }
    }

    /// Keeps the cache usable after an edit until the worker answers: lines below the edit move,
    /// the edited lines are dropped (they show plain text), and an edit inside one line shifts the
    /// colors behind it.
    pub(super) fn apply_change(&mut self, change: &TextChange) {
        let TextChange::Replace {
            start,
            end,
            text,
            start_at,
            end_at,
        } = change
        else {
            self.clear();
            return;
        };
        let (first, first_column) = *start_at;
        let (last, last_column) = *end_at;
        let inserted_breaks = line_breaks(text);
        if first == last && inserted_breaks == 0 {
            let delta = text.len() as isize - (end - start) as isize;
            if let Some(spans) = self.lines.get_mut(&first) {
                shift_in_line(spans, first_column, last_column, delta);
            }
            return;
        }
        let removed_breaks = last - first;
        let moved = self
            .lines
            .drain()
            .filter(|(line, _)| *line < first || *line > last)
            .map(|(line, spans)| {
                if line > last {
                    (line + inserted_breaks - removed_breaks, spans)
                } else {
                    (line, spans)
                }
            })
            .collect();
        self.lines = moved;
    }
}

/// The number of line breaks in `text` (`\r\n` counts once).
fn line_breaks(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut count = 0;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\n' => count += 1,
            b'\r' => {
                if bytes.get(index + 1) == Some(&b'\n') {
                    index += 1;
                }
                count += 1;
            }
            _ => {}
        }
        index += 1;
    }
    count
}

/// Adjusts the colors of a line after the bytes `from..to` were replaced by text that is `delta`
/// bytes longer: colors before the edit stay, colors behind it move, a color that contains the edit
/// grows or shrinks, a color inside the replaced bytes disappears.
fn shift_in_line(spans: &mut LineSpans, from: usize, to: usize, delta: isize) {
    let shift = |position: usize| position.saturating_add_signed(delta);
    spans.retain_mut(|(range, _)| {
        if range.end <= from {
            return true;
        }
        if range.start >= to {
            range.start = shift(range.start);
            range.end = shift(range.end);
            return true;
        }
        // The color touches the replaced bytes.
        if range.start < from && range.end > to {
            range.end = shift(range.end);
            true
        } else if range.start < from {
            range.end = from;
            true
        } else if range.end > to {
            range.start = shift(to);
            range.end = shift(range.end);
            range.start < range.end
        } else {
            false
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(range: Range<usize>, group: HighlightGroup) -> HighlightSpan {
        HighlightSpan { range, group }
    }

    fn replace(start_at: (usize, usize), end_at: (usize, usize), text: &str) -> TextChange {
        TextChange::Replace {
            start: 0,
            end: 0,
            text: text.to_owned(),
            start_at,
            end_at,
        }
    }

    /// An edit inside one line: the byte range is the column range.
    fn edit_in_line(line: usize, from: usize, to: usize, text: &str) -> TextChange {
        TextChange::Replace {
            start: from,
            end: to,
            text: text.to_owned(),
            start_at: (line, from),
            end_at: (line, to),
        }
    }

    #[test]
    fn fill_splits_spans_across_lines() {
        // "ab\ncd\nef": a comment over "b\nc", a keyword over "ef".
        let spans = [
            span(1..4, HighlightGroup::Comment),
            span(6..8, HighlightGroup::Keyword),
        ];
        let starts = [0..2, 3..5, 6..8];
        let mut cache = LineCache::default();
        cache.fill(0..3, |line| starts[line].clone(), &spans);
        assert_eq!(cache.get(0), Some(&vec![(1..2, HighlightGroup::Comment)]));
        assert_eq!(cache.get(1), Some(&vec![(0..1, HighlightGroup::Comment)]));
        assert_eq!(cache.get(2), Some(&vec![(0..2, HighlightGroup::Keyword)]));
        assert!(cache.contains_all(0..3));
        assert!(!cache.contains_all(0..4));
    }

    #[test]
    fn lines_without_spans_are_known_but_empty() {
        let mut cache = LineCache::default();
        cache.fill(0..1, |_| 0..3, &[]);
        assert_eq!(cache.get(0), Some(&Vec::new()));
    }

    #[test]
    fn inserting_a_line_moves_the_lines_below() {
        let mut cache = LineCache::default();
        let kinds = [
            HighlightGroup::Keyword,
            HighlightGroup::String,
            HighlightGroup::Number,
        ];
        for (line, group) in kinds.into_iter().enumerate() {
            cache.fill(line..line + 1, |_| 0..2, &[span(0..2, group)]);
        }
        // Enter at the end of line 0.
        cache.apply_change(&replace((0, 2), (0, 2), "\n"));
        assert!(cache.get(0).is_none(), "the edited line is dropped");
        assert!(cache.get(1).is_none(), "the new line has no colors yet");
        assert_eq!(cache.get(2), Some(&vec![(0..2, HighlightGroup::String)]));
        assert_eq!(cache.get(3), Some(&vec![(0..2, HighlightGroup::Number)]));
    }

    #[test]
    fn deleting_lines_moves_the_lines_below_up() {
        let mut cache = LineCache::default();
        for line in 0..5 {
            cache.fill(
                line..line + 1,
                |_| 0..2,
                &[span(0..2, HighlightGroup::Keyword)],
            );
        }
        cache.fill(4..5, |_| 0..2, &[span(0..1, HighlightGroup::Number)]);
        // Delete from line 1 to line 3.
        cache.apply_change(&replace((1, 1), (3, 1), ""));
        assert!(cache.get(0).is_some());
        assert!(cache.get(1).is_none());
        assert_eq!(cache.get(2), Some(&vec![(0..1, HighlightGroup::Number)]));
        assert!(cache.get(3).is_none() && cache.get(4).is_none());
    }

    #[test]
    fn typing_in_a_line_shifts_the_colors_behind_the_caret() {
        let mut cache = LineCache::default();
        cache.fill(
            0..1,
            |_| 0..11,
            &[
                span(0..2, HighlightGroup::Keyword),
                span(3..8, HighlightGroup::String),
                span(9..11, HighlightGroup::Number),
            ],
        );
        // Insert "xx" at column 5, inside the string.
        cache.apply_change(&edit_in_line(0, 5, 5, "xx"));
        assert_eq!(
            cache.get(0),
            Some(&vec![
                (0..2, HighlightGroup::Keyword),
                (3..10, HighlightGroup::String),
                (11..13, HighlightGroup::Number),
            ])
        );
        // Delete the two bytes again.
        cache.apply_change(&edit_in_line(0, 5, 7, ""));
        assert_eq!(cache.get(0).map(Vec::len), Some(3));
        assert_eq!(
            cache.get(0).and_then(|s| s.get(1)),
            Some(&(3..8, HighlightGroup::String))
        );
    }

    #[test]
    fn deleting_across_colors_trims_and_drops_them() {
        let mut spans: LineSpans = vec![
            (0..4, HighlightGroup::Keyword),
            (5..9, HighlightGroup::String),
            (10..12, HighlightGroup::Number),
        ];
        // Delete bytes 2..11: the first color is cut, the second is gone, the third is cut.
        shift_in_line(&mut spans, 2, 11, -9);
        assert_eq!(
            spans,
            vec![
                (0..2, HighlightGroup::Keyword),
                (2..3, HighlightGroup::Number)
            ]
        );
    }

    #[test]
    fn a_reset_clears_the_cache() {
        let mut cache = LineCache::default();
        cache.fill(0..1, |_| 0..1, &[]);
        cache.apply_change(&TextChange::Reset);
        assert!(cache.get(0).is_none());
    }

    #[test]
    fn line_breaks_count_crlf_once() {
        assert_eq!(line_breaks("a\r\nb\nc\rd"), 3);
        assert_eq!(line_breaks("abc"), 0);
    }
}
