//! Navigation requests: the parameters of `textDocument/definition` and the parsing of its
//! answer.

use std::path::PathBuf;

use serde_json::{Value, json};

/// A position in a file as the protocol has it: zero-based line, column in UTF-16 code units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// The file.
    pub path: PathBuf,
    /// Zero-based line.
    pub line: u32,
    /// Zero-based column in UTF-16 code units.
    pub character: u32,
}

/// The parameters of a request at a position of a document.
#[must_use]
pub fn position_params(uri: &str, line: u32, character: u32) -> Value {
    json!({
        "textDocument": {"uri": uri},
        "position": {"line": line, "character": character},
    })
}

/// The parameters of `textDocument/references`: the usages of the symbol at a position, without
/// its declaration (as `Find Usages` lists them).
#[must_use]
pub fn references_params(uri: &str, line: u32, character: u32) -> Value {
    let mut params = position_params(uri, line, character);
    params["context"] = json!({"includeDeclaration": false});
    params
}

/// A range of the same file where the symbol at a position occurs (`documentHighlight`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Highlight {
    /// Zero-based line of the start.
    pub line: u32,
    /// Zero-based column of the start in UTF-16 code units.
    pub character: u32,
    /// Zero-based line of the end.
    pub end_line: u32,
    /// Zero-based column of the end in UTF-16 code units.
    pub end_character: u32,
}

/// The ranges in the answer to `textDocument/documentHighlight`; broken entries are skipped.
#[must_use]
pub fn parse_highlights(result: &Value) -> Vec<Highlight> {
    let Some(entries) = result.as_array() else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let range = entry.get("range")?;
            let number = |end: &str, field: &str| {
                range
                    .get(end)?
                    .get(field)?
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok())
            };
            Some(Highlight {
                line: number("start", "line")?,
                character: number("start", "character")?,
                end_line: number("end", "line")?,
                end_character: number("end", "character")?,
            })
        })
        .collect()
}

/// The targets in the answer to `textDocument/definition`: a `Location`, a list of `Location`s or
/// of `LocationLink`s, or `null`. Entries that do not point to a local file are skipped and
/// duplicates are removed; the order of the server is kept.
///
/// `to_path` gives the path of a URI of the server.
#[must_use]
pub fn parse_locations(result: &Value, to_path: impl Fn(&str) -> Option<PathBuf>) -> Vec<Location> {
    let entries: &[Value] = match result {
        Value::Array(items) => items,
        Value::Object(_) => std::slice::from_ref(result),
        _ => &[],
    };
    let mut locations: Vec<Location> = Vec::new();
    for entry in entries {
        // `LocationLink` has `targetUri`/`targetSelectionRange`, `Location` has `uri`/`range`.
        let (uri, range) = match entry.get("targetUri") {
            Some(uri) => (
                uri,
                entry
                    .get("targetSelectionRange")
                    .or(entry.get("targetRange")),
            ),
            None => (entry.get("uri").unwrap_or(&Value::Null), entry.get("range")),
        };
        let Some(path) = uri.as_str().and_then(&to_path) else {
            continue;
        };
        let start = range.and_then(|range| range.get("start"));
        let number = |name: &str| {
            start
                .and_then(|start| start.get(name))
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
        };
        let (Some(line), Some(character)) = (number("line"), number("character")) else {
            continue;
        };
        let location = Location {
            path,
            line,
            character,
        };
        if !locations.contains(&location) {
            locations.push(location);
        }
    }
    locations
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(line: u32, character: u32) -> Value {
        json!({"start": {"line": line, "character": character},
               "end": {"line": line, "character": character + 3}})
    }

    #[test]
    fn the_references_request_leaves_out_the_declaration() {
        let params = references_params("file:///a.php", 2, 5);
        assert_eq!(params["context"]["includeDeclaration"], false);
        assert_eq!(params["position"]["line"], 2);
        assert_eq!(params["textDocument"]["uri"], "file:///a.php");
    }

    #[test]
    fn parses_the_ranges_of_a_highlight_answer() {
        let result = json!([
            {"range": {"start": {"line": 1, "character": 4}, "end": {"line": 1, "character": 7}},
             "kind": 2},
            {"range": {"start": {"line": 5, "character": 0}, "end": {"line": 5, "character": 3}}},
            {"kind": 1},
            {"range": {"start": {"line": -1, "character": 0}, "end": {"line": 0, "character": 0}}},
        ]);
        let found = parse_highlights(&result);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].line, found[0].character), (1, 4));
        assert_eq!((found[1].end_line, found[1].end_character), (5, 3));
        assert!(parse_highlights(&Value::Null).is_empty());
    }

    #[test]
    fn parses_a_single_location() {
        let result = json!({"uri": "file:///srv/a.php", "range": range(3, 6)});
        assert_eq!(
            parse_locations(&result, crate::uri::uri_to_path),
            [Location {
                path: PathBuf::from("/srv/a.php"),
                line: 3,
                character: 6
            }]
        );
    }

    #[test]
    fn parses_lists_links_and_removes_duplicates() {
        let result = json!([
            {"uri": "file:///srv/a.php", "range": range(1, 2)},
            {"uri": "file:///srv/a.php", "range": range(1, 2)},
            {"targetUri": "file:///srv/b.php", "targetRange": range(0, 0),
             "targetSelectionRange": range(4, 9)},
        ]);
        let locations = parse_locations(&result, crate::uri::uri_to_path);
        assert_eq!(locations.len(), 2);
        assert_eq!((locations[1].line, locations[1].character), (4, 9));
    }

    #[test]
    fn skips_unusable_entries() {
        for result in [
            Value::Null,
            json!([]),
            json!("x"),
            json!([{"uri": "http://example.com/a.php", "range": range(0, 0)}]),
            json!([{"uri": "file:///a.php"}]),
            json!([{"uri": "file:///a.php", "range": {"start": {"line": -1, "character": 0}}}]),
        ] {
            assert!(
                parse_locations(&result, crate::uri::uri_to_path).is_empty(),
                "{result}"
            );
        }
    }

    #[test]
    fn builds_position_params() {
        let params = position_params("file:///srv/a%20b.php", 2, 5);
        assert_eq!(params["textDocument"]["uri"], "file:///srv/a%20b.php");
        assert_eq!(params["position"], json!({"line": 2, "character": 5}));
    }
}
