//! `Enter` in `/** */` comments: a new block behind `/**`, else the next ` * ` line. See
//! `docs/parity/phpdoc-generation.md`.

use std::ops::Range;

use crate::comment::{CommentLanguage, Scan, scan, starts_with};
use crate::typing::Step;

const OPEN: &str = "/**";
const CLOSE: &str = "*/";

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t')
}

/// The offset behind the blanks from `at` on.
fn skip_blanks(chars: &[char], at: usize) -> usize {
    at + chars[at..].iter().take_while(|&&c| is_blank(c)).count()
}

/// The scanned text and what is needed to continue its doc comments.
pub(crate) struct DocEnter<'a> {
    chars: &'a [char],
    scan: &'a Scan,
    language: CommentLanguage,
    ending: &'a str,
}

impl<'a> DocEnter<'a> {
    pub(crate) fn new(
        chars: &'a [char],
        scan: &'a Scan,
        language: CommentLanguage,
        ending: &'a str,
    ) -> Self {
        Self {
            chars,
            scan,
            language,
            ending,
        }
    }

    fn line_start(&self, at: usize) -> usize {
        self.chars[..at]
            .iter()
            .rposition(|&c| c == '\n')
            .map_or(0, |i| i + 1)
    }

    /// The doc comment that `selection` is in, not counting its delimiters.
    fn comment(&self, selection: &Range<usize>) -> Option<Range<usize>> {
        let range = self.scan.block_comment(selection.start)?;
        let inside = range.start + 3;
        let closed = range.len() >= 5 && starts_with(self.chars, range.end - 2, CLOSE);
        let end = if closed { range.end - 2 } else { range.end };
        let doc = starts_with(self.chars, range.start, OPEN)
            && self.chars.get(inside) != Some(&'/')
            && inside <= selection.start
            && selection.end <= end;
        (doc && !self.in_heredoc(range.start)).then_some(range)
    }

    /// Whether `at` is in a heredoc or nowdoc, which the scan does not know.
    fn in_heredoc(&self, at: usize) -> bool {
        if self.language != CommentLanguage::Php {
            return false;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let mut open: Option<String> = None;
        let mut start = 0;
        for line in self.chars[..at].split_inclusive(|&c| c == '\n') {
            if let Some(label) = &open {
                let text: String = line.iter().collect();
                let ends = text
                    .trim_start()
                    .strip_prefix(label.as_str())
                    .is_some_and(|rest| !rest.starts_with(word));
                if ends {
                    open = None;
                }
            } else if let Some(found) = (0..line.len())
                .find(|&i| starts_with(line, i, "<<<") && self.scan.is_code(start + i))
            {
                let label: String = line[found + 3..]
                    .iter()
                    .skip_while(|&&c| is_blank(c) || matches!(c, '\'' | '"'))
                    .take_while(|&&c| word(c))
                    .collect();
                open = (!label.is_empty()).then_some(label);
            }
            start += line.len();
        }
        open.is_some()
    }

    /// Whether the caret is right behind a `/**` that starts its line.
    pub(crate) fn opens_block(&self, selection: Range<usize>) -> bool {
        let before = &self.chars[self.line_start(selection.start)..selection.start];
        let before: String = before.iter().collect();
        selection.is_empty() && before.trim_matches(is_blank) == OPEN
    }

    /// What `Enter` does at `selection`, `None` outside of doc comments. `tags` gives the tag
    /// lines for the code of a PHP declaration.
    pub(crate) fn step(
        &self,
        selection: Range<usize>,
        tags: &impl Fn(&str) -> Option<Vec<String>>,
    ) -> Option<Step> {
        let comment = self.comment(&selection)?;
        let at = selection.start;
        let line_start = self.line_start(at);
        let content = skip_blanks(self.chars, line_start);
        let mut indent: String = self.chars[line_start..content.min(at)].iter().collect();
        if self.opens_block(selection.clone())
            && let Some(step) = self.new_block(at, comment.start, &indent, tags)
        {
            return Some(step);
        }
        let end = skip_blanks(self.chars, selection.end);
        let first_line = line_start <= comment.start;
        if first_line {
            indent.push(' ');
        } else if self.chars.get(content) != Some(&'*') {
            // A comment without leading asterisks stays like that.
            return None;
        }
        // The rest of the line brings its own asterisk.
        let asterisk =
            starts_with(self.chars, end, CLOSE) || (at <= content && selection.is_empty());
        if at < content {
            indent = self.chars[line_start..content].iter().collect();
        }
        let prefix = if asterisk { "" } else { "* " };
        let text = format!("{}{indent}{prefix}", self.ending);
        let caret = text.chars().count();
        Some(Step {
            range: at..end,
            text,
            anchor: caret,
            head: caret,
        })
    }

    /// The new block for the caret `at` behind the `/**` at `open`, `None` if that already
    /// begins a longer comment.
    fn new_block(
        &self,
        at: usize,
        open: usize,
        indent: &str,
        tags: &impl Fn(&str) -> Option<Vec<String>>,
    ) -> Option<Step> {
        let mut end = skip_blanks(self.chars, at);
        let closed = starts_with(self.chars, end, CLOSE);
        if closed {
            end += CLOSE.len();
        } else if !matches!(self.chars.get(end), None | Some('\n' | '\r')) {
            return None;
        }
        let rest = Rest::new(&self.chars[end..], self.language);
        let tags = tags(&rest.declaration());
        if !closed && rest.continues_comment(tags.is_some()) {
            return None;
        }
        let ending = self.ending;
        let mut text = format!("{ending}{indent} * ");
        let caret = text.chars().count();
        for tag in tags.unwrap_or_default() {
            text.push_str(&format!("{ending}{indent} * {tag}"));
        }
        text.push_str(&format!("{ending}{indent} {CLOSE}"));
        Some(Step {
            range: open + OPEN.len()..end,
            text,
            anchor: caret,
            head: caret,
        })
    }
}

/// The text behind a `/**`, scanned as if there were no comment.
struct Rest {
    chars: Vec<char>,
    scan: Scan,
}

impl Rest {
    fn new(rest: &[char], language: CommentLanguage) -> Self {
        // Without the tag PHP would be scanned as markup.
        let tag = if language == CommentLanguage::Php {
            "<?"
        } else {
            ""
        };
        let chars: Vec<char> = tag.chars().chain(rest.iter().copied()).collect();
        let scan = scan(&chars, language);
        Self { chars, scan }
    }

