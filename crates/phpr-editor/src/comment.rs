//! `Comment with Line Comment` and `Comment with Block Comment`.
//!
//! The comment style follows the file type; in PHP files it also follows the position: PHP code
//! gets `//` and `/* */`, the HTML around it `<!-- -->`. The text is scanned, not parsed: only
//! strings, comments and PHP tags are told apart.

use std::ops::Range;

use crate::history::EditKind;
use crate::lines::{lines_of, merge};
use crate::{Document, EditError, Selection, Selections};

/// The comment syntax of a file type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentLanguage {
    /// PHP with HTML around it.
    Php,
    /// HTML and XML.
    Html,
    /// `//` and `/* */`: JavaScript, TypeScript, SCSS and the like.
    CStyle,
    /// Only `/* */`.
    Css,
    /// `#` and no block comments: YAML, shell, dotenv.
    Hash,
}

impl CommentLanguage {
    /// The language for a file extension, `None` if its comments are not known.
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        Some(match extension.to_ascii_lowercase().as_str() {
            "php" | "phtml" | "inc" => Self::Php,
            "html" | "htm" | "xml" | "xhtml" | "svg" | "md" => Self::Html,
            "js" | "jsx" | "ts" | "tsx" | "scss" | "less" | "java" | "rs" => Self::CStyle,
            "css" => Self::Css,
            "yml" | "yaml" | "sh" | "env" | "toml" | "neon" => Self::Hash,
            _ => return None,
        })
    }
}

const BLOCK: (&str, &str) = ("/*", "*/");
const MARKUP: (&str, &str) = ("<!--", "-->");

/// What surrounds an offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Context {
    Code,
    Markup,
    Comment,
    /// A string with this quote.
    String(char),
}

/// What the scan of a text found, in char offsets.
#[derive(Debug, Default)]
pub(crate) struct Scan {
    /// The parts that are markup.
    html: Vec<Range<usize>>,
    /// Block comments with their delimiters.
    comments: Vec<(Range<usize>, (&'static str, &'static str))>,
    /// Strings and comments in order: the offsets inside them, and the quote of a string.
    quoted: Vec<(Range<usize>, Option<char>)>,
}

impl Scan {
    fn is_html(&self, offset: usize) -> bool {
        self.html.iter().any(|range| range.contains(&offset))
    }

    /// The `/* */` comment that a caret at `offset` is in or right behind.
    pub(crate) fn block_comment(&self, offset: usize) -> Option<Range<usize>> {
        self.comments
            .iter()
            .find(|(range, _)| range.start < offset && offset <= range.end)
            .filter(|(_, markers)| *markers == BLOCK)
            .map(|(range, _)| range.clone())
    }

    /// The surroundings of a caret at `offset`.
    pub(crate) fn context(&self, offset: usize) -> Context {
        let index = self
            .quoted
            .partition_point(|(range, _)| range.end <= offset);
        match self.quoted.get(index) {
            Some((range, quote)) if range.contains(&offset) => {
                quote.map_or(Context::Comment, Context::String)
            }
            _ if self
                .html
                .iter()
                .any(|range| range.start <= offset && offset <= range.end) =>
            {
                Context::Markup
            }
            _ => Context::Code,
        }
    }

    /// Whether the char at `offset` is code: not markup and not part of a string or comment.
    pub(crate) fn is_code(&self, offset: usize) -> bool {
        !self.is_html(offset) && matches!(self.context(offset), Context::Code | Context::Markup)
    }
}

pub(crate) fn starts_with(chars: &[char], at: usize, what: &str) -> bool {
    what.chars()
        .enumerate()
        .all(|(i, c)| chars.get(at + i) == Some(&c))
}

/// The offset behind the next `what` from `from` on, or the end of the text.
fn behind(chars: &[char], from: usize, what: &str) -> usize {
    (from..chars.len())
        .find(|&at| starts_with(chars, at, what))
        .map_or(chars.len(), |at| at + what.chars().count())
}

