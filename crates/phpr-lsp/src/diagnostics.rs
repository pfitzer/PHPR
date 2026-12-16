//! Pull diagnostics: the requests `textDocument/diagnostic` and `workspace/diagnostic` and the
//! parsing of their answers, for the underlines of the editor and the `Problems` tool window.

use std::path::PathBuf;

use serde_json::{Value, json};

/// How serious a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// An error.
    Error,
    /// A warning.
    Warning,
    /// Information (a weak warning in PhpStorm).
    Information,
    /// A hint.
    Hint,
}

impl Severity {
    /// The severity for a number of the protocol; a missing one counts as an error.
    #[must_use]
    pub fn from_lsp(severity: Option<u64>) -> Severity {
        match severity {
            Some(2) => Severity::Warning,
            Some(3) => Severity::Information,
            Some(4) => Severity::Hint,
            _ => Severity::Error,
        }
    }
}

/// One problem found by the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Zero-based line of the start.
    pub line: u32,
    /// Zero-based column of the start in UTF-16 code units.
    pub character: u32,
    /// Zero-based line of the end.
    pub end_line: u32,
    /// Zero-based column of the end in UTF-16 code units.
    pub end_character: u32,
    /// How serious it is.
    pub severity: Severity,
    /// The message.
    pub message: String,
    /// The code of the rule (`unknown_class`); empty if there is none.
    pub code: String,
}

/// The problems of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiagnostics {
    /// The file.
    pub path: PathBuf,
    /// Its problems, in the order of the server.
    pub items: Vec<Diagnostic>,
}

/// The parameters of `textDocument/diagnostic`.
#[must_use]
pub fn document_diagnostic_params(uri: &str) -> Value {
    json!({"textDocument": {"uri": uri}})
}

/// The parameters of `workspace/diagnostic`: no earlier results are given, so every file comes
/// with its problems in full.
#[must_use]
pub fn workspace_diagnostic_params() -> Value {
    json!({"previousResultIds": []})
}

/// The problems in a list of `Diagnostic` objects of the protocol; broken entries are skipped.
#[must_use]
pub fn parse_diagnostics(items: &Value) -> Vec<Diagnostic> {
    let Some(items) = items.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let range = item.get("range")?;
            let number = |end: &str, field: &str| {
                range
                    .get(end)
                    .and_then(|position| position.get(field))
                    .and_then(Value::as_u64)
                    .and_then(|value| u32::try_from(value).ok())
            };
            let code = match item.get("code") {
                Some(Value::String(code)) => code.clone(),
                Some(Value::Number(code)) => code.to_string(),
                _ => String::new(),
            };
            Some(Diagnostic {
                line: number("start", "line")?,
                character: number("start", "character")?,
                end_line: number("end", "line")?,
                end_character: number("end", "character")?,
                severity: Severity::from_lsp(item.get("severity").and_then(Value::as_u64)),
                message: item.get("message")?.as_str()?.to_owned(),
                code,
            })
        })
        .collect()
}

/// The answer to `textDocument/diagnostic`: the problems of a full report; `None` for an
/// `unchanged` report (the earlier answer still holds) or anything else.
#[must_use]
pub fn parse_document_report(result: &Value) -> Option<Vec<Diagnostic>> {
    if result.get("kind").and_then(Value::as_str) == Some("unchanged") {
        return None;
    }
    Some(parse_diagnostics(result.get("items")?))
}

/// The answer to `workspace/diagnostic`: the problems per file, for the full reports of files
/// that are local; files without problems are left out.
///
/// `to_path` gives the path of a URI of the server.
#[must_use]
pub fn parse_workspace_report(
    result: &Value,
    to_path: impl Fn(&str) -> Option<PathBuf>,
) -> Vec<FileDiagnostics> {
    let Some(reports) = result.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };
    reports
        .iter()
        .filter_map(|report| {
            let path = to_path(report.get("uri")?.as_str()?)?;
            let items = parse_document_report(report)?;
            (!items.is_empty()).then_some(FileDiagnostics { path, items })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(line: u64, severity: u64, message: &str) -> Value {
        json!({"range": {"start": {"line": line, "character": 4},
                         "end": {"line": line, "character": 9}},
               "severity": severity, "code": "unknown_class", "message": message})
    }

    fn to_path(uri: &str) -> Option<PathBuf> {
        uri.strip_prefix("file://").map(PathBuf::from)
    }

    #[test]
    fn parses_the_problems_of_a_full_report() {
        let report =
            json!({"kind": "full", "items": [item(3, 2, "Class X not found"), item(5, 1, "no")]});
        let found = parse_document_report(&report).unwrap_or_default();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].severity, Severity::Warning);
        assert_eq!(found[0].message, "Class X not found");
        assert_eq!(found[0].code, "unknown_class");
        assert_eq!((found[0].line, found[0].character), (3, 4));
        assert_eq!((found[0].end_line, found[0].end_character), (3, 9));
        assert_eq!(found[1].severity, Severity::Error);
    }

    #[test]
    fn an_unchanged_report_and_garbage_give_nothing() {
        assert_eq!(
            parse_document_report(&json!({"kind": "unchanged", "resultId": "1"})),
            None
        );
        assert_eq!(parse_document_report(&Value::Null), None);
        let broken = json!([{"message": "no range"}, {"range": {}, "message": "x"}]);
        assert!(parse_diagnostics(&broken).is_empty());
    }

    #[test]
    fn a_missing_severity_is_an_error_and_a_numeric_code_is_kept() {
        let items = json!([{"range": {"start": {"line": 0, "character": 0},
                                      "end": {"line": 0, "character": 1}},
                            "message": "m", "code": 42}]);
        let found = parse_diagnostics(&items);
        assert_eq!(found[0].severity, Severity::Error);
        assert_eq!(found[0].code, "42");
        assert_eq!(Severity::from_lsp(Some(3)), Severity::Information);
        assert_eq!(Severity::from_lsp(Some(4)), Severity::Hint);
    }

    #[test]
    fn the_workspace_report_lists_the_files_with_problems() {
        let result = json!({"items": [
            {"uri": "file:///a.php", "kind": "full", "items": [item(1, 1, "a")]},
            {"uri": "file:///b.php", "kind": "full", "items": []},
            {"uri": "file:///c.php", "kind": "unchanged", "resultId": "1"},
            {"uri": "http://x/d.php", "kind": "full", "items": [item(1, 1, "d")]},
        ]});
        let files = parse_workspace_report(&result, to_path);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, PathBuf::from("/a.php"));
        assert_eq!(files[0].items.len(), 1);
        assert!(parse_workspace_report(&Value::Null, to_path).is_empty());
    }

    #[test]
    fn the_requests_have_the_shape_of_the_protocol() {
        assert_eq!(
            document_diagnostic_params("file:///a.php")["textDocument"]["uri"],
            "file:///a.php"
        );
        assert_eq!(
            workspace_diagnostic_params()["previousResultIds"],
            json!([])
        );
    }
}
