//! The tags of the PHPDoc block for a PHP declaration. See `docs/parity/phpdoc-generation.md`.

use tree_sitter::{Language, Node, Parser};

/// Methods that return nothing worth documenting.
const NO_RETURN: [&str; 3] = ["__construct", "__destruct", "__clone"];

fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    source.get(node.byte_range()).unwrap_or("")
}

/// A native type as PHPDoc writes it: without blanks and with `null` in place of `?`.
fn type_text(node: Node<'_>, source: &str) -> String {
    let compact: String = text(node, source).split_whitespace().collect();
    match compact.strip_prefix('?') {
        Some(inner) => format!("{inner}|null"),
        None => compact,
    }
}

fn accepts_null(kind: &str) -> bool {
    kind.split('|')
        .any(|part| part.eq_ignore_ascii_case("null") || part.eq_ignore_ascii_case("mixed"))
}

/// The type and the name of a parameter.
fn parameter(node: Node<'_>, source: &str) -> Option<(String, String)> {
    let name = node.child_by_field_name("name")?;
    // The name of a promoted property contains its `&`.
    let name = text(name, source).trim_start_matches('&').trim_start();
    let mut kind = node
        .child_by_field_name("type")
        .map(|kind| type_text(kind, source))
        .unwrap_or_default();
    let null = node
        .child_by_field_name("default_value")
        .is_some_and(|value| text(value, source).eq_ignore_ascii_case("null"));
    if null && !kind.is_empty() && !accepts_null(&kind) {
        kind.push_str("|null");
    }
    let dots = if node.kind() == "variadic_parameter" {
        "..."
    } else {
        ""
    };
    Some((kind, format!("{dots}{name}")))
}

/// Whether a `catch` of the `try` takes an exception of this class.
fn caught(statement: Node<'_>, class: &str, source: &str) -> bool {
    let mut cursor = statement.walk();
    statement
        .named_children(&mut cursor)
        .filter(|child| child.kind() == "catch_clause")
        .filter_map(|clause| clause.child_by_field_name("type"))
        .any(|types| {
            text(types, source).split('|').map(str::trim).any(|caught| {
                caught.eq_ignore_ascii_case(class)
                    || caught
                        .trim_start_matches('\\')
                        .eq_ignore_ascii_case("Throwable")
            })
        })
}

/// The class of a `throw new X`.
fn thrown_class<'a>(throw: Node<'_>, source: &'a str) -> Option<&'a str> {
    let created = throw
        .named_child(0)
        .filter(|node| node.kind() == "object_creation_expression")?;
    let mut cursor = created.walk();
    let class = created
        .named_children(&mut cursor)
        .find(|node| matches!(node.kind(), "name" | "qualified_name" | "relative_name"))?;
    let class = text(class, source);
    (!matches!(
        class.to_ascii_lowercase().as_str(),
        "self" | "static" | "parent"
    ))
    .then_some(class)
}

/// Collects the classes of `throw new X` that leave the function body, each once.
fn collect_throws(body: Node<'_>, source: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    // Each node with the `try` blocks around it.
    let mut pending: Vec<(Node<'_>, Vec<Node<'_>>)> = vec![(body, Vec::new())];
    while let Some((node, tries)) = pending.pop() {
        match node.kind() {
            // Code of its own.
            "anonymous_function"
            | "arrow_function"
            | "function_definition"
            | "anonymous_class"
            | "class_declaration"
            | "interface_declaration"
            | "trait_declaration"
            | "enum_declaration" => continue,
            "throw_expression" => {
                if let Some(class) = thrown_class(node, source)
                    && !found.iter().any(|known| known.eq_ignore_ascii_case(class))
                    && !tries.iter().any(|t| caught(*t, class, source))
                {
                    found.push(class.to_owned());
                }
            }
            _ => {}
        }
        let guarded = (node.kind() == "try_statement")
            .then(|| node.child_by_field_name("body"))
            .flatten();
        let mut cursor = node.walk();
        let children: Vec<_> = node.named_children(&mut cursor).collect();
        // Taken from the end, so that the first one comes first.
        for child in children.into_iter().rev() {
            let mut tries = tries.clone();
            if guarded == Some(child) {
                tries.push(node);
            }
            pending.push((child, tries));
        }
    }
    found
}

