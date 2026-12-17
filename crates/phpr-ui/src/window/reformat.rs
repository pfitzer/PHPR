//! `Code | Reformat Code` (`Ctrl+Alt+L`) and `Code | Optimize Imports` (`Ctrl+Alt+O`) for PHP
//! files: the language server formats the file or the selection and organizes the `use`
//! statements; its answer is applied to the document as one undo step.

use std::path::Path;
use std::time::Duration;

use gpui_kit::gpui::{AppContext as _, Context, Entity, Window};
use phpr_lsp::{CodeAction, ORGANIZE_IMPORTS, TextEdit};

use super::MainWindow;
use crate::editor_view::EditorView;
use crate::editor_view::Reformatted;

/// How long a request waits for the worker, which gives up on its own after
/// `phpr_lsp::handle::REQUEST_TIMEOUT`.
const TIMEOUT: Duration = Duration::from_secs(130);

/// How many times the imports are asked for: the server offers removing the unused ones and
/// sorting the rest as separate actions on the same text, so the second one is asked for again
/// once the first is applied.
const IMPORT_ROUNDS: usize = 3;

/// The edits of the actions for `path` that do not get in each other's way, in the order of the
/// actions. An action that touches another file, asks for file operations or does not fit the
/// text is left out, and so is one that overlaps an action chosen before it.
pub(super) fn independent_edits(text: &str, path: &Path, actions: &[CodeAction]) -> Vec<TextEdit> {
    let mut chosen: Vec<TextEdit> = Vec::new();
    let mut taken: Vec<std::ops::Range<usize>> = Vec::new();
    for action in actions {
        let edit = &action.edit;
        if edit.unsupported || edit.files.iter().any(|file| file.path != path) {
            continue;
        }
        let edits: Vec<TextEdit> = edit.files.iter().flat_map(|f| f.edits.clone()).collect();
        let Some(ranges) = phpr_lsp::char_edits(text, &edits) else {
            continue;
        };
        let overlaps = |range: &std::ops::Range<usize>| {
            taken
                .iter()
                .any(|other| range.start < other.end && other.start < range.end)
        };
        if ranges.iter().any(|(range, _)| overlaps(range)) {
            continue;
        }
        taken.extend(ranges.into_iter().map(|(range, _)| range));
        chosen.extend(edits);
    }
    chosen
}

impl MainWindow {
    /// `Reformat Code`: the selection if there is one, else the whole file.
    pub(super) fn reformat_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        self.sync_changes(&editor, cx);
        let request = editor.read(cx).path().map(|path| {
            let editor = editor.read(cx);
            (
                path.to_owned(),
                editor.selection_lsp_range(),
                editor.format_options(),
                editor.document().buffer().text(),
            )
        });
        let Some((path, range, options, text)) = request else {
            return;
        };
        let Some(reply) = self.intelligence.format(path, range, options) else {
            self.show_message(
                "Reformat Code is not available for this file".to_owned(),
                cx,
            );
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(TIMEOUT) })
                .await;
            this.update(cx, |this, cx| match answer {
                Ok(Ok(edits)) => {
                    let result = apply_to(&editor, &text, &edits, cx);
                    this.show_message(reformat_message(result), cx);
                }
                Ok(Err(err)) => {
                    tracing::warn!(%err, "formatting failed");
                    this.show_message(format!("Reformat Code failed: {err}"), cx);
                }
                Err(_) => this.show_message("The language server did not answer".to_owned(), cx),
            })
            .ok();
        })
        .detach();
    }

    /// `Optimize Imports`: removes the unused `use` statements and sorts the rest.
    pub(super) fn optimize_imports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        self.organize_imports_round(editor, 1, false, window, cx);
    }

    fn organize_imports_round(
        &mut self,
        editor: Entity<EditorView>,
        round: usize,
        changed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_changes(&editor, cx);
        let request = editor.read(cx).path().map(|path| {
            let editor = editor.read(cx);
            (
                path.to_owned(),
                editor.whole_lsp_range(),
                editor.document().buffer().text(),
            )
        });
        let Some((path, range, text)) = request else {
            return;
        };
        let Some(reply) = self
            .intelligence
            .code_actions(path.clone(), range, ORGANIZE_IMPORTS)
        else {
            self.show_message(
                "Optimize Imports is not available for this file".to_owned(),
                cx,
            );
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(TIMEOUT) })
                .await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(actions)) => {
                    let edits = independent_edits(&text, &path, &actions);
                    match apply_to(&editor, &text, &edits, cx) {
                        Reformatted::Changed if round < IMPORT_ROUNDS => {
                            this.organize_imports_round(editor, round + 1, true, window, cx);
                        }
                        Reformatted::Changed => this.show_message(imports_message(true), cx),
                        Reformatted::Unchanged => this.show_message(imports_message(changed), cx),
                        Reformatted::Stale => this.show_message(stale_message(), cx),
                        Reformatted::Failed => {
                            this.show_message("The imports could not be changed".to_owned(), cx);
                        }
                    }
                }
                Ok(Err(err)) => {
                    tracing::warn!(%err, "organizing the imports failed");
                    this.show_message(format!("Optimize Imports failed: {err}"), cx);
                }
                Err(_) => this.show_message("The language server did not answer".to_owned(), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Applies the edits of a formatting request that was made for `text`; the message tells how
    /// it went. The path the tests use, without a server.
    #[cfg(test)]
    pub(super) fn apply_formatting(
        &mut self,
        editor: &Entity<EditorView>,
        text: &str,
        edits: &[TextEdit],
        cx: &mut Context<Self>,
    ) {
        let result = apply_to(editor, text, edits, cx);
        self.show_message(reformat_message(result), cx);
    }
}

