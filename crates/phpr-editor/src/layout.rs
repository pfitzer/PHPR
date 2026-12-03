//! The geometry of an editor view that does not depend on a UI toolkit: tab expansion, visual
//! columns, clipping of long lines to the visible window and vertical scrolling.
//!
//! Text is laid out on a monospace grid: every char occupies one cell, a tab advances to the next
//! multiple of the tab width. Wide (CJK) and combining chars are not handled specially yet.

/// The default tab width in columns.
pub const DEFAULT_TAB_WIDTH: usize = 4;

/// Width in cells of a tab at visual column `column`.
fn tab_advance(column: usize, tab_width: usize) -> usize {
    let tab_width = tab_width.max(1);
    tab_width - column % tab_width
}

/// The visual column of the char at index `chars` of `line` (tabs expanded).
pub fn visual_column(line: &str, chars: usize, tab_width: usize) -> usize {
    let mut column = 0;
    for c in line.chars().take(chars) {
        column += if c == '\t' {
            tab_advance(column, tab_width)
        } else {
            1
        };
    }
    column
}

/// The index of the char at visual column `visual` of `line`. A column inside a tab belongs to the
/// tab; a column beyond the end gives the line length. With `round` the column is taken to the
/// nearest char boundary (for mouse clicks: the right half of a cell selects the next boundary).
pub fn char_at_visual_column(line: &str, visual: f32, tab_width: usize) -> usize {
    let mut column = 0usize;
    let mut count = 0;
    for c in line.chars() {
        let width = if c == '\t' {
            tab_advance(column, tab_width)
        } else {
            1
        };
        if visual < (column + width) as f32 - width as f32 / 2.0 {
            return count;
        }
        column += width;
        count += 1;
    }
    count
}

/// The part of a line that is visible, with tabs expanded to spaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineSlice {
    /// The expanded text of the slice.
    pub text: String,
    /// The char index in the line of the first char of the slice.
    pub first_char: usize,
    /// The visual column where the slice starts.
    pub first_visual: usize,
    /// For every char of the slice (and one more for the end): the byte offset in the original
    /// line.
    pub original_bytes: Vec<usize>,
    /// For every char of the slice (and one more for the end): the byte offset in `text`.
    pub expanded_bytes: Vec<usize>,
}

impl LineSlice {
    /// The number of chars of the line that are in the slice.
    pub fn len_chars(&self) -> usize {
        self.original_bytes.len().saturating_sub(1)
    }
}

/// Cuts the cells `first_visual..first_visual + width` out of `line`. A tab that straddles the left
/// edge is replaced by the spaces that are still visible. Cost is linear in the chars up to the
/// right edge, independent of the line length beyond it.
pub fn slice_line(line: &str, first_visual: usize, width: usize, tab_width: usize) -> LineSlice {
    let end_visual = first_visual.saturating_add(width);
    let mut text = String::new();
    let mut original_bytes = Vec::new();
    let mut expanded_bytes = Vec::new();
    let mut column = 0usize;
    let mut first_char = None;
    let mut index = 0usize;
    let mut slice_start_visual = first_visual;
    for (byte, c) in line.char_indices() {
        let advance = if c == '\t' {
            tab_advance(column, tab_width)
        } else {
            1
        };
        let next = column + advance;
        if column >= end_visual {
            original_bytes.push(byte);
            expanded_bytes.push(text.len());
            return LineSlice {
                text,
                first_char: first_char.unwrap_or(index),
                first_visual: slice_start_visual,
                original_bytes,
                expanded_bytes,
            };
        }
        if next > first_visual {
            if first_char.is_none() {
                first_char = Some(index);
                slice_start_visual = column.max(first_visual);
            }
            original_bytes.push(byte);
            expanded_bytes.push(text.len());
            if c == '\t' {
                // Only the visible cells of the tab.
                let from = column.max(first_visual);
                let to = next.min(end_visual);
                text.extend(std::iter::repeat_n(' ', to - from));
            } else {
                text.push(c);
            }
        }
        column = next;
        index += 1;
    }
    original_bytes.push(line.len());
    expanded_bytes.push(text.len());
    LineSlice {
        text,
        first_char: first_char.unwrap_or(index),
        first_visual: slice_start_visual,
        original_bytes,
        expanded_bytes,
    }
}

/// Vertical scrolling state in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scroll {
    /// Distance of the first visible pixel row from the top of the document.
    pub top: f32,
}

impl Scroll {
    /// The largest scroll offset: the last line may scroll up to the top of the view (PhpStorm's
    /// "virtual space at file bottom").
    pub fn max_top(total_lines: usize, line_height: f32) -> f32 {
        (total_lines.saturating_sub(1) as f32 * line_height).max(0.0)
    }

    /// Scrolls by `delta` pixels (positive moves the content up), keeping the offset in range.
    pub fn scrolled(self, delta: f32, total_lines: usize, line_height: f32) -> Scroll {
        Scroll {
            top: (self.top + delta).clamp(0.0, Self::max_top(total_lines, line_height)),
        }
    }

    /// The lines that are at least partly visible: `first..last` (exclusive end).
    pub fn visible_lines(
        self,
        total_lines: usize,
        line_height: f32,
        view_height: f32,
    ) -> std::ops::Range<usize> {
        if line_height <= 0.0 {
            return 0..0;
        }
        let first = (self.top / line_height).floor().max(0.0) as usize;
        let last = ((self.top + view_height) / line_height).ceil().max(0.0) as usize;
        first.min(total_lines)..last.min(total_lines)
    }

