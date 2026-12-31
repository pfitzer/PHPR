//! Smart typing: paired brackets and quotes, smart Enter and Backspace, indenting with Tab.
//!
//! What a language wants is described by its [`Rules`]; HTML and others add theirs there. The
//! text is scanned for strings, comments and brackets, not parsed. See
//! `docs/parity/smart-typing.md`.

use std::ops::Range;

use crate::comment::{CommentLanguage, Context, Scan, scan};
use crate::doc_comment::DocEnter;
use crate::history::EditKind;
use crate::lines::{lines_of, merge};
use crate::{Buffer, Document, EditError, Selection, Selections, visual_column};

/// How code is indented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndentStyle {
    /// Columns of one indentation level.
    pub indent_size: usize,
    /// Indent with tab characters instead of spaces.
    pub use_tab: bool,
}

impl Default for IndentStyle {
    /// PSR-12: four spaces.
    fn default() -> Self {
        Self {
            indent_size: 4,
            use_tab: false,
        }
    }
}

impl IndentStyle {
    /// The text of one level.
    #[must_use]
    pub fn unit(&self) -> String {
        if self.use_tab {
            "\t".to_owned()
        } else {
            " ".repeat(self.indent_size.max(1))
        }
    }
}

/// What a language does while typing.
struct Rules {
    /// Brackets that are closed automatically and open an indentation level.
    brackets: &'static [(char, char)],
    /// Quotes that are closed automatically.
    quotes: &'static [char],
    /// Whether `case x:` and `default:` open an indentation level.
    case_labels: bool,
}

const BRACKETS: &[(char, char)] = &[('(', ')'), ('[', ']'), ('{', '}')];

fn rules(language: CommentLanguage) -> Option<Rules> {
    let (quotes, case_labels): (&[char], bool) = match language {
        CommentLanguage::Php | CommentLanguage::CStyle => (&['\'', '"', '`'], true),
        CommentLanguage::Css => (&['\'', '"'], false),
        CommentLanguage::Html | CommentLanguage::Hash => return None,
    };
    Some(Rules {
        brackets: BRACKETS,
        quotes,
        case_labels,
    })
}

impl Rules {
    fn closer(&self, open: char) -> Option<char> {
        self.brackets.iter().find(|p| p.0 == open).map(|p| p.1)
    }

    fn opener(&self, close: char) -> Option<char> {
        self.brackets.iter().find(|p| p.1 == close).map(|p| p.0)
    }
}

/// The scanned text.
struct Source {
    chars: Vec<char>,
    scan: Scan,
}

impl Source {
    fn new(buffer: &Buffer, language: CommentLanguage) -> Self {
        let chars: Vec<char> = buffer.text().chars().collect();
        let scan = scan(&chars, language);
        Self { chars, scan }
    }

    /// The opening bracket in front of `at` that the `close` typed there would match.
    fn matching_opener(&self, at: usize, open: char, close: char) -> Option<usize> {
        let mut depth = 0usize;
        for index in (0..at).rev() {
            let c = self.chars[index];
            if (c != open && c != close) || !self.scan.is_code(index) {
                continue;
            }
            if c == close {
                depth += 1;
            } else if depth == 0 {
                return Some(index);
            } else {
                depth -= 1;
            }
        }
        None
    }

    /// Whether every `open` has its `close`, so that a typed `close` would be one too many.
    fn balanced(&self, open: char, close: char) -> bool {
        let (mut opened, mut closed) = (0usize, 0usize);
        for (index, &c) in self.chars.iter().enumerate() {
            if (c == open || c == close) && self.scan.is_code(index) {
                if c == open {
                    opened += 1;
                } else {
                    closed += 1;
                }
            }
        }
        closed >= opened
    }
}

/// The indentation of the line that contains `offset`.
fn indentation_at(buffer: &Buffer, offset: usize) -> Result<String, EditError> {
    let line = buffer.offset_to_position(offset)?.line;
    Ok(buffer
        .line_text(line)?
        .chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .collect())
}

