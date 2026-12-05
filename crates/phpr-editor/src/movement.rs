//! Caret movement and selection extension.
//!
//! Movement works on every selection at once. Vertical movement keeps a *goal column*: after
//! moving through a short line the caret returns to its original column on longer lines, until a
//! horizontal movement or an edit resets it. The goal column is owned by the caller (the editor
//! view) because it is view state, not document state.

use unicode_segmentation::UnicodeSegmentation;

use crate::{
    Buffer, Document, EditError, Position, Selection, Selections, char_at_visual_column,
    visual_column,
};

/// A caret movement. The goal column of vertical movement is a visual column (tabs expanded).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Movement {
    /// One grapheme cluster to the left (a line break counts as one).
    Left,
    /// One grapheme cluster to the right (a line break counts as one).
    Right,
    /// One line up, keeping the goal column.
    Up,
    /// One line down, keeping the goal column.
    Down,
    /// The first non-blank char of the line; from there, the start of the line ("smart Home").
    LineStart,
    /// End of the line.
    LineEnd,
    /// Start of the document.
    DocumentStart,
    /// End of the document.
    DocumentEnd,
    /// The given number of lines up, keeping the goal column.
    PageUp(usize),
    /// The given number of lines down, keeping the goal column.
    PageDown(usize),
    /// Start of the previous word.
    WordLeft,
    /// End of the next word.
    WordRight,
}

