//! Intention actions and quick fixes (`Alt+Enter`): the parameters of `textDocument/codeAction`
//! for a caret or a selection, the parsing of the actions, and `codeAction/resolve` for the ones
//! that carry no changes yet.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::rename::{TextRange, WorkspaceEdit, parse_workspace_edit};

/// One entry of the `Alt+Enter` popup.
#[derive(Debug, Clone, PartialEq)]
pub struct Intention {
    /// What the user sees.
    pub title: String,
    /// The kind of the action (`quickfix`, `refactor.extract`, ...), if the server says.
    pub kind: Option<String>,
    /// The server wants this one first (`isPreferred`).
    pub preferred: bool,
    /// The changes it makes, if the server sent them with the action.
    pub edit: Option<WorkspaceEdit>,
    /// The action as the server sent it, when its changes have to be asked for with
    /// `codeAction/resolve`.
    pub unresolved: Option<Value>,
}

impl Intention {
    /// Whether the action is a quick fix.
    #[must_use]
    pub fn is_quick_fix(&self) -> bool {
        self.kind_is("quickfix")
    }

    /// Whether the kind is `kind` or one below it (`refactor` covers `refactor.extract`).
    #[must_use]
    pub fn kind_is(&self, kind: &str) -> bool {
        self.kind.as_deref().is_some_and(|own| {
            own == kind
                || own
                    .strip_prefix(kind)
                    .is_some_and(|rest| rest.starts_with('.'))
        })
    }
}

/// The parameters of `textDocument/codeAction` for every kind of action on `range` (a caret is an
/// empty range). The server finds the problems at the range itself.
#[must_use]
pub fn intention_params(uri: &str, range: TextRange) -> Value {
    json!({
        "textDocument": {"uri": uri},
        "range": {
            "start": {"line": range.line, "character": range.character},
            "end": {"line": range.end_line, "character": range.end_character},
        },
        // `Invoked`: the user asked.
        "context": {"diagnostics": [], "triggerKind": 1},
    })
}

/// The actions in the answer to `textDocument/codeAction`. Entries that are commands without
/// changes, that are disabled or that have no title are left out; an action without changes but
/// with `data` is kept to be resolved when it is chosen.
#[must_use]
pub fn parse_intentions(
    result: &Value,
    to_path: impl Fn(&str) -> Option<PathBuf>,
) -> Vec<Intention> {
    let Some(actions) = result.as_array() else {
        return Vec::new();
    };
    actions
        .iter()
        .filter(|action| action.get("disabled").is_none())
        .filter_map(|action| {
            let title = action.get("title")?.as_str()?.to_owned();
            let kind = action
                .get("kind")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let preferred = action.get("isPreferred").and_then(Value::as_bool) == Some(true);
            match action.get("edit") {
                Some(edit) => {
                    let edit = parse_workspace_edit(edit, &to_path);
                    (edit.count() > 0 || edit.unsupported).then_some(Intention {
                        title,
                        kind,
                        preferred,
                        edit: Some(edit),
                        unresolved: None,
                    })
                }
                None => action.get("data").map(|_| Intention {
                    title,
                    kind,
                    preferred,
                    edit: None,
                    unresolved: Some(action.clone()),
                }),
            }
        })
        .collect()
}

/// The changes in the answer to `codeAction/resolve`; `None` if the answer has none.
#[must_use]
pub fn parse_resolved(
    result: &Value,
    to_path: impl Fn(&str) -> Option<PathBuf>,
) -> Option<WorkspaceEdit> {
    let edit = parse_workspace_edit(result.get("edit")?, to_path);
    (edit.count() > 0 || edit.unsupported).then_some(edit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_path(uri: &str) -> Option<PathBuf> {
        uri.strip_prefix("file://").map(PathBuf::from)
    }

    fn edit_of(uri: &str) -> Value {
        json!({"changes": {uri: [{"range": {"start": {"line": 0, "character": 0},
            "end": {"line": 0, "character": 1}}, "newText": "x"}]}})
    }

    #[test]
    fn the_parameters_name_the_range_and_ask_for_every_kind() {
        let params = intention_params(
            "file:///a.php",
            TextRange {
                line: 1,
                character: 2,
                end_line: 3,
                end_character: 4,
            },
        );
        assert_eq!(params["range"]["start"]["character"], 2);
        assert_eq!(params["range"]["end"]["line"], 3);
        assert!(params["context"].get("only").is_none());
    }

    #[test]
    fn actions_with_changes_and_resolvable_ones_are_kept() {
        let result = json!([
            {"title": "Alias", "kind": "refactor.rewrite", "edit": edit_of("file:///a.php")},
            {"title": "Remove import", "kind": "quickfix", "isPreferred": true,
                "data": {"action_kind": "x"}},
            {"title": "Only a command", "command": {"title": "c", "command": "c"}},
            {"title": "Off", "disabled": {"reason": "no"}, "data": {}},
            {"title": "Empty", "edit": {"changes": {}}},
            {"kind": "quickfix", "data": {}},
        ]);
        let found = parse_intentions(&result, to_path);
        let titles: Vec<&str> = found.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Alias", "Remove import"]);
        assert!(found[0].edit.is_some() && found[0].unresolved.is_none());
        assert!(found[1].edit.is_none() && found[1].unresolved.is_some());
        assert!(found[1].preferred && found[1].is_quick_fix());
        assert!(parse_intentions(&Value::Null, to_path).is_empty());
    }

    #[test]
    fn a_kind_covers_the_kinds_below_it() {
        let action = |kind: &str| Intention {
            title: String::new(),
            kind: Some(kind.to_owned()),
            preferred: false,
            edit: None,
            unresolved: None,
        };
        assert!(action("refactor.extract").kind_is("refactor"));
        assert!(action("refactor.extract").kind_is("refactor.extract"));
        assert!(!action("refactorx").kind_is("refactor"));
        assert!(!action("quickfix").kind_is("refactor"));
    }

    #[test]
    fn a_resolved_action_carries_its_changes() {
        let resolved = json!({"title": "t", "edit": edit_of("file:///a.php")});
        assert_eq!(
            parse_resolved(&resolved, to_path).map(|edit| edit.count()),
            Some(1)
        );
        assert!(parse_resolved(&json!({"title": "t"}), to_path).is_none());
    }
}