    /// Whether the text belongs to a comment that was there before, so that its `*/` is not
    /// missing. `declared` tells that a declaration follows.
    fn continues_comment(&self, declared: bool) -> bool {
        let first = self.chars.iter().skip_while(|c| "<?".contains(**c));
        if first.clone().find(|c| !c.is_whitespace()) == Some(&'*') {
            return true;
        }
        let Some(at) = (0..self.chars.len())
            .find(|&at| starts_with(&self.chars, at, CLOSE) || starts_with(&self.chars, at, "/*"))
        else {
            return false;
        };
        // In code, `*/` can only be part of a string.
        self.chars[at] == '*' && (!declared || self.scan.is_code(at))
    }

    /// The code of the declaration at the start: up to its `;` or body, for functions with the
    /// body, and for a parameter up to the `,` or `)`.
    fn declaration(&self) -> String {
        let start = usize::from(self.chars.starts_with(&['<', '?'])) * 2;
        let mut depth = 0usize;
        let mut parameters = false;
        let mut end = self.chars.len();
        for (index, &c) in self.chars.iter().enumerate().skip(start) {
            if !"()[]{},;".contains(c) || !self.scan.is_code(index) {
                continue;
            }
            match c {
                '{' if depth == 0 && !parameters => end = index,
                '(' | '[' | '{' => {
                    parameters |= c == '(' && depth == 0;
                    depth += 1;
                    continue;
                }
                ')' | ']' | '}' if depth > 0 => {
                    depth -= 1;
                    if c != '}' || depth > 0 {
                        continue;
                    }
                    end = index + 1;
                }
                ',' | ';' if depth > 0 => continue,
                ';' => end = index + 1,
                _ => end = index,
            }
            break;
        }
        self.chars[start..end].iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::lines::tests::{doc, show};
    use crate::{CommentLanguage, IndentStyle};
    use CommentLanguage::{CStyle, Css, Hash, Php};

    /// `Enter` with the declaration as the only tag, if it is a function or property.
    fn enter_in(language: CommentLanguage, before: &str) -> String {
        let mut document = doc(before);
        let tags = |code: &str| {
            let code = code.trim();
            if code.starts_with("class") {
                return Some(Vec::new());
            }
            let known = ["function", "public"].iter().any(|k| code.starts_with(k));
            known.then(|| vec![format!("@x {}", code.replace(char::is_whitespace, "_"))])
        };
        document
            .smart_enter_with_tags(language, IndentStyle::default(), tags)
            .unwrap();
        let after = show(&document);
        document.undo().unwrap();
        assert_eq!(show(&document), before, "one undo step");
        after
    }

    fn enter(before: &str) -> String {
        enter_in(Php, before)
    }

    #[test]
    fn a_new_block_has_the_tags_of_the_declaration() {
        assert_eq!(
            enter("<?php\n/**|\nfunction f() { a(';}'); }\n$b;"),
            "<?php\n/**\n * |\n * @x function_f()_{_a(';}');_}\n */\nfunction f() { a(';}'); }\n$b;"
        );
        // The declaration ends with `;`, with the bracket behind it, or before a body.
        assert_eq!(
            enter("<?php\n{\n\t/**  |  \n\n\tpublic $a = [1, 2];\n\tpublic $b;\n}"),
            "<?php\n{\n\t/**\n\t * |\n\t * @x public_$a_=_[1,_2];\n\t */\n\n\tpublic $a = [1, 2];\n\tpublic $b;\n}"
        );
        assert_eq!(
            enter("<?php\nfunction c(\n  /**|\n  public A $a) {}"),
            "<?php\nfunction c(\n  /**\n   * |\n   * @x public_A_$a\n   */\n  public A $a) {}"
        );
        assert_eq!(
            enter("<?php\r\n/**|\r\npublic A $a { get; }"),
            "<?php\r\n/**\r\n * |\r\n * @x public_A_$a\r\n */\r\npublic A $a { get; }"
        );
    }

    #[test]
    fn without_a_declaration_the_block_is_empty() {
        assert_eq!(enter("<?php\n/**|"), "<?php\n/**\n * |\n */");
        assert_eq!(
            enter("<?php\n/**|\n$a = 1;\n/* b */"),
            "<?php\n/**\n * |\n */\n$a = 1;\n/* b */"
        );
    }

    #[test]
    fn a_closed_empty_comment_is_opened_up() {
        for start in ["/**|*/", "/** | */"] {
            assert_eq!(
                enter(&format!("<?php\n{start}\nfunction f();")),
                "<?php\n/**\n * |\n * @x function_f();\n */\nfunction f();"
            );
        }
    }

    #[test]
    fn an_existing_block_gets_no_second_one() {
        assert_eq!(
            enter("<?php\n/**|\n * Text.\n */\nfunction f();"),
            "<?php\n/**\n * |\n * Text.\n */\nfunction f();"
        );
        assert_eq!(
            enter("<?php\n/**|\nfunction f();\n*/"),
            "<?php\n/**\n * |\nfunction f();\n*/"
        );
        // The end of a comment in a string does not count.
        for code in ["function f() { a('*/5'); }", "class A { const B = '*/5'; }"] {
            let after = enter(&format!("<?php\n/**|\n{code}"));
            assert!(after.contains("\n */\n"), "{after}");
        }
    }

    #[test]
    fn a_line_of_a_block_is_continued() {
        assert_eq!(
            enter("<?php\n  /**\n   * Some |text.\n   */"),
            "<?php\n  /**\n   * Some \n   * |text.\n   */"
        );
        assert_eq!(
            enter("<?php\r\n\t/** Text.|\r\n\t */"),
            "<?php\r\n\t/** Text.\r\n\t * |\r\n\t */"
        );
        assert_eq!(enter("<?php\n/**\n * «a» b"), "<?php\n/**\n * \n * |b");
        // In front of an asterisk no other one is added.
        assert_eq!(enter("<?php\n/** A| */"), "<?php\n/** A\n |*/");
        assert_eq!(enter("<?php\n/**\n| * A\n */"), "<?php\n/**\n\n |* A\n */");
        // Every caret on its own.
        assert_eq!(
            enter("<?php\n/**\n * a|\n * b|\n */"),
            "<?php\n/**\n * a\n * |\n * b\n * |\n */"
        );
    }

    #[test]
    fn other_text_is_not_continued() {
        for (before, after) in [
            ("<?php\n$a = 1\n    * 2|;", "<?php\n$a = 1\n    * 2\n    |;"),
            ("<?php\n$a = '/**|';", "<?php\n$a = '/**\n|';"),
            ("<?php\n$a = '\n/**|\n';", "<?php\n$a = '\n/**\n|\n';"),
            ("<?php\n// /**|\n$a;", "<?php\n// /**\n|\n$a;"),
            ("<?php\n/*\n * a|\n */", "<?php\n/*\n * a\n |\n */"),
            ("<?php\n/**\n  a|\n*/", "<?php\n/**\n  a\n  |\n*/"),
            ("<?php\n/** a */|\n$a;", "<?php\n/** a */\n|\n$a;"),
            (
                "<?php\n$a = <<<'JS'\n/**|\nfunction f();\nJS;",
                "<?php\n$a = <<<'JS'\n/**\n|\nfunction f();\nJS;",
            ),
            ("<p>\n/**|\n</p>", "<p>\n/**\n|\n</p>"),
        ] {
            assert_eq!(enter(before), after);
        }
        assert_eq!(enter_in(Hash, "/**|"), "/**\n|");
        // A block behind a heredoc is one.
        assert_eq!(
            enter("<?php\n$a = <<<X\n  a\n  X;\n/**|"),
            "<?php\n$a = <<<X\n  a\n  X;\n/**\n * |\n */"
        );
    }

    #[test]
    fn several_new_blocks_are_only_line_breaks() {
        assert_eq!(
            enter("<?php\n/**|\nfunction f();\n/**|\nfunction g();"),
            "<?php\n/**\n|\nfunction f();\n/**\n|\nfunction g();"
        );
    }

    #[test]
    fn scripts_and_stylesheets_have_blocks_without_tags() {
        assert_eq!(enter_in(CStyle, "/**|"), "/**\n * |\n */");
        assert_eq!(enter_in(Css, "/**\n * a|\n */"), "/**\n * a\n * |\n */");
    }
}
