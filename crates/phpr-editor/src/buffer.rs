//! Rope-backed text buffer.

use std::ops::Range;

use ropey::Rope;

use crate::{EditError, LineEnding, normalize_line_endings};

/// A zero-based line/column position. The column counts `char`s from the start of the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Position {
    /// Zero-based line index.
    pub line: usize,
    /// Zero-based column in chars.
    pub column: usize,
}

impl Position {
    /// Creates a position.
    #[must_use]
    pub const fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

/// A UTF-8 text buffer backed by a rope, with line-ending awareness.
///
/// Only `\n`, `\r\n` and `\r` count as line breaks. Text is stored exactly as given, so mixed or
/// unusual line endings survive a load/save round trip. The detected dominant [`LineEnding`] is
/// used for line breaks that are newly inserted by higher layers.
///
/// All offsets are `char` offsets. Mutating methods validate their arguments and return
/// [`EditError`] instead of panicking.
#[derive(Debug, Clone, Default)]
pub struct Buffer {
    rope: Rope,
    line_ending: LineEnding,
}

impl Buffer {
    /// Creates an empty buffer using `\n`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a buffer from text and detects its dominant line ending (`\n` if there is none).
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        let rope = Rope::from_str(text);
        let line_ending = LineEnding::detect(rope.chunks()).unwrap_or_default();
        Self { rope, line_ending }
    }

    /// Length in `char`s.
    #[must_use]
    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    /// Length in UTF-8 bytes.
    #[must_use]
    pub fn len_bytes(&self) -> usize {
        self.rope.len_bytes()
    }

    /// Number of lines. A trailing line break starts a final empty line, so this is always >= 1.
    #[must_use]
    pub fn len_lines(&self) -> usize {
        self.rope.len_lines()
    }

