//! Line actions: duplicate, delete, move, join, split, new line and toggle case.
//!
//! Every action works on all carets at once and is one undo step. Behavior and edge cases are
//! described in `docs/parity/line-actions.md`.

use std::ops::Range;

use crate::history::EditKind;
use crate::{Buffer, Document, EditError, Selection, Selections};

/// A run of lines, both ends inclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineBlock {
    /// First line.
    pub first: usize,
    /// Last line.
    pub last: usize,
}

/// The lines a selection touches. A selection that ends at the start of a line does not touch it.
pub(crate) fn lines_of(buffer: &Buffer, selection: Selection) -> Result<LineBlock, EditError> {
    let start = buffer.offset_to_position(selection.start())?;
    let end = buffer.offset_to_position(selection.end())?;
    let last = if end.column == 0 && end.line > start.line {
        end.line - 1
    } else {
        end.line
    };
    Ok(LineBlock {
        first: start.line,
        last,
    })
}

/// Sorts blocks and merges those that overlap; with `adjacent` also those that touch.
pub(crate) fn merge(mut blocks: Vec<LineBlock>, adjacent: bool) -> Vec<LineBlock> {
    blocks.sort_by_key(|block| (block.first, block.last));
    let mut out: Vec<LineBlock> = Vec::with_capacity(blocks.len());
    for block in blocks {
        match out.last_mut() {
            Some(previous) if block.first <= previous.last + usize::from(adjacent) => {
                previous.last = previous.last.max(block.last);
            }
            _ => out.push(block),
        }
    }
    out
}

/// The start of the line behind `line`, or the end of the text.
fn next_line_start(buffer: &Buffer, line: usize) -> usize {
    buffer
        .line_start(line + 1)
        .unwrap_or_else(|_| buffer.len_chars())
}

