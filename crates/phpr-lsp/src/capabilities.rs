//! What the client offers and what the server answers during `initialize`.

use serde_json::{Value, json};

/// How the server wants to receive document changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncKind {
    /// No synchronization (the server reads files itself).
    None,
    /// The whole text with every change.
    Full,
    /// Ranges with every change.
    #[default]
    Incremental,
}

/// The server's capabilities that PHPR uses. Missing providers count as unsupported.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ServerCapabilities {
    /// How document changes are sent.
    pub sync: SyncKind,
    /// `textDocument/definition`.
    pub definition: bool,
    /// `textDocument/references`.
    pub references: bool,
    /// `textDocument/hover`.
    pub hover: bool,
    /// `textDocument/documentHighlight`.
    pub document_highlight: bool,
    /// `textDocument/completion`.
    pub completion: bool,
    /// Characters that open the completion popup by themselves.
    pub completion_triggers: Vec<String>,
    /// `textDocument/signatureHelp`.
    pub signature_help: bool,
    /// `textDocument/documentSymbol`.
    pub document_symbol: bool,
    /// `workspace/symbol`.
    pub workspace_symbol: bool,
    /// `textDocument/diagnostic` (pull diagnostics).
    pub diagnostics: bool,
    /// `workspace/diagnostic`: the problems of the whole project.
    pub workspace_diagnostics: bool,
    /// `textDocument/rename`.
    pub rename: bool,
    /// `textDocument/prepareRename`, to ask whether a symbol can be renamed.
    pub rename_prepare: bool,
    /// `textDocument/formatting`.
    pub formatting: bool,
    /// `textDocument/rangeFormatting`.
    pub range_formatting: bool,
    /// `textDocument/codeAction`.
    pub code_action: bool,
}

impl ServerCapabilities {
    /// Reads the `capabilities` object of an `initialize` result.
    #[must_use]
    pub fn from_initialize_result(result: &Value) -> ServerCapabilities {
        let capabilities = result.get("capabilities").unwrap_or(&Value::Null);
        // A provider is either `true` or an options object; `false`/absent/`null` mean no.
        let provider = |name: &str| match capabilities.get(name) {
            Some(Value::Bool(enabled)) => *enabled,
            Some(Value::Null) | None => false,
            Some(_) => true,
        };
        let sync = match capabilities.get("textDocumentSync") {
            Some(Value::Number(kind)) => kind_from_number(kind.as_u64()),
            Some(Value::Object(options)) => {
                kind_from_number(options.get("change").and_then(Value::as_u64))
            }
            // The default of the protocol is no synchronization, but a server that does not say
            // anything and still works on open documents expects incremental changes.
            _ => SyncKind::Incremental,
        };
        let completion_triggers = capabilities
            .get("completionProvider")
            .and_then(|p| p.get("triggerCharacters"))
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        ServerCapabilities {
            sync,
            definition: provider("definitionProvider"),
            references: provider("referencesProvider"),
            hover: provider("hoverProvider"),
            document_highlight: provider("documentHighlightProvider"),
            completion: provider("completionProvider"),
            completion_triggers,
            signature_help: provider("signatureHelpProvider"),
            document_symbol: provider("documentSymbolProvider"),
            workspace_symbol: provider("workspaceSymbolProvider"),
            diagnostics: provider("diagnosticProvider"),
            workspace_diagnostics: capabilities
                .get("diagnosticProvider")
                .and_then(|options| options.get("workspaceDiagnostics"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            rename: provider("renameProvider"),
            rename_prepare: capabilities
                .get("renameProvider")
                .and_then(|options| options.get("prepareProvider"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            formatting: provider("documentFormattingProvider"),
            range_formatting: provider("documentRangeFormattingProvider"),
            code_action: provider("codeActionProvider"),
        }
    }
}

fn kind_from_number(kind: Option<u64>) -> SyncKind {
    match kind {
        Some(0) => SyncKind::None,
        Some(1) => SyncKind::Full,
        _ => SyncKind::Incremental,
    }
}

/// The capabilities PHPR announces: UTF-16 positions, plain requests without dynamic
/// registration, and the formats the UI can show.
#[must_use]
pub fn client_capabilities() -> Value {
    json!({
        "general": {"positionEncodings": ["utf-16"]},
        "workspace": {"workspaceFolders": true, "configuration": true,
                      "diagnostics": {"refreshSupport": false}},
        "window": {"workDoneProgress": true},
        "textDocument": {
            "synchronization": {"dynamicRegistration": false, "didSave": true},
            "completion": {"completionItem": {
                "snippetSupport": false,
                "documentationFormat": ["markdown", "plaintext"],
            }},
            "hover": {"contentFormat": ["markdown", "plaintext"]},
            "signatureHelp": {"signatureInformation": {
                "documentationFormat": ["markdown", "plaintext"]}},
            "definition": {"linkSupport": false},
            "references": {},
            "documentHighlight": {"dynamicRegistration": false},
            "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
            "rename": {"prepareSupport": true},
            "formatting": {"dynamicRegistration": false},
            "rangeFormatting": {"dynamicRegistration": false},
            "codeAction": {"dynamicRegistration": false,
                "codeActionLiteralSupport": {"codeActionKind": {"valueSet": [
                    "quickfix", "refactor", "refactor.extract", "refactor.inline",
                    "refactor.rewrite", "source", "source.organizeImports"]}},
                "resolveSupport": {"properties": ["edit"]}, "isPreferredSupport": true,
                "dataSupport": true},
            "diagnostic": {"dynamicRegistration": false, "relatedDocumentSupport": false},
            "publishDiagnostics": {"relatedInformation": true},
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_providers_and_sync() {
        let result = json!({"capabilities": {
            "textDocumentSync": {"openClose": true, "change": 1},
            "definitionProvider": true,
            "hoverProvider": false,
            "completionProvider": {"triggerCharacters": [">", ":"]},
            "renameProvider": {"prepareProvider": true},
            "documentFormattingProvider": true,
            "codeActionProvider": {"codeActionKinds": ["source.organizeImports"]},
        }});
        let caps = ServerCapabilities::from_initialize_result(&result);
        assert_eq!(caps.sync, SyncKind::Full);
        assert!(caps.definition && caps.completion && caps.rename);
        assert!(!caps.hover && !caps.references);
        assert!(caps.formatting && caps.code_action && !caps.range_formatting);
        assert_eq!(caps.completion_triggers, [">", ":"]);
    }

    #[test]
    fn reads_the_diagnostic_provider() {
        let result = json!({"capabilities": {"diagnosticProvider": {
            "interFileDependencies": true, "workspaceDiagnostics": true}}});
        let caps = ServerCapabilities::from_initialize_result(&result);
        assert!(caps.diagnostics && caps.workspace_diagnostics);
        let document_only = json!({"capabilities": {"diagnosticProvider": {
            "interFileDependencies": false, "workspaceDiagnostics": false}}});
        let caps = ServerCapabilities::from_initialize_result(&document_only);
        assert!(caps.diagnostics && !caps.workspace_diagnostics);
    }

    #[test]
    fn numeric_sync_and_defaults() {
        let numeric = json!({"capabilities": {"textDocumentSync": 0}});
        assert_eq!(
            ServerCapabilities::from_initialize_result(&numeric).sync,
            SyncKind::None
        );
        let empty = ServerCapabilities::from_initialize_result(&Value::Null);
        assert_eq!(empty.sync, SyncKind::Incremental);
        assert!(!empty.definition);
    }
}