fn apply_to<T: 'static>(
    editor: &Entity<EditorView>,
    text: &str,
    edits: &[TextEdit],
    cx: &mut Context<T>,
) -> Reformatted {
    editor.update(cx, |editor, cx| editor.apply_reformatted(text, edits, cx))
}

fn stale_message() -> String {
    "The file changed meanwhile; nothing was changed".to_owned()
}

/// The message after `Reformat Code`.
pub(super) fn reformat_message(result: Reformatted) -> String {
    match result {
        Reformatted::Changed => "Code reformatted".to_owned(),
        Reformatted::Unchanged => "No lines changed".to_owned(),
        Reformatted::Stale => stale_message(),
        Reformatted::Failed => "The file could not be reformatted".to_owned(),
    }
}

/// The message after `Optimize Imports`.
pub(super) fn imports_message(changed: bool) -> String {
    if changed {
        "Imports optimized".to_owned()
    } else {
        "No unused imports found, the imports are in order".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phpr_lsp::{FileEdits, TextRange, WorkspaceEdit};
    use std::path::PathBuf;

    fn lines(from: u32, to: u32, text: &str) -> TextEdit {
        TextEdit {
            range: TextRange {
                line: from,
                character: 0,
                end_line: to,
                end_character: 0,
            },
            new_text: text.to_owned(),
        }
    }

    fn action(path: &str, edits: Vec<TextEdit>) -> CodeAction {
        CodeAction {
            title: "a".to_owned(),
            edit: WorkspaceEdit {
                files: vec![FileEdits {
                    path: PathBuf::from(path),
                    edits,
                }],
                unsupported: false,
            },
        }
    }

    #[test]
    fn overlapping_actions_wait_for_the_next_round() {
        let text = "<?php\nuse A;\nuse B;\nuse C;\n";
        let remove = action("/a.php", vec![lines(2, 3, ""), lines(3, 4, "")]);
        let sort = action("/a.php", vec![lines(1, 4, "use A;\nuse B;\nuse C;\n")]);
        let picked = independent_edits(text, Path::new("/a.php"), &[remove, sort]);
        assert_eq!(picked.len(), 2);
        assert!(picked.iter().all(|edit| edit.new_text.is_empty()));
    }

    #[test]
    fn actions_for_other_files_or_with_file_operations_are_left_out() {
        let text = "<?php\nuse A;\n";
        let other = action("/b.php", vec![lines(1, 2, "")]);
        let mut operations = action("/a.php", vec![lines(1, 2, "")]);
        operations.edit.unsupported = true;
        let broken = action("/a.php", vec![lines(40, 41, "")]);
        let fine = action("/a.php", vec![lines(1, 2, "")]);
        let picked = independent_edits(
            text,
            Path::new("/a.php"),
            &[other, operations, broken, fine],
        );
        assert_eq!(picked.len(), 1);
    }

    #[test]
    fn the_messages_tell_what_happened() {
        assert_eq!(reformat_message(Reformatted::Changed), "Code reformatted");
        assert_eq!(reformat_message(Reformatted::Unchanged), "No lines changed");
        assert!(imports_message(true).contains("optimized"));
        assert!(imports_message(false).contains("in order"));
    }
}