impl Movement {
    fn is_vertical(self) -> bool {
        matches!(
            self,
            Movement::Up | Movement::Down | Movement::PageUp(_) | Movement::PageDown(_)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Space,
    Word,
    Other,
}

fn class_of(c: char) -> CharClass {
    if c.is_whitespace() {
        CharClass::Space
    } else if c.is_alphanumeric() || c == '_' {
        CharClass::Word
    } else {
        CharClass::Other
    }
}

/// The grapheme cluster boundaries of a line (its text without the line break), in chars.
fn boundaries(buffer: &Buffer, line: usize) -> Vec<usize> {
    let text = buffer.line_text(line).unwrap_or_default();
    let mut chars = 0;
    let mut found = vec![0];
    for grapheme in text.graphemes(true) {
        chars += grapheme.chars().count();
        found.push(chars);
    }
    found
}

/// One user-perceived character to the left; a line break counts as one.
fn step_left(buffer: &Buffer, offset: usize) -> usize {
    let Ok(position) = buffer.offset_to_position(offset) else {
        return offset;
    };
    let Ok(start) = buffer.line_start(position.line) else {
        return offset;
    };
    if offset <= start {
        // To the end of the previous line.
        return position
            .line
            .checked_sub(1)
            .and_then(|line| buffer.line_range(line).ok())
            .map_or(0, |range| range.end);
    }
    let column = offset - start;
    let previous = boundaries(buffer, position.line)
        .into_iter()
        .take_while(|&boundary| boundary < column)
        .last()
        .unwrap_or(0);
    start + previous
}

/// One user-perceived character to the right; a line break counts as one.
fn step_right(buffer: &Buffer, offset: usize) -> usize {
    let Ok(position) = buffer.offset_to_position(offset) else {
        return offset;
    };
    let Ok(range) = buffer.line_range(position.line) else {
        return offset;
    };
    if offset >= range.end {
        // To the start of the next line, or stay at the end of the text.
        return buffer
            .line_start(position.line + 1)
            .unwrap_or_else(|_| buffer.len_chars());
    }
    let column = offset - range.start;
    boundaries(buffer, position.line)
        .into_iter()
        .find(|&boundary| boundary > column)
        .map_or(range.end, |boundary| range.start + boundary)
}

fn is_break(c: char) -> bool {
    c == '\n' || c == '\r'
}

fn class_at(buffer: &Buffer, offset: usize) -> Option<CharClass> {
    buffer.char_at(offset).map(class_of)
}

/// Blanks, but not line breaks.
fn is_blank_at(buffer: &Buffer, offset: usize) -> bool {
    buffer
        .char_at(offset)
        .is_some_and(|c| c.is_whitespace() && !is_break(c))
}

/// To the start of the word on the left. Line ends are stops: from the start of a line the caret
/// goes to the end of the line above.
fn word_left(buffer: &Buffer, mut offset: usize) -> usize {
    if offset == 0 {
        return 0;
    }
    if buffer.char_at(offset - 1).is_some_and(is_break) {
        return step_left(buffer, offset);
    }
    while offset > 0 && is_blank_at(buffer, offset - 1) {
        offset -= 1;
    }
    let Some(previous) = offset.checked_sub(1) else {
        return 0;
    };
    if buffer.char_at(previous).is_some_and(is_break) {
        return offset;
    }
    let class = class_at(buffer, previous);
    while offset > 0 && class_at(buffer, offset - 1) == class {
        offset -= 1;
    }
    offset
}

/// To the start of the next word. Line ends are stops: from the end of a line the caret goes to
/// the first non-blank of the line below.
fn word_right(buffer: &Buffer, mut offset: usize) -> usize {
    let len = buffer.len_chars();
    if buffer.char_at(offset).is_some_and(is_break) {
        offset = step_right(buffer, offset);
    } else if let Some(class) = class_at(buffer, offset)
        && class != CharClass::Space
    {
        while offset < len && class_at(buffer, offset) == Some(class) {
            offset += 1;
        }
    }
    while offset < len && is_blank_at(buffer, offset) {
        offset += 1;
    }
    offset
}

/// The first non-blank of the line, or the line start if the caret is there already.
fn smart_line_start(buffer: &Buffer, line: usize, head: usize) -> Result<usize, EditError> {
    let range = buffer.line_range(line)?;
    let mut text = range.start;
    while text < range.end && is_blank_at(buffer, text) {
        text += 1;
    }
    // A line of blanks only has no text to go to.
    Ok(if head == text || text == range.end {
        range.start
    } else {
        text
    })
}

/// The offset `movement` leads to from `head`.
fn target(
    buffer: &Buffer,
    head: usize,
    movement: Movement,
    goal: &mut Option<usize>,
    tab_width: usize,
) -> Result<usize, EditError> {
    let position = buffer.offset_to_position(head)?;
    let last_line = buffer.len_lines().saturating_sub(1);
    let vertical = |lines: isize, goal: &mut Option<usize>| -> Result<usize, EditError> {
        let current = buffer.line_text(position.line)?;
        let wanted =
            *goal.get_or_insert_with(|| visual_column(&current, position.column, tab_width));
        let line = position.line.saturating_add_signed(lines).min(last_line);
        if (lines < 0 && position.line == 0) || (lines > 0 && position.line == last_line) {
            // No line to move to: stay, as PhpStorm does.
            return Ok(head);
        }
        let text = buffer.line_text(line)?;
        #[allow(clippy::cast_precision_loss, reason = "columns are small")]
        let column = char_at_visual_column(&text, wanted as f32, tab_width);
        // Never into the middle of a grapheme cluster.
        let column = boundaries(buffer, line)
            .into_iter()
            .take_while(|&boundary| boundary <= column)
            .last()
            .unwrap_or(0);
        buffer.position_to_offset(Position::new(line, column))
    };
    let offset = match movement {
        Movement::Left => step_left(buffer, head),
        Movement::Right => step_right(buffer, head),
        Movement::Up => vertical(-1, goal)?,
        Movement::Down => vertical(1, goal)?,
        Movement::PageUp(lines) => vertical(-isize::try_from(lines).unwrap_or(isize::MAX), goal)?,
        Movement::PageDown(lines) => vertical(isize::try_from(lines).unwrap_or(isize::MAX), goal)?,
        Movement::LineStart => smart_line_start(buffer, position.line, head)?,
        Movement::LineEnd => buffer.line_range(position.line)?.end,
        Movement::DocumentStart => 0,
        Movement::DocumentEnd => buffer.len_chars(),
        Movement::WordLeft => word_left(buffer, head),
        Movement::WordRight => word_right(buffer, head),
    };
    Ok(offset)
}

impl Document {
    /// Moves every caret. With `extend` the anchors stay and the selections grow or shrink;
    /// without it the selections collapse to carets (a non-empty selection moved with
    /// [`Movement::Left`]/[`Movement::Right`] collapses to its start/end instead of moving).
    ///
    /// `goal` is the goal column for vertical movement; it is set by vertical movement and cleared
    /// by every other movement.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn move_selections(
        &mut self,
        movement: Movement,
        extend: bool,
        goal: &mut Option<usize>,
    ) -> Result<(), EditError> {
        if !movement.is_vertical() {
            *goal = None;
        }
        let primary = self.selections().primary_index();
        let mut moved = Vec::with_capacity(self.selections().len());
        for selection in self.selections().iter() {
            let collapse = !extend && !selection.is_empty();
            let selection = match (collapse, movement) {
                (true, Movement::Left) => Selection::caret(selection.start()),
                (true, Movement::Right) => Selection::caret(selection.end()),
                _ => {
                    let head = target(
                        self.buffer(),
                        selection.head,
                        movement,
                        goal,
                        self.tab_width(),
                    )?;
                    if extend {
                        Selection::new(selection.anchor, head)
                    } else {
                        Selection::caret(head)
                    }
                }
            };
            moved.push(selection);
        }
        self.set_selections(Selections::new(moved, primary));
        Ok(())
    }

    /// The next larger selection around `selection` (`Extend Selection` without the syntax
    /// tree): the word, the text of the line, the whole line with its break, the document.
    /// `None` if the whole document is selected.
    ///
    /// # Errors
    /// Returns an error if the selection is outside the document.
    pub fn extended(&self, selection: Selection) -> Result<Option<Selection>, EditError> {
        let buffer = self.buffer();
        let (start, end) = (selection.start(), selection.end());
        let contains_more =
            |from: usize, to: usize| from <= start && to >= end && (to - from) > (end - start);
        let line = buffer.offset_to_position(start)?.line;
        // A selection that ends at the start of a line does not include that line.
        let end_position = buffer.offset_to_position(end)?;
        let last_line = if end_position.column == 0 && end_position.line > line {
            end_position.line - 1
        } else {
            end_position.line
        };

        // The word at the caret (or ending there).
        let anchor = [Some(start), start.checked_sub(1)]
            .into_iter()
            .flatten()
            .find(|&at| class_at(buffer, at) == Some(CharClass::Word));
        if let Some(anchor) = anchor {
            let (mut from, mut to) = (anchor, anchor);
            while from > 0 && class_at(buffer, from - 1) == Some(CharClass::Word) {
                from -= 1;
            }
            while class_at(buffer, to) == Some(CharClass::Word) {
                to += 1;
            }
            if contains_more(from, to) {
                return Ok(Some(Selection::new(from, to)));
            }
        }
        // The text of the lines, without indentation and trailing blanks.
        let mut from = buffer.line_start(line)?;
        let mut to = buffer.line_range(last_line)?.end;
        let (full_from, full_to) = (from, to);
        while from < to && is_blank_at(buffer, from) {
            from += 1;
        }
        while to > from && is_blank_at(buffer, to - 1) {
            to -= 1;
        }
        if contains_more(from, to) {
            return Ok(Some(Selection::new(from, to)));
        }
        // The whole lines, with the line break.
        let after = buffer
            .line_start(last_line + 1)
            .unwrap_or_else(|_| buffer.len_chars());
        for (from, to) in [(full_from, full_to.max(after)), (0, buffer.len_chars())] {
            if contains_more(from, to) {
                return Ok(Some(Selection::new(from, to)));
            }
        }
        Ok(None)
    }

    /// Selects the whole document.
    pub fn select_all(&mut self) {
        let len = self.buffer().len_chars();
        self.set_selections(Selections::single(Selection::new(0, len)));
    }

    /// Replaces the selections with a single caret at the position (a mouse click); a column
    /// beyond the end of the line is clamped.
    ///
    /// # Errors
    /// Returns an error if the line is out of bounds.
    pub fn set_caret_at(&mut self, position: Position) -> Result<(), EditError> {
        let offset = self.buffer().position_to_offset(position)?;
        self.set_selections(Selections::caret(offset));
        Ok(())
    }

    /// Selects the word (run of chars of one class) around the char `offset` (a double click).
    ///
    /// # Errors
    /// Returns an error if `offset` exceeds the document.
    pub fn select_word_at(&mut self, offset: usize) -> Result<(), EditError> {
        let len = self.buffer().len_chars();
        if offset > len {
            return Err(EditError::OffsetOutOfBounds { offset, len });
        }
        let buffer = self.buffer();
        let class = buffer
            .char_at(offset)
            .or_else(|| offset.checked_sub(1).and_then(|i| buffer.char_at(i)))
            .map(class_of);
        let (mut start, mut end) = (offset, offset);
        if let Some(class) = class {
            while start > 0
                && buffer
                    .char_at(start - 1)
                    .is_some_and(|c| class_of(c) == class)
            {
                start -= 1;
            }
            while end < len && buffer.char_at(end).is_some_and(|c| class_of(c) == class) {
                end += 1;
            }
        }
        self.set_selections(Selections::single(Selection::new(start, end)));
        Ok(())
    }

    /// Selects the whole line including its line break (a triple click).
    ///
    /// # Errors
    /// Returns an error if the line is out of bounds.
    pub fn select_line(&mut self, line: usize) -> Result<(), EditError> {
        let start = self.buffer().line_start(line)?;
        let end = if line + 1 < self.buffer().len_lines() {
            self.buffer().line_start(line + 1)?
        } else {
            self.buffer().len_chars()
        };
        self.set_selections(Selections::single(Selection::new(start, end)));
        Ok(())
    }

    /// Extends the primary selection to the position (a mouse drag or shift-click).
    ///
    /// # Errors
    /// Returns an error if the line is out of bounds.
    pub fn extend_primary_to(&mut self, position: Position) -> Result<(), EditError> {
        let head = self.buffer().position_to_offset(position)?;
        let anchor = self.selections().primary().anchor;
        self.set_selections(Selections::single(Selection::new(anchor, head)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str, caret: usize) -> Document {
        let mut doc = Document::from_text(text);
        doc.set_selections(Selections::caret(caret));
        doc
    }

    fn head(doc: &Document) -> usize {
        doc.selections().primary().head
    }

    fn mv(doc: &mut Document, movement: Movement, extend: bool, goal: &mut Option<usize>) {
        doc.move_selections(movement, extend, goal).expect("move");
    }

    #[test]
    fn left_and_right_step_over_crlf_as_one() {
        let mut d = doc("a\r\nb", 3);
        let mut goal = None;
        mv(&mut d, Movement::Left, false, &mut goal);
        assert_eq!(head(&d), 1);
        mv(&mut d, Movement::Right, false, &mut goal);
        assert_eq!(head(&d), 3);
        let mut d = doc("x", 0);
        mv(&mut d, Movement::Left, false, &mut goal);
        assert_eq!(head(&d), 0);
        mv(&mut d, Movement::Right, false, &mut goal);
        mv(&mut d, Movement::Right, false, &mut goal);
        assert_eq!(head(&d), 1);
    }

    #[test]
    fn collapsing_a_selection_goes_to_its_edge() {
        let mut d = Document::from_text("hello");
        d.set_selections(Selections::single(Selection::new(4, 1)));
        let mut goal = None;
        mv(&mut d, Movement::Left, false, &mut goal);
        assert_eq!(d.selections().primary(), Selection::caret(1));
        d.set_selections(Selections::single(Selection::new(4, 1)));
        mv(&mut d, Movement::Right, false, &mut goal);
        assert_eq!(d.selections().primary(), Selection::caret(4));
    }

    #[test]
    fn extending_keeps_the_anchor() {
        let mut d = doc("hello", 2);
        let mut goal = None;
        mv(&mut d, Movement::Right, true, &mut goal);
        mv(&mut d, Movement::Right, true, &mut goal);
        assert_eq!(d.selections().primary(), Selection::new(2, 4));
        mv(&mut d, Movement::LineStart, true, &mut goal);
        assert_eq!(d.selections().primary(), Selection::new(2, 0));
    }

    #[test]
    fn vertical_movement_keeps_the_goal_column() {
        let mut d = doc("abcdef\nab\nabcdef", 5);
        let mut goal = None;
        mv(&mut d, Movement::Down, false, &mut goal);
        assert_eq!(head(&d), 9); // end of the short line
        mv(&mut d, Movement::Down, false, &mut goal);
        assert_eq!(head(&d), 10 + 5);
        mv(&mut d, Movement::Up, false, &mut goal);
        mv(&mut d, Movement::Up, false, &mut goal);
        assert_eq!(head(&d), 5);
        // Horizontal movement resets the goal.
        mv(&mut d, Movement::Left, false, &mut goal);
        assert_eq!(goal, None);
    }

    #[test]
    fn first_and_last_line_do_not_move_vertically() {
        let mut d = doc("ab\ncd", 1);
        let mut goal = None;
        mv(&mut d, Movement::Up, false, &mut goal);
        assert_eq!(head(&d), 1);
        mv(&mut d, Movement::Down, false, &mut goal);
        mv(&mut d, Movement::Down, false, &mut goal);
        assert_eq!(head(&d), 4);
    }

    #[test]
    fn pages_clamp_to_the_document() {
        let mut d = doc("a\nb\nc\nd", 0);
        let mut goal = None;
        mv(&mut d, Movement::PageDown(10), false, &mut goal);
        assert_eq!(head(&d), 6);
        mv(&mut d, Movement::PageUp(2), false, &mut goal);
        assert_eq!(head(&d), 2);
    }

    #[test]
    fn line_and_document_edges() {
        let mut d = doc("ab\ncd", 4);
        let mut goal = None;
        mv(&mut d, Movement::LineStart, false, &mut goal);
        assert_eq!(head(&d), 3);
        mv(&mut d, Movement::LineEnd, false, &mut goal);
        assert_eq!(head(&d), 5);
        mv(&mut d, Movement::DocumentStart, false, &mut goal);
        assert_eq!(head(&d), 0);
        mv(&mut d, Movement::DocumentEnd, false, &mut goal);
        assert_eq!(head(&d), 5);
    }

    #[test]
    fn word_movement_follows_char_classes() {
        let mut d = doc("foo  bar_baz.qux", 0);
        let mut goal = None;
        mv(&mut d, Movement::WordRight, false, &mut goal);
        assert_eq!(head(&d), 5);
        mv(&mut d, Movement::WordRight, false, &mut goal);
        assert_eq!(head(&d), 12);
        mv(&mut d, Movement::WordRight, false, &mut goal);
        assert_eq!(head(&d), 13);
        mv(&mut d, Movement::WordLeft, false, &mut goal);
        assert_eq!(head(&d), 12);
        mv(&mut d, Movement::WordLeft, false, &mut goal);
        assert_eq!(head(&d), 5);
        mv(&mut d, Movement::WordLeft, false, &mut goal);
        assert_eq!(head(&d), 0);
        mv(&mut d, Movement::WordLeft, false, &mut goal);
        assert_eq!(head(&d), 0);
    }

    #[test]
    fn multiple_carets_move_together_and_merge() {
        let mut d = Document::from_text("ab\nab");
        d.set_selections(Selections::carets([0, 1]));
        let mut goal = None;
        mv(&mut d, Movement::Left, false, &mut goal);
        assert_eq!(d.selections().len(), 1);
    }

    #[test]
    fn double_and_triple_click_select_word_and_line() {
        let mut d = Document::from_text("foo bar\nbaz");
        d.select_word_at(5).expect("word");
        assert_eq!(d.selections().primary(), Selection::new(4, 7));
        d.select_word_at(3).expect("space");
        assert_eq!(d.selections().primary(), Selection::new(3, 4));
        d.select_word_at(11).expect("end of text");
        assert_eq!(d.selections().primary(), Selection::new(8, 11));
        assert!(d.select_word_at(99).is_err());
        d.select_line(0).expect("line");
        assert_eq!(d.selections().primary(), Selection::new(0, 8));
        d.select_line(1).expect("last line");
        assert_eq!(d.selections().primary(), Selection::new(8, 11));
        assert!(d.select_line(2).is_err());
    }

    #[test]
    fn left_and_right_step_over_grapheme_clusters() {
        // "e" + combining accent, a flag and a family emoji are one step each.
        let text = "e\u{301}\u{1F1E9}\u{1F1EA}\u{1F468}\u{200D}\u{1F469}x";
        let mut d = doc(text, 0);
        let mut goal = None;
        let mut stops = Vec::new();
        for _ in 0..4 {
            mv(&mut d, Movement::Right, false, &mut goal);
            stops.push(head(&d));
        }
        assert_eq!(stops, [2, 4, 7, 8]);
        mv(&mut d, Movement::Left, false, &mut goal);
        mv(&mut d, Movement::Left, false, &mut goal);
        assert_eq!(head(&d), 4);
    }

    #[test]
    fn home_toggles_between_text_and_line_start() {
        let mut d = doc("    foo\n    ", 6);
        let mut goal = None;
        for expected in [4, 0, 4] {
            mv(&mut d, Movement::LineStart, false, &mut goal);
            assert_eq!(head(&d), expected);
        }
        d.set_selections(Selections::caret(12));
        mv(&mut d, Movement::LineStart, false, &mut goal);
        assert_eq!(head(&d), 8, "a blank line has only a start");
    }

    #[test]
    fn word_movement_stops_at_line_ends() {
        let mut d = doc("ab  \n  cd", 0);
        let mut goal = None;
        let mut right = Vec::new();
        for _ in 0..3 {
            mv(&mut d, Movement::WordRight, false, &mut goal);
            right.push(head(&d));
        }
        assert_eq!(right, [4, 7, 9]);
        let mut left = Vec::new();
        for _ in 0..3 {
            mv(&mut d, Movement::WordLeft, false, &mut goal);
            left.push(head(&d));
        }
        assert_eq!(left, [7, 5, 4]);
    }

    #[test]
    fn the_goal_column_is_visual() {
        // The tab is four columns wide.
        let mut d = doc("\tab\nabcdefgh", 2);
        let mut goal = None;
        mv(&mut d, Movement::Down, false, &mut goal);
        assert_eq!(head(&d), 4 + 5);
        mv(&mut d, Movement::Up, false, &mut goal);
        assert_eq!(head(&d), 2);
    }

    #[test]
    fn extending_grows_from_word_to_document() {
        let d = Document::from_text("a\n    $foo->bar();  \nz");
        let mut selection = Selection::caret(8);
        let mut seen = Vec::new();
        while let Some(next) = d.extended(selection).expect("extend") {
            selection = next;
            seen.push((selection.start(), selection.end()));
        }
        assert_eq!(seen, [(7, 10), (6, 18), (2, 21), (0, 22)]);
    }

    #[test]
    fn clicking_and_dragging() {
        let mut d = Document::from_text("ab\ncdef");
        d.set_caret_at(Position::new(1, 99)).expect("click");
        assert_eq!(d.selections().primary(), Selection::caret(7));
        d.set_caret_at(Position::new(0, 1)).expect("click");
        d.extend_primary_to(Position::new(1, 2)).expect("drag");
        assert_eq!(d.selections().primary(), Selection::new(1, 5));
        assert!(d.set_caret_at(Position::new(9, 0)).is_err());
        d.select_all();
        assert_eq!(d.selections().primary(), Selection::new(0, 7));
    }
}