    /// Whether the buffer contains no text.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rope.len_chars() == 0
    }

    /// The dominant line ending, used for newly inserted line breaks.
    #[must_use]
    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    /// Sets the line ending used for newly inserted line breaks. Existing text is not changed;
    /// use [`Buffer::convert_line_endings`] for that.
    pub fn set_line_ending(&mut self, ending: LineEnding) {
        self.line_ending = ending;
    }

    /// Rewrites every line break in the buffer to `ending` and makes it the buffer's line ending.
    pub fn convert_line_endings(&mut self, ending: LineEnding) {
        let text = self.text();
        let converted = normalize_line_endings(&text, ending);
        if converted != text {
            self.rope = Rope::from_str(&converted);
        }
        self.line_ending = ending;
    }

    /// The whole text.
    #[must_use]
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// Iterates over the text chunks (zero-copy), e.g. for writing a file.
    pub fn chunks(&self) -> impl Iterator<Item = &str> {
        self.rope.chunks()
    }

    /// The text in `range`.
    ///
    /// # Errors
    /// Returns an error if the range is inverted or exceeds the buffer.
    pub fn slice(&self, range: Range<usize>) -> Result<String, EditError> {
        self.check_range(&range)?;
        Ok(self.rope.slice(range).to_string())
    }

    /// The char at `offset`, if any.
    #[must_use]
    pub fn char_at(&self, offset: usize) -> Option<char> {
        self.rope.get_char(offset)
    }

    /// Inserts `text` at `offset`.
    ///
    /// # Errors
    /// Returns an error if `offset` exceeds the buffer length.
    pub fn insert(&mut self, offset: usize, text: &str) -> Result<(), EditError> {
        self.check_offset(offset)?;
        self.rope.insert(offset, text);
        Ok(())
    }

    /// Removes the text in `range`.
    ///
    /// # Errors
    /// Returns an error if the range is inverted or exceeds the buffer.
    pub fn remove(&mut self, range: Range<usize>) -> Result<(), EditError> {
        self.check_range(&range)?;
        self.rope.remove(range);
        Ok(())
    }

    /// Replaces the text in `range` with `text`.
    ///
    /// # Errors
    /// Returns an error if the range is inverted or exceeds the buffer.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Result<(), EditError> {
        self.check_range(&range)?;
        let start = range.start;
        self.rope.remove(range);
        self.rope.insert(start, text);
        Ok(())
    }

    /// Char offset of the start of `line`.
    ///
    /// # Errors
    /// Returns an error if `line` is out of bounds.
    pub fn line_start(&self, line: usize) -> Result<usize, EditError> {
        self.check_line(line)?;
        Ok(self.rope.line_to_char(line))
    }

    /// Char range of `line`, excluding its line break.
    ///
    /// # Errors
    /// Returns an error if `line` is out of bounds.
    pub fn line_range(&self, line: usize) -> Result<Range<usize>, EditError> {
        self.check_line(line)?;
        let start = self.rope.line_to_char(line);
        let slice = self.rope.line(line);
        let total = slice.len_chars();
        let terminator = match (
            total.checked_sub(2).and_then(|i| slice.get_char(i)),
            total.checked_sub(1).and_then(|i| slice.get_char(i)),
        ) {
            (Some('\r'), Some('\n')) => 2,
            (_, Some('\n' | '\r')) => 1,
            _ => 0,
        };
        Ok(start..start + total - terminator)
    }

    /// Text of `line`, excluding its line break.
    ///
    /// # Errors
    /// Returns an error if `line` is out of bounds.
    pub fn line_text(&self, line: usize) -> Result<String, EditError> {
        let range = self.line_range(line)?;
        Ok(self.rope.slice(range).to_string())
    }

    /// Length of `line` in chars, excluding its line break.
    ///
    /// # Errors
    /// Returns an error if `line` is out of bounds.
    pub fn line_len(&self, line: usize) -> Result<usize, EditError> {
        let range = self.line_range(line)?;
        Ok(range.end - range.start)
    }

    /// Converts a char offset to a UTF-8 byte offset (for the syntax layer). Offsets beyond the end
    /// are clamped.
    #[must_use]
    pub fn char_to_byte(&self, offset: usize) -> usize {
        self.rope.char_to_byte(offset.min(self.rope.len_chars()))
    }

    /// Converts a UTF-8 byte offset to a char offset. Offsets beyond the end are clamped; an offset
    /// inside a multi-byte char maps to the char that contains it.
    #[must_use]
    pub fn byte_to_char(&self, offset: usize) -> usize {
        self.rope.byte_to_char(offset.min(self.rope.len_bytes()))
    }

    /// Converts a char offset to UTF-16 code units (for platform text input). Offsets beyond the
    /// end are clamped.
    #[must_use]
    pub fn char_to_utf16(&self, offset: usize) -> usize {
        self.rope
            .char_to_utf16_cu(offset.min(self.rope.len_chars()))
    }

    /// Converts UTF-16 code units to a char offset. Offsets beyond the end are clamped; an offset
    /// inside a surrogate pair maps to the char that contains it.
    #[must_use]
    pub fn utf16_to_char(&self, units: usize) -> usize {
        self.rope
            .utf16_cu_to_char(units.min(self.rope.len_utf16_cu()))
    }

    /// Converts a char offset to a line/column position.
    ///
    /// # Errors
    /// Returns an error if `offset` exceeds the buffer length.
    pub fn offset_to_position(&self, offset: usize) -> Result<Position, EditError> {
        self.check_offset(offset)?;
        let line = self.rope.char_to_line(offset);
        Ok(Position {
            line,
            column: offset - self.rope.line_to_char(line),
        })
    }

    /// Converts a position to a char offset. A column beyond the end of the line is clamped to
    /// the end of the line (before its line break).
    ///
    /// # Errors
    /// Returns an error if the line is out of bounds.
    pub fn position_to_offset(&self, position: Position) -> Result<usize, EditError> {
        let range = self.line_range(position.line)?;
        Ok(range.start + position.column.min(range.end - range.start))
    }

    fn check_offset(&self, offset: usize) -> Result<(), EditError> {
        let len = self.rope.len_chars();
        if offset > len {
            Err(EditError::OffsetOutOfBounds { offset, len })
        } else {
            Ok(())
        }
    }

    fn check_range(&self, range: &Range<usize>) -> Result<(), EditError> {
        if range.start > range.end {
            return Err(EditError::InvalidRange {
                start: range.start,
                end: range.end,
            });
        }
        self.check_offset(range.end)
    }

    fn check_line(&self, line: usize) -> Result<(), EditError> {
        let len = self.rope.len_lines();
        if line >= len {
            Err(EditError::LineOutOfBounds { line, len })
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_offsets_count_utf8_bytes() {
        let buf = Buffer::from_text("a\u{e9}\u{20ac}\u{1f600}b");
        assert_eq!(buf.char_to_byte(0), 0);
        assert_eq!(buf.char_to_byte(2), 3);
        assert_eq!(buf.char_to_byte(3), 6);
        assert_eq!(buf.char_to_byte(4), 10);
        assert_eq!(buf.char_to_byte(99), 11);
        assert_eq!(buf.byte_to_char(6), 3);
        assert_eq!(buf.byte_to_char(4), 2);
        assert_eq!(buf.byte_to_char(99), 5);
    }

    #[test]
    fn utf16_offsets_count_surrogate_pairs() {
        let buf = Buffer::from_text("a😀b");
        assert_eq!(buf.char_to_utf16(0), 0);
        assert_eq!(buf.char_to_utf16(2), 3);
        assert_eq!(buf.char_to_utf16(99), 4);
        assert_eq!(buf.utf16_to_char(3), 2);
        assert_eq!(buf.utf16_to_char(99), 3);
    }
    #[test]
    fn empty_buffer_has_one_empty_line() {
        let buf = Buffer::new();
        assert!(buf.is_empty());
        assert_eq!(buf.len_lines(), 1);
        assert_eq!(buf.line_range(0), Ok(0..0));
    }

    #[test]
    fn counts_chars_and_bytes_separately() {
        let buf = Buffer::from_text("aä😀");
        assert_eq!(buf.len_chars(), 3);
        assert_eq!(buf.len_bytes(), 1 + 2 + 4);
        assert_eq!(buf.slice(1..3).as_deref(), Ok("ä😀"));
    }

    #[test]
    fn line_ranges_exclude_all_line_break_kinds() {
        let buf = Buffer::from_text("ab\r\ncd\nef\rg");
        assert_eq!(buf.len_lines(), 4);
        assert_eq!(buf.line_text(0).as_deref(), Ok("ab"));
        assert_eq!(buf.line_text(1).as_deref(), Ok("cd"));
        assert_eq!(buf.line_text(2).as_deref(), Ok("ef"));
        assert_eq!(buf.line_text(3).as_deref(), Ok("g"));
        assert_eq!(buf.line_start(1), Ok(4));
    }

    #[test]
    fn only_lf_crlf_cr_are_line_breaks() {
        // VT, FF, NEL, LS and PS must not split lines (PhpStorm does not treat them as breaks).
        let buf = Buffer::from_text("a\u{b}b\u{c}c\u{85}d\u{2028}e\u{2029}f");
        assert_eq!(buf.len_lines(), 1);
    }

    #[test]
    fn trailing_line_break_starts_empty_last_line() {
        let buf = Buffer::from_text("a\n");
        assert_eq!(buf.len_lines(), 2);
        assert_eq!(buf.line_range(1), Ok(2..2));
    }

    #[test]
    fn detects_and_preserves_line_endings() {
        let text = "a\r\nb\r\nc\n";
        let buf = Buffer::from_text(text);
        assert_eq!(buf.line_ending(), LineEnding::CrLf);
        assert_eq!(buf.text(), text, "text is stored unchanged");
    }

    #[test]
    fn converts_line_endings() {
        let mut buf = Buffer::from_text("a\r\nb\rc\nd");
        buf.convert_line_endings(LineEnding::Lf);
        assert_eq!(buf.text(), "a\nb\nc\nd");
        assert_eq!(buf.line_ending(), LineEnding::Lf);
        buf.convert_line_endings(LineEnding::CrLf);
        assert_eq!(buf.text(), "a\r\nb\r\nc\r\nd");
    }

    #[test]
    fn position_offset_round_trip() {
        let buf = Buffer::from_text("ab\ncde\n\nf");
        for offset in 0..=buf.len_chars() {
            let pos = buf.offset_to_position(offset).unwrap();
            assert_eq!(buf.position_to_offset(pos), Ok(offset), "offset {offset}");
        }
        assert_eq!(buf.offset_to_position(4), Ok(Position::new(1, 1)));
    }

    #[test]
    fn position_column_is_clamped_to_line_end() {
        let buf = Buffer::from_text("ab\ncd");
        assert_eq!(buf.position_to_offset(Position::new(0, 99)), Ok(2));
    }

    #[test]
    fn edits_are_applied() {
        let mut buf = Buffer::from_text("hello world");
        buf.replace(0..5, "HELLO").unwrap();
        buf.insert(5, ",").unwrap();
        buf.remove(7..12).unwrap();
        assert_eq!(buf.text(), "HELLO, ");
    }

    #[test]
    #[allow(
        clippy::reversed_empty_ranges,
        reason = "testing the inverted-range error"
    )]
    fn invalid_arguments_return_errors() {
        let mut buf = Buffer::from_text("abc");
        assert_eq!(
            buf.insert(4, "x"),
            Err(EditError::OffsetOutOfBounds { offset: 4, len: 3 })
        );
        assert_eq!(
            buf.remove(2..1),
            Err(EditError::InvalidRange { start: 2, end: 1 })
        );
        assert_eq!(
            buf.remove(0..9),
            Err(EditError::OffsetOutOfBounds { offset: 9, len: 3 })
        );
        assert_eq!(
            buf.line_range(5),
            Err(EditError::LineOutOfBounds { line: 5, len: 1 })
        );
        assert_eq!(buf.text(), "abc", "failed edits leave the buffer untouched");
    }
}
