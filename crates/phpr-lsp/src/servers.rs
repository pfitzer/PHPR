//! One language server per kind of file (ADR 0006): a document goes only to the server of its
//! language, and requests are routed the same way.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use phpr_editor::TextChange;
use phpr_syntax::Language;
use serde_json::Value;

use crate::format::FormatOptions;
use crate::handle::{
    CodeActionReply, CompletionReply, DiagnosticReply, FormatReply, HighlightReply, HoverReply,
    IntentionReply, NavigationReply, PrepareRenameReply, ProjectDiagnosticReply, RenameReply,
    ResolveReply, ServerHandle, SignatureReply, SymbolRequester,
};
use crate::rename::TextRange;

/// The kind of server that handles a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerKind {
    /// PHP files.
    Php,
    /// JavaScript, TypeScript and TSX files.
    TypeScript,
}

impl ServerKind {
    /// The kind of server for a file, chosen by its extension; `None` if no server handles it.
    #[must_use]
    pub fn of_path(path: &Path) -> Option<Self> {
        match Language::from_path(path)? {
            Language::Php => Some(Self::Php),
            Language::JavaScript | Language::TypeScript | Language::Tsx => Some(Self::TypeScript),
            Language::Html
            | Language::Css
            | Language::Scss
            | Language::Less
            | Language::Yaml
            | Language::Twig
            | Language::Json
            | Language::Xml
            | Language::Sql => None,
        }
    }

    /// A name for messages.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Php => "PHP",
            Self::TypeScript => "JavaScript and TypeScript",
        }
    }
}

/// The running servers of a project, at most one per [`ServerKind`]. Each runs on its own
/// thread with its own document state and restart supervision ([`ServerHandle`]).
#[derive(Debug, Default)]
pub struct ServerSet {
    handles: HashMap<ServerKind, ServerHandle>,
}

impl ServerSet {
    /// A set without servers.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the server of `kind`; an earlier one of that kind is stopped.
    pub fn insert(&mut self, kind: ServerKind, handle: ServerHandle) {
        self.handles.insert(kind, handle);
    }