pub(crate) fn scan(chars: &[char], language: CommentLanguage) -> Scan {
    use CommentLanguage::{CStyle, Css, Hash, Html, Php};
    let mut scan = Scan::default();
    let mut markup = matches!(language, Php | Html);
    let mut html_start = 0;
    let mut at = 0;
    while at < chars.len() {
        if markup {
            if starts_with(chars, at, MARKUP.0) {
                let end = behind(chars, at + 4, MARKUP.1);
                scan.comments.push((at..end, MARKUP));
                at = end;
            } else if language == Php && starts_with(chars, at, "<?") {
                scan.html.push(html_start..at);
                markup = false;
                at += 2;
            } else {
                at += 1;
            }
            continue;
        }
        let c = chars[at];
        if language == Php && starts_with(chars, at, "?>") {
            markup = true;
            at += 2;
            html_start = at;
        } else if matches!(c, '\'' | '"' | '`') && language != Hash {
            let start = at;
            at += 1;
            while at < chars.len() && chars[at] != c {
                at += if chars[at] == '\\' { 2 } else { 1 };
            }
            // Inside: behind the opening quote up to the closing one, or to the end of the text.
            let end = if at < chars.len() {
                at + 1
            } else {
                chars.len() + 1
            };
            scan.quoted.push((start + 1..end, Some(c)));
            at += 1;
        } else if language != Hash && starts_with(chars, at, BLOCK.0) {
            let end = behind(chars, at + 2, BLOCK.1);
            scan.comments.push((at..end, BLOCK));
            scan.quoted.push((at + 1..end, None));
            at = end;
        } else if (matches!(language, Php | CStyle) && starts_with(chars, at, "//"))
            || (language == Php && c == '#' && chars.get(at + 1) != Some(&'['))
        {
            let start = at;
            while at < chars.len()
                && !matches!(chars[at], '\n' | '\r')
                && !(language == Php && starts_with(chars, at, "?>"))
            {
                at += 1;
            }
            scan.quoted.push((start + 1..at + 1, None));
        } else {
            at += 1;
        }
    }
    if markup && language != Css {
        scan.html.push(html_start..chars.len());
    }
    scan
}

/// Moves an offset past the edits (sorted, not overlapping). Text inserted exactly at the offset
/// ends up in front of it if `after_insert`.
fn shifted(offset: usize, edits: &[(Range<usize>, String)], after_insert: bool) -> usize {
    let (mut removed, mut inserted) = (0, 0);
    for (range, text) in edits {
        let length = text.chars().count();
        if range.end < offset || (range.end == offset && (after_insert || !range.is_empty())) {
            removed += range.len();
            inserted += length;
        } else if range.start < offset {
            return range.start - removed + inserted + length.min(offset - range.start);
        } else {
            break;
        }
    }
    offset - removed + inserted
}

fn shifted_selections(selections: &Selections, edits: &[(Range<usize>, String)]) -> Selections {
    let items = selections
        .iter()
        .map(|s| {
            // The start of a selection stays in front of an inserted comment, everything else
            // moves behind it.
            let map = |offset| shifted(offset, edits, s.is_empty() || offset != s.start());
            Selection::new(map(s.anchor), map(s.head))
        })
        .collect();
    Selections::new(items, selections.primary_index())
}

impl Document {
    /// Comments the touched lines with line comments, or uncomments them if all of them (apart
    /// from blank ones) are comments. Comment markers go to the first column. Without a selection
    /// the carets then move one line down.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn toggle_line_comment(&mut self, language: CommentLanguage) -> Result<(), EditError> {
        let buffer = self.buffer();
        let chars: Vec<char> = buffer.text().chars().collect();
        let found = scan(&chars, language);
        let mut blocks = Vec::new();
        for &selection in self.selections().iter() {
            blocks.push(lines_of(buffer, selection)?);
        }
        // Per line: its range, its text and its markers.
        let mut lines = Vec::new();
        for block in merge(blocks, true) {
            for line in block.first..=block.last {
                let range = buffer.line_range(line)?;
                let text = buffer.line_text(line)?;
                let content = range.start + text.chars().take_while(|c| c.is_whitespace()).count();
                let markers = match language {
                    _ if found.is_html(content) => (MARKUP.0, MARKUP.1),
                    CommentLanguage::Css => BLOCK,
                    CommentLanguage::Hash => ("#", ""),
                    _ => ("//", ""),
                };
                lines.push((range, text, markers));
            }
        }
        // The marker a line is commented with, if it is.
        let commented = |text: &str, (open, close): (&'static str, &'static str)| {
            let text = text.trim();
            if open == "//" && text.starts_with('#') && !text.starts_with("#[") {
                return language == CommentLanguage::Php;
            }
            text.starts_with(open) && text.ends_with(close)
        };
        let blank = |text: &str| text.trim().is_empty();
        let uncomment = lines.iter().any(|(_, text, _)| !blank(text))
            && lines
                .iter()
                .all(|(_, text, markers)| blank(text) || commented(text, *markers));