/// The tags of a function or method: the parameters, the return type and the exceptions.
fn function_tags(function: Node<'_>, source: &str) -> Vec<String> {
    let mut tags = Vec::new();
    if let Some(list) = function.child_by_field_name("parameters") {
        let mut cursor = list.walk();
        let parameters: Vec<_> = list
            .named_children(&mut cursor)
            .filter_map(|node| parameter(node, source))
            .collect();
        let width = parameters
            .iter()
            .map(|(kind, _)| kind.chars().count())
            .max()
            .unwrap_or(0);
        for (kind, name) in parameters {
            tags.push(if width == 0 {
                format!("@param {name}")
            } else {
                format!("@param {kind:width$} {name}")
            });
        }
    }
    let name = function
        .child_by_field_name("name")
        .map_or("", |name| text(name, source));
    if !NO_RETURN.iter().any(|n| n.eq_ignore_ascii_case(name))
        && let Some(kind) = function.child_by_field_name("return_type")
    {
        let kind = type_text(kind, source);
        if !kind.eq_ignore_ascii_case("void") {
            tags.push(format!("@return {kind}"));
        }
    }
    if let Some(body) = function.child_by_field_name("body") {
        let throws = collect_throws(body, source);
        tags.extend(throws.into_iter().map(|class| format!("@throws {class}")));
    }
    tags
}

/// The first node of a container that is no comment; `None` if it already has a PHPDoc block.
fn first_item<'t>(container: Node<'t>, source: &str) -> Option<Node<'t>> {
    let mut cursor = container.walk();
    for child in container.named_children(&mut cursor) {
        match child.kind() {
            "php_tag" => {}
            "comment" if text(child, source).starts_with("/**") => return None,
            "comment" => {}
            _ => return Some(child),
        }
    }
    None
}

/// The tags of a declaration, `None` for any other code.
fn tags_of(node: Node<'_>, source: &str) -> Option<Vec<String>> {
    match node.kind() {
        "class_declaration"
        | "interface_declaration"
        | "trait_declaration"
        | "enum_declaration" => Some(Vec::new()),
        "function_definition" | "method_declaration" => Some(function_tags(node, source)),
        "property_declaration" => {
            // The parser completes a mere variable to a property.
            let mut cursor = node.walk();
            let modifier = node
                .named_children(&mut cursor)
                .any(|child| child.kind().ends_with("_modifier") && !child.byte_range().is_empty());
            if !modifier {
                return None;
            }
            let kind = node
                .child_by_field_name("type")
                .map_or_else(|| "mixed".to_owned(), |kind| type_text(kind, source));
            Some(vec![format!("@var {kind}")])
        }
        "const_declaration" => Some(
            node.child_by_field_name("type")
                .map(|kind| format!("@var {}", type_text(kind, source)))
                .into_iter()
                .collect(),
        ),
        _ => None,
    }
}

