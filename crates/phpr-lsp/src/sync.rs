//! Document synchronization: turns the editor's change log into `didOpen`/`didChange`/
//! `didSave`/`didClose` notifications.
//!
//! The editor reports changes as UTF-8 byte offsets; LSP positions are UTF-16. The tracker keeps
//! a copy of every open document's text so that it can convert a change into a range for the
//! text *before* the change, and so that the documents can be re-sent to a restarted server.

use std::collections::HashMap;

use phpr_editor::TextChange;
use serde_json::{Value, json};

use crate::capabilities::SyncKind;

/// The language id sent with `didOpen`.
const LANGUAGE_ID: &str = "php";

/// A notification to send to the server.
#[derive(Debug, Clone, PartialEq)]
pub struct Outgoing {
    /// The method, e.g. `textDocument/didChange`.
    pub method: &'static str,
    /// The parameters.
    pub params: Value,
}

#[derive(Debug)]
struct Tracked {
    version: i32,
    text: String,
}

/// The open documents and their versions.
#[derive(Debug, Default)]
pub struct DocumentSync {
    documents: HashMap<String, Tracked>,
    kind: SyncKind,
}

impl DocumentSync {
    /// A tracker without documents that assumes incremental synchronization.
    #[must_use]
    pub fn new() -> DocumentSync {
        DocumentSync::default()
    }

    /// Sets how the server wants changes (from its capabilities).
    pub fn set_kind(&mut self, kind: SyncKind) {
        self.kind = kind;
    }

    /// Whether the document is open.
    #[must_use]
    pub fn is_open(&self, uri: &str) -> bool {
        self.documents.contains_key(uri)
    }

    /// The URIs of the open documents.
    pub fn open_documents(&self) -> impl Iterator<Item = &str> {
        self.documents.keys().map(String::as_str)
    }

    /// Starts tracking a document (a second open of the same URI restarts it).
    pub fn open(&mut self, uri: &str, text: &str) -> Outgoing {
        let tracked = Tracked {
            version: 1,
            text: text.to_owned(),
        };
        let params = did_open(uri, &tracked);
        self.documents.insert(uri.to_owned(), tracked);
        Outgoing {
            method: "textDocument/didOpen",
            params,
        }
    }

    /// Records changes of an open document. `current_text` is only called if the tracked text
    /// cannot follow (`Reset`, or offsets that do not fit it).
    /// Returns `None` if nothing has to be sent.
    pub fn change(
        &mut self,
        uri: &str,
        changes: &[TextChange],
        current_text: impl FnOnce() -> String,
    ) -> Option<Outgoing> {
        let kind = self.kind;
        let tracked = self.documents.get_mut(uri)?;
        if changes.is_empty() {
            return None;
        }
        // The tracked text always follows the changes, so that a full-sync server gets it
        // without asking the editor and a restarted server gets the current text.
        let applied = apply_incremental(&mut tracked.text, changes);
        tracked.version += 1;
        if kind == SyncKind::None {
            if applied.is_none() {
                tracked.text = current_text();
            }
            return None;
        }
        let content_changes = match applied {
            Some(ranges) if kind == SyncKind::Incremental => ranges,
            Some(_) => vec![json!({"text": tracked.text})],
            None => {
                tracked.text = current_text();
                vec![json!({"text": tracked.text})]
            }
        };
        Some(Outgoing {
            method: "textDocument/didChange",
            params: json!({
                "textDocument": {"uri": uri, "version": tracked.version},
                "contentChanges": content_changes,
            }),
        })
    }

    /// The `didSave` notification of an open document.
    #[must_use]
    pub fn save(&self, uri: &str) -> Option<Outgoing> {
        self.documents.contains_key(uri).then(|| Outgoing {
            method: "textDocument/didSave",
            params: json!({"textDocument": {"uri": uri}}),
        })
    }

