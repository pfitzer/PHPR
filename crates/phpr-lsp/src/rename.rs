//! Rename: the parameters of `textDocument/prepareRename` and `textDocument/rename` and the
//! parsing of their answers (a `WorkspaceEdit`).

use std::path::PathBuf;

use serde_json::{Value, json};

/// A range of a document as the protocol has it: zero-based lines, columns in UTF-16 units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextRange {
    /// Line of the start.
    pub line: u32,
    /// Column of the start.
    pub character: u32,
    /// Line of the end.
    pub end_line: u32,
    /// Column of the end.
    pub end_character: u32,
}

/// One replacement in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    /// The replaced range.
    pub range: TextRange,
    /// The text that takes its place.
    pub new_text: String,
}

/// The replacements in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEdits {
    /// The file.
    pub path: PathBuf,
    /// The replacements; they do not overlap.
    pub edits: Vec<TextEdit>,
}

/// What a rename changes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkspaceEdit {
    /// The files with their replacements, in the order of the server.
    pub files: Vec<FileEdits>,
    /// The server also asked to create, rename or delete files, which PHPR does not do; the
    /// edit must then not be applied.
    pub unsupported: bool,
}

impl WorkspaceEdit {
    /// How many replacements there are in all.
    #[must_use]
    pub fn count(&self) -> usize {
        self.files.iter().map(|file| file.edits.len()).sum()
    }
}

/// What `textDocument/prepareRename` says about the symbol at a position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrepareRename {
    /// The range of the name, if the server says.
    pub range: Option<TextRange>,
    /// The name as it is now, if the server says; without it the text of `range` counts.
    pub placeholder: Option<String>,
}

/// The parameters of `textDocument/rename`.
#[must_use]
pub fn rename_params(uri: &str, line: u32, character: u32, new_name: &str) -> Value {
    json!({
        "textDocument": {"uri": uri},
        "position": {"line": line, "character": character},
        "newName": new_name,
    })
}

pub(crate) fn parse_range(range: &Value) -> Option<TextRange> {
    let number = |end: &str, field: &str| {
        range
            .get(end)?
            .get(field)?
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
    };
    Some(TextRange {
        line: number("start", "line")?,
        character: number("start", "character")?,
        end_line: number("end", "line")?,
        end_character: number("end", "character")?,
    })
}

/// The answer to `textDocument/prepareRename`: a range, a range with a placeholder, or the
/// default behavior; `None` if the symbol cannot be renamed (`null`).
#[must_use]
pub fn parse_prepare_rename(result: &Value) -> Option<PrepareRename> {
    if result.is_null() {
        return None;
    }
    if result.get("defaultBehavior").and_then(Value::as_bool) == Some(true) {
        return Some(PrepareRename {
            range: None,
            placeholder: None,
        });
    }
    match result.get("range") {
        Some(range) => Some(PrepareRename {
            range: Some(parse_range(range)?),
            placeholder: result
                .get("placeholder")
                .and_then(Value::as_str)
                .map(str::to_owned),
        }),
        // A bare range.
        None => Some(PrepareRename {
            range: Some(parse_range(result)?),
            placeholder: None,
        }),
    }
}

