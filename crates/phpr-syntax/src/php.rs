//! Incremental PHP parsing and highlighting on top of tree-sitter.

use std::ops::Range;

use streaming_iterator::StreamingIterator;
use tree_sitter::{InputEdit, Language, Parser, Point, Query, QueryCursor, Tree};

use crate::{HighlightGroup, HighlightSpan, SyntaxError};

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

/// A PHP text with an incrementally maintained syntax tree.
///
/// The text is copied into the syntax object so that it can be parsed on a background thread.
/// Embedded HTML outside of `<?php ... ?>` is part of the tree but not highlighted.
pub struct PhpSyntax {
    parser: Parser,
    query: Query,
    /// Highlight group per capture index of `query`.
    groups: Vec<Option<HighlightGroup>>,
    text: String,
    tree: Option<Tree>,
    revision: u64,
}

impl std::fmt::Debug for PhpSyntax {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhpSyntax")
            .field("len", &self.text.len())
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl PhpSyntax {
    /// Creates a syntax object with an empty text.
    ///
    /// # Errors
    /// Returns an error if the grammar or the highlight query cannot be loaded.
    pub fn new() -> Result<Self, SyntaxError> {
        let language = Language::from(tree_sitter_php::LANGUAGE_PHP);
        let mut parser = Parser::new();
        parser.set_language(&language)?;
        let query = Query::new(&language, tree_sitter_php::HIGHLIGHTS_QUERY)?;
        let groups = query
            .capture_names()
            .iter()
            .map(|name| HighlightGroup::from_capture(name))
            .collect();
        Ok(Self {
            parser,
            query,
            groups,
            text: String::new(),
            tree: None,
            revision: 0,
        })
    }

    /// The current text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Counter that increases with every text change ([`PhpSyntax::set_text`] and
    /// [`PhpSyntax::edit`]). Lets callers discard results that belong to an older text.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether the current tree contains syntax errors.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.tree
            .as_ref()
            .is_some_and(|tree| tree.root_node().has_error())
    }

    /// S-expression of the current tree (for tests and debugging).
    #[must_use]
    pub fn tree_sexp(&self) -> Option<String> {
        self.tree.as_ref().map(|tree| tree.root_node().to_sexp())
    }

    /// Replaces the whole text and parses it from scratch.
    ///
    /// # Errors
    /// Returns an error if the parser produces no tree.
    pub fn set_text(&mut self, text: impl Into<String>) -> Result<(), SyntaxError> {
        self.text = text.into();
        self.tree = None;
        self.revision += 1;
        self.reparse()
    }

    /// Applies an edit and incrementally reparses, reusing unchanged parts of the old tree.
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

        if let Some(tree) = &mut self.tree {
            tree.edit(&InputEdit {
                start_byte: start,
                old_end_byte: end,
                new_end_byte,
                start_position,
                old_end_position,
                new_end_position,
            });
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
        let Some(tree) = &self.tree else {
            return Ok(Vec::new());
        };

        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(range.clone());
        let mut raw = Vec::new();
        let mut captures = cursor.captures(&self.query, tree.root_node(), self.text.as_bytes());
        while let Some((query_match, capture_index)) = captures.next() {
            let capture = query_match.captures()[*capture_index];
            let Some(Some(mut group)) = self.groups.get(capture.index as usize).copied() else {
                continue;
            };
            let node_range = capture.node.byte_range();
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
                    order: query_match.pattern_index,
                });
            }
        }
        Ok(flatten(raw))
    }

    fn is_doc_comment(&self, range: &Range<usize>) -> bool {
        self.text
            .get(range.clone())
            .is_some_and(|text| text.starts_with("/**") && !text.starts_with("/**/"))
    }

    fn reparse(&mut self) -> Result<(), SyntaxError> {
        let tree = self
            .parser
            .parse(&self.text, self.tree.as_ref())
            .ok_or(SyntaxError::Parse)?;
        self.tree = Some(tree);
        Ok(())
    }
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

    fn syntax(text: &str) -> PhpSyntax {
        let mut syntax = PhpSyntax::new().unwrap();
        syntax.set_text(text).unwrap();
        syntax
    }

    fn all(syntax: &PhpSyntax) -> Vec<(String, HighlightGroup)> {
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
    fn inline_html_is_not_highlighted_as_php() {
        let syntax = syntax("<div>text</div>\n<?php echo 1; ?>\n<p>more</p>");
        let spans = all(&syntax);
        assert!(
            !spans
                .iter()
                .any(|(t, _)| t.contains("div") || t.contains("more")),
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
        let syntax = PhpSyntax::new().unwrap();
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
}
