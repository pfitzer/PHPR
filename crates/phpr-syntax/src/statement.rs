//! Which lines `Move Statement` exchanges, from the PHP syntax tree.

use tree_sitter::{Language, Node, Parser};

/// Where the statement at some lines can move. Lines are counted from 0, both ends inclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementMove {
    /// Exchange these two blocks of lines.
    Swap {
        /// The block that is above now.
        upper: (usize, usize),
        /// The block that is below now.
        lower: (usize, usize),
    },
    /// There is a statement but nothing to move it past in its block.
    Blocked,
    /// No statement at these lines.
    NotAStatement,
}

/// Nodes whose named children are statements or members.
const CONTAINERS: [&str; 7] = [
    "program",
    "compound_statement",
    "declaration_list",
    "enum_declaration_list",
    "switch_block",
    "case_statement",
    "default_statement",
];

/// The line ranges of the statements of a container. Comments belong to the statement that
/// follows them directly, and statements sharing a line count as one.
fn items(container: Node<'_>) -> Vec<(usize, usize)> {
    let value = container.child_by_field_name("value");
    let mut cursor = container.walk();
    let mut items: Vec<(usize, usize)> = Vec::new();
    // The comment lines waiting for their statement.
    let mut comment: Option<(usize, usize)> = None;
    for child in container.named_children(&mut cursor) {
        if matches!(child.kind(), "php_tag" | "text_interpolation") || Some(child) == value {
            continue;
        }
        let start = child.start_position().row;
        let end = child.end_position();
        let end = if end.column == 0 && end.row > start {
            end.row - 1
        } else {
            end.row
        };
        let mut range = (start, end);
        if let Some(pending) = comment.take() {
            if pending.1 + 1 >= start {
                range.0 = pending.0;
            } else {
                items.push(pending);
            }
        }
        match items.last_mut() {
            Some(last) if range.0 <= last.1 => last.1 = last.1.max(range.1),
            _ if child.kind() == "comment" => comment = Some(range),
            _ => items.push(range),
        }
    }
    items.extend(comment);
    items
}

/// A statement that can be moved: where it is among its neighbors.
struct Candidate {
    items: Vec<(usize, usize)>,
    index: usize,
    /// Better candidates have larger ranks: starting at the line, ending at it, containing it;
    /// then the deeper one.
    rank: (u8, usize),
}

fn find(node: Node<'_>, line: usize, depth: usize, best: &mut Option<Candidate>) {
    if CONTAINERS.contains(&node.kind()) {
        let items = items(node);
        if let Some(index) = items.iter().position(|&(a, b)| a <= line && line <= b) {
            let (first, last) = items[index];
            let kind = if first == line {
                2
            } else {
                u8::from(last == line)
            };
            let rank = (kind, depth);
            if best.as_ref().is_none_or(|b| rank > b.rank) {
                *best = Some(Candidate { items, index, rank });
            }
        }
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.start_position().row <= line && line <= child.end_position().row {
            find(child, line, depth + 1, best);
        }
    }
}

/// Finds what moving the statement at the lines `first..=last` up or down exchanges.
#[must_use]
pub fn statement_move(text: &str, first: usize, last: usize, down: bool) -> StatementMove {
    let mut parser = Parser::new();
    if parser
        .set_language(&Language::from(tree_sitter_php::LANGUAGE_PHP))
        .is_err()
    {
        return StatementMove::NotAStatement;
    }
    let Some(tree) = parser.parse(text, None) else {
        return StatementMove::NotAStatement;
    };
    let mut best = None;
    find(tree.root_node(), first, 0, &mut best);
    let Some(Candidate { items, index, .. }) = best else {
        return StatementMove::NotAStatement;
    };
    // The selection may cover several statements.
    let mut end = index;
    while items[end].1 < last && end + 1 < items.len() {
        end += 1;
    }
    let block = (items[index].0, items[end].1);
    let neighbor = if down {
        items.get(end + 1)
    } else {
        index.checked_sub(1).and_then(|i| items.get(i))
    };
    match neighbor {
        Some(&other) if down => StatementMove::Swap {
            upper: block,
            lower: other,
        },
        Some(&other) => StatementMove::Swap {
            upper: other,
            lower: block,
        },
        None => StatementMove::Blocked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "<?php
class A
{
    /** Doc. */
    public function a(): void
    {
        $x = 1;
        if ($x) {
            echo $x;
        }
    }

    public function b(): void
    {
    }
}
";

    fn swap(upper: (usize, usize), lower: (usize, usize)) -> StatementMove {
        StatementMove::Swap { upper, lower }
    }

    #[test]
    fn methods_move_with_their_doc_comment() {
        let methods = swap((3, 10), (12, 14));
        // From the signature, the closing brace or the comment.
        for line in [3, 4, 10] {
            assert_eq!(statement_move(CODE, line, line, true), methods, "{line}");
        }
        assert_eq!(statement_move(CODE, 12, 12, false), methods);
        assert_eq!(statement_move(CODE, 12, 12, true), StatementMove::Blocked);
    }

    #[test]
    fn statements_stay_in_their_block() {
        assert_eq!(statement_move(CODE, 6, 6, true), swap((6, 6), (7, 9)));
        assert_eq!(statement_move(CODE, 9, 9, false), swap((6, 6), (7, 9)));
        assert_eq!(statement_move(CODE, 6, 6, false), StatementMove::Blocked);
        assert_eq!(statement_move(CODE, 8, 8, true), StatementMove::Blocked);
    }

    #[test]
    fn a_selection_moves_all_its_statements() {
        let code = "<?php\n$a = 1;\n$b = [\n    2,\n];\n$c = 3;\n";
        assert_eq!(statement_move(code, 1, 2, true), swap((1, 4), (5, 5)));
        // A line inside a statement moves the whole statement.
        assert_eq!(statement_move(code, 3, 3, false), swap((1, 1), (2, 4)));
    }

    #[test]
    fn markup_is_not_a_statement() {
        assert_eq!(
            statement_move("<?php\n", 5, 5, true),
            StatementMove::NotAStatement
        );
    }
}
