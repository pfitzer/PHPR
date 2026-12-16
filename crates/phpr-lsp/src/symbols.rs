//! Workspace symbols: the parameters of `workspace/symbol` and the parsing of its answer, for
//! `Go to Class` and `Go to Symbol`.

use std::path::PathBuf;

use serde_json::{Value, json};

/// The kind of a symbol, as far as PHPR tells them apart (`SymbolKind` of the protocol).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    /// A class.
    Class,
    /// An interface.
    Interface,
    /// An enum.
    Enum,
    /// A trait (reported as a class or an interface by some servers, as a struct by others).
    Trait,
    /// A function.
    Function,
    /// A method or a constructor.
    Method,
    /// A property or a field.
    Property,
    /// A constant or an enum case.
    Constant,
    /// A namespace or a module.
    Namespace,
    /// Anything else.
    Other,
}

impl SymbolKind {
    /// The kind for a number of the protocol.
    #[must_use]
    pub fn from_lsp(kind: u64) -> SymbolKind {
        match kind {
            2..=4 => SymbolKind::Namespace,
            5 => SymbolKind::Class,
            6 | 9 => SymbolKind::Method,
            7 | 8 => SymbolKind::Property,
            10 => SymbolKind::Enum,
            11 => SymbolKind::Interface,
            12 => SymbolKind::Function,
            14 | 22 => SymbolKind::Constant,
            23 => SymbolKind::Trait,
            _ => SymbolKind::Other,
        }
    }

    /// Whether `Go to Class` lists it: classes, interfaces, traits and enums.
    #[must_use]
    pub fn is_class_like(self) -> bool {
        matches!(
            self,
            SymbolKind::Class | SymbolKind::Interface | SymbolKind::Enum | SymbolKind::Trait
        )
    }
}

/// A symbol of the project and where it is declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSymbol {
    /// The name, without its container.
    pub name: String,
    /// The kind.
    pub kind: SymbolKind,
    /// The namespace or class it is in; empty at the top level.
    pub container: String,
    /// The file.
    pub path: PathBuf,
    /// Zero-based line of the declaration.
    pub line: u32,
    /// Zero-based column of the declaration in UTF-16 code units.
    pub character: u32,
}

/// The parameters of `workspace/symbol`.
#[must_use]
pub fn workspace_symbol_params(query: &str) -> Value {
    json!({"query": query})
}

/// The symbols in the answer to `workspace/symbol`: a list of `SymbolInformation` or
/// `WorkspaceSymbol`, or `null`. Entries that do not point to a local file are skipped (a
/// `WorkspaceSymbol` without a range counts as the start of its file); the order of the server is
/// kept.
///
/// `to_path` gives the path of a URI of the server.
#[must_use]
pub fn parse_workspace_symbols(
    result: &Value,
    to_path: impl Fn(&str) -> Option<PathBuf>,
) -> Vec<WorkspaceSymbol> {
    let Some(entries) = result.as_array() else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let qualified = entry.get("name")?.as_str()?;
            let (qualifier, name) = split_qualified(qualified);
            let kind = SymbolKind::from_lsp(entry.get("kind")?.as_u64()?);
            let location = entry.get("location")?;
            let path = to_path(location.get("uri")?.as_str()?)?;
            let start = location.get("range").and_then(|range| range.get("start"));
            let number = |field: &str| {
                start
                    .and_then(|start| start.get(field))
                    .and_then(Value::as_u64)
                    .and_then(|value| u32::try_from(value).ok())
                    .unwrap_or(0)
            };
            Some(WorkspaceSymbol {
                name: name.to_owned(),
                kind,
                container: if qualifier.is_empty() {
                    entry
                        .get("containerName")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                } else {
                    qualifier.to_owned()
                },
                path,
                line: number("line"),
                character: number("character"),
            })
        })
        .collect()
}

