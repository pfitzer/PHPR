//! Which regions of a file can be folded, from the syntax tree.

use tree_sitter::Node;

use crate::Language;

/// What to fold at a node: the header line and the last hidden line, `None` if the node is not
/// foldable. `end` is the last line of the node.
fn region(language: Language, node: Node<'_>) -> Option<(usize, usize)> {
    let start = node.start_position().row;
    let mut end = node.end_position().row;
    // A node that ends at the start of a line does not include that line.
    if node.end_position().column == 0 && end > start {
        end -= 1;
    }
    // The closing bracket stays visible; a comment is hidden to its end.
    let last = match language {
        Language::Php => match node.kind() {
            "compound_statement"
            | "declaration_list"
            | "enum_declaration_list"
            | "switch_block"
            | "match_block"
            | "array_creation_expression" => end.checked_sub(1),
            "comment" => Some(end),
            _ => None,
        },
        Language::JavaScript | Language::TypeScript | Language::Tsx => match node.kind() {
            "statement_block" | "class_body" | "object" | "array" | "switch_body" | "enum_body"
            | "interface_body" | "object_type" | "named_imports" | "object_pattern"
            | "array_pattern" => end.checked_sub(1),
            "jsx_element" => {
                let close = node.child_by_field_name("close_tag")?;
                close.start_position().row.checked_sub(1)
            }
            "comment" => Some(end),
            _ => None,
        },
        Language::Css | Language::Scss | Language::Less => match node.kind() {
            "block" => end.checked_sub(1),
            "comment" => Some(end),
            _ => None,
        },
        Language::Html => match node.kind() {
            "element" | "script_element" | "style_element" => {
                let close = node
                    .children(&mut node.walk())
                    .find(|n| n.kind() == "end_tag")?;
                let open = node
                    .children(&mut node.walk())
                    .find(|n| n.kind() == "start_tag")?;
                // The start tag stays visible, also when its attributes span lines.
                let header = open.end_position().row;
                let last = close.start_position().row.checked_sub(1)?;
                return (last > header).then_some((header, last));
            }
            "comment" => Some(end),
            _ => None,
        },
        // Folding of JSON and XML is a ticket of its own.
        Language::Twig | Language::Json | Language::Xml | Language::Sql => return None,
        Language::Yaml => match node.kind() {
            "block_mapping_pair" | "block_sequence_item" | "block_scalar" => Some(end),
            _ => None,
        },
    }?;
    (last > start).then_some((start, last))
}

fn walk(language: Language, node: Node<'_>, regions: &mut Vec<(usize, usize)>) {
    regions.extend(region(language, node));
    // Imports that follow each other fold as one.
    let import_kind = match language {
        Language::Php => "namespace_use_declaration",
        Language::JavaScript | Language::TypeScript | Language::Tsx => "import_statement",
        _ => "",
    };
    let mut cursor = node.walk();
    let mut imports: Option<(usize, usize)> = None;
    for child in node.named_children(&mut cursor) {
        if child.kind() == import_kind {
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
        walk(language, child, regions);
    }
    regions.extend(imports.filter(|(from, until)| until > from));
}

/// The foldable regions below `root` as `(header line, last hidden line)`, sorted, one per
/// header (the largest).
pub(crate) fn regions(language: Language, root: Node<'_>) -> Vec<(usize, usize)> {
    let mut regions = Vec::new();
    walk(language, root, &mut regions);
    regions.sort_unstable_by_key(|&(header, last)| (header, std::cmp::Reverse(last)));
    regions.dedup_by_key(|region| region.0);
    regions
}

#[cfg(test)]
mod tests {
    use crate::{Language, analyze, analyze_as};

    fn folds(language: Language, code: &str) -> Vec<(usize, usize)> {
        analyze_as(language, code).folds
    }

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
            analyze(code).folds,
            [(1, 2), (4, 6), (8, 14), (10, 13), (11, 12)]
        );
        assert!(analyze("<?php function a() {}\n").folds.is_empty());
    }

    #[test]
    fn folds_javascript_and_typescript() {
        let code = "import a from 'a';
import b from 'b';

/* one
   two */
export class C {
  m() {
    return { x: 1 };
  }
}
const e = <div>
  <p/>
</div>;
";
        assert_eq!(
            folds(Language::JavaScript, code),
            [(0, 1), (3, 4), (5, 8), (6, 7), (10, 11)]
        );
        let ts = "interface I {\n  a: number;\n}\nenum E {\n  A,\n}\n";
        assert_eq!(folds(Language::TypeScript, ts), [(0, 1), (3, 4)]);
    }

    #[test]
    fn folds_css() {
        let css = "/* c\n   d */\n@media print {\n  a {\n    color: red;\n  }\n}\n";
        assert_eq!(folds(Language::Css, css), [(0, 1), (2, 5), (3, 4)]);
    }

    #[test]
    fn folds_scss_and_less_blocks() {
        let scss = "@mixin m {
  a: b;
}
.a {
  &:hover {
    c: d;
  }
}
";
        assert_eq!(folds(Language::Scss, scss), [(0, 1), (3, 6), (4, 5)]);
        let less = ".m() {
  a: b;
}
.a {
  .m();
}
";
        assert_eq!(folds(Language::Less, less), [(0, 1), (3, 4)]);
    }

    #[test]
    fn folds_html_elements_comments_and_blocks() {
        let html = "<ul>
  <li>a</li>
  <li
    class=\"x\"
  >
    b
  </li>
</ul>
<!-- c
  d -->
<script>
  if (a) {
    b();
  }
</script>
";
        assert_eq!(
            folds(Language::Html, html),
            // `<li` keeps its start tag, whose attributes span lines, visible.
            [(0, 6), (4, 5), (8, 9), (10, 13), (11, 12)]
        );
    }

    #[test]
    fn folds_yaml_mappings_sequences_and_scalars() {
        let yaml = "services:
  web:
    image: x
    ports:
      - 80
      - 81
  text: |
    one
    two
top: 1
";
        assert_eq!(
            folds(Language::Yaml, yaml),
            [(0, 8), (1, 5), (3, 5), (6, 8)]
        );
    }
}
