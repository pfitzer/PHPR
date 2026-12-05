//! Multiple carets: adding and removing them, column selections, the occurrences of a text and
//! pasting at several carets. See `docs/parity/multiple-carets.md`.

use crate::history::EditKind;
use crate::layout::char_at_visual_column;
use crate::lines::lines_of;
use crate::{Document, EditError, Selection, Selections, normalize_line_endings};

/// A place in the text grid: the line and the visual column, which may be behind the line end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridPoint {
    /// The line, from 0.
    pub line: usize,
    /// The column with tabs expanded, from 0.
    pub column: usize,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Document {
    /// Removes the caret or selection at `offset` if it is not the only one, else adds a caret
    /// there.
    pub fn toggle_caret_at(&mut self, offset: usize) {
        let selections = self.selections();
        let hit = selections.iter().position(|s| {
            if s.is_empty() {
                s.head == offset
            } else {
                s.start() <= offset && offset <= s.end()
            }
        });
        let mut items = selections.as_slice().to_vec();
        match hit {
            Some(index) if items.len() > 1 => {
                items.remove(index);
                let primary = selections.primary_index();
                let primary = primary.saturating_sub(usize::from(primary > index));
                self.set_selections(Selections::new(items, primary));
            }
            Some(_) => {}
            None => {
                let mut selections = selections.clone();
                selections.add(Selection::caret(offset));
                self.set_selections(selections);
            }
        }
    }

    /// Selects the rectangle between two points, one selection per line; lines that end before
    /// the rectangle get a caret at their end. With `keep`, those selections stay as well.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn select_column(
        &mut self,
        anchor: GridPoint,
        head: GridPoint,
        keep: Option<&Selections>,
    ) -> Result<(), EditError> {
        let buffer = self.buffer();
        let last_line = buffer.len_lines().saturating_sub(1);
        let (from, to) = (anchor.line.min(last_line), head.line.min(last_line));
        let mut items = keep.map_or_else(Vec::new, |s| s.as_slice().to_vec());
        let mut primary = items.len();
        for (index, line) in (from.min(to)..=from.max(to)).enumerate() {
            let text = buffer.line_text(line)?;
            let start = buffer.line_start(line)?;
            let offset = |column: usize| {
                #[allow(clippy::cast_precision_loss, reason = "columns are small")]
                let column = column as f32;
                start + char_at_visual_column(&text, column, self.tab_width())
            };
            if line == to {
                primary = items.len().max(index);
            }
            items.push(Selection::new(offset(anchor.column), offset(head.column)));
        }
        self.set_selections(Selections::new(items, primary));
        Ok(())
    }

    /// A caret at the end of every selected line (`Add Carets to Ends of Selected Lines`).
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn add_carets_to_line_ends(&mut self) -> Result<(), EditError> {
        let buffer = self.buffer();
        let mut carets = Vec::new();
        for &selection in self.selections().iter() {
            let block = lines_of(buffer, selection)?;
            for line in block.first..=block.last {
                carets.push(buffer.line_range(line)?.end);
            }
        }
        self.set_selections(Selections::carets(carets));
        Ok(())
    }

    /// Collapses to one plain caret: first drops the additional carets, then the selection.
    /// Returns whether anything changed.
    pub fn escape(&mut self) -> bool {
        let primary = self.selections().primary();
        if self.selections().len() > 1 {
            self.set_selections(Selections::single(primary));
        } else if !primary.is_empty() {
            self.set_selections(Selections::caret(primary.head));
        } else {
            return false;
        }
        true
    }

    /// The word around or in front of `offset`.
    fn word_around(&self, offset: usize) -> Option<Selection> {
        let buffer = self.buffer();
        let word = |at: usize| buffer.char_at(at).is_some_and(is_word);
        let (mut from, mut to) = (offset, offset);
        while from > 0 && word(from - 1) {
            from -= 1;
        }
        while word(to) {
            to += 1;
        }
        (from < to).then(|| Selection::new(from, to))
    }

    /// Where `needle` occurs, as char offsets; with `whole_words` only where it is not part of a
    /// longer word.
    fn occurrences(&self, needle: &str, whole_words: bool) -> Vec<Selection> {
        let buffer = self.buffer();
        let text = buffer.text();
        let length = needle.chars().count();
        if length == 0 {
            return Vec::new();
        }
        text.match_indices(needle)
            .map(|(byte, _)| {
                let start = buffer.byte_to_char(byte);
                Selection::new(start, start + length)
            })
            .filter(|found| {
                !whole_words
                    || (!found
                        .start()
                        .checked_sub(1)
                        .and_then(|at| buffer.char_at(at))
                        .is_some_and(is_word)
                        && !buffer.char_at(found.end()).is_some_and(is_word))
            })
            .collect()
    }

    /// Selects the words at the carets that have no selection. Returns whether there was one.
    fn select_words_at_carets(&mut self) -> bool {
        let mut changed = false;
        let items = self
            .selections()
            .iter()
            .map(
                |&s| match self.word_around(s.head).filter(|_| s.is_empty()) {
                    Some(word) => {
                        changed = true;
                        word
                    }
                    None => s,
                },
            )
            .collect();
        if changed {
            let primary = self.selections().primary_index();
            self.set_selections(Selections::new(items, primary));
            self.whole_words = true;
        }
        changed
    }

    /// `Add Selection for Next Occurrence`: selects the word at the caret, then one more
    /// occurrence of the selected text with every call. A search that started with a word at a
    /// caret finds whole words only.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn select_next_occurrence(&mut self) -> Result<(), EditError> {
        if self.select_words_at_carets() {
            return Ok(());
        }
        let primary = self.selections().primary();
        if primary.is_empty() {
            return Ok(());
        }
        let needle = self.buffer().slice(primary.range())?;
        let found = self.occurrences(&needle, self.whole_words);
        let free = |candidate: &&Selection| {
            self.selections()
                .iter()
                .all(|s| candidate.end() <= s.start() || candidate.start() >= s.end())
        };
        // Behind the last added one, else from the start of the text.
        let next = found
            .iter()
            .filter(|c| c.start() >= primary.end())
            .find(free)
            .or_else(|| found.iter().find(free))
            .copied();
        let Some(next) = next else {
            return Ok(());
        };
        let (whole_words, mut added) = (self.whole_words, std::mem::take(&mut self.added));
        let mut selections = self.selections().clone();
        selections.add(next);
        added.push((primary, next));
        self.set_selections(selections);
        (self.whole_words, self.added) = (whole_words, added);
        Ok(())
    }

    /// `Unselect Occurrence`: drops the occurrence added last, or the only selection.
    pub fn unselect_occurrence(&mut self) {
        let (whole_words, mut added) = (self.whole_words, std::mem::take(&mut self.added));
        match added.pop() {
            Some((previous, last)) => {
                let items: Vec<Selection> = self
                    .selections()
                    .iter()
                    .copied()
                    .filter(|&s| s != last)
                    .collect();
                let primary = items.iter().position(|&s| s == previous).unwrap_or(0);
                self.set_selections(Selections::new(items, primary));
                (self.whole_words, self.added) = (whole_words, added);
            }
            None => {
                self.escape();
            }
        }
    }

    /// `Select All Occurrences` of the selection, or of the word at the caret.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn select_all_occurrences(&mut self) -> Result<(), EditError> {
        self.select_words_at_carets();
        let primary = self.selections().primary();
        if primary.is_empty() {
            return Ok(());
        }
        let needle = self.buffer().slice(primary.range())?;
        let found = self.occurrences(&needle, self.whole_words);
        let index = found
            .iter()
            .position(|s| s.start() == primary.start())
            .unwrap_or(0);
        if !found.is_empty() {
            self.set_selections(Selections::new(found, index));
        }
        Ok(())
    }

    /// Pastes whole lines: above the line of a single caret, which keeps its place in the text.
    /// With a selection or several carets they are pasted like any text.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn paste_lines(&mut self, text: &str) -> Result<(), EditError> {
        let selection = self.selections().primary();
        if self.selections().len() > 1 || !selection.is_empty() {
            return self.paste(text);
        }
        let buffer = self.buffer();
        let ending = buffer.line_ending();
        let mut text = normalize_line_endings(text, ending).into_owned();
        if !text.ends_with(ending.as_str()) {
            text.push_str(ending.as_str());
        }
        let line = buffer.offset_to_position(selection.head)?.line;
        let start = buffer.line_start(line)?;
        let caret = selection.head + text.chars().count();
        self.apply_replacements(vec![(start..start, text)], EditKind::Other, |_| {
            Selections::caret(caret)
        })
    }

    /// Pastes `text`. If it has as many lines as there are carets, each caret gets its line;
    /// else each gets the whole text.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn paste(&mut self, text: &str) -> Result<(), EditError> {
        let carets = self.selections().len();
        let normalized = normalize_line_endings(text, crate::LineEnding::Lf);
        let lines: Vec<&str> = normalized
            .strip_suffix('\n')
            .unwrap_or(&normalized)
            .split('\n')
            .collect();
        if carets < 2 || lines.len() != carets {
            return self.insert_text(text);
        }
        let edits = self
            .selections()
            .iter()
            .zip(lines)
            .map(|(s, line)| (s.range(), line.to_owned()))
            .collect();
        self.replace_ranges(edits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lines::tests::{doc, show};

    #[test]
    fn toggles_carets() {
        let mut document = doc("ab|c");
        document.toggle_caret_at(0);
        assert_eq!(show(&document), "|ab|c");
        document.toggle_caret_at(2);
        assert_eq!(show(&document), "|abc");
        // The only caret stays.
        document.toggle_caret_at(0);
        assert_eq!(show(&document), "|abc");
        let mut document = doc("«ab»c|");
        document.toggle_caret_at(1);
        assert_eq!(show(&document), "abc|");
    }

    fn point(line: usize, column: usize) -> GridPoint {
        GridPoint { line, column }
    }

    #[test]
    fn selects_columns_clamped_to_the_lines() {
        let mut document = doc("|abcd\nx\n\tcd");
        document
            .select_column(point(0, 1), point(2, 5), None)
            .unwrap();
        assert_eq!(show(&document), "a«bcd»\nx|\n«\tc»d");
        assert_eq!(document.selections().primary(), Selection::new(7, 9));
        // Upwards, keeping what is there.
        let mut document = doc("ab\ncd\n|ef");
        let keep = document.selections().clone();
        document
            .select_column(point(1, 1), point(0, 1), Some(&keep))
            .unwrap();
        assert_eq!(show(&document), "a|b\nc|d\n|ef");
        assert_eq!(document.selections().primary(), Selection::caret(1));
    }

    #[test]
    fn carets_at_line_ends_and_escape() {
        let mut document = doc("«aa\nb\nccc»");
        document.add_carets_to_line_ends().unwrap();
        assert_eq!(show(&document), "aa|\nb|\nccc|");
        assert!(document.escape());
        assert_eq!(show(&document), "aa\nb\nccc|");
        assert!(!document.escape());
    }

    #[test]
    fn selects_occurrences_one_by_one() {
        let mut document = doc("$id = $ids + $i|d + ID;");
        document.select_next_occurrence().unwrap();
        assert_eq!(show(&document), "$id = $ids + $«id» + ID;");
        // Whole words, wrapping around; `$ids` and `ID` do not count.
        document.select_next_occurrence().unwrap();
        assert_eq!(show(&document), "$«id» = $ids + $«id» + ID;");
        document.select_next_occurrence().unwrap();
        assert_eq!(show(&document), "$«id» = $ids + $«id» + ID;");
        document.unselect_occurrence();
        assert_eq!(show(&document), "$id = $ids + $«id» + ID;");
        document.unselect_occurrence();
        assert_eq!(show(&document), "$id = $ids + $id| + ID;");
    }

    #[test]
    fn a_selected_text_is_found_inside_words() {
        let mut document = doc("«id» ids");
        document.select_next_occurrence().unwrap();
        assert_eq!(show(&document), "«id» «id»s");
        let mut document = doc("a| aa a");
        document.select_all_occurrences().unwrap();
        assert_eq!(show(&document), "«a» aa «a»");
    }

    #[test]
    fn pastes_whole_lines_above_the_caret_line() {
        let paste = |before: &str, text: &str| {
            let mut document = doc(before);
            document.paste_lines(text).unwrap();
            show(&document)
        };
        assert_eq!(paste("aa\nb|b", "x\r\n"), "aa\nx\nb|b");
        assert_eq!(paste("a|", "x"), "x\na|");
        assert_eq!(paste("a\r\n|", "x\ny\n"), "a\r\nx\r\ny\r\n|");
        assert_eq!(paste("«a»b", "x\n"), "x\n|b");
    }

    #[test]
    fn pastes_several_megabytes() {
        let text = "$value = 'ünïcode';\r\n".repeat(200_000);
        let mut document = Document::from_text("<?php\n");
        document.set_selections(Selections::caret(6));
        document.paste(&text).unwrap();
        assert_eq!(document.buffer().len_lines(), 200_002);
        assert!(!document.buffer().text().contains('\r'));
        document.undo().unwrap();
        assert_eq!(document.buffer().text(), "<?php\n");
    }

    #[test]
    fn pastes_one_line_per_caret() {
        let paste = |before: &str, text: &str| {
            let mut document = doc(before);
            document.paste(text).unwrap();
            show(&document)
        };
        assert_eq!(paste("a|\nb|", "1\r\n2\n"), "a1|\nb2|");
        assert_eq!(paste("a|\nb|", "x"), "ax|\nbx|");
        assert_eq!(paste("|", "1\n2"), "1\n2|");
    }
}