/// Whether the pair may be inserted in front of this char.
fn may_close_before(next: Option<char>) -> bool {
    next.is_none_or(|c| c.is_whitespace() || matches!(c, ')' | ']' | '}' | ',' | ';' | ':'))
}

/// One caret's part of an action: what to replace and where the selection ends up, relative to
/// the start of the replaced range.
pub(crate) struct Step {
    pub(crate) range: Range<usize>,
    pub(crate) text: String,
    pub(crate) anchor: usize,
    pub(crate) head: usize,
}

impl Step {
    fn insert(selection: Selection, text: impl Into<String>, caret: usize) -> Self {
        Self {
            range: selection.range(),
            text: text.into(),
            anchor: caret,
            head: caret,
        }
    }
}

impl Document {
    /// Applies one step per selection as one undo step. Returns `false`, having done nothing, if
    /// the steps overlap.
    fn apply_steps(&mut self, steps: Vec<Step>) -> Result<bool, EditError> {
        let mut edits = Vec::new();
        let mut items = Vec::new();
        let (mut removed, mut inserted, mut end) = (0, 0, 0);
        for step in steps {
            if step.range.start < end {
                return Ok(false);
            }
            end = step.range.end;
            let start = step.range.start - removed + inserted;
            items.push(Selection::new(start + step.anchor, start + step.head));
            removed += step.range.len();
            inserted += step.text.chars().count();
            if !step.range.is_empty() || !step.text.is_empty() {
                edits.push((step.range, step.text));
            }
        }
        let after = Selections::new(items, self.selections().primary_index());
        self.apply_replacements(edits, EditKind::Other, |_| after)?;
        Ok(true)
    }