    /// Stops tracking a document.
    pub fn close(&mut self, uri: &str) -> Option<Outgoing> {
        self.documents.remove(uri).map(|_| Outgoing {
            method: "textDocument/didClose",
            params: json!({"textDocument": {"uri": uri}}),
        })
    }

    /// `didOpen` for every tracked document with its current text and version, for a server
    /// that was (re)started.
    #[must_use]
    pub fn reopen_all(&self) -> Vec<Outgoing> {
        self.documents
            .iter()
            .map(|(uri, tracked)| Outgoing {
                method: "textDocument/didOpen",
                params: did_open(uri, tracked),
            })
            .collect()
    }
}

fn did_open(uri: &str, tracked: &Tracked) -> Value {
    json!({"textDocument": {
        "uri": uri,
        "languageId": LANGUAGE_ID,
        "version": tracked.version,
        "text": tracked.text,
    }})
}

/// Applies `changes` to `text` and returns them as LSP content changes, or `None` if a change
/// cannot be expressed (then `text` may be partially changed and must be replaced).
fn apply_incremental(text: &mut String, changes: &[TextChange]) -> Option<Vec<Value>> {
    let mut result = Vec::with_capacity(changes.len());
    for change in changes {
        let TextChange::Replace {
            start,
            end,
            text: replacement,
            start_at,
            end_at,
        } = change
        else {
            return None;
        };
        if *start > *end || !text.is_char_boundary(*start) || !text.is_char_boundary(*end) {
            return None;
        }
        let start_position = position(text, *start, *start_at)?;
        let end_position = position(text, *end, *end_at)?;
        result.push(json!({
            "range": {"start": start_position, "end": end_position},
            "text": replacement,
        }));
        text.replace_range(*start..*end, replacement);
    }
    Some(result)
}

/// The LSP position of the byte offset `offset`, which lies on `line` at byte column `column`.
fn position(text: &str, offset: usize, (line, column): (usize, usize)) -> Option<Value> {
    let line_start = offset.checked_sub(column)?;
    let prefix = text.get(line_start..offset)?;
    let character: usize = prefix.chars().map(char::len_utf16).sum();
    Some(json!({"line": line, "character": character}))
}

#[cfg(test)]
mod tests {
    use phpr_editor::Document;

    use super::*;

    const URI: &str = "file:///a.php";

    fn replace(
        start: usize,
        end: usize,
        text: &str,
        start_at: (usize, usize),
        end_at: (usize, usize),
    ) -> TextChange {
        TextChange::Replace {
            start,
            end,
            text: text.to_owned(),
            start_at,
            end_at,
        }
    }

    #[test]
    fn open_sends_version_one_and_the_text() {
        let mut sync = DocumentSync::new();
        let open = sync.open(URI, "<?php\n");
        assert_eq!(open.method, "textDocument/didOpen");
        assert_eq!(open.params["textDocument"]["version"], 1);
        assert_eq!(open.params["textDocument"]["languageId"], "php");
        assert_eq!(open.params["textDocument"]["text"], "<?php\n");
        assert!(sync.is_open(URI));
    }

    #[test]
    fn incremental_changes_use_utf16_columns() {
        let mut sync = DocumentSync::new();
        sync.open(URI, "a😀b\nxy\n");
        // Replace `b` (byte 5, line 0 byte column 5; `😀` is 4 bytes and 2 UTF-16 units).
        let change = replace(5, 6, "BB", (0, 5), (0, 6));
        let out = sync.change(URI, &[change], || unreachable!()).unwrap();
        assert_eq!(out.params["textDocument"]["version"], 2);
        let range = &out.params["contentChanges"][0]["range"];
        assert_eq!(range["start"], json!({"line": 0, "character": 3}));
        assert_eq!(range["end"], json!({"line": 0, "character": 4}));
        assert_eq!(out.params["contentChanges"][0]["text"], "BB");
        // The tracked text follows: now insert at the start of line 1.
        let insert = replace(8, 8, "!", (1, 0), (1, 0));
        let out = sync.change(URI, &[insert], || unreachable!()).unwrap();
        assert_eq!(
            out.params["contentChanges"][0]["range"]["start"],
            json!({"line": 1, "character": 0})
        );
        assert_eq!(
            sync.reopen_all()[0].params["textDocument"]["text"],
            "a😀BB\n!xy\n"
        );
    }