    /// Whether no server is running.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.handles.is_empty()
    }

    /// Whether a server of `kind` is running.
    #[must_use]
    pub fn has(&self, kind: ServerKind) -> bool {
        self.handles.contains_key(&kind)
    }

    /// The server that handles `path`, if one is running.
    #[must_use]
    pub fn for_path(&self, path: &Path) -> Option<&ServerHandle> {
        self.handles.get(&ServerKind::of_path(path)?)
    }

    /// A document was opened; only its server learns about it.
    pub fn open(&self, path: PathBuf, text: String) {
        if let Some(handle) = self.for_path(&path) {
            handle.open(path, text);
        }
    }

    /// An open document changed; see [`ServerHandle::change`].
    pub fn change(&self, path: PathBuf, changes: Vec<TextChange>, text: Option<String>) {
        if let Some(handle) = self.for_path(&path) {
            handle.change(path, changes, text);
        }
    }

    /// A document was closed.
    pub fn close(&self, path: PathBuf) {
        if let Some(handle) = self.for_path(&path) {
            handle.close(path);
        }
    }

    /// Asks the server of the file for a declaration; `None` if no server handles the file.
    #[must_use]
    pub fn definition(&self, path: PathBuf, line: u32, character: u32) -> Option<NavigationReply> {
        let handle = self.for_path(&path)?;
        Some(handle.definition(path, line, character))
    }

    /// Asks the server of the file for the usages of a symbol; `None` if no server handles the
    /// file.
    #[must_use]
    pub fn references(&self, path: PathBuf, line: u32, character: u32) -> Option<NavigationReply> {
        let handle = self.for_path(&path)?;
        Some(handle.references(path, line, character))
    }

    /// Asks the server of the file for its problems; `None` if no server handles the file.
    #[must_use]
    pub fn diagnostics(&self, path: PathBuf) -> Option<DiagnosticReply> {
        let handle = self.for_path(&path)?;
        Some(handle.diagnostics(path))
    }

    /// Asks the server of `kind` for the problems of the project; `None` if no such server runs.
    #[must_use]
    pub fn workspace_diagnostics(&self, kind: ServerKind) -> Option<ProjectDiagnosticReply> {
        Some(self.handles.get(&kind)?.workspace_diagnostics())
    }

    /// A requester for the workspace symbols of the server of `kind`; `None` if no such server
    /// runs.
    #[must_use]
    pub fn symbol_requester(&self, kind: ServerKind) -> Option<SymbolRequester> {
        Some(self.handles.get(&kind)?.symbol_requester())
    }

    /// Asks the server of the file where the symbol at a position occurs in the file; `None` if
    /// no server handles the file.
    #[must_use]
    pub fn document_highlights(
        &self,
        path: PathBuf,
        line: u32,
        character: u32,
    ) -> Option<HighlightReply> {
        let handle = self.for_path(&path)?;
        Some(handle.document_highlights(path, line, character))
    }

    /// Asks the server of the file whether the symbol at a position can be renamed; `None` if no
    /// server handles the file.
    #[must_use]
    pub fn prepare_rename(
        &self,
        path: PathBuf,
        line: u32,
        character: u32,
    ) -> Option<PrepareRenameReply> {
        let handle = self.for_path(&path)?;
        Some(handle.prepare_rename(path, line, character))
    }

    /// Asks the server of the file for the changes that rename the symbol at a position; `None`
    /// if no server handles the file.
    #[must_use]
    pub fn rename(
        &self,
        path: PathBuf,
        line: u32,
        character: u32,
        new_name: String,
    ) -> Option<RenameReply> {
        let handle = self.for_path(&path)?;
        Some(handle.rename(path, line, character, new_name))
    }

    /// Asks the server of the file for the edits that format it (or `range` of it); `None` if no
    /// server handles the file.
    #[must_use]
    pub fn format(
        &self,
        path: PathBuf,
        range: Option<TextRange>,
        options: FormatOptions,
    ) -> Option<FormatReply> {
        let handle = self.for_path(&path)?;
        Some(handle.format(path, range, options))
    }

    /// Asks the server of the file for every context action on `range`; `None` if no server
    /// handles the file.
    #[must_use]
    pub fn intentions(&self, path: PathBuf, range: TextRange) -> Option<IntentionReply> {
        let handle = self.for_path(&path)?;
        Some(handle.intentions(path, range))
    }

    /// Asks the server of the file for the changes of an action that came without them.
    #[must_use]
    pub fn resolve_intention(&self, path: &Path, action: Value) -> Option<ResolveReply> {
        let handle = self.for_path(path)?;
        Some(handle.resolve_intention(action))
    }

    /// Asks the server of the file for its code actions of one kind on `range`; `None` if no
    /// server handles the file.
    #[must_use]
    pub fn code_actions(
        &self,
        path: PathBuf,
        range: TextRange,
        kind: &str,
    ) -> Option<CodeActionReply> {
        let handle = self.for_path(&path)?;
        Some(handle.code_actions(path, range, kind.to_owned()))
    }

    /// Asks the server of the file for the documentation of the symbol at a position; `None` if no
    /// server handles the file.
    #[must_use]
    pub fn hover(&self, path: PathBuf, line: u32, character: u32) -> Option<HoverReply> {
        let handle = self.for_path(&path)?;
        Some(handle.hover(path, line, character))
    }

    /// Asks the server of the file for the signatures of the call at a position; `None` if no
    /// server handles the file.
    #[must_use]
    pub fn signature_help(
        &self,
        path: PathBuf,
        line: u32,
        character: u32,
    ) -> Option<SignatureReply> {
        let handle = self.for_path(&path)?;
        Some(handle.signature_help(path, line, character))
    }

    /// Asks the server of the file for suggestions; `None` if no server handles the file.
    #[must_use]
    pub fn completion(&self, path: PathBuf, line: u32, character: u32) -> Option<CompletionReply> {
        let handle = self.for_path(&path)?;
        Some(handle.completion(path, line, character))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_the_server_by_extension() {
        let kind = |name: &str| ServerKind::of_path(Path::new(name));
        for name in ["a.php", "a.PHTML", "a.inc", "a.php7", "a.phps"] {
            assert_eq!(kind(name), Some(ServerKind::Php), "{name}");
        }
        for name in ["a.js", "a.jsx", "a.mjs", "a.ts", "a.tsx", "a.cts"] {
            assert_eq!(kind(name), Some(ServerKind::TypeScript), "{name}");
        }
        for name in ["a.php8", "a.txt", "a.html", "a.css", "a.yml", "php", "a"] {
            assert_eq!(kind(name), None, "{name}");
        }
    }

    #[test]
    fn an_empty_set_answers_nothing() {
        let set = ServerSet::new();
        assert!(set.is_empty());
        assert!(set.definition("a.php".into(), 0, 0).is_none());
        assert!(set.completion("a.ts".into(), 0, 0).is_none());
        set.open("a.php".into(), String::new());
        set.close("a.php".into());
    }
}
