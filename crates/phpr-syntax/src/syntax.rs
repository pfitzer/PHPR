//! Incremental parsing and highlighting on top of tree-sitter, for all supported languages and
//! the languages embedded in them.

use std::ops::Range;
use std::sync::Arc;

use streaming_iterator::StreamingIterator;
use tree_sitter::{InputEdit, Node, Parser, Point, QueryCursor, Tree};

use crate::language::{Grammar, grammar};
use crate::{HighlightGroup, HighlightSpan, Language, SyntaxError};

/// A replacement of the byte range `start..end` by `new_text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    /// Start byte offset of the replaced range.
    pub start: usize,
    /// End byte offset (exclusive) of the replaced range.
    pub end: usize,
    /// The text that replaces the range.
    pub new_text: String,
}

/// One parse of the text (or of parts of it) in one language.
struct Layer {
    language: Language,
    grammar: Arc<Grammar>,
    parser: Parser,
    tree: Option<Tree>,
}

impl Layer {
    fn new(language: Language) -> Result<Self, SyntaxError> {
        let grammar = grammar(language)?;
        let mut parser = Parser::new();
        parser.set_language(&grammar.language)?;
        Ok(Self {
            language,
            grammar,
            parser,
            tree: None,
        })
    }

    /// Parses `text`, restricted to `ranges` for an embedded language, reusing the old tree.
    fn parse(
        &mut self,
        text: &str,
        ranges: Option<&[tree_sitter::Range]>,
    ) -> Result<(), SyntaxError> {
        self.parser
            .set_included_ranges(ranges.unwrap_or_default())?;
        let tree = self
            .parser
            .parse(text, self.tree.as_ref())
            .ok_or(SyntaxError::Parse)?;
        self.tree = Some(tree);
        Ok(())
    }
}

/// A text with an incrementally maintained syntax tree.
///
/// The text is copied into the syntax object so that it can be parsed on a background thread.
/// Languages embedded in the text have their own trees over the same text: HTML around the PHP
/// tags, and `<script>` and `<style>` blocks of HTML (also inside PHP files).
pub struct Syntax {
    /// The language of the whole text first, then the embedded ones.
    layers: Vec<Layer>,
    text: String,
    revision: u64,
}

impl std::fmt::Debug for Syntax {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Syntax")
            .field("language", &self.language())
            .field("len", &self.text.len())
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl Syntax {
    /// Creates a syntax object with an empty text.
    ///
    /// # Errors
    /// Returns an error if the grammar or the highlight query cannot be loaded.
    pub fn new(language: Language) -> Result<Self, SyntaxError> {
        Ok(Self {
            layers: vec![Layer::new(language)?],
            text: String::new(),
            revision: 0,
        })
    }

    /// The language of the whole text.
    #[must_use]
    pub fn language(&self) -> Language {
        self.layers[0].language
    }

    /// The current text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Counter that increases with every text change ([`Syntax::set_text`] and
    /// [`Syntax::edit`]). Lets callers discard results that belong to an older text.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether the current tree contains syntax errors.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.layers[0]
            .tree
            .as_ref()
            .is_some_and(|tree| tree.root_node().has_error())
    }

    /// S-expression of the current tree (for tests and debugging).
    #[must_use]
    pub fn tree_sexp(&self) -> Option<String> {
        self.layers[0]
            .tree
            .as_ref()
            .map(|tree| tree.root_node().to_sexp())
    }

    /// The syntax trees with their languages: the text's own first, then the embedded ones.
    pub(crate) fn trees(&self) -> impl Iterator<Item = (Language, &Tree)> {
        self.layers
            .iter()
            .filter_map(|layer| Some((layer.language, layer.tree.as_ref()?)))
    }

    /// The languages of the layers: the language of the text, then the embedded ones.
    #[must_use]
    pub fn layer_languages(&self) -> Vec<Language> {
        self.layers.iter().map(|layer| layer.language).collect()
    }

    /// Replaces the whole text and parses it from scratch.
    ///
    /// # Errors
    /// Returns an error if the parser produces no tree.
    pub fn set_text(&mut self, text: impl Into<String>) -> Result<(), SyntaxError> {
        self.text = text.into();
        self.layers.truncate(1);
        self.layers[0].tree = None;
        self.revision += 1;
        self.reparse()
    }

    /// Applies an edit and incrementally reparses, reusing unchanged parts of the old trees.
    ///
    /// # Errors
    /// Returns an error if the edit is outside the text or splits a UTF-8 sequence (the text is
    /// then unchanged), or if the parser produces no tree.
    pub fn edit(&mut self, edit: &TextEdit) -> Result<(), SyntaxError> {
        let TextEdit {
            start,
            end,
            ref new_text,
        } = *edit;
        let invalid = |reason| SyntaxError::InvalidEdit { start, end, reason };
        if start > end {
            return Err(invalid("start is after end"));
        }
        if end > self.text.len() {
            return Err(invalid("end is beyond the text"));
        }
        if !self.text.is_char_boundary(start) || !self.text.is_char_boundary(end) {
            return Err(invalid("offset is not on a char boundary"));
        }

        let start_position = point_at(&self.text, start);
        let old_end_position = point_at(&self.text, end);
        self.text.replace_range(start..end, new_text);
        let new_end_byte = start + new_text.len();
        let new_end_position = point_at(&self.text, new_end_byte);
        self.revision += 1;

        let input_edit = InputEdit {
            start_byte: start,
            old_end_byte: end,
            new_end_byte,
            start_position,
            old_end_position,
            new_end_position,
        };
        for layer in &mut self.layers {
            if let Some(tree) = &mut layer.tree {
                tree.edit(&input_edit);
            }
        }
        self.reparse()
    }

