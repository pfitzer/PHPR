//! Which regions of a PHP file can be folded, from the syntax tree.

use tree_sitter::{Language, Node, Parser};

fn walk(node: Node<'_>, regions: &mut Vec<(usize, usize)>) {
    let start = node.start_position().row;
    let end = node.end_position().row;
    // The closing bracket stays visible; a comment is hidden to its end.
    let last = match node.kind() {
        "compound_statement"
        | "declaration_list"
        | "enum_declaration_list"
        | "switch_block"
        | "match_block"
        | "array_creation_expression" => end.checked_sub(1),
        "comment" => Some(end),
        _ => None,
    };
    if let Some(last) = last
        && last > start
    {
        regions.push((start, last));
    }
    // Imports that follow each other fold as one.
    let mut cursor = node.walk();
    let mut imports: Option<(usize, usize)> = None;
    for child in node.named_children(&mut cursor) {
        if child.kind() == "namespace_use_declaration" {
            let row = child.start_position().row;
            let to = child.end_position().row;
            imports = match imports {
                Some((from, until)) if row <= until + 1 => Some((from, to)),
                other => {
                    regions.extend(other.filter(|(from, until)| until > from));
                    Some((row, to))
                }
            };
        }
        walk(child, regions);
    }
    regions.extend(imports.filter(|(from, until)| until > from));
}

/// The foldable regions as `(header line, last hidden line)`, sorted, one per header (the
/// largest).
#[must_use]
pub fn fold_regions(text: &str) -> Vec<(usize, usize)> {
    let mut parser = Parser::new();
    if parser
        .set_language(&Language::from(tree_sitter_php::LANGUAGE_PHP))
        .is_err()
    {
        return Vec::new();
    }
    let Some(tree) = parser.parse(text, None) else {
        return Vec::new();
    };
    let mut regions = Vec::new();
    walk(tree.root_node(), &mut regions);
    regions.sort_unstable_by_key(|&(header, last)| (header, std::cmp::Reverse(last)));
    regions.dedup_by_key(|region| region.0);
    regions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_blocks_comments_and_imports() {
        let code = "<?php
use A\\B;
use A\\C;

/**
 * Doc.
 */
class D
{
    public function e(): array
    {
        return [
            1,
        ];
    }
}
";
        assert_eq!(
            fold_regions(code),
            [(1, 2), (4, 6), (8, 14), (10, 13), (11, 12)]
        );
        assert!(fold_regions("<?php function a() {}\n").is_empty());
    }
}
