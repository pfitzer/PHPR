//! Formatting and organizing imports: the parameters of `textDocument/formatting`,
//! `textDocument/rangeFormatting` and `textDocument/codeAction`, and the parsing of their answers.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::rename::{TextEdit, TextRange, WorkspaceEdit, parse_edits, parse_workspace_edit};

/// The code action kind of `Optimize Imports`.
pub const ORGANIZE_IMPORTS: &str = "source.organizeImports";

/// How the server indents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatOptions {
    /// The width of an indent.
    pub tab_size: u32,
    /// Spaces instead of tab characters.
    pub insert_spaces: bool,
}

impl FormatOptions {
    fn to_json(self) -> Value {
        json!({"tabSize": self.tab_size, "insertSpaces": self.insert_spaces})
    }
}

/// The parameters of `textDocument/formatting`.
#[must_use]
pub fn formatting_params(uri: &str, options: FormatOptions) -> Value {
    json!({"textDocument": {"uri": uri}, "options": options.to_json()})
}

/// The parameters of `textDocument/rangeFormatting`.
#[must_use]
pub fn range_formatting_params(uri: &str, range: TextRange, options: FormatOptions) -> Value {
    let mut params = formatting_params(uri, options);
    params["range"] = range_json(range);
    params
}

fn range_json(range: TextRange) -> Value {
    json!({
        "start": {"line": range.line, "character": range.character},
        "end": {"line": range.end_line, "character": range.end_character},
    })
}

/// The parameters of `textDocument/codeAction` for the actions of one `kind` on `range`.
#[must_use]
pub fn code_action_params(uri: &str, range: TextRange, kind: &str) -> Value {
    json!({
        "textDocument": {"uri": uri},
        "range": range_json(range),
        "context": {"diagnostics": [], "only": [kind]},
    })
}

/// A code action that changes text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeAction {
    /// What the user would see.
    pub title: String,
    /// The changes it makes.
    pub edit: WorkspaceEdit,
}

/// The edits in the answer to a formatting request (`null` means nothing to change).
#[must_use]
pub fn parse_formatting(result: &Value) -> Vec<TextEdit> {
    parse_edits(result)
}

/// The code actions of the answer to `textDocument/codeAction` that carry their changes; commands
/// and actions that still have to be resolved are skipped.
#[must_use]
pub fn parse_code_actions(
    result: &Value,
    to_path: impl Fn(&str) -> Option<PathBuf>,
) -> Vec<CodeAction> {
    let Some(actions) = result.as_array() else {
        return Vec::new();
    };
    actions
        .iter()
        .filter_map(|action| {
            let edit = parse_workspace_edit(action.get("edit")?, &to_path);
            Some(CodeAction {
                title: action.get("title")?.as_str()?.to_owned(),
                edit,
            })
        })
        .filter(|action| action.edit.count() > 0 || action.edit.unsupported)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTIONS: FormatOptions = FormatOptions {
        tab_size: 4,
        insert_spaces: true,
    };

    fn to_path(uri: &str) -> Option<PathBuf> {
        uri.strip_prefix("file://").map(PathBuf::from)
    }

    #[test]
    fn the_parameters_carry_the_indent_and_the_range() {
        let params = formatting_params("file:///a.php", OPTIONS);
        assert_eq!(params["options"]["tabSize"], 4);
        assert_eq!(params["options"]["insertSpaces"], true);
        let range = TextRange {
            line: 1,
            character: 2,
            end_line: 3,
            end_character: 4,
        };
        let params = range_formatting_params("file:///a.php", range, OPTIONS);
        assert_eq!(params["range"]["end"]["line"], 3);
        let params = code_action_params("file:///a.php", range, ORGANIZE_IMPORTS);
        assert_eq!(params["context"]["only"][0], "source.organizeImports");
    }

    #[test]
    fn formatting_edits_are_read_and_null_is_nothing() {
        let result = json!([{"range": {"start": {"line": 0, "character": 0},
            "end": {"line": 2, "character": 0}}, "newText": "<?php\n"}]);
        assert_eq!(parse_formatting(&result).len(), 1);
        assert!(parse_formatting(&Value::Null).is_empty());
    }

    #[test]
    fn code_actions_without_changes_are_skipped() {
        let edit = json!({"changes": {"file:///a.php": [{"range": {
            "start": {"line": 2, "character": 0}, "end": {"line": 3, "character": 0}},
            "newText": ""}]}});
        let result = json!([
            {"title": "Remove all unused imports", "kind": ORGANIZE_IMPORTS, "edit": edit},
            {"title": "A command", "command": {"title": "x", "command": "y"}},
            {"title": "Empty", "edit": {"changes": {}}},
        ]);
        let actions = parse_code_actions(&result, to_path);
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].title, "Remove all unused imports");
        assert_eq!(actions[0].edit.count(), 1);
        assert!(parse_code_actions(&Value::Null, to_path).is_empty());
    }
}
