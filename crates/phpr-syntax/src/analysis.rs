//! What the editor reads from one parse of a file: foldable regions, bracket pairs and
//! syntax errors.

use tree_sitter::{Node, Parser};

use crate::language::grammar;
use crate::{Language, Syntax, folding};

/// The result of [`analyze`]. Offsets are UTF-8 byte offsets, lines count from 0.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Analysis {
    /// Foldable regions as `(header line, last hidden line)`.
    pub folds: Vec<(usize, usize)>,
    /// The opening and closing bracket of every pair, sorted by the opening one.
    pub brackets: Vec<(usize, usize)>,
    /// Where the parser could not make sense of the text, as `(start, end)`; the end may equal
    /// the start where something is missing.
    pub errors: Vec<(usize, usize)>,
}

/// The most errors reported.
const MAX_ERRORS: usize = 500;

/// The closing bracket an opening token asks for; `#[`, `{$` and `${` count too.
fn closer_of(kind: &str) -> Option<&'static str> {
    match kind {
        "(" => Some(")"),
        "[" | "#[" => Some("]"),
        "{" | "${" => Some("}"),
        _ => None,
    }
}

fn walk(node: Node<'_>, analysis: &mut Analysis) {
    if (node.is_error() || node.is_missing()) && analysis.errors.len() < MAX_ERRORS {
        analysis.errors.push((node.start_byte(), node.end_byte()));
    }
    // Brackets pair up among the children of one node.
    let mut open: Vec<(&'static str, usize)> = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() && !child.is_missing() {
            let kind = child.kind();
            // The bracket itself is the last byte of `#[` and `${`.
            if let Some(closer) = closer_of(kind) {
                open.push((closer, child.end_byte() - 1));
            } else if matches!(kind, ")" | "]" | "}")
                && let Some(at) = open.iter().rposition(|&(closer, _)| closer == kind)
            {
                analysis.brackets.push((open[at].1, child.start_byte()));
                open.truncate(at);
            }
        }
        walk(child, analysis);
    }
}

/// Parses PHP `text` once and collects what the editor needs.
#[must_use]
pub fn analyze(text: &str) -> Analysis {
    analyze_as(Language::Php, text)
}

/// Parses `text` of `language` once and collects what the editor needs. HTML files include
/// their `<script>` and `<style>` blocks; for PHP only the PHP code counts (the HTML around it
/// is cut into pieces by the PHP tags and would report errors that are none).
#[must_use]
pub fn analyze_as(language: Language, text: &str) -> Analysis {
    let mut analysis = Analysis::default();
    if language == Language::Html {
        let mut syntax = match Syntax::new(language) {
            Ok(syntax) => syntax,
            Err(err) => {
                tracing::warn!(%err, "cannot analyze the text");
                return analysis;
            }
        };
        if syntax.set_text(text).is_err() {
            return analysis;
        }
        for (language, tree) in syntax.trees() {
            collect(language, tree.root_node(), &mut analysis);
        }
    } else {
        let Ok(grammar) = grammar(language) else {
            return analysis;
        };
        let mut parser = Parser::new();
        if parser.set_language(&grammar.language).is_err() {
            return analysis;
        }
        let Some(tree) = parser.parse(text, None) else {
            return analysis;
        };
        collect(language, tree.root_node(), &mut analysis);
    }
    analysis
        .folds
        .sort_unstable_by_key(|&(header, last)| (header, std::cmp::Reverse(last)));
    analysis.folds.dedup_by_key(|region| region.0);
    if matches!(language, Language::Scss | Language::Less | Language::Twig) {
        // The grammars do not know every construct (`@extend %placeholder`, `@each` lists, Less
        // guards, Twig's `include ... with {...} only`), so their errors would mark valid code.
        analysis.errors.clear();
    }
    analysis.brackets.sort_unstable();
    analysis
}

fn collect(language: Language, root: Node<'_>, analysis: &mut Analysis) {
    analysis.folds.extend(folding::regions(language, root));
    walk(root, analysis);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bracket pairs as the text from the opening to the closing one.
    fn pairs(text: &str) -> Vec<&str> {
        analyze(text)
            .brackets
            .iter()
            .map(|&(open, close)| &text[open..=close])
            .collect()
    }

    #[test]
    fn pairs_come_from_the_tree() {
        assert_eq!(pairs("<?php f(')', [1]); // )\n"), ["(')', [1])", "[1]"]);
        // Brackets in heredoc text are not code.
        assert_eq!(pairs("<?php $a = <<<X\n ) ( \nX;\n"), Vec::<&str>::new());
        assert_eq!(pairs("<?php #[A]\nfunction f() {}\n"), ["[A]", "()", "{}"]);
    }

    #[test]
    fn errors_are_reported_where_the_text_is_wrong() {
        assert!(analyze("<?php\n$a = 1;\n").errors.is_empty());
        let broken = analyze("<?php\n$a = 1\n$b = 2;\n");
        assert_eq!(broken.errors.len(), 1, "{:?}", broken.errors);
        assert!(!analyze("<?php function (\n").errors.is_empty());
    }

    #[test]
    fn other_languages_report_errors_and_folds() {
        let ok = analyze_as(Language::JavaScript, "function f() {\n  g();\n}\n");
        assert!(ok.errors.is_empty());
        assert_eq!(ok.folds, [(0, 1)]);
        assert!(
            !analyze_as(Language::JavaScript, "function f( {\n")
                .errors
                .is_empty()
        );
        assert!(
            analyze_as(Language::Css, "a { color: red; }\n")
                .errors
                .is_empty()
        );
        assert!(
            !analyze_as(Language::Yaml, "a: [1, 2\nb: 3\n")
                .errors
                .is_empty()
        );
        // Errors inside a script block of an HTML file are found, too.
        let html = analyze_as(Language::Html, "<p>x</p>\n<script>\nlet a = ;\n</script>\n");
        assert!(!html.errors.is_empty(), "{html:?}");
    }

    #[test]
    fn scss_and_less_report_no_errors() {
        // Valid SCSS that the grammar cannot parse: `@extend` of a placeholder.
        let scss = analyze_as(
            Language::Scss,
            ".a {
  @extend %ph;
}
",
        );
        assert!(scss.errors.is_empty());
        assert_eq!(scss.folds, [(0, 1)]);
        assert!(
            analyze_as(
                Language::Less,
                ".b when (@a > 1) { c: d }
"
            )
            .errors
            .is_empty()
        );
    }

    #[test]
    fn brackets_of_other_languages() {
        let text = "const a = f([1], {b: 2});";
        let found = analyze_as(Language::JavaScript, text);
        let pairs: Vec<&str> = found.brackets.iter().map(|&(o, c)| &text[o..=c]).collect();
        assert_eq!(pairs, ["([1], {b: 2})", "[1]", "{b: 2}"]);
    }

    #[test]
    fn folds_are_included() {
        assert_eq!(
            analyze("<?php\nfunction f()\n{\n    g();\n}\n").folds,
            [(2, 3)]
        );
    }
}