    /// A typed character: closes brackets and quotes, types over a closing one, surrounds a
    /// selection and puts a closing bracket on its own line at the level of its opener.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn type_char(&mut self, c: char, language: CommentLanguage) -> Result<(), EditError> {
        let mut typed = [0; 4];
        let typed: &str = c.encode_utf8(&mut typed);
        let Some(rules) = rules(language) else {
            return self.insert_text(typed);
        };
        let quote = rules.quotes.contains(&c);
        let closer = rules.closer(c);
        let opener = rules.opener(c);
        if !quote && closer.is_none() && opener.is_none() {
            return self.insert_text(typed);
        }
        let buffer = self.buffer();
        let source = Source::new(buffer, language);
        let mut steps = Vec::new();
        let mut special = false;
        for &selection in self.selections().iter() {
            let at = selection.start();
            let context = source.scan.context(at);
            let next = source.chars.get(selection.end()).copied();
            let previous = at.checked_sub(1).and_then(|i| source.chars.get(i).copied());
            let pair = if quote { Some(c) } else { closer };
            let backslashes = source.chars[..at]
                .iter()
                .rev()
                .take_while(|&&c| c == '\\')
                .count();
            let escaped = quote && backslashes % 2 == 1;
            let plain = || Step::insert(selection, typed, 1);
            let step = if context == Context::Markup {
                plain()
            } else if !selection.is_empty() {
                match pair.filter(|_| context == Context::Code) {
                    Some(close) => {
                        let inner = buffer.slice(selection.range())?;
                        let length = inner.chars().count();
                        let (anchor, head) = if selection.is_reversed() {
                            (1 + length, 1)
                        } else {
                            (1, 1 + length)
                        };
                        Step {
                            range: selection.range(),
                            text: format!("{c}{inner}{close}"),
                            anchor,
                            head,
                        }
                    }
                    None => plain(),
                }
            } else if next == Some(c)
                && !escaped
                && ((quote && context == Context::String(c))
                    || (context == Context::Code
                        && opener.is_some_and(|open| source.balanced(open, c))))
            {
                Step {
                    range: at..at,
                    text: String::new(),
                    anchor: 1,
                    head: 1,
                }
            } else if context != Context::Code {
                plain()
            } else if let Some(open) = opener {
                let line_start = buffer.line_start(buffer.offset_to_position(at)?.line)?;
                let blank = (line_start..at).all(|i| matches!(source.chars[i], ' ' | '\t'));
                match source.matching_opener(at, open, c).filter(|_| blank) {
                    Some(found) => {
                        let text = format!("{}{c}", indentation_at(buffer, found)?);
                        let caret = text.chars().count();
                        Step {
                            range: line_start..at,
                            text,
                            anchor: caret,
                            head: caret,
                        }
                    }
                    None => plain(),
                }
            } else if let Some(close) = pair
                && may_close_before(next)
                && !(quote && previous.is_some_and(|p| p.is_alphanumeric() || p == '_' || p == c))
            {
                Step::insert(selection, format!("{c}{close}"), 1)
            } else {
                plain()
            };
            special |= step.text != typed || step.range != selection.range();
            steps.push(step);
        }
        // Plain typing stays plain, so that a word is one undo step.
        if special && self.apply_steps(steps)? {
            return Ok(());
        }
        self.insert_text(typed)
    }

    /// `Enter`: the new line is indented like the current one, one level deeper behind an open
    /// bracket. Between a pair of brackets the closing one gets a line of its own.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn smart_enter(
        &mut self,
        language: CommentLanguage,
        style: IndentStyle,
    ) -> Result<(), EditError> {
        self.smart_enter_with_tags(language, style, |_| None)
    }

    /// [`Document::smart_enter`] that fills a new PHPDoc block: `tags` gets the PHP code of the
    /// declaration behind `/**` (of a class only its header) and gives the tag lines, or `None`
    /// if it is no declaration.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn smart_enter_with_tags(
        &mut self,
        language: CommentLanguage,
        style: IndentStyle,
        tags: impl Fn(&str) -> Option<Vec<String>>,
    ) -> Result<(), EditError> {
        let buffer = self.buffer();
        let ending = buffer.line_ending().as_str();
        let rules = rules(language);
        let source = Source::new(buffer, language);
        let doc = DocEnter::new(&source.chars, &source.scan, language, ending);
        // Several carets behind `/**` would see each other's open comment.
        let several = self.selections().len() > 1;
        let simple = several && self.selections().iter().any(|s| doc.opens_block(s.range()));
        let mut steps = Vec::new();
        for &selection in self.selections().iter() {
            if !simple && let Some(step) = doc.step(selection.range(), &tags) {
                steps.push(step);
                continue;
            }
            let at = selection.start();
            let position = buffer.offset_to_position(at)?;
            let line_start = buffer.line_start(position.line)?;
            let mut end = selection.end();
            // Blanks behind the caret would add to the indentation.
            while matches!(source.chars.get(end), Some(' ' | '\t')) {
                end += 1;
            }
            let next = source.chars.get(end).copied();
            let before: String = source.chars[line_start..at].iter().collect();
            let base: String = before
                .chars()
                .take_while(|c| matches!(c, ' ' | '\t'))
                .collect();
            let mut indent = base.clone();
            let mut closing_line = None;
            if let Some(rules) = &rules {
                // The brackets this line opens and leaves open.
                let mut open = Vec::new();
                for index in line_start..at {
                    let c = source.chars[index];
                    if !source.scan.is_code(index) {
                        continue;
                    }
                    if rules.closer(c).is_some() {
                        open.push(c);
                    } else if rules.opener(c).is_some() {
                        open.pop();
                    }
                }
                let trimmed = before.trim();
                let label = rules.case_labels
                    && trimmed.ends_with(':')
                    && (trimmed.starts_with("case ") || trimmed == "default:");
                if let Some(&last) = open.last() {
                    indent.push_str(&style.unit());
                    if next == rules.closer(last) {
                        closing_line = Some(base.clone());
                    }
                } else if label {
                    indent.push_str(&style.unit());
                } else if trimmed.starts_with("->") && trimmed.ends_with(';') {
                    // The end of a method chain: back to the line the statement starts on.
                    let mut line = position.line;
                    while line > 0 && buffer.line_text(line)?.trim_start().starts_with("->") {
                        line -= 1;
                    }
                    indent = indentation_at(buffer, buffer.line_start(line)?)?;
                } else if let Some(close) = next
                    && let Some(opening) = rules.opener(close)
                    && let Some(found) = source.matching_opener(at, opening, close)
                {
                    indent = indentation_at(buffer, found)?;
                }
            }
            let mut text = format!("{ending}{indent}");
            let caret = text.chars().count();
            if let Some(closing) = closing_line {
                text.push_str(ending);
                text.push_str(&closing);
            }
            steps.push(Step {
                range: at..end,
                text,
                anchor: caret,
                head: caret,
            });
        }
        if self.apply_steps(steps)? {
            return Ok(());
        }
        self.insert_newline()
    }

    /// `Backspace`: removes an empty pair as a whole and, in the indentation, goes back to the
    /// previous indentation level.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn smart_backspace(
        &mut self,
        language: CommentLanguage,
        style: IndentStyle,
    ) -> Result<(), EditError> {
        if self.selections().has_selection() {
            return self.delete_backward();
        }
        let buffer = self.buffer();
        let rules = rules(language);
        // Scanned only if a caret sits behind an opening bracket or quote.
        let mut source = None;
        let mut steps = Vec::new();
        let mut special = false;
        for &selection in self.selections().iter() {
            let at = selection.head;
            let previous = at.checked_sub(1).and_then(|i| buffer.char_at(i));
            let next = buffer.char_at(at);
            let remove = |range: Range<usize>| Step {
                range,
                text: String::new(),
                anchor: 0,
                head: 0,
            };
            let pair = rules.as_ref().is_some_and(|rules| {
                previous.is_some_and(|p| {
                    rules.closer(p).is_some() && rules.closer(p) == next
                        || rules.quotes.contains(&p) && next == Some(p)
                })
            });
            if pair && let Some(open) = previous {
                let source = source.get_or_insert_with(|| Source::new(buffer, language));
                let fits = if next == Some(open) {
                    source.scan.context(at) == Context::String(open)
                        && source.scan.context(at - 1) == Context::Code
                } else {
                    source.scan.context(at) == Context::Code
                };
                if fits {
                    steps.push(remove(at - 1..at + 1));
                    special = true;
                    continue;
                }
            }
            let line_start = buffer.line_start(buffer.offset_to_position(at)?.line)?;
            let before = buffer.slice(line_start..at)?;
            if before.len() > 1 && before.chars().all(|c| c == ' ') {
                let size = style.indent_size.max(1);
                let keep = (before.len() - 1) / size * size;
                steps.push(remove(line_start + keep..at));
                special = true;
                continue;
            }
            // A `\r\n` pair counts as one char.
            let mut start = at.saturating_sub(1);
            if previous == Some('\n') && start > 0 && buffer.char_at(start - 1) == Some('\r') {
                start -= 1;
            }
            steps.push(remove(start..at));
        }
        if special && self.apply_steps(steps)? {
            return Ok(());
        }
        self.delete_backward()
    }

    /// `Tab`: indents the selected lines, or inserts blanks up to the next indentation level at
    /// each caret.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn tab(&mut self, style: IndentStyle) -> Result<(), EditError> {
        if self.selections().has_selection() {
            return self.indent_lines(style);
        }
        let buffer = self.buffer();
        let size = style.indent_size.max(1);
        let mut steps = Vec::new();
        for &selection in self.selections().iter() {
            let position = buffer.offset_to_position(selection.head)?;
            let line = buffer.line_text(position.line)?;
            let text = if style.use_tab {
                "\t".to_owned()
            } else {
                let column = visual_column(&line, position.column, self.tab_width());
                " ".repeat(size - column % size)
            };
            let caret = text.chars().count();
            steps.push(Step::insert(selection, text, caret));
        }
        self.apply_steps(steps)?;
        Ok(())
    }

    /// Indents every touched line that is not blank by one level.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn indent_lines(&mut self, style: IndentStyle) -> Result<(), EditError> {
        self.change_indentation(|line| (!line.trim().is_empty()).then(|| (0, style.unit())))
    }

    /// `Unindent Line or Selection`: removes up to one level from every touched line.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn unindent_lines(&mut self, style: IndentStyle) -> Result<(), EditError> {
        let size = style.indent_size.max(1);
        self.change_indentation(|line| {
            let remove = if line.starts_with('\t') {
                1
            } else {
                line.chars().take(size).take_while(|&c| c == ' ').count()
            };
            (remove > 0).then(|| (remove, String::new()))
        })
    }

    /// Replaces the start of every touched line: `change` gives how many chars to drop and what
    /// to put there. Carets and selections stay with their text.
    fn change_indentation(
        &mut self,
        change: impl Fn(&str) -> Option<(usize, String)>,
    ) -> Result<(), EditError> {
        let buffer = self.buffer();
        let blocks = self
            .selections()
            .iter()
            .map(|&s| lines_of(buffer, s))
            .collect::<Result<_, _>>()?;
        let mut edits = Vec::new();
        for block in merge(blocks, true) {
            for line in block.first..=block.last {
                if let Some((remove, text)) = change(&buffer.line_text(line)?) {
                    let start = buffer.line_start(line)?;
                    edits.push((start..start + remove, text));
                }
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let map = |offset: usize, keep_at_start: bool| {
            let (mut removed, mut inserted) = (0, 0);
            for (range, text) in &edits {
                if range.start > offset || (range.start == offset && keep_at_start) {
                    break;
                }
                if range.end > offset {
                    return range.start - removed + inserted + text.len();
                }
                removed += range.len();
                inserted += text.len();
            }
            offset - removed + inserted
        };
        // The start of a selection in the first column stays there.
        let items = self
            .selections()
            .iter()
            .map(|s| {
                let keep = |offset| !s.is_empty() && offset == s.start();
                Selection::new(map(s.anchor, keep(s.anchor)), map(s.head, keep(s.head)))
            })
            .collect();
        let after = Selections::new(items, self.selections().primary_index());
        self.apply_replacements(edits, EditKind::Other, |_| after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lines::tests::{doc, show};
    use CommentLanguage::{Html, Php};

    fn typed(before: &str, keys: &str) -> String {
        let mut document = doc(before);
        for c in keys.chars() {
            document.type_char(c, Php).unwrap();
        }
        show(&document)
    }

    fn run(before: &str, action: impl Fn(&mut Document) -> Result<(), EditError>) -> String {
        let mut document = doc(before);
        action(&mut document).unwrap();
        let after = show(&document);
        if document.history().can_undo() {
            document.undo().unwrap();
            assert_eq!(show(&document), before, "one undo step");
        }
        after
    }

    fn enter(before: &str) -> String {
        run(before, |d| d.smart_enter(Php, IndentStyle::default()))
    }

    fn backspace(before: &str) -> String {
        run(before, |d| d.smart_backspace(Php, IndentStyle::default()))
    }

    #[test]
    fn closes_brackets_and_quotes() {
        assert_eq!(typed("<?php\n|", "("), "<?php\n(|)");
        assert_eq!(typed("<?php\nfoo|;", "(["), "<?php\nfoo([|]);");
        assert_eq!(typed("<?php\n$a = |;", "'"), "<?php\n$a = '|';");
        // Not in front of a word, behind a word, in a string, a comment or the markup.
        assert_eq!(typed("<?php\n|$a", "("), "<?php\n(|$a");
        assert_eq!(typed("<?php\ndon|", "'"), "<?php\ndon'|");
        assert_eq!(typed("<?php\n'a |'", "("), "<?php\n'a (|'");
        assert_eq!(typed("<?php\n// it |", "'"), "<?php\n// it '|");
        assert_eq!(typed("<p>|</p>", "\""), "<p>\"|</p>");
        let mut document = doc("a |");
        document.type_char('(', Html).unwrap();
        assert_eq!(show(&document), "a (|");
    }

    #[test]
    fn types_over_the_closing_character() {
        assert_eq!(typed("<?php\n|", "()"), "<?php\n()|");
        assert_eq!(typed("<?php\n|", "'a'"), "<?php\n'a'|");
        assert_eq!(typed("<?php\nfoo(bar(1|)", ")"), "<?php\nfoo(bar(1)|)");
        // A quote of the other kind is just text.
        assert_eq!(typed("<?php\n\"|\"", "'"), "<?php\n\"'|\"");
    }

    #[test]
    fn an_escaped_quote_is_typed() {
        // `\u{5c}` is a backslash.
        assert_eq!(typed("<?php\n'a\u{5c}|'", "'"), "<?php\n'a\u{5c}'|'");
        assert_eq!(
            typed("<?php\n'a\u{5c}\u{5c}|'", "'"),
            "<?php\n'a\u{5c}\u{5c}'|"
        );
    }

    #[test]
    fn surrounds_a_selection() {
        assert_eq!(typed("<?php\n«$a» + 1", "("), "<?php\n(«$a») + 1");
        assert_eq!(typed("<?php\n«ab» «cd»", "'"), "<?php\n'«ab»' '«cd»'");
    }

    #[test]
    fn a_closing_brace_moves_to_the_level_of_its_opener() {
        assert_eq!(
            typed("<?php\n  if (1) {\n      |", "}"),
            "<?php\n  if (1) {\n  }|"
        );
    }

    #[test]
    fn plain_typing_stays_one_undo_step() {
        let mut document = doc("<?php\n|");
        for c in "abc".chars() {
            document.type_char(c, Php).unwrap();
        }
        document.undo().unwrap();
        assert_eq!(show(&document), "<?php\n|");
    }

    #[test]
    fn enter_indents() {
        assert_eq!(enter("<?php\nif (1) {|}"), "<?php\nif (1) {\n    |\n}");
        assert_eq!(
            enter("<?php\n  $a = [|];"),
            "<?php\n  $a = [\n      |\n  ];"
        );
        assert_eq!(enter("<?php\nfoo($a,| $b"), "<?php\nfoo($a,\n    |$b");
        assert_eq!(enter("<?php\n    $a;|"), "<?php\n    $a;\n    |");
        assert_eq!(enter("<?php\ncase 1:|"), "<?php\ncase 1:\n    |");
        assert_eq!(enter("<?php\n// {|"), "<?php\n// {\n|");
        assert_eq!(enter("<?php\n$s = '{';|"), "<?php\n$s = '{';\n|");
        assert_eq!(enter("<?php\n$a\n    ->b();|"), "<?php\n$a\n    ->b();\n|");
        assert_eq!(enter("<?php\n{\n    a(); |}"), "<?php\n{\n    a(); \n|}");
        assert_eq!(enter("<?php\r\na {|"), "<?php\r\na {\r\n    |");
        // Markup only keeps its indentation.
        assert_eq!(enter("  <p>{|"), "  <p>{\n  |");
    }

    #[test]
    fn backspace_removes_pairs_and_indentation_levels() {
        assert_eq!(backspace("<?php\nfoo(|)"), "<?php\nfoo|");
        assert_eq!(backspace("<?php\n'|'"), "<?php\n|");
        assert_eq!(backspace("<?php\n        |x"), "<?php\n    |x");
        assert_eq!(backspace("<?php\n      |x"), "<?php\n    |x");
        assert_eq!(backspace("<?php\n'a(|)'"), "<?php\n'a|)'");
        assert_eq!(backspace("ab|"), "a|");
    }

    #[test]
    fn tab_and_shift_tab() {
        let style = IndentStyle::default();
        let tab = |d: &mut Document| d.tab(style);
        let back = |d: &mut Document| d.unindent_lines(style);
        assert_eq!(run("ab|", tab), "ab  |");
        assert_eq!(run("«a\n\nb»\nc", tab), "«    a\n\n    b»\nc");
        assert_eq!(run("«    a\n  b»", back), "«a\nb»");
        assert_eq!(run("      a|", back), "  a|");
        assert_eq!(run("a|", back), "a|");
        let tabs = IndentStyle {
            indent_size: 4,
            use_tab: true,
        };
        assert_eq!(run("a|", |d| d.tab(tabs)), "a\t|");
        assert_eq!(run("\ta|", |d| d.unindent_lines(tabs)), "a|");
    }
}