        let mut edits = Vec::new();
        for (range, text, (open, close)) in &lines {
            if uncomment {
                if blank(text) {
                    continue;
                }
                let leading = text.chars().take_while(|c| c.is_whitespace()).count();
                let start = range.start + leading;
                let open_len = if text.trim_start().starts_with(open) {
                    open.len()
                } else {
                    1
                };
                edits.push((start..start + open_len, String::new()));
                if !close.is_empty() {
                    let end = range.start + text.trim_end().chars().count();
                    edits.push((end - close.len()..end, String::new()));
                }
            } else {
                edits.push((range.start..range.start, (*open).to_owned()));
                if !close.is_empty() {
                    // On an empty line both markers are inserted at one place.
                    if range.is_empty() {
                        edits.pop();
                        edits.push((range.start..range.end, format!("{open}{close}")));
                    } else {
                        edits.push((range.end..range.end, (*close).to_owned()));
                    }
                }
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let selections = self.selections().clone();
        let mut after = shifted_selections(&selections, &edits);
        let move_down = !selections.has_selection();
        self.apply_replacements(edits, EditKind::Other, |buffer| {
            if move_down {
                let items = after
                    .iter()
                    .map(|s| {
                        let Ok(position) = buffer.offset_to_position(s.head) else {
                            return *s;
                        };
                        match buffer.line_range(position.line + 1) {
                            Ok(range) => {
                                Selection::caret(range.start + position.column.min(range.len()))
                            }
                            Err(_) => *s,
                        }
                    })
                    .collect();
                after = Selections::new(items, after.primary_index());
            }
            after
        })
    }

    /// Removes the block comment around each selection, or puts one around it. A caret outside a
    /// comment gets an empty one.
    ///
    /// # Errors
    /// Returns an error only if an internal invariant is violated.
    pub fn toggle_block_comment(&mut self, language: CommentLanguage) -> Result<(), EditError> {
        if language == CommentLanguage::Hash {
            return Ok(());
        }
        let chars: Vec<char> = self.buffer().text().chars().collect();
        let found = scan(&chars, language);
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        // Carets of new empty comments: edit index and length of the opening marker.
        let mut empty = Vec::new();
        for (index, selection) in self.selections().iter().enumerate() {
            let (start, end) = (selection.start(), selection.end());
            let around = found.comments.iter().find(|(range, _)| {
                if selection.is_empty() {
                    range.start < start && start < range.end
                } else {
                    range.start <= start && end <= range.end
                }
            });
            if let Some((range, (open, close))) = around {
                if edits.iter().any(|(edit, _)| edit.start == range.start) {
                    continue;
                }
                edits.push((range.start..range.start + open.len(), String::new()));
                // An unterminated comment has no closing marker.
                if range.len() >= open.len() + close.len()
                    && starts_with(&chars, range.end - close.len(), close)
                {
                    edits.push((range.end - close.len()..range.end, String::new()));
                }
                continue;
            }
            let (open, close) = if found.is_html(start) { MARKUP } else { BLOCK };
            if selection.is_empty() {
                empty.push((index, edits.len(), open.len()));
                edits.push((start..start, format!("{open}{close}")));
            } else {
                // Wrapping text that already ends a comment would break it.
                if (start..end).any(|at| starts_with(&chars, at, close)) {
                    continue;
                }
                edits.push((start..start, open.to_owned()));
                edits.push((end..end, close.to_owned()));
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        edits.sort_by_key(|(range, _)| (range.start, range.end));
        let selections = self.selections().clone();
        let mut items: Vec<Selection> = selections
            .iter()
            .map(|s| {
                // The selection afterwards covers the comment it was wrapped in.
                let map = |offset| shifted(offset, &edits, offset != s.start());
                Selection::new(map(s.anchor), map(s.head))
            })
            .collect();
        for (index, _, open) in empty {
            let at = selections.as_slice()[index].head;
            let inside = shifted(at, &edits, false) + open;
            items[index] = Selection::caret(inside);
        }
        let after = Selections::new(items, selections.primary_index());
        self.apply_replacements(edits, EditKind::Other, |_| after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lines::tests::{doc, show};
    use CommentLanguage::{Css, Hash, Php};

    fn line(before: &str, language: CommentLanguage) -> String {
        let mut document = doc(before);
        document.toggle_line_comment(language).unwrap();
        show(&document)
    }

    fn block(before: &str, language: CommentLanguage) -> String {
        let mut document = doc(before);
        document.toggle_block_comment(language).unwrap();
        show(&document)
    }

    #[test]
    fn line_comments_in_php() {
        assert_eq!(line("<?php\n  $a|;\n$b;", Php), "<?php\n//  $a;\n$b;|");
        assert_eq!(line("<?php\n//  $a|;\n$b;", Php), "<?php\n  $a;\n$b;|");
        assert_eq!(line("<?php\n#  $a|;\n$b;", Php), "<?php\n  $a;\n$b;|");
        assert_eq!(
            line("<?php\n«$a;\n\n$b;»", Php),
            "<?php\n«//$a;\n//\n//$b;»"
        );
        assert_eq!(line("<?php\n«//$a;\n\n//$b;»", Php), "<?php\n«$a;\n\n$b;»");
        // One line without a comment: everything gets one more.
        assert_eq!(line("<?php\n«//$a;\n$b;»", Php), "<?php\n«////$a;\n//$b;»");
    }

    #[test]
    fn line_comments_in_the_html_of_a_php_file() {
        let text = "<?php $a; ?>\n  <p|>x</p>\n";
        let commented = "<?php $a; ?>\n<!--  <p>x</p>-->\n|";
        assert_eq!(line(text, Php), commented);
        assert_eq!(
            line("<?php $a; ?>\n<!--  <p|>x</p>-->\n", Php),
            "<?php $a; ?>\n  <p>x</p>\n|"
        );
        // `?>` inside a string does not leave PHP.
        assert_eq!(
            line("<?php\n$s = '?>';\n$b|;", Php),
            "<?php\n$s = '?>';\n//$b|;"
        );
    }

    #[test]
    fn line_comments_of_other_languages() {
        assert_eq!(line("a|: 1", Hash), "#a|: 1");
        assert_eq!(line("a {}|", Css), "/*a {}*/|");
        assert_eq!(CommentLanguage::from_extension("PHP"), Some(Php));
        assert_eq!(CommentLanguage::from_extension("json"), None);
    }

    #[test]
    fn block_comments() {
        assert_eq!(
            block("<?php\n$a = «1 + 2»;", Php),
            "<?php\n$a = «/*1 + 2*/»;"
        );
        assert_eq!(
            block("<?php\n$a = «/*1 + 2*/»;", Php),
            "<?php\n$a = «1 + 2»;"
        );
        assert_eq!(block("<?php\n$a = /*1 |+ 2*/;", Php), "<?php\n$a = 1 |+ 2;");
        assert_eq!(block("<?php\n$a = |;", Php), "<?php\n$a = /*|*/;");
        assert_eq!(block("<p>«x»</p>", Php), "<p>«<!--x-->»</p>");
        assert_eq!(block("<!--a|-->", Php), "a|");
        assert_eq!(
            block("<?php\n$s = '/*';\n«x»", Php),
            "<?php\n$s = '/*';\n«/*x*/»"
        );
        assert_eq!(block("«a /* b */»  c", Css), "«a /* b */»  c");
        assert_eq!(block("a|", Hash), "a|");
    }

    #[test]
    fn commenting_is_one_undo_step() {
        let mut document = doc("<?php\n«$a;\n$b;»");
        document.toggle_line_comment(Php).unwrap();
        document.undo().unwrap();
        assert_eq!(show(&document), "<?php\n«$a;\n$b;»");
    }
}