    /// Returns the highlighted spans that intersect `range`, clipped to it, sorted and without
    /// overlaps. Where tokens nest (e.g. an escape inside a string) the innermost one wins.
    ///
    /// # Errors
    /// Returns an error if `range` is inverted or beyond the text.
    pub fn highlights(&self, range: Range<usize>) -> Result<Vec<HighlightSpan>, SyntaxError> {
        let len = self.text.len();
        if range.start > range.end || range.end > len {
            return Err(SyntaxError::InvalidRange {
                start: range.start,
                end: range.end,
                len,
            });
        }

        let mut raw = Vec::new();
        for (index, layer) in self.layers.iter().enumerate() {
            let Some(tree) = &layer.tree else { continue };
            let grammar = &layer.grammar;
            let mut cursor = QueryCursor::new();
            cursor.set_byte_range(range.clone());
            let mut captures =
                cursor.captures(&grammar.query, tree.root_node(), self.text.as_bytes());
            while let Some((query_match, capture_index)) = captures.next() {
                let capture = query_match.captures()[*capture_index];
                let Some(Some(mut group)) = grammar.groups.get(capture.index as usize).copied()
                else {
                    continue;
                };
                let node_range = capture.node.byte_range();
                if Some(capture.index) == grammar.builtin_variable
                    && layer.language != Language::Php
                    && !matches!(self.text.get(node_range.clone()), Some("this" | "super"))
                {
                    // `console`, `document` and the like are plain identifiers.
                    continue;
                }
                if group == HighlightGroup::Comment && self.is_doc_comment(&node_range) {
                    group = HighlightGroup::DocComment;
                }
                let start = node_range.start.max(range.start);
                let end = node_range.end.min(range.end);
                if start < end {
                    raw.push(RawSpan {
                        start,
                        end,
                        group,
                        order: index * LAYER_ORDER + query_match.pattern_index,
                    });
                }
            }
        }
        Ok(flatten(raw))
    }

    fn is_doc_comment(&self, range: &Range<usize>) -> bool {
        self.text
            .get(range.clone())
            .is_some_and(|text| text.starts_with("/**") && !text.starts_with("/**/"))
    }

    /// Parses the text in its own language, then every embedded language found in the trees.
    /// Trees of embedded layers are reused when the same language is found again in the same
    /// place of the list.
    fn reparse(&mut self) -> Result<(), SyntaxError> {
        self.layers[0].parse(&self.text, None)?;
        let mut count = 1;
        let mut scan = 0;
        while scan < count {
            let found = self.layers[scan]
                .tree
                .as_ref()
                .map(|tree| injections(self.layers[scan].language, tree, &self.text))
                .unwrap_or_default();
            for (language, ranges) in found {
                if self.layers.get(count).map(|layer| layer.language) != Some(language) {
                    let layer = Layer::new(language)?;
                    if count < self.layers.len() {
                        self.layers[count] = layer;
                    } else {
                        self.layers.push(layer);
                    }
                }
                self.layers[count].parse(&self.text, Some(&ranges))?;
                count += 1;
            }
            scan += 1;
        }
        self.layers.truncate(count);
        Ok(())
    }
}

/// Room for the patterns of one query when ranking captures of different layers.
const LAYER_ORDER: usize = 1_000_000;

/// The embedded languages in a tree, each with the ranges of the text it covers.
fn injections(
    language: Language,
    tree: &Tree,
    text: &str,
) -> Vec<(Language, Vec<tree_sitter::Range>)> {
    match language {
        Language::Php => {
            // The HTML between `?>` and `<?php` lies on the top level of the tree.
            let root = tree.root_node();
            let mut cursor = root.walk();
            let mut ranges = Vec::new();
            for child in root.children(&mut cursor) {
                match child.kind() {
                    "text" => ranges.push(child.range()),
                    "text_interpolation" => {
                        let mut inner = child.walk();
                        ranges.extend(
                            child
                                .children(&mut inner)
                                .filter(|n| n.kind() == "text")
                                .map(|n| n.range()),
                        );
                    }
                    _ => {}
                }
            }
            ranges.retain(|range| range.end_byte > range.start_byte);
            if ranges.is_empty() {
                Vec::new()
            } else {
                vec![(Language::Html, ranges)]
            }
        }
        Language::Twig => {
            // The HTML between the Twig tags, also inside `{% if %}` and `{% block %}` bodies.
            let mut ranges = Vec::new();
            collect_text(tree.root_node(), &mut ranges);
            if ranges.is_empty() {
                Vec::new()
            } else {
                vec![(Language::Html, ranges)]
            }
        }
        Language::Html => {
            let mut found = Vec::new();
            collect_blocks(tree.root_node(), text, &mut found);
            found
        }
        Language::JavaScript | Language::TypeScript | Language::Tsx => html_templates(tree, text),
        _ => Vec::new(),
    }
}

/// The most template literals of one file that get an HTML layer of their own.
const MAX_HTML_TEMPLATES: usize = 256;

/// The template literals of JavaScript and TypeScript that hold HTML, as PhpStorm's language
/// injection finds them: after the tag `html`, after a `/* html */` comment, or when the text
/// starts with a tag. Each literal is one layer; the `${...}` expressions are left out of it.
fn html_templates(tree: &Tree, text: &str) -> Vec<(Language, Vec<tree_sitter::Range>)> {
    let mut found = Vec::new();
    let mut cursor = tree.walk();
    // Depth first over all nodes, without recursion.
    loop {
        let node = cursor.node();
        if node.kind() == "template_string"
            && found.len() < MAX_HTML_TEMPLATES
            && let Some(ranges) = template_text(node)
            && holds_html(node, &ranges, text)
        {
            found.push((Language::Html, ranges));
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return found;
            }
        }
    }
}

