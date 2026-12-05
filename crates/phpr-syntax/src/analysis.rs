//! What the editor reads from one parse of a PHP file: foldable regions, bracket pairs and
//! syntax errors.

use tree_sitter::{Language, Node, Parser};

use crate::folding;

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

/// Parses `text` once and collects what the editor needs.
#[must_use]
pub fn analyze(text: &str) -> Analysis {
    let mut parser = Parser::new();
    if parser
        .set_language(&Language::from(tree_sitter_php::LANGUAGE_PHP))
        .is_err()
    {
        return Analysis::default();
    }
    let Some(tree) = parser.parse(text, None) else {
        return Analysis::default();
    };
    let mut analysis = Analysis {
        folds: folding::regions(tree.root_node()),
        ..Analysis::default()
    };
    walk(tree.root_node(), &mut analysis);
    analysis.brackets.sort_unstable();
    analysis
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
    fn folds_are_included() {
        assert_eq!(
            analyze("<?php\nfunction f()\n{\n    g();\n}\n").folds,
            [(2, 3)]
        );
    }
}