/// The PHPDoc tags, like `@param int $a`, for the PHP declaration that `code` starts with (without
/// `<?php`; a class needs only its header). `None` if it starts with something else or if the
/// declaration already has a PHPDoc block.
#[must_use]
pub fn phpdoc_tags(code: &str) -> Option<Vec<String>> {
    let mut parser = Parser::new();
    parser
        .set_language(&Language::from(tree_sitter_php::LANGUAGE_PHP))
        .ok()?;
    let complete = code.trim_end().ends_with([';', '}']);

    // A member, a promoted property or a function, which reads like a method.
    let end = if complete { "" } else { ";" };
    let member = format!("<?php class A {{ {code}{end}\n}}");
    let tree = parser.parse(&member, None)?;
    let class = first_item(tree.root_node(), &member);
    if let Some(body) = class.and_then(|class| class.child_by_field_name("body"))
        && let Some(item) = first_item(body, &member)
        && let Some(tags) = tags_of(item, &member)
    {
        return Some(tags);
    }

    let end = if complete { "" } else { " {}" };
    let top = format!("<?php {code}{end}");
    let tree = parser.parse(&top, None)?;
    tags_of(first_item(tree.root_node(), &top)?, &top)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(code: &str) -> Vec<String> {
        phpdoc_tags(code).unwrap_or_else(|| panic!("no declaration: {code}"))
    }

    #[test]
    fn functions_and_methods() {
        assert_eq!(
            tags("function add(int $a, string $name = 'x', $c = 1): bool { return true; }"),
            [
                "@param int    $a",
                "@param string $name",
                "@param        $c",
                "@return bool"
            ]
        );
        assert_eq!(tags("function f($a, $b) {}"), ["@param $a", "@param $b"]);
        assert_eq!(
            tags("#[Pure]\n#[A('x')]\nfinal public static function &get(): ?Foo\\Bar {}"),
            ["@return Foo\\Bar|null"]
        );
        assert_eq!(
            tags("abstract protected function run(self $x): static;"),
            ["@param self $x", "@return static"]
        );
        assert_eq!(tags("// note\nfunction f(): never {}"), ["@return never"]);
    }

    #[test]
    fn kinds_of_parameters() {
        assert_eq!(tags("function f(?int $a) {}"), ["@param int|null $a"]);
        assert_eq!(
            tags("function f(int | string $a) {}"),
            ["@param int|string $a"]
        );
        assert_eq!(
            tags("function f((A&B)|null $a) {}"),
            ["@param (A&B)|null $a"]
        );
        assert_eq!(tags("function f(A $a = null) {}"), ["@param A|null $a"]);
        assert_eq!(tags("function f(mixed $a = NULL) {}"), ["@param mixed $a"]);
        assert_eq!(tags("function f(array &$a) {}"), ["@param array $a"]);
        assert_eq!(tags("function f(int ...$a) {}"), ["@param int ...$a"]);
        assert_eq!(tags("function f(int &...$a) {}"), ["@param int ...$a"]);
    }

    #[test]
    fn void_and_constructors_return_nothing() {
        assert!(tags("function f(): void {}").is_empty());
        assert_eq!(
            tags("public function __construct(private readonly int $a, protected ?B $b = null) {}"),
            ["@param int    $a", "@param B|null $b"]
        );
    }

    #[test]
    fn exceptions_are_listed_once() {
        let code = "function f(): int {
            if ($a) { throw new A('x'); }
            $b = $c ?? throw new \\B\\C();
            throw new A();
        }";
        assert_eq!(tags(code), ["@return int", "@throws A", "@throws \\B\\C"]);
        // Thrown by other code, of an unknown class or caught here.
        let code = "function f() {
            $f = function () { throw new A(); };
            $g = fn () => throw new B();
            $h = new class { function x() { throw new C(); } };
            throw $e;
            throw new $class;
            throw new static;
            try { throw new D(); } catch (X | D $e) { throw new E(); } finally { throw new F(); }
            try { throw new G(); } catch (\\Throwable) {}
        }";
        assert_eq!(tags(code), ["@throws E", "@throws F"]);
    }

    #[test]
    fn properties_and_constants() {
        assert_eq!(tags("private ?int $a = null;"), ["@var int|null"]);
        assert_eq!(tags("public static $a;"), ["@var mixed"]);
        assert_eq!(tags("public string $a { get => 'x'; }"), ["@var string"]);
        // Promoted properties, cut in front of the comma or bracket.
        assert_eq!(tags("private readonly Foo $a"), ["@var Foo"]);
        assert_eq!(tags("protected int $a = 1"), ["@var int"]);
        assert_eq!(tags("final public const string A = 'x';"), ["@var string"]);
        assert!(tags("const A = 1;").is_empty());
    }

    #[test]
    fn class_like_types_have_no_tags() {
        for code in [
            "class A",
            "#[X] final readonly class A extends B implements C",
            "interface A {}",
            "trait A",
            "enum A: string",
        ] {
            assert!(tags(code).is_empty(), "{code}");
        }
    }

    #[test]
    fn other_code_has_no_tags() {
        for code in [
            "",
            "$a = 1;",
            "foo($a);",
            "if ($a) { b(); }",
            "return function (int $a) {};",
            "namespace App;",
            "use App\\A;",
            "int $a",
            "string $a, int $b",
            "/** Has one. */ function f(int $a) {}",
            "/** Has one. */ class A",
        ] {
            assert_eq!(phpdoc_tags(code), None, "{code}");
        }
    }
}