/// The text of a template literal between its backticks without the `${...}` parts, in order.
fn template_text(literal: Node<'_>) -> Option<Vec<tree_sitter::Range>> {
    let count = literal.child_count();
    if count < 2 {
        return None;
    }
    let first = literal.child(0)?;
    let last = literal.child(count - 1)?;
    if first.kind() != "`" || last.kind() != "`" {
        return None;
    }
    let range = |from: Node<'_>, start: bool, to: Node<'_>, end: bool| tree_sitter::Range {
        start_byte: if start {
            from.start_byte()
        } else {
            from.end_byte()
        },
        start_point: if start {
            from.start_position()
        } else {
            from.end_position()
        },
        end_byte: if end { to.end_byte() } else { to.start_byte() },
        end_point: if end {
            to.end_position()
        } else {
            to.start_position()
        },
    };
    let mut ranges = Vec::new();
    // The text starts after the opening backtick and after every substitution.
    let mut from = first;
    for index in 1..count - 1 {
        let Some(child) = literal.child(index) else {
            continue;
        };
        if child.kind() == "template_substitution" {
            ranges.push(range(from, false, child, false));
            from = child;
        }
    }
    ranges.push(range(from, false, last, false));
    ranges.retain(|r| r.end_byte > r.start_byte);
    (!ranges.is_empty()).then_some(ranges)
}

/// Whether a template literal is HTML: tagged `html`, preceded by `/* html */`, or starting with
/// a tag (`<div`, `</p>`, `<!--`) and having a `>` after it.
fn holds_html(literal: Node<'_>, ranges: &[tree_sitter::Range], text: &str) -> bool {
    if let Some(parent) = literal.parent()
        && parent.kind() == "call_expression"
        && parent
            .child_by_field_name("function")
            .and_then(|function| text.get(function.byte_range()))
            == Some("html")
    {
        return true;
    }
    if let Some(previous) = literal.prev_sibling()
        && previous.kind() == "comment"
        && text.get(previous.byte_range()).is_some_and(|comment| {
            comment
                .trim_matches(['/', '*', ' '])
                .eq_ignore_ascii_case("html")
        })
    {
        return true;
    }
    let Some(first) = ranges
        .first()
        .and_then(|r| text.get(r.start_byte..r.end_byte))
    else {
        return false;
    };
    let mut chars = first.trim_start().chars();
    let starts_tag = chars.next() == Some('<')
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!');
    starts_tag
        && ranges
            .iter()
            .filter_map(|r| text.get(r.start_byte..r.end_byte))
            .any(|part| part.contains('>'))
}

/// The ranges of the `text` nodes (everything that is not Twig) below `node`.
fn collect_text(node: Node<'_>, ranges: &mut Vec<tree_sitter::Range>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "text" {
            if child.end_byte() > child.start_byte() {
                ranges.push(child.range());
            }
        } else {
            collect_text(child, ranges);
        }
    }
}

/// Finds the `<script>` and `<style>` contents below `node`.
fn collect_blocks(
    node: Node<'_>,
    text: &str,
    found: &mut Vec<(Language, Vec<tree_sitter::Range>)>,
) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        let language = match child.kind() {
            "script_element" => script_language(child, text),
            "style_element" => Some(Language::Css),
            _ => {
                collect_blocks(child, text, found);
                continue;
            }
        };
        let Some(language) = language else { continue };
        let mut inner = child.walk();
        if let Some(body) = child.children(&mut inner).find(|n| n.kind() == "raw_text") {
            found.push((language, vec![body.range()]));
        }
    }
}

/// The language of a `<script>` element: TypeScript for `lang="ts"`, nothing for data blocks
/// (`type="application/json"`, templates), else JavaScript.
fn script_language(script: Node<'_>, text: &str) -> Option<Language> {
    let mut cursor = script.walk();
    let start_tag = script
        .children(&mut cursor)
        .find(|n| n.kind() == "start_tag")?;
    let mut language = Language::JavaScript;
    let mut tag_cursor = start_tag.walk();
    for attribute in start_tag
        .children(&mut tag_cursor)
        .filter(|n| n.kind() == "attribute")
    {
        let mut parts = attribute.walk();
        let mut name = None;
        let mut value = None;
        for part in attribute.children(&mut parts) {
            match part.kind() {
                "attribute_name" => name = text.get(part.byte_range()),
                "attribute_value" => value = text.get(part.byte_range()),
                "quoted_attribute_value" => {
                    value = text
                        .get(part.byte_range())
                        .map(|v| v.trim_matches(|c| c == '"' || c == '\''));
                }
                _ => {}
            }
        }
        let value = value.unwrap_or_default().to_ascii_lowercase();
        match name {
            Some("lang") if value == "ts" => language = Language::TypeScript,
            Some("lang") if value == "tsx" => language = Language::Tsx,
            Some("type") if !(value.contains("javascript") || value == "module") => return None,
            _ => {}
        }
    }
    Some(language)
}

/// A capture before overlaps are resolved.
struct RawSpan {
    start: usize,
    end: usize,
    group: HighlightGroup,
    /// Index of the query pattern; the earlier pattern wins ties.
    order: usize,
}

/// Resolves overlapping captures: for every position the innermost (shortest) capture wins, ties
/// go to the earlier pattern. Adjacent pieces of the same group are merged.
fn flatten(mut raw: Vec<RawSpan>) -> Vec<HighlightSpan> {
    raw.sort_by_key(|span| (span.start, span.end));
    let mut boundaries: Vec<usize> = raw.iter().flat_map(|span| [span.start, span.end]).collect();
    boundaries.sort_unstable();
    boundaries.dedup();

    let mut out: Vec<HighlightSpan> = Vec::new();
    let mut next = 0;
    let mut active: Vec<usize> = Vec::new();
    for window in boundaries.windows(2) {
        let (from, to) = (window[0], window[1]);
        while next < raw.len() && raw[next].start <= from {
            active.push(next);
            next += 1;
        }
        active.retain(|&i| raw[i].end > from);
        let winner = active
            .iter()
            .min_by_key(|&&i| (raw[i].end - raw[i].start, raw[i].order));
        let Some(&winner) = winner else { continue };
        let group = raw[winner].group;
        match out.last_mut() {
            Some(last) if last.range.end == from && last.group == group => last.range.end = to,
            _ => out.push(HighlightSpan {
                range: from..to,
                group,
            }),
        }
    }
    out
}