/// Splits `App\Models\User::find` into the container `App\Models\User` and the name `find`. The
/// backend reports names fully qualified; a plain name has no container.
fn split_qualified(name: &str) -> (&str, &str) {
    if let Some((container, member)) = name.rsplit_once("::") {
        return (container, member);
    }
    match name.rsplit_once('\\') {
        Some((namespace, short)) => (namespace, short),
        None => ("", name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_path(uri: &str) -> Option<PathBuf> {
        uri.strip_prefix("file://").map(PathBuf::from)
    }

    #[test]
    fn maps_the_kinds_of_the_protocol() {
        assert_eq!(SymbolKind::from_lsp(5), SymbolKind::Class);
        assert_eq!(SymbolKind::from_lsp(11), SymbolKind::Interface);
        assert_eq!(SymbolKind::from_lsp(6), SymbolKind::Method);
        assert_eq!(SymbolKind::from_lsp(14), SymbolKind::Constant);
        assert_eq!(SymbolKind::from_lsp(99), SymbolKind::Other);
        assert!(SymbolKind::Trait.is_class_like());
        assert!(!SymbolKind::Method.is_class_like());
    }

    #[test]
    fn parses_symbols_with_container_and_position() {
        let result = json!([
            {"name": "Foo", "kind": 5, "containerName": "App\\Models",
             "location": {"uri": "file:///srv/Foo.php",
                          "range": {"start": {"line": 3, "character": 6},
                                    "end": {"line": 3, "character": 9}}}},
            {"name": "bar", "kind": 6,
             "location": {"uri": "file:///srv/Foo.php",
                          "range": {"start": {"line": 5, "character": 20},
                                    "end": {"line": 5, "character": 23}}}},
        ]);
        let symbols = parse_workspace_symbols(&result, to_path);
        assert_eq!(symbols.len(), 2);
        assert_eq!(symbols[0].name, "Foo");
        assert_eq!(symbols[0].kind, SymbolKind::Class);
        assert_eq!(symbols[0].container, "App\\Models");
        assert_eq!((symbols[0].line, symbols[0].character), (3, 6));
        assert_eq!(symbols[1].container, "");
        assert_eq!(symbols[1].kind, SymbolKind::Method);
    }

    #[test]
    fn splits_the_qualified_names_of_the_backend() {
        assert_eq!(
            split_qualified("App\\Models\\User"),
            ("App\\Models", "User")
        );
        assert_eq!(split_qualified("App\\User::find"), ("App\\User", "find"));
        assert_eq!(split_qualified("strlen"), ("", "strlen"));
        let result = json!([{"name": "App\\User::MAX", "kind": 14, "containerName": "Other",
            "location": {"uri": "file:///u.php"}}]);
        let symbols = parse_workspace_symbols(&result, to_path);
        assert_eq!(symbols[0].name, "MAX");
        assert_eq!(symbols[0].container, "App\\User");
    }

    #[test]
    fn a_symbol_without_a_range_starts_its_file() {
        let result = json!([{"name": "Foo", "kind": 5, "location": {"uri": "file:///a.php"}}]);
        let symbols = parse_workspace_symbols(&result, to_path);
        assert_eq!((symbols[0].line, symbols[0].character), (0, 0));
    }

    #[test]
    fn skips_foreign_and_broken_entries_and_null() {
        let result = json!([
            {"name": "A", "kind": 5, "location": {"uri": "http://x/a"}},
            {"name": "B", "location": {"uri": "file:///b.php"}},
            {"kind": 5, "location": {"uri": "file:///c.php"}},
            {"name": "D", "kind": 5, "location": {"uri": "file:///d.php"}},
        ]);
        let symbols = parse_workspace_symbols(&result, to_path);
        assert_eq!(symbols.len(), 1);
        assert_eq!(symbols[0].name, "D");
        assert!(parse_workspace_symbols(&Value::Null, to_path).is_empty());
    }

    #[test]
    fn the_request_carries_the_query() {
        assert_eq!(workspace_symbol_params("Foo")["query"], "Foo");
    }
}
