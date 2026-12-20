//! The declaration of the PHP symbol whose name is under a position: what `Quick Documentation`
//! shows where the language server has nothing to say (it answers for uses, not for the name in
//! the declaration itself).

use tree_sitter::{Node, Parser};

use crate::Language;
use crate::language::grammar;

/// A declaration as the popup shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    /// The PHP code: the namespace, the owner and the signature, without the `<?php` line.
    pub code: String,
    /// The line of the declaration, counted from 0.
    pub line: usize,
}

/// The kinds of node that declare a class-like type.
const TYPES: [&str; 4] = [
    "class_declaration",
    "interface_declaration",
    "trait_declaration",
    "enum_declaration",
];

/// The text of a node.
fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    source.get(node.start_byte()..node.end_byte()).unwrap_or("")
}

/// The header of a declaration: from its start up to the body, without the trailing `;`.
fn header(node: Node<'_>, source: &str) -> String {
    let end = node
        .child_by_field_name("body")
        .map_or_else(|| node.end_byte(), |body| body.start_byte());
    let raw = source.get(node.start_byte()..end).unwrap_or("");
    raw.trim_end().trim_end_matches(';').trim_end().to_owned()
}

/// The UTF-8 byte offset of a line and a UTF-16 column.
fn byte_offset(source: &str, line: usize, character: usize) -> Option<usize> {
    let mut start = 0;
    for _ in 0..line {
        start += source.get(start..)?.find('\n')? + 1;
    }
    let rest = source.get(start..)?;
    let line_text = rest.split('\n').next().unwrap_or("");
    let mut units = 0;
    for (at, ch) in line_text.char_indices() {
        if units >= character {
            return Some(start + at);
        }
        units += ch.len_utf16();
    }
    Some(start + line_text.len())
}

/// The node that is the declaration whose name `node` is, with the node of the name.
fn declaration_of<'t>(node: Node<'t>) -> Option<Node<'t>> {
    // The name inside `$name` is part of the variable.
    let node = match node.parent() {
        Some(parent) if node.kind() == "name" && parent.kind() == "variable_name" => parent,
        _ => node,
    };
    let parent = node.parent()?;
    match (node.kind(), parent.kind()) {
        ("name", kind)
            if TYPES.contains(&kind)
                || matches!(
                    kind,
                    "function_definition" | "method_declaration" | "enum_case"
                ) =>
        {
            (parent.child_by_field_name("name") == Some(node)).then_some(parent)
        }
        ("name", "const_element") => parent.parent(),
        ("variable_name", "property_element") => parent.parent(),
        _ => None,
    }
}

/// The namespace that holds the declaration at `offset`.
fn namespace_at(root: Node<'_>, source: &str, offset: usize) -> Option<String> {
    let mut found = None;
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        if child.kind() == "namespace_definition" && child.start_byte() <= offset {
            let braced = child.child_by_field_name("body").is_some();
            if !braced || child.end_byte() >= offset {
                found = child
                    .child_by_field_name("name")
                    .map(|name| text(name, source).to_owned());
            }
        }
    }
    found
}

/// The declaration whose name is at `line` and the UTF-16 column `character` of PHP `source`;
/// `None` where there is no name of a class, interface, trait, enum, function, method, property,
/// constant or enum case.
#[must_use]
pub fn declaration_at(source: &str, line: usize, character: usize) -> Option<Declaration> {
    let offset = byte_offset(source, line, character)?;
    let grammar = grammar(Language::Php).ok()?;
    let mut parser = Parser::new();
    parser.set_language(&grammar.language).ok()?;
    let tree = parser.parse(source, None)?;
    let root = tree.root_node();
    let leaf = root.descendant_for_byte_range(offset, offset)?;
    // The caret may sit right behind the name.
    let named = [
        Some(leaf),
        offset
            .checked_sub(1)
            .and_then(|before| root.descendant_for_byte_range(before, before)),
    ]
    .into_iter()
    .flatten()
    .find_map(|node| declaration_of(node).map(|declaration| (node, declaration)))?;
    let declaration = named.1;
    let own = match declaration.kind() {
        "property_declaration" | "const_declaration" | "enum_case" => text(declaration, source)
            .trim_end()
            .trim_end_matches(';')
            .to_owned(),
        _ => header(declaration, source),
    };
    let owner = {
        let mut parent = declaration.parent();
        let mut found = None;
        while let Some(node) = parent {
            if TYPES.contains(&node.kind()) {
                found = Some(node);
                break;
            }
            parent = node.parent();
        }
        found
    };
    let mut code = String::new();
    if let Some(namespace) = namespace_at(root, source, offset) {
        code.push_str(&format!("namespace {namespace};\n"));
    }
    match owner {
        Some(owner) => {
            let semicolon = if declaration.kind() == "method_declaration"
                || declaration.kind() == "property_declaration"
                || declaration.kind() == "const_declaration"
                || declaration.kind() == "enum_case"
            {
                ";"
            } else {
                ""
            };
            code.push_str(&format!(
                "{} {{\n    {}{semicolon}\n}}",
                header(owner, source),
                own.replace('\n', "\n    ")
            ));
        }
        None => {
            code.push_str(&own);
            if declaration.kind() == "function_definition" {
                code.push(';');
            }
        }
    }
    Some(Declaration {
        code,
        line: declaration.start_position().row,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "<?php
namespace App\\Models;

abstract class Plain extends Base {
    public int $count = 0;
    const LIMIT = 3;
    public function run(string $a, int $b = 2): bool { return true; }
    abstract protected function stop(): void;
}
function helper(int $x): string { return ''; }
enum Suit { case Hearts; }
$x = helper(1);
";

    fn at(line: usize, character: usize) -> Option<String> {
        declaration_at(SOURCE, line, character).map(|d| d.code)
    }

    #[test]
    fn a_class_shows_its_header_in_its_namespace() {
        assert_eq!(
            at(3, 18).as_deref(),
            Some("namespace App\\Models;\nabstract class Plain extends Base")
        );
    }

    #[test]
    fn a_method_shows_its_signature_in_its_class() {
        assert_eq!(
            at(6, 22).as_deref(),
            Some(
                "namespace App\\Models;\nabstract class Plain extends Base {\n    public function run(string $a, int $b = 2): bool;\n}"
            )
        );
        assert!(
            at(7, 32)
                .unwrap_or_default()
                .contains("abstract protected function stop(): void;")
        );
    }

    #[test]
    fn properties_constants_functions_and_cases_have_declarations() {
        assert!(
            at(4, 17)
                .unwrap_or_default()
                .contains("public int $count = 0;")
        );
        assert!(at(5, 12).unwrap_or_default().contains("const LIMIT = 3;"));
        assert!(
            at(9, 12)
                .unwrap_or_default()
                .ends_with("function helper(int $x): string;")
        );
        assert!(at(10, 20).unwrap_or_default().contains("case Hearts;"));
    }

    #[test]
    fn a_use_or_plain_text_has_no_declaration() {
        assert_eq!(at(11, 7), None);
        assert_eq!(at(0, 1), None);
        assert_eq!(at(99, 0), None);
    }
}