/// Row and byte column of a byte offset. Rows are counted by `\n` only, which is what
/// tree-sitter uses; the same function is used for old and new positions so that they stay
/// consistent.
fn point_at(text: &str, byte: usize) -> Point {
    let prefix = &text.as_bytes()[..byte];
    let row = prefix.iter().filter(|&&b| b == b'\n').count();
    let line_start = prefix
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    Point {
        row,
        column: byte - line_start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn syntax(text: &str) -> Syntax {
        let mut syntax = Syntax::new(Language::Php).unwrap();
        syntax.set_text(text).unwrap();
        syntax
    }

    fn all(syntax: &Syntax) -> Vec<(String, HighlightGroup)> {
        let text = syntax.text().to_owned();
        syntax
            .highlights(0..text.len())
            .unwrap()
            .into_iter()
            .map(|span| (text[span.range].to_owned(), span.group))
            .collect()
    }

    fn has(spans: &[(String, HighlightGroup)], text: &str, group: HighlightGroup) -> bool {
        spans.iter().any(|(t, g)| t == text && *g == group)
    }

    #[test]
    fn highlights_basic_php_tokens() {
        let syntax = syntax("<?php\n// note\n$a = 42 + 1.5;\necho \"hi\";\nfunction foo() {}\n");
        let spans = all(&syntax);
        assert!(has(&spans, "<?php", HighlightGroup::PhpTag), "{spans:?}");
        assert!(has(&spans, "// note", HighlightGroup::Comment), "{spans:?}");
        assert!(has(&spans, "$a", HighlightGroup::Variable), "{spans:?}");
        assert!(has(&spans, "42", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "1.5", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "echo", HighlightGroup::Keyword), "{spans:?}");
        assert!(
            has(&spans, "function", HighlightGroup::Keyword),
            "{spans:?}"
        );
        assert!(has(&spans, "foo", HighlightGroup::Function), "{spans:?}");
        assert!(
            spans
                .iter()
                .any(|(t, g)| t.contains("hi") && *g == HighlightGroup::String)
        );
    }

    #[test]
    fn distinguishes_doc_comments() {
        let syntax = syntax("<?php\n/** doc */\nfunction f() {}\n/* plain */\n/**/\n# hash\n");
        let spans = all(&syntax);
        assert!(
            has(&spans, "/** doc */", HighlightGroup::DocComment),
            "{spans:?}"
        );
        assert!(
            has(&spans, "/* plain */", HighlightGroup::Comment),
            "{spans:?}"
        );
        assert!(has(&spans, "/**/", HighlightGroup::Comment), "{spans:?}");
        assert!(has(&spans, "# hash", HighlightGroup::Comment), "{spans:?}");
    }

    #[test]
    fn highlights_constants_and_builtin_constants() {
        let syntax = syntax("<?php\nconst LIMIT = 5;\n$x = LIMIT;\n$y = null;\n$z = true;\n");
        let spans = all(&syntax);
        assert!(has(&spans, "LIMIT", HighlightGroup::Constant), "{spans:?}");
        assert!(
            has(&spans, "null", HighlightGroup::BuiltinConstant),
            "{spans:?}"
        );
        assert!(
            has(&spans, "true", HighlightGroup::BuiltinConstant),
            "{spans:?}"
        );
    }

    #[test]
    fn highlights_class_members() {
        let syntax = syntax(
            "<?php\nclass A extends B {\n  public int $count = 0;\n  public function run(): void { $this->count++; }\n}\n",
        );
        let spans = all(&syntax);
        assert!(has(&spans, "class", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "public", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "int", HighlightGroup::Type), "{spans:?}");
        assert!(has(&spans, "run", HighlightGroup::Function), "{spans:?}");
        assert!(has(&spans, "count", HighlightGroup::Property), "{spans:?}");
        assert!(has(&spans, "$this", HighlightGroup::Variable), "{spans:?}");
    }

    #[test]
    fn inline_html_is_highlighted_as_html_not_php() {
        let syntax = syntax("<div>text</div>\n<?php echo 1; ?>\n<p>more</p>");
        let spans = all(&syntax);
        // Only tags are colored; the text between them is plain.
        assert!(has(&spans, "div", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "p", HighlightGroup::Tag), "{spans:?}");
        assert!(
            !spans
                .iter()
                .any(|(t, _)| t.contains("text") || t.contains("more")),
            "{spans:?}"
        );
        assert!(has(&spans, "echo", HighlightGroup::Keyword), "{spans:?}");
    }

    #[test]
    fn spans_are_sorted_and_disjoint() {
        let syntax = syntax("<?php\n$s = \"a $b {$c['k']} \\n\";\n$h = <<<EOT\nline $x\nEOT;\n");
        let spans = syntax.highlights(0..syntax.text().len()).unwrap();
        assert!(!spans.is_empty());
        for pair in spans.windows(2) {
            assert!(pair[0].range.end <= pair[1].range.start, "{pair:?}");
        }
    }

    #[test]
    fn range_query_clips_spans() {
        let syntax = syntax("<?php\n$abcdef = 1;\n");
        let start = syntax.text().find("$abcdef").unwrap();
        let spans = syntax.highlights(start + 2..start + 5).unwrap();
        assert_eq!(
            spans,
            vec![HighlightSpan {
                range: start + 2..start + 5,
                group: HighlightGroup::Variable
            }]
        );
    }

    #[test]
    fn invalid_ranges_are_rejected() {
        let syntax = syntax("<?php\n");
        assert!(matches!(
            syntax.highlights(3..99),
            Err(SyntaxError::InvalidRange { .. })
        ));
        #[allow(
            clippy::reversed_empty_ranges,
            reason = "testing the inverted-range error"
        )]
        let inverted = syntax.highlights(4..2);
        assert!(matches!(inverted, Err(SyntaxError::InvalidRange { .. })));
    }

    #[test]
    fn empty_syntax_has_no_highlights() {
        let syntax = Syntax::new(Language::Php).unwrap();
        assert_eq!(syntax.highlights(0..0).unwrap(), vec![]);
    }

    #[test]
    fn incremental_edit_matches_full_parse() {
        let original = "<?php\nfunction add($a, $b) {\n    return $a + $b;\n}\n$x = add(1, 2);\n";
        let mut incremental = syntax(original);

        // Every edit is applied to the syntax object and, independently, to a plain string.
        let mut expected = original.to_owned();
        let mut apply = |start: usize, end: usize, text: &str| {
            incremental
                .edit(&TextEdit {
                    start,
                    end,
                    new_text: text.to_owned(),
                })
                .unwrap();
            expected.replace_range(start..end, text);
        };
        let at = original.find("1, 2").unwrap();
        apply(at, at + 1, "100");
        apply(0, 0, "<?php // header\n?>\n");
        // "1" became "100" (+2 bytes) and the header was inserted: append at the new end.
        let end = original.len() + 2 + "<?php // header\n?>\n".len();
        apply(end, end, "echo \"ä😀\";\n");

        assert_eq!(incremental.text(), expected);
        let fresh = syntax(&expected);
        assert_eq!(incremental.tree_sexp(), fresh.tree_sexp());
        assert_eq!(
            incremental.highlights(0..expected.len()).unwrap(),
            fresh.highlights(0..expected.len()).unwrap()
        );
        assert_eq!(incremental.revision(), 4);
    }

    #[test]
    fn edit_that_breaks_and_repairs_syntax() {
        let mut syntax = syntax("<?php\n$a = [1, 2];\n");
        assert!(!syntax.has_errors());
        let close = syntax.text().find(']').unwrap();
        syntax
            .edit(&TextEdit {
                start: close,
                end: close + 1,
                new_text: String::new(),
            })
            .unwrap();
        assert!(syntax.has_errors());
        syntax
            .edit(&TextEdit {
                start: close,
                end: close,
                new_text: "]".to_owned(),
            })
            .unwrap();
        assert!(!syntax.has_errors());
    }

    #[test]
    fn invalid_edits_leave_the_text_unchanged() {
        let mut syntax = syntax("<?php\n$ä = 1;\n");
        let before = syntax.text().to_owned();
        let revision = syntax.revision();
        let inside_umlaut = before.find('ä').unwrap() + 1;
        for edit in [
            TextEdit {
                start: 5,
                end: 2,
                new_text: String::new(),
            },
            TextEdit {
                start: 0,
                end: 999,
                new_text: String::new(),
            },
            TextEdit {
                start: inside_umlaut,
                end: inside_umlaut,
                new_text: "x".to_owned(),
            },
        ] {
            assert!(
                matches!(syntax.edit(&edit), Err(SyntaxError::InvalidEdit { .. })),
                "{edit:?}"
            );
        }
        assert_eq!(syntax.text(), before);
        assert_eq!(syntax.revision(), revision);
    }

    #[test]
    fn point_at_counts_rows_and_byte_columns() {
        assert_eq!(point_at("ab\ncä\nx", 0), Point { row: 0, column: 0 });
        assert_eq!(point_at("ab\ncä\nx", 3), Point { row: 1, column: 0 });
        assert_eq!(point_at("ab\ncä\nx", 6), Point { row: 1, column: 3 });
        assert_eq!(point_at("ab\ncä\nx", 7), Point { row: 2, column: 0 });
    }

    #[test]
    fn flatten_prefers_innermost_and_merges_neighbours() {
        let raw = vec![
            RawSpan {
                start: 0,
                end: 10,
                group: HighlightGroup::String,
                order: 0,
            },
            RawSpan {
                start: 3,
                end: 5,
                group: HighlightGroup::Keyword,
                order: 1,
            },
            RawSpan {
                start: 10,
                end: 12,
                group: HighlightGroup::String,
                order: 0,
            },
        ];
        let spans = flatten(raw);
        assert_eq!(
            spans,
            vec![
                HighlightSpan {
                    range: 0..3,
                    group: HighlightGroup::String
                },
                HighlightSpan {
                    range: 3..5,
                    group: HighlightGroup::Keyword
                },
                HighlightSpan {
                    range: 5..12,
                    group: HighlightGroup::String
                },
            ]
        );
    }

    fn lang(language: Language, text: &str) -> Syntax {
        let mut syntax = Syntax::new(language).unwrap();
        syntax.set_text(text).unwrap();
        syntax
    }

    #[test]
    fn highlights_javascript() {
        let syntax = lang(
            Language::JavaScript,
            "// c\nconst a = 1;\nfunction f(x) { return this.y + 'z'; }\nconst el = <div id=\"a\">{x}</div>;\nconsole.log(true);\n",
        );
        let spans = all(&syntax);
        assert!(has(&spans, "// c", HighlightGroup::Comment), "{spans:?}");
        assert!(has(&spans, "const", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "1", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "f", HighlightGroup::Function), "{spans:?}");
        assert!(has(&spans, "this", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "'z'", HighlightGroup::String), "{spans:?}");
        assert!(has(&spans, "true", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "div", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "id", HighlightGroup::Attribute), "{spans:?}");
        // Plain identifiers and `console` stay uncolored.
        assert!(
            !spans.iter().any(|(t, _)| t == "x" || t == "console"),
            "{spans:?}"
        );
    }

    #[test]
    fn a_template_literal_is_a_string() {
        let syntax = lang(
            Language::JavaScript,
            "const a = `plain ${b} text`;
",
        );
        let spans = all(&syntax);
        assert!(
            spans
                .iter()
                .any(|(t, g)| t.starts_with("`plain") && *g == HighlightGroup::String),
            "{spans:?}"
        );
    }

    #[test]
    fn html_in_a_template_literal_is_highlighted_as_html() {
        let text = "const t = `
<div class=\"a\" data-x=\"${x}\">
  <select name=\"p\">
    <option value=\"1\">Jan</option>
  </select>
</div>
`;
const n = 5;
";
        for language in [Language::JavaScript, Language::TypeScript, Language::Tsx] {
            let syntax = lang(language, text);
            assert_eq!(
                syntax.layer_languages(),
                [language, Language::Html],
                "{language:?}"
            );
            let spans = all(&syntax);
            for tag in ["div", "select", "option"] {
                assert!(
                    has(&spans, tag, HighlightGroup::Tag),
                    "{language:?} {tag}: {spans:?}"
                );
            }
            assert!(has(&spans, "class", HighlightGroup::Attribute), "{spans:?}");
            assert!(
                has(&spans, "data-x", HighlightGroup::Attribute),
                "{spans:?}"
            );
            // The code after the literal is still JavaScript.
            assert!(has(&spans, "5", HighlightGroup::Number), "{spans:?}");
        }
    }

    #[test]
    fn the_expressions_of_the_literal_stay_javascript() {
        let syntax = lang(
            Language::JavaScript,
            "const t = `<p title=\"${a + 1}\">${f(2)}</p>`;
",
        );
        let spans = all(&syntax);
        assert!(has(&spans, "p", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "1", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "2", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "f", HighlightGroup::Function), "{spans:?}");
    }

    #[test]
    fn a_literal_that_is_not_html_gets_no_html_layer() {
        for text in [
            "const a = `hello ${name}, 1 < 2`;
",
            "const q = `SELECT * FROM t WHERE a > 1`;
",
            "const e = ``;
",
            "const m = `a <b`;
",
        ] {
            let syntax = lang(Language::JavaScript, text);
            assert_eq!(syntax.layer_languages(), [Language::JavaScript], "{text}");
        }
    }

    #[test]
    fn every_literal_is_parsed_on_its_own() {
        // The `<b>` of the first literal is never closed; it must not reach the second.
        let syntax = lang(
            Language::JavaScript,
            "const a = `<b>open`;
const c = `<i>x</i>`;
",
        );
        assert_eq!(
            syntax.layer_languages(),
            [Language::JavaScript, Language::Html, Language::Html]
        );
        let spans = all(&syntax);
        assert!(has(&spans, "i", HighlightGroup::Tag), "{spans:?}");
    }

    #[test]
    fn editing_inside_a_literal_keeps_the_html_colors() {
        let mut syntax = lang(
            Language::JavaScript,
            "const a = `<p>x</p>`;
",
        );
        let at = syntax.text().find('x').unwrap();
        syntax
            .edit(&TextEdit {
                start: at,
                end: at,
                new_text: "<em>y</em>".to_owned(),
            })
            .unwrap();
        let spans = all(&syntax);
        assert!(has(&spans, "em", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "p", HighlightGroup::Tag), "{spans:?}");
        // Typing the first character of a new tag outside any literal drops the layer again.
        let literal = syntax.text().find("`<p>").unwrap();
        syntax
            .edit(&TextEdit {
                start: literal + 1,
                end: literal + 2,
                new_text: String::new(),
            })
            .unwrap();
        assert_eq!(syntax.layer_languages(), [Language::JavaScript]);
    }

    #[test]
    fn a_tagged_html_template_is_html_too() {
        let syntax = lang(
            Language::JavaScript,
            "const v = html`<span>${x}</span>`;
const w = /* html */ `<em>y</em>`;
",
        );
        let spans = all(&syntax);
        assert!(has(&spans, "span", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "em", HighlightGroup::Tag), "{spans:?}");
    }

    #[test]
    fn highlights_typescript_and_tsx() {
        let ts = lang(
            Language::TypeScript,
            "interface A { n: number }\nexport class B implements A { private n = 1; }\n",
        );
        let spans = all(&ts);
        assert!(
            has(&spans, "interface", HighlightGroup::Keyword),
            "{spans:?}"
        );
        assert!(has(&spans, "private", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "number", HighlightGroup::Type), "{spans:?}");
        assert!(has(&spans, "A", HighlightGroup::Type), "{spans:?}");
        let tsx = lang(
            Language::Tsx,
            "const a: string = 'x';\nconst e = <p class=\"c\">t</p>;\n",
        );
        let spans = all(&tsx);
        assert!(has(&spans, "string", HighlightGroup::Type), "{spans:?}");
        assert!(has(&spans, "p", HighlightGroup::Tag), "{spans:?}");
        assert!(!tsx.has_errors());
    }

    #[test]
    fn highlights_html_with_script_and_style_blocks() {
        let syntax = lang(
            Language::Html,
            "<!DOCTYPE html>\n<!-- c -->\n<div class=\"a\">hi</div>\n<script>const n = 5;</script>\n<style>p { color: #fff; margin: 2px; }</style>\n",
        );
        assert_eq!(
            syntax.layer_languages(),
            [Language::Html, Language::JavaScript, Language::Css]
        );
        let spans = all(&syntax);
        assert!(
            has(&spans, "<!-- c -->", HighlightGroup::Comment),
            "{spans:?}"
        );
        assert!(has(&spans, "div", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "class", HighlightGroup::Attribute), "{spans:?}");
        assert!(
            has(&spans, "\"a\"", HighlightGroup::AttributeValue),
            "{spans:?}"
        );
        assert!(has(&spans, "const", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "5", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "color", HighlightGroup::Property), "{spans:?}");
        assert!(has(&spans, "#fff", HighlightGroup::Number), "{spans:?}");
    }

    #[test]
    fn script_blocks_choose_their_language() {
        let syntax = lang(
            Language::Html,
            "<script lang=\"ts\">let a: string;</script>\n<script type=\"application/json\">{\"a\": 1}</script>\n",
        );
        assert_eq!(
            syntax.layer_languages(),
            [Language::Html, Language::TypeScript]
        );
    }

    #[test]
    fn html_and_blocks_inside_php_are_highlighted() {
        let syntax = lang(
            Language::Php,
            "<?php $a = 1; ?>\n<ul class=\"x\"><li><?= $a ?></li></ul>\n<script>var q = 2;</script>\n",
        );
        let spans = all(&syntax);
        assert!(has(&spans, "ul", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "class", HighlightGroup::Attribute), "{spans:?}");
        assert!(has(&spans, "var", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "$a", HighlightGroup::Variable), "{spans:?}");
        assert!(syntax.layer_languages().contains(&Language::JavaScript));
    }

    #[test]
    fn pure_php_has_no_embedded_layers() {
        let syntax = lang(Language::Php, "<?php\necho 1;\n");
        assert_eq!(syntax.layer_languages(), [Language::Php]);
    }

    #[test]
    fn highlights_css() {
        let syntax = lang(
            Language::Css,
            "/* c */\n@media print { .a > p:hover { color: red; width: calc(1px + 2em); --v: \"s\"; } }\n",
        );
        let spans = all(&syntax);
        assert!(has(&spans, "/* c */", HighlightGroup::Comment), "{spans:?}");
        assert!(has(&spans, "@media", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "p", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "color", HighlightGroup::Property), "{spans:?}");
        assert!(has(&spans, "calc", HighlightGroup::Function), "{spans:?}");
        assert!(has(&spans, "\"s\"", HighlightGroup::String), "{spans:?}");
        assert!(has(&spans, "--v", HighlightGroup::Variable), "{spans:?}");
    }

    #[test]
    fn highlights_json() {
        let syntax = lang(
            Language::Json,
            "{
  // c
  \"name\": \"x\",
  \"n\": [1, 2.5, -3e2],
  \"ok\": true,
  \"no\": null
}
",
        );
        let spans = all(&syntax);
        assert!(has(&spans, "// c", HighlightGroup::Comment), "{spans:?}");
        assert!(
            has(&spans, "\"name\"", HighlightGroup::Property),
            "{spans:?}"
        );
        assert!(has(&spans, "\"n\"", HighlightGroup::Property), "{spans:?}");
        assert!(has(&spans, "\"x\"", HighlightGroup::String), "{spans:?}");
        assert!(has(&spans, "1", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "2.5", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "true", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "null", HighlightGroup::Keyword), "{spans:?}");
    }

    #[test]
    fn highlights_sql() {
        let syntax = lang(
            Language::Sql,
            "-- c
SELECT u.name, COUNT(*) AS n FROM users u WHERE u.age > 18 AND u.city = 'Bonn' ORDER BY n DESC;
",
        );
        let spans = all(&syntax);
        assert!(has(&spans, "-- c", HighlightGroup::Comment), "{spans:?}");
        assert!(has(&spans, "SELECT", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "FROM", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "'Bonn'", HighlightGroup::String), "{spans:?}");
        assert!(has(&spans, "18", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "COUNT", HighlightGroup::Function), "{spans:?}");
        assert!(!syntax.has_errors());
    }

    #[test]
    fn highlights_xml() {
        let syntax = lang(
            Language::Xml,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<!-- c -->
<phpunit bootstrap=\"vendor/autoload.php\">
  <testsuite name=\"a\"/>
</phpunit>
",
        );
        let spans = all(&syntax);
        assert!(
            has(&spans, "<!-- c -->", HighlightGroup::Comment),
            "{spans:?}"
        );
        // The brackets around a tag are colored as the tag, in one span with its name.
        assert!(has(&spans, "<phpunit", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "</phpunit>", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "<testsuite", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "<?xml", HighlightGroup::Tag), "{spans:?}");
        assert!(
            has(&spans, "bootstrap", HighlightGroup::Attribute),
            "{spans:?}"
        );
        assert!(
            has(&spans, "version", HighlightGroup::Attribute),
            "{spans:?}"
        );
        assert!(
            has(
                &spans,
                "\"vendor/autoload.php\"",
                HighlightGroup::AttributeValue
            ),
            "{spans:?}"
        );
        assert!(
            has(&spans, "\"UTF-8\"", HighlightGroup::AttributeValue),
            "{spans:?}"
        );
    }

    #[test]
    fn highlights_yaml() {
        let syntax = lang(
            Language::Yaml,
            "# c\nname: \"x\"\nitems:\n  - 1\n  - true\n  - null\nbase: &b\n  k: plain\nref: *b\n",
        );
        let spans = all(&syntax);
        assert!(has(&spans, "# c", HighlightGroup::Comment), "{spans:?}");
        assert!(has(&spans, "name", HighlightGroup::Key), "{spans:?}");
        assert!(has(&spans, "items", HighlightGroup::Key), "{spans:?}");
        assert!(has(&spans, "k", HighlightGroup::Key), "{spans:?}");
        assert!(has(&spans, "\"x\"", HighlightGroup::String), "{spans:?}");
        assert!(has(&spans, "plain", HighlightGroup::String), "{spans:?}");
        assert!(has(&spans, "1", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "true", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "null", HighlightGroup::Keyword), "{spans:?}");
        assert!(
            spans
                .iter()
                .any(|(t, g)| t.contains('b') && *g == HighlightGroup::Variable),
            "{spans:?}"
        );
    }

    #[test]
    fn edits_keep_embedded_layers_in_sync() {
        let mut syntax = lang(Language::Html, "<p>a</p>\n<script>var a = 1;</script>\n");
        // Turn the number into a string, then add a style block.
        let at = syntax.text().find('1').unwrap();
        syntax
            .edit(&TextEdit {
                start: at,
                end: at + 1,
                new_text: "'s'".to_owned(),
            })
            .unwrap();
        let spans = all(&syntax);
        assert!(has(&spans, "'s'", HighlightGroup::String), "{spans:?}");
        let end = syntax.text().len();
        syntax
            .edit(&TextEdit {
                start: end,
                end,
                new_text: "<style>a { color: red }</style>\n".to_owned(),
            })
            .unwrap();
        let spans = all(&syntax);
        assert!(has(&spans, "color", HighlightGroup::Property), "{spans:?}");
        assert!(has(&spans, "var", HighlightGroup::Keyword), "{spans:?}");
        // Removing the script block drops its layer.
        let from = syntax.text().find("<script>").unwrap();
        let to = syntax.text().find("</script>").unwrap() + "</script>".len();
        syntax
            .edit(&TextEdit {
                start: from,
                end: to,
                new_text: String::new(),
            })
            .unwrap();
        assert_eq!(syntax.layer_languages(), [Language::Html, Language::Css]);
    }

    #[test]
    fn highlights_scss() {
        let syntax = lang(
            Language::Scss,
            "// line
$primary: #333;
@mixin box($w: 1px) {
  width: $w;
}
.a {
  @include box(2px);
  &:hover { color: darken($primary, 10%); }
}
%ph { x: y }
",
        );
        let spans = all(&syntax);
        assert!(has(&spans, "// line", HighlightGroup::Comment), "{spans:?}");
        assert!(
            has(&spans, "$primary", HighlightGroup::Variable),
            "{spans:?}"
        );
        assert!(has(&spans, "#333", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "@mixin", HighlightGroup::Keyword), "{spans:?}");
        assert!(
            has(&spans, "@include", HighlightGroup::Keyword),
            "{spans:?}"
        );
        assert!(has(&spans, "width", HighlightGroup::Property), "{spans:?}");
        assert!(has(&spans, "darken", HighlightGroup::Function), "{spans:?}");
        // Plain values such as `y` are not strings.
        assert!(!has(&spans, "y", HighlightGroup::String), "{spans:?}");
    }

    #[test]
    fn highlights_less() {
        let syntax = lang(
            Language::Less,
            "// line
@color: #333;
.mixin(@a) { width: @a; }
.a {
  .mixin(1);
  color: darken(@color, 10%);
}
@import \"foo\";
",
        );
        let spans = all(&syntax);
        assert!(has(&spans, "// line", HighlightGroup::Comment), "{spans:?}");
        assert!(has(&spans, "@color", HighlightGroup::Variable), "{spans:?}");
        assert!(has(&spans, "#333", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "width", HighlightGroup::Property), "{spans:?}");
        assert!(has(&spans, "darken", HighlightGroup::Function), "{spans:?}");
        assert!(has(&spans, "@import", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "\"foo\"", HighlightGroup::String), "{spans:?}");
    }

    #[test]
    fn highlights_twig_with_html_around_it() {
        let syntax = lang(
            Language::Twig,
            "{# note #}
{% extends 'base.html.twig' %}
{% block body %}
<ul class=\"x\">
{% for item in items %}
  <li>{{ item.name|upper }} {{ 42 }}</li>
{% endfor %}
</ul>
{% if active and true %}<b>on</b>{% endif %}
{% endblock %}
",
        );
        assert_eq!(syntax.layer_languages(), [Language::Twig, Language::Html]);
        let spans = all(&syntax);
        assert!(
            has(&spans, "{# note #}", HighlightGroup::Comment),
            "{spans:?}"
        );
        // Delimiters; spans of neighbors may merge with the whitespace between them.
        assert!(has(&spans, "{{", HighlightGroup::PhpTag), "{spans:?}");
        assert!(
            spans
                .iter()
                .any(|(t, g)| t.starts_with("{%") && *g == HighlightGroup::PhpTag),
            "{spans:?}"
        );
        assert!(has(&spans, "extends", HighlightGroup::Keyword), "{spans:?}");
        assert!(has(&spans, "for", HighlightGroup::Keyword), "{spans:?}");
        assert!(
            has(&spans, "'base.html.twig'", HighlightGroup::String),
            "{spans:?}"
        );
        assert!(has(&spans, "42", HighlightGroup::Number), "{spans:?}");
        assert!(has(&spans, "name", HighlightGroup::Property), "{spans:?}");
        assert!(has(&spans, "upper", HighlightGroup::Function), "{spans:?}");
        assert!(has(&spans, "true", HighlightGroup::Keyword), "{spans:?}");
        // The HTML around and between the tags, also inside a block.
        assert!(has(&spans, "ul", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "class", HighlightGroup::Attribute), "{spans:?}");
        assert!(has(&spans, "li", HighlightGroup::Tag), "{spans:?}");
        assert!(has(&spans, "b", HighlightGroup::Tag), "{spans:?}");
    }

    #[test]
    fn script_blocks_in_twig_are_highlighted() {
        let syntax = lang(
            Language::Twig,
            "<script>
  var a = {{ n }};
</script>
",
        );
        assert!(syntax.layer_languages().contains(&Language::Html));
        let spans = all(&syntax);
        assert!(has(&spans, "script", HighlightGroup::Tag), "{spans:?}");
    }
}