fn indentation(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

impl Document {
    fn selected_blocks(&self, adjacent: bool) -> Result<Vec<LineBlock>, EditError> {
        let blocks = self
            .selections()
            .iter()
            .map(|&s| lines_of(self.buffer(), s))
            .collect::<Result<_, _>>()?;
        Ok(merge(blocks, adjacent))
    }

    /// The lines of the primary selection.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn primary_lines(&self) -> Result<LineBlock, EditError> {
        lines_of(self.buffer(), self.selections().primary())
    }

    /// `Delete Line`: removes every line a caret or selection touches. The caret keeps its column
    /// on the line that follows.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn delete_lines(&mut self) -> Result<(), EditError> {
        let buffer = self.buffer();
        let blocks = self.selected_blocks(true)?;
        let primary_line = self.primary_lines()?.first;
        let mut edits = Vec::with_capacity(blocks.len());
        let mut carets = Vec::with_capacity(blocks.len());
        let mut primary = 0;
        let mut removed_lines = 0;
        for (index, block) in blocks.iter().enumerate() {
            let mut start = buffer.line_start(block.first)?;
            // The last line has no break of its own: take the one in front of it.
            if block.last + 1 >= buffer.len_lines() && block.first > 0 {
                start = buffer.line_range(block.first - 1)?.end;
            }
            edits.push((start..next_line_start(buffer, block.last), String::new()));
            let column = self
                .selections()
                .iter()
                .find(|s| lines_of(buffer, **s).is_ok_and(|b| b.first >= block.first))
                .map(|s| buffer.offset_to_position(s.head).map(|p| p.column))
                .transpose()?
                .unwrap_or(0);
            carets.push((block.first - removed_lines, column));
            removed_lines += block.last - block.first + 1;
            if (block.first..=block.last).contains(&primary_line) {
                primary = index;
            }
        }
        self.apply_replacements(edits, EditKind::Other, |after| {
            let items = carets
                .iter()
                .map(|&(line, column)| {
                    let line = line.min(after.len_lines().saturating_sub(1));
                    let range = after.line_range(line).unwrap_or(0..0);
                    Selection::caret(range.start + column.min(range.len()))
                })
                .collect();
            Selections::new(items, primary)
        })
    }

    /// `Duplicate Line or Selection`: a selection is copied behind itself and the copy selected; a
    /// caret copies its line below and moves into the copy.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn duplicate(&mut self) -> Result<(), EditError> {
        let buffer = self.buffer();
        let ending = buffer.line_ending().as_str();
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        // For each selection: the edit it belongs to and its offsets relative to the insertion
        // point, in the copy.
        let mut targets = Vec::new();
        let mut copied_line = None;
        for &selection in self.selections().iter() {
            if selection.is_empty() {
                let position = buffer.offset_to_position(selection.head)?;
                let range = buffer.line_range(position.line)?;
                if copied_line != Some(position.line) {
                    let text = format!("{ending}{}", buffer.slice(range.clone())?);
                    edits.push((range.end..range.end, text));
                    copied_line = Some(position.line);
                }
                let at = ending.chars().count() + selection.head - range.start;
                targets.push((edits.len() - 1, at, at));
            } else {
                let end = selection.end();
                edits.push((end..end, buffer.slice(selection.range())?));
                targets.push((
                    edits.len() - 1,
                    selection.anchor - selection.start(),
                    selection.head - selection.start(),
                ));
            }
        }
        let mut inserted = 0;
        let starts: Vec<usize> = edits
            .iter()
            .map(|(range, text)| {
                let start = range.start + inserted;
                inserted += text.chars().count();
                start
            })
            .collect();
        let items = targets
            .into_iter()
            .map(|(edit, anchor, head)| Selection::new(starts[edit] + anchor, starts[edit] + head))
            .collect();
        let after = Selections::new(items, self.selections().primary_index());
        self.apply_replacements(edits, EditKind::Other, |_| after)
    }

    /// `Move Line Up`/`Down`: the touched lines change places with the line above or below. Blocks
    /// at the edge of the document stay.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn move_lines(&mut self, down: bool) -> Result<(), EditError> {
        let lines = self.buffer().len_lines();
        let mut orders = Vec::new();
        for block in self.selected_blocks(true)? {
            if down && block.last + 1 < lines {
                let mut order = vec![block.last + 1];
                order.extend(block.first..=block.last);
                orders.push((block.first, order));
            } else if !down && block.first > 0 {
                let mut order: Vec<usize> = (block.first..=block.last).collect();
                order.push(block.first - 1);
                orders.push((block.first - 1, order));
            }
        }
        self.reorder_lines(&orders)
    }

    /// Exchanges two blocks of lines; the lines between them stay between them. This is how
    /// `Move Statement` moves a statement past its neighbor. Does nothing unless `upper` lies
    /// completely above `lower` inside the document.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn swap_line_blocks(
        &mut self,
        upper: LineBlock,
        lower: LineBlock,
    ) -> Result<(), EditError> {
        if upper.first > upper.last
            || upper.last >= lower.first
            || lower.first > lower.last
            || lower.last >= self.buffer().len_lines()
        {
            return Ok(());
        }
        let mut order: Vec<usize> = (lower.first..=lower.last).collect();
        order.extend(upper.last + 1..lower.first);
        order.extend(upper.first..=upper.last);
        self.reorder_lines(&[(upper.first, order)])
    }

    /// Puts lines into a new order. Each entry names the first line of a region and, for every
    /// line of the region, the old line that moves there. Line breaks keep their places and the
    /// selections move with their lines.
    fn reorder_lines(&mut self, regions: &[(usize, Vec<usize>)]) -> Result<(), EditError> {
        if regions.is_empty() {
            return Ok(());
        }
        let buffer = self.buffer();
        let mut moved = std::collections::HashMap::new();
        let mut edits = Vec::new();
        for (first, order) in regions {
            for (index, &old) in order.iter().enumerate() {
                let line = first + index;
                moved.insert(old, line);
                if old != line {
                    edits.push((buffer.line_range(line)?, buffer.line_text(old)?));
                }
            }
        }
        let new_line = |line: usize| moved.get(&line).copied().unwrap_or(line);
        let mut positions = Vec::with_capacity(self.selections().len());
        for &selection in self.selections().iter() {
            let block = lines_of(buffer, selection)?;
            let mut ends = [(0, 0); 2];
            for (slot, offset) in ends.iter_mut().zip([selection.anchor, selection.head]) {
                let position = buffer.offset_to_position(offset)?;
                // The end of a selection at the start of the next line stays behind its last line.
                *slot = if position.line > block.last {
                    (new_line(block.last) + 1, position.column)
                } else {
                    (new_line(position.line), position.column)
                };
            }
            positions.push(ends);
        }
        let primary = self.selections().primary_index();
        self.apply_replacements(edits, EditKind::Other, |after| {
            let offset = |(line, column): (usize, usize)| match after.line_range(line) {
                Ok(range) => range.start + column.min(range.len()),
                Err(_) => after.len_chars(),
            };
            let items = positions
                .iter()
                .map(|&[anchor, head]| Selection::new(offset(anchor), offset(head)))
                .collect();
            Selections::new(items, primary)
        })
    }

    /// `Join Lines`: joins the selected lines, or the caret line with the next one. Indentation is
    /// dropped and one space put between the parts, except around brackets, commas and `->`.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn join_lines(&mut self) -> Result<(), EditError> {
        let buffer = self.buffer();
        let last_line = buffer.len_lines() - 1;
        let mut blocks = Vec::new();
        for &selection in self.selections().iter() {
            let mut block = lines_of(buffer, selection)?;
            if block.first == block.last {
                block.last = (block.last + 1).min(last_line);
            }
            if block.first < block.last {
                blocks.push(block);
            }
        }
        let mut edits = Vec::new();
        let mut carets = Vec::new();
        let mut removed = 0;
        for block in merge(blocks, false) {
            let range = buffer.line_start(block.first)?..buffer.line_range(block.last)?.end;
            let mut joined = buffer.line_text(block.first)?;
            let mut caret = 0;
            for line in block.first + 1..=block.last {
                let text = buffer.line_text(line)?;
                let mut next = text.trim_start();
                joined.truncate(joined.trim_end().len());
                if joined.trim_start().starts_with("//")
                    && let Some(rest) = next.strip_prefix("//")
                {
                    next = rest.trim_start();
                }
                caret = joined.chars().count();
                let tight = joined.is_empty()
                    || next.is_empty()
                    || joined.ends_with(['(', '['])
                    || next.starts_with([')', ']', ',', ';'])
                    || next.starts_with("->")
                    || next.starts_with("?->");
                if !tight {
                    joined.push(' ');
                }
                joined.push_str(next);
            }
            carets.push(Selection::caret(range.start - removed + caret));
            removed += range.len() - joined.chars().count();
            edits.push((range, joined));
        }
        if edits.is_empty() {
            return Ok(());
        }
        let after = Selections::new(carets, 0);
        self.apply_replacements(edits, EditKind::Other, |_| after)
    }

    /// `Split Line`: breaks the line at each caret and leaves the caret at the end of the first
    /// part. The second part gets the indentation of the line.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn split_line(&mut self) -> Result<(), EditError> {
        let buffer = self.buffer();
        let ending = buffer.line_ending().as_str();
        let mut edits = Vec::new();
        let mut carets = Vec::new();
        let (mut removed, mut inserted) = (0, 0);
        for &selection in self.selections().iter() {
            let position = buffer.offset_to_position(selection.start())?;
            let line = buffer.line_text(position.line)?;
            let indent: String = indentation(&line).chars().take(position.column).collect();
            let text = format!("{ending}{indent}");
            carets.push(Selection::caret(selection.start() - removed + inserted));
            removed += selection.range().len();
            inserted += text.chars().count();
            edits.push((selection.range(), text));
        }
        let after = Selections::new(carets, self.selections().primary_index());
        self.apply_replacements(edits, EditKind::Other, |_| after)
    }

    /// `Start New Line`: opens an indented line below each caret line, one level deeper if the
    /// line ends with an opening bracket.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn start_new_line(&mut self, indent_unit: &str) -> Result<(), EditError> {
        let buffer = self.buffer();
        let ending = buffer.line_ending().as_str();
        let primary_line = buffer
            .offset_to_position(self.selections().primary().head)?
            .line;
        let mut lines = Vec::new();
        for selection in self.selections().iter() {
            lines.push(buffer.offset_to_position(selection.head)?.line);
        }
        lines.dedup();
        let mut edits = Vec::new();
        let mut carets = Vec::new();
        let mut inserted = 0;
        let mut primary = 0;
        for (index, &line) in lines.iter().enumerate() {
            let text = buffer.line_text(line)?;
            let mut new = format!("{ending}{}", indentation(&text));
            if text.trim_end().ends_with(['{', '(', '[']) {
                new.push_str(indent_unit);
            }
            let end = buffer.line_range(line)?.end;
            inserted += new.chars().count();
            carets.push(Selection::caret(end + inserted));
            edits.push((end..end, new));
            if line == primary_line {
                primary = index;
            }
        }
        let after = Selections::new(carets, primary);
        self.apply_replacements(edits, EditKind::Other, |_| after)
    }

    /// `Toggle Case` of the selections, or of the word at a caret: to upper case, or to lower case
    /// if nothing would change. The changed text stays selected.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn toggle_case(&mut self) -> Result<(), EditError> {
        let buffer = self.buffer();
        let is_word = |at: usize| {
            buffer
                .char_at(at)
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        };
        let mut targets: Vec<Selection> = Vec::new();
        for &selection in self.selections().iter() {
            let mut target = selection;
            if selection.is_empty() {
                let (mut from, mut to) = (selection.head, selection.head);
                while from > 0 && is_word(from - 1) {
                    from -= 1;
                }
                while is_word(to) {
                    to += 1;
                }
                target = Selection::new(from, to);
            }
            // Two carets in one word change it once.
            if targets.last().is_none_or(|t| t.end() <= target.start()) {
                targets.push(target);
            }
        }
        let texts = targets
            .iter()
            .map(|t| buffer.slice(t.range()))
            .collect::<Result<Vec<_>, _>>()?;
        let to_upper = texts.iter().any(|t| t.to_uppercase() != *t);
        let mut edits = Vec::new();
        let mut items = Vec::new();
        let (mut removed, mut inserted) = (0, 0);
        for (target, text) in targets.iter().zip(texts) {
            let new = if to_upper {
                text.to_uppercase()
            } else {
                text.to_lowercase()
            };
            let start = target.start() - removed + inserted;
            let end = start + new.chars().count();
            items.push(if target.is_reversed() {
                Selection::new(end, start)
            } else {
                Selection::new(start, end)
            });
            removed += target.range().len();
            inserted += new.chars().count();
            if new != text {
                edits.push((target.range(), new));
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let after = Selections::new(items, self.selections().primary_index());
        self.apply_replacements(edits, EditKind::Other, |_| after)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A document from text with `|` carets, or one `<selection>` between `<` and `>`.
    pub(crate) fn doc(marked: &str) -> Document {
        let mut text = String::new();
        let mut carets = Vec::new();
        let mut anchor = None;
        let mut selections = Vec::new();
        for c in marked.chars() {
            let at = text.chars().count();
            match c {
                '|' => carets.push(Selection::caret(at)),
                '«' => anchor = Some(at),
                '»' => selections.push(Selection::new(anchor.take().unwrap_or(0), at)),
                _ => text.push(c),
            }
        }
        carets.extend(selections);
        let mut document = Document::from_text(&text);
        document.set_selections(Selections::new(carets, 0));
        document
    }

    /// The text with the carets and selections marked.
    pub(crate) fn show(document: &Document) -> String {
        let mut chars: Vec<char> = document.buffer().text().chars().collect();
        for selection in document.selections().as_slice().iter().rev() {
            if selection.is_empty() {
                chars.insert(selection.head, '|');
            } else {
                chars.insert(selection.end(), '»');
                chars.insert(selection.start(), '«');
            }
        }
        chars.into_iter().collect()
    }

    /// Runs an action, checks the result and that one undo restores the start.
    fn check(before: &str, action: impl Fn(&mut Document) -> Result<(), EditError>, after: &str) {
        let mut document = doc(before);
        action(&mut document).unwrap();
        assert_eq!(show(&document), after, "from {before:?}");
        if document.history().can_undo() {
            document.undo().unwrap();
            assert_eq!(show(&document), before, "undo of {before:?}");
            document.redo().unwrap();
            assert_eq!(show(&document), after, "redo of {before:?}");
        }
    }

    #[test]
    fn delete_lines() {
        let delete = Document::delete_lines;
        check("one\nt|wo\nthree", delete, "one\nt|hree");
        check("one\ntwo\nth|ree", delete, "one\ntw|o");
        check("on|e", delete, "|");
        check("a|a\nbb\nc|c\ndd", delete, "b|b\nd|d");
        check("«aa\n»bb", delete, "|bb");
        check("aa\n«bb\ncc»\ndd", delete, "aa\ndd|");
    }

    #[test]
    fn duplicate() {
        let duplicate = Document::duplicate;
        check("a|b\ncd", duplicate, "ab\na|b\ncd");
        check("ab\nc|d", duplicate, "ab\ncd\nc|d");
        check("x «foo» y", duplicate, "x foo«foo» y");
        check("a|b|", duplicate, "ab\na|b|");
        check("a|a\nb|b", duplicate, "aa\na|a\nbb\nb|b");
        check("a\r\n|b", duplicate, "a\r\nb\r\n|b");
    }

    #[test]
    fn move_lines() {
        let up = |d: &mut Document| d.move_lines(false);
        let down = |d: &mut Document| d.move_lines(true);
        check("a\nb|b\nc", up, "b|b\na\nc");
        check("a\nb|b\nc", down, "a\nc\nb|b");
        check("|a\nb", up, "|a\nb");
        check("a\n|b", down, "a\n|b");
        check("a\n«b\nc\n»d", down, "a\nd\n«b\nc»");
        check("a\n«b\n»c\nd", down, "a\nc\n«b\n»d");
        check("a|\nb\nc|\nd", down, "b\na|\nd\nc|");
        check("a\r\nb|", up, "b|\r\na");
    }

    #[test]
    fn carets_move_even_if_the_text_stays_the_same() {
        let mut document = doc("a
|

b");
        document.move_lines(true).unwrap();
        assert_eq!(
            show(&document),
            "a

|
b"
        );
        assert!(!document.history().can_undo());
    }

    #[test]
    fn swap_line_blocks_keeps_the_gap() {
        let swap = |d: &mut Document| {
            d.swap_line_blocks(
                LineBlock { first: 0, last: 1 },
                LineBlock { first: 3, last: 3 },
            )
        };
        check("a|\nb\n\nc\nd", swap, "c\n\na|\nb\nd");
    }

    #[test]
    fn join_lines() {
        let join = Document::join_lines;
        check("a|b  \n    cd\nef", join, "ab| cd\nef");
        check("$a|\n    ->b();", join, "$a|->b();");
        check("f(|\n  $x\n);", join, "f(|$x\n);");
        check("// on|e\n// two", join, "// one| two");
        check("«a\n  b\n\nc»\nd", join, "a b| c\nd");
        check("a\n|b", join, "a\n|b");
        check("a|\nb\nc|\nd", join, "a| b\nc| d");
    }

    #[test]
    fn split_and_new_line() {
        check("    ab|cd", Document::split_line, "    ab|\n    cd");
        check("a|b|", Document::split_line, "a|\nb|\n");
        let new_line = |d: &mut Document| d.start_new_line("    ");
        check("  a|b\ncd", new_line, "  ab\n  |\ncd");
        check("if (x) {|\n}", new_line, "if (x) {\n    |\n}");
        check("a|a\nbb|", new_line, "aa\n|\nbb\n|");
    }

    #[test]
    fn toggle_case() {
        let toggle = Document::toggle_case;
        check("fo|o bar", toggle, "«FOO» bar");
        check("«FOO» bar", toggle, "«foo» bar");
        check("«Straße»", toggle, "«STRASSE»");
        check("a | b", toggle, "a | b");
    }
}