    #[test]
    fn several_changes_are_sent_in_order() {
        let mut sync = DocumentSync::new();
        sync.open(URI, "abc");
        let changes = [
            replace(0, 1, "X", (0, 0), (0, 1)),
            replace(3, 3, "Y", (0, 3), (0, 3)),
        ];
        let out = sync.change(URI, &changes, || unreachable!()).unwrap();
        assert_eq!(out.params["contentChanges"].as_array().unwrap().len(), 2);
        assert_eq!(sync.reopen_all()[0].params["textDocument"]["text"], "XbcY");
    }

    #[test]
    fn reset_and_bad_offsets_send_the_full_text() {
        let mut sync = DocumentSync::new();
        sync.open(URI, "abc");
        let out = sync
            .change(URI, &[TextChange::Reset], || "new".to_owned())
            .unwrap();
        assert_eq!(out.params["contentChanges"], json!([{"text": "new"}]));
        let bad = replace(99, 100, "x", (0, 99), (0, 100));
        let out = sync.change(URI, &[bad], || "again".to_owned()).unwrap();
        assert_eq!(out.params["contentChanges"], json!([{"text": "again"}]));
        assert_eq!(sync.reopen_all()[0].params["textDocument"]["version"], 3);
    }

    #[test]
    fn full_sync_sends_the_tracked_text() {
        let mut sync = DocumentSync::new();
        sync.set_kind(SyncKind::Full);
        sync.open(URI, "abc");
        let change = replace(0, 0, "x", (0, 0), (0, 0));
        let out = sync.change(URI, &[change], || unreachable!()).unwrap();
        assert_eq!(out.params["contentChanges"], json!([{"text": "xabc"}]));
    }

    #[test]
    fn no_sync_and_unknown_documents_send_nothing() {
        let mut sync = DocumentSync::new();
        let change = replace(0, 0, "x", (0, 0), (0, 0));
        assert!(
            sync.change(URI, std::slice::from_ref(&change), String::new)
                .is_none()
        );
        sync.open(URI, "abc");
        sync.set_kind(SyncKind::None);
        assert!(sync.change(URI, &[change], String::new).is_none());
        // The tracked text still followed the change.
        assert_eq!(sync.reopen_all()[0].params["textDocument"]["text"], "xabc");
        assert!(sync.change(URI, &[], String::new).is_none());
        assert!(sync.save("file:///other.php").is_none());
        assert!(sync.close("file:///other.php").is_none());
    }

    #[test]
    fn save_and_close() {
        let mut sync = DocumentSync::new();
        sync.open(URI, "abc");
        assert_eq!(sync.save(URI).unwrap().method, "textDocument/didSave");
        assert_eq!(sync.close(URI).unwrap().method, "textDocument/didClose");
        assert!(!sync.is_open(URI));
        assert!(sync.reopen_all().is_empty());
    }

    /// The tracked text follows a real editor document through edits with multi-byte text.
    #[test]
    fn follows_the_editor_document() {
        let mut document = Document::from_text("héllo\nwörld 😀\n");
        document.track_changes();
        let mut sync = DocumentSync::new();
        sync.open(URI, &document.buffer().text());
        document.insert_text("é😀").unwrap();
        document.delete_backward().unwrap();
        let changes = document.take_changes();
        assert!(!changes.is_empty());
        sync.change(URI, &changes, || unreachable!());
        assert_eq!(
            sync.reopen_all()[0].params["textDocument"]["text"],
            document.buffer().text()
        );
    }
}