pub(crate) fn parse_edits(edits: &Value) -> Vec<TextEdit> {
    edits
        .as_array()
        .map(|edits| {
            edits
                .iter()
                .filter_map(|edit| {
                    Some(TextEdit {
                        range: parse_range(edit.get("range")?)?,
                        new_text: edit.get("newText")?.as_str()?.to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The `WorkspaceEdit` in the answer to `textDocument/rename`: the `changes` of file URIs, or the
/// `documentChanges` with their text edits. Files that are not local are skipped.
///
/// `to_path` gives the path of a URI of the server.
#[must_use]
pub fn parse_workspace_edit(
    result: &Value,
    to_path: impl Fn(&str) -> Option<PathBuf>,
) -> WorkspaceEdit {
    let mut edit = WorkspaceEdit::default();
    let add = |uri: &str, edits: Vec<TextEdit>, edit: &mut WorkspaceEdit| {
        let Some(path) = to_path(uri) else {
            return;
        };
        if edits.is_empty() {
            return;
        }
        match edit.files.iter_mut().find(|file| file.path == path) {
            Some(file) => file.edits.extend(edits),
            None => edit.files.push(FileEdits { path, edits }),
        }
    };
    if let Some(changes) = result.get("changes").and_then(Value::as_object) {
        for (uri, edits) in changes {
            add(uri, parse_edits(edits), &mut edit);
        }
    }
    if let Some(changes) = result.get("documentChanges").and_then(Value::as_array) {
        for change in changes {
            if change.get("kind").is_some() {
                edit.unsupported = true;
            } else if let Some(uri) = change
                .get("textDocument")
                .and_then(|document| document.get("uri"))
                .and_then(Value::as_str)
            {
                add(
                    uri,
                    parse_edits(change.get("edits").unwrap_or(&Value::Null)),
                    &mut edit,
                );
            }
        }
    }
    edit
}

/// The char offset of a position in `text`: the start of the line plus the column, counted in
/// UTF-16 units and clamped to the end of the line. `None` if the line does not exist.
fn char_offset(text: &str, line: u32, character: u32) -> Option<usize> {
    let chars: Vec<char> = text.chars().collect();
    let mut start = 0;
    for _ in 0..line {
        let newline = chars[start..].iter().position(|&c| c == '\n')?;
        start += newline + 1;
    }
    let mut units = 0u32;
    let mut at = start;
    while let Some(&c) = chars.get(at) {
        let crlf = c == '\r' && chars.get(at + 1) == Some(&'\n');
        if c == '\n' || crlf || units >= character {
            break;
        }
        units += u32::try_from(c.len_utf16()).unwrap_or(1);
        at += 1;
    }
    Some(at)
}

/// The replacements as char ranges of `text` with their new text, sorted by position. `None` if a
/// range lies outside the text, ends before it starts, or two of them overlap.
#[must_use]
pub fn char_edits(text: &str, edits: &[TextEdit]) -> Option<Vec<(std::ops::Range<usize>, String)>> {
    let mut found = Vec::with_capacity(edits.len());
    for edit in edits {
        let start = char_offset(text, edit.range.line, edit.range.character)?;
        let end = char_offset(text, edit.range.end_line, edit.range.end_character)?;
        if end < start {
            return None;
        }
        found.push((start..end, edit.new_text.clone()));
    }
    found.sort_by_key(|(range, _)| (range.start, range.end));
    if found.windows(2).any(|pair| pair[0].0.end > pair[1].0.start) {
        return None;
    }
    Some(found)
}

/// `text` with the replacements applied; `None` as for [`char_edits`].
#[must_use]
pub fn apply_edits(text: &str, edits: &[TextEdit]) -> Option<String> {
    let found = char_edits(text, edits)?;
    let chars: Vec<char> = text.chars().collect();
    let mut result = String::with_capacity(text.len());
    let mut at = 0;
    for (range, new_text) in found {
        result.extend(&chars[at..range.start]);
        result.push_str(&new_text);
        at = range.end;
    }
    result.extend(&chars[at..]);
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(line: u32, from: u32, to: u32) -> Value {
        json!({"start": {"line": line, "character": from}, "end": {"line": line, "character": to}})
    }

    fn to_path(uri: &str) -> Option<PathBuf> {
        uri.strip_prefix("file://").map(PathBuf::from)
    }

    #[test]
    fn prepare_answers_in_their_three_forms() {
        let with = parse_prepare_rename(&json!({"range": range(1, 6, 9), "placeholder": "Foo"}));
        assert_eq!(
            with.as_ref().and_then(|p| p.placeholder.as_deref()),
            Some("Foo")
        );
        assert_eq!(with.and_then(|p| p.range).map(|r| r.character), Some(6));
        let bare = parse_prepare_rename(&range(2, 3, 5)).unwrap_or(PrepareRename {
            range: None,
            placeholder: None,
        });
        assert_eq!(bare.range.map(|r| (r.line, r.end_character)), Some((2, 5)));
        assert_eq!(bare.placeholder, None);
        let default = parse_prepare_rename(&json!({"defaultBehavior": true}));
        assert_eq!(default.map(|p| p.range), Some(None));
        assert_eq!(parse_prepare_rename(&Value::Null), None);
    }

    #[test]
    fn changes_are_read_per_file() {
        let result = json!({"changes": {
            "file:///a.php": [{"range": range(1, 6, 9), "newText": "Bar"}],
            "file:///b.php": [{"range": range(2, 9, 12), "newText": "Bar"},
                              {"range": range(5, 0, 3), "newText": "Bar"}],
            "http://x/c.php": [{"range": range(0, 0, 1), "newText": "Bar"}],
        }});
        let edit = parse_workspace_edit(&result, to_path);
        assert_eq!(edit.files.len(), 2);
        assert_eq!(edit.count(), 3);
        assert!(!edit.unsupported);
        let b = edit
            .files
            .iter()
            .find(|f| f.path.as_path() == std::path::Path::new("/b.php"));
        assert_eq!(b.map(|f| f.edits.len()), Some(2));
    }

    #[test]
    fn document_changes_are_read_and_file_operations_are_flagged() {
        let result = json!({"documentChanges": [
            {"textDocument": {"uri": "file:///a.php", "version": 1},
             "edits": [{"range": range(1, 6, 9), "newText": "Bar"}]},
            {"textDocument": {"uri": "file:///a.php", "version": 1},
             "edits": [{"range": range(3, 0, 3), "newText": "Bar"}]},
            {"kind": "rename", "oldUri": "file:///a.php", "newUri": "file:///Bar.php"},
        ]});
        let edit = parse_workspace_edit(&result, to_path);
        assert_eq!(edit.files.len(), 1);
        assert_eq!(edit.files[0].edits.len(), 2);
        assert!(edit.unsupported);
        assert_eq!(
            parse_workspace_edit(&Value::Null, to_path),
            WorkspaceEdit::default()
        );
    }

    fn edit(line: u32, from: u32, to: u32, text: &str) -> TextEdit {
        TextEdit {
            range: TextRange {
                line,
                character: from,
                end_line: line,
                end_character: to,
            },
            new_text: text.to_owned(),
        }
    }

    #[test]
    fn edits_apply_to_a_text_in_any_order() {
        let text = "<?php\nclass Foo {}\n$a = new Foo();\n";
        let edits = [edit(2, 9, 12, "Bar"), edit(1, 6, 9, "Quux")];
        assert_eq!(
            apply_edits(text, &edits).as_deref(),
            Some("<?php\nclass Quux {}\n$a = new Bar();\n")
        );
        let ranges = char_edits(text, &edits).unwrap_or_default();
        assert_eq!(ranges[0].0, 12..15);
    }

    #[test]
    fn columns_count_utf16_units_and_crlf_lines() {
        // The emoji is two UTF-16 units and one char.
        let text = "a\u{1F600}b Foo\r\nFoo\r\n";
        let edits = [edit(0, 5, 8, "Bar"), edit(1, 0, 3, "Bar")];
        assert_eq!(
            apply_edits(text, &edits).as_deref(),
            Some("a\u{1F600}b Bar\r\nBar\r\n")
        );
    }

    #[test]
    fn bad_ranges_and_overlaps_are_refused() {
        let text = "abc\n";
        assert_eq!(apply_edits(text, &[edit(5, 0, 1, "x")]), None);
        assert_eq!(
            apply_edits(text, &[edit(0, 0, 2, "x"), edit(0, 1, 3, "y")]),
            None
        );
        // A column past the end of the line stops at its end.
        assert_eq!(
            apply_edits(text, &[edit(0, 1, 99, "x")]).as_deref(),
            Some("ax\n")
        );
        assert_eq!(
            apply_edits(text, &[edit(0, 3, 3, "d")]).as_deref(),
            Some("abcd\n")
        );
    }

    #[test]
    fn the_request_carries_the_new_name() {
        let params = rename_params("file:///a.php", 1, 7, "Bar");
        assert_eq!(params["newName"], "Bar");
        assert_eq!(params["position"]["character"], 7);
    }
}