    /// The offset that brings `line` fully into view with the least scrolling.
    pub fn revealing(self, line: usize, line_height: f32, view_height: f32) -> Scroll {
        let top = line as f32 * line_height;
        let bottom = top + line_height;
        if top < self.top {
            Scroll { top }
        } else if bottom > self.top + view_height {
            Scroll {
                top: (bottom - view_height).max(0.0),
            }
        } else {
            self
        }
    }
}

/// The number of chars of the line-number gutter for a document of `total_lines` lines (at least
/// two so the gutter does not jump between 9 and 10 lines... PhpStorm sizes it to the digits).
pub fn gutter_digits(total_lines: usize) -> usize {
    total_lines.max(1).to_string().len().max(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_advance_to_the_next_multiple() {
        assert_eq!(visual_column("a\tb", 1, 4), 1);
        assert_eq!(visual_column("a\tb", 2, 4), 4);
        assert_eq!(visual_column("\t\tx", 2, 4), 8);
        assert_eq!(visual_column("abc", 99, 4), 3);
        assert_eq!(visual_column("\tx", 1, 0), 1);
    }

    #[test]
    fn clicks_select_the_nearest_boundary() {
        assert_eq!(char_at_visual_column("abc", 0.2, 4), 0);
        assert_eq!(char_at_visual_column("abc", 0.6, 4), 1);
        assert_eq!(char_at_visual_column("abc", 2.4, 4), 2);
        assert_eq!(char_at_visual_column("abc", 99.0, 4), 3);
        assert_eq!(char_at_visual_column("abc", -3.0, 4), 0);
        // A tab spans four cells: the first half belongs before it, the rest after it.
        assert_eq!(char_at_visual_column("\tx", 1.5, 4), 0);
        assert_eq!(char_at_visual_column("\tx", 2.5, 4), 1);
    }

    #[test]
    fn slices_a_window_out_of_a_line() {
        let slice = slice_line("hello world", 2, 5, 4);
        assert_eq!(slice.text, "llo w");
        assert_eq!(slice.first_char, 2);
        assert_eq!(slice.first_visual, 2);
        assert_eq!(slice.original_bytes[0], 2);
        assert_eq!(slice.len_chars(), 5);
    }

    #[test]
    fn expands_tabs_and_clips_straddling_tabs() {
        let slice = slice_line("\tab", 0, 10, 4);
        assert_eq!(slice.text, "    ab");
        assert_eq!(slice.expanded_bytes, vec![0, 4, 5, 6]);
        assert_eq!(slice.original_bytes, vec![0, 1, 2, 3]);
        // The tab is cut by the left edge: two of its four cells remain.
        let slice = slice_line("\tab", 2, 10, 4);
        assert_eq!(slice.text, "  ab");
        assert_eq!(slice.first_char, 0);
        assert_eq!(slice.first_visual, 2);
        // ... and by the right edge.
        let slice = slice_line("a\tb", 0, 3, 4);
        assert_eq!(slice.text, "a  ");
    }

    #[test]
    fn slicing_a_huge_line_only_touches_the_window() {
        let line = "x".repeat(1_000_000);
        let slice = slice_line(&line, 500_000, 200, 4);
        assert_eq!(slice.text.len(), 200);
        assert_eq!(slice.first_char, 500_000);
        assert_eq!(slice.original_bytes[0], 500_000);
    }

    #[test]
    fn slices_past_the_end_are_empty() {
        let slice = slice_line("abc", 10, 5, 4);
        assert_eq!(slice.text, "");
        assert_eq!(slice.first_char, 3);
        assert_eq!(slice_line("", 0, 5, 4).text, "");
    }

    #[test]
    fn multibyte_chars_keep_byte_offsets() {
        let slice = slice_line("aé€b", 1, 2, 4);
        assert_eq!(slice.text, "é€");
        assert_eq!(slice.original_bytes, vec![1, 3, 6]);
        assert_eq!(slice.expanded_bytes, vec![0, 2, 5]);
    }

    #[test]
    fn scrolling_stays_in_range() {
        let scroll = Scroll { top: 0.0 };
        assert_eq!(scroll.scrolled(-50.0, 100, 20.0).top, 0.0);
        assert_eq!(scroll.scrolled(50.0, 100, 20.0).top, 50.0);
        assert_eq!(scroll.scrolled(1e9, 100, 20.0).top, 99.0 * 20.0);
        assert_eq!(scroll.scrolled(10.0, 1, 20.0).top, 0.0);
        assert_eq!(Scroll::max_top(0, 20.0), 0.0);
    }

    #[test]
    fn visible_lines_follow_the_scroll_offset() {
        let scroll = Scroll { top: 45.0 };
        assert_eq!(scroll.visible_lines(100, 20.0, 100.0), 2..8);
        assert_eq!(scroll.visible_lines(5, 20.0, 100.0), 2..5);
        assert_eq!(Scroll { top: 0.0 }.visible_lines(0, 20.0, 100.0), 0..0);
        assert_eq!(scroll.visible_lines(100, 0.0, 100.0), 0..0);
    }

    #[test]
    fn revealing_a_line_scrolls_minimally() {
        let scroll = Scroll { top: 100.0 };
        assert_eq!(scroll.revealing(6, 20.0, 100.0), scroll); // 120..140 is visible
        assert_eq!(scroll.revealing(2, 20.0, 100.0).top, 40.0);
        assert_eq!(scroll.revealing(10, 20.0, 100.0).top, 120.0);
    }

    #[test]
    fn gutter_has_at_least_two_digits() {
        assert_eq!(gutter_digits(0), 2);
        assert_eq!(gutter_digits(9), 2);
        assert_eq!(gutter_digits(1000), 4);
    }
}
