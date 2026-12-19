//! `Refactor | Rename...` (`Shift+F6`) for the symbol at the caret of a PHP file: the language
//! server says whether the symbol can be renamed, the dialog asks for the new name, and the
//! changes the server answers with are applied to the open documents (one undo step per file) and
//! to the other files on disk, off the UI thread.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::gpui::{AppContext as _, Context, Window};
use phpr_lsp::{LspError, TextEdit, WorkspaceEdit};
use phpr_project::{FileStamp, read_file, write_file};

use super::MainWindow;
use super::rename_dialog::{FileOpDialog, Operation};
use crate::text_field::TextField;

/// How long a request waits for the worker, which gives up on its own after
/// `phpr_lsp::handle::REQUEST_TIMEOUT`.
const TIMEOUT: Duration = Duration::from_secs(130);

/// What happened to one file on disk.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum DiskResult {
    /// The edits were written.
    Written,
    /// The file changed after it was read; nothing was written.
    ChangedMeanwhile,
    /// The file could not be changed (the reason is for the message).
    Failed(String),
}

/// Applies `edits` to the file at `path`. A file that is read-only, has bytes that cannot be
/// written back unchanged, or changes on disk while this runs is left alone.
pub(super) fn apply_to_disk(path: &Path, edits: &[TextEdit]) -> DiskResult {
    let loaded = match read_file(path) {
        Ok(loaded) => loaded,
        Err(err) => return DiskResult::Failed(err.to_string()),
    };
    if loaded.read_only {
        return DiskResult::Failed("the file is read-only".to_owned());
    }
    if loaded.lossy {
        return DiskResult::Failed("the file has bytes that cannot be kept".to_owned());
    }
    let Some(text) = phpr_lsp::apply_edits(&loaded.text, edits) else {
        return DiskResult::Failed("the changes do not fit the text".to_owned());
    };
    if FileStamp::of(path) != loaded.stamp {
        return DiskResult::ChangedMeanwhile;
    }
    match write_file(path, &text, loaded.encoding) {
        Ok(_) => DiskResult::Written,
        Err(err) => DiskResult::Failed(err.to_string()),
    }
}

/// The message after a rename.
pub(super) fn summary(usages: usize, files: usize, problems: &[String]) -> String {
    let mut message = format!(
        "Renamed {usages} {} in {files} {}",
        if usages == 1 { "usage" } else { "usages" },
        if files == 1 { "file" } else { "files" },
    );
    if !problems.is_empty() {
        message.push_str(&format!("; not changed: {}", problems.join(", ")));
    }
    message
}

/// The text of a server error for the dialog.
fn server_message(err: &LspError) -> String {
    match err {
        LspError::Server(response) => response.to_string(),
        other => other.to_string(),
    }
}

impl MainWindow {
    /// `Rename...` in the editor: asks the server whether the symbol at the caret can be renamed,
    /// then opens the dialog with its name.
    pub(super) fn ask_rename_symbol(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_op_dialog.is_some() || self.popup.is_some() || self.find_dialog.is_some() {
            return;
        }
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        self.sync_changes(&editor, cx);
        let request = editor.update(cx, |editor, _| {
            let path = editor.path()?.to_owned();
            let position = editor.caret_position();
            let word = editor.word_text_at(position)?;
            let (line, character) = editor.lsp_position(position);
            Some((path, line, character, word))
        });
        let Some((path, line, character, word)) = request else {
            self.show_message("Cannot rename: no name at the caret".to_owned(), cx);
            return;
        };
        let Some(reply) = self
            .intelligence
            .prepare_rename(path.clone(), line, character)
        else {
            self.show_message("Rename is not available for this file".to_owned(), cx);
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(TIMEOUT) })
                .await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(prepared))) => {
                    // Without a placeholder the word at the caret is the name.
                    let name = prepared.placeholder.unwrap_or(word);
                    this.open_symbol_rename(path, line, character, name, window, cx);
                }
                Ok(Ok(None)) => {
                    this.show_message("Cannot rename the element at the caret".to_owned(), cx);
                }
                Ok(Err(err)) => {
                    tracing::debug!(%err, "the symbol cannot be renamed");
                    this.show_message(format!("Cannot rename: {}", server_message(&err)), cx);
                }
                Err(_) => {
                    this.show_message("The language server did not answer".to_owned(), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn open_symbol_rename(
        &mut self,
        path: PathBuf,
        line: u32,
        character: u32,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_op_dialog.is_some() {
            return;
        }
        // PhpStorm shows a variable without its `$`; the server adds it back.
        let dollar = name.starts_with('$');
        let shown = name.trim_start_matches('$').to_owned();
        let length = shown.chars().count();
        let mut field = TextField::with_text(&shown);
        field.select(0, length);
        self.popup = None;
        self.find_dialog = None;
        self.file_op_dialog = Some(FileOpDialog::for_symbol(
            Operation::Symbol {
                line,
                character,
                name: shown,
                dollar,
            },
            path,
            field,
        ));
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// `Refactor` in the dialog of a symbol: asks the server for the changes and applies them.
    pub(super) fn run_symbol_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.file_op_dialog else {
            return;
        };
        if dialog.is_working() {
            return;
        }
        let Some((path, typed, line, character, name)) = dialog.symbol_request() else {
            return;
        };
        let new_name = typed.trim().trim_start_matches('$').to_owned();
        if new_name.is_empty() || new_name.contains(char::is_whitespace) {
            dialog.set_problem("The name must be one word".to_owned());
            cx.notify();
            return;
        }
        if new_name == name {
            self.file_op_dialog = None;
            self.sync_focus(window, cx);
            cx.notify();
            return;
        }
        // The server must know every change before it renames.
        for editor in self.tabs.all().cloned().collect::<Vec<_>>() {
            self.sync_changes(&editor, cx);
        }
        let Some(reply) = self
            .intelligence
            .rename(path.clone(), line, character, new_name)
        else {
            self.show_message("Rename is not available for this file".to_owned(), cx);
            self.file_op_dialog = None;
            self.sync_focus(window, cx);
            return;
        };
        if let Some(dialog) = &mut self.file_op_dialog {
            dialog.start_working();
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(TIMEOUT) })
                .await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(edit)) => this.apply_rename(edit, window, cx),
                Ok(Err(err)) => this.rename_failed(server_message(&err), cx),
                Err(_) => this.rename_failed("The language server did not answer".to_owned(), cx),
            })
            .ok();
        })
        .detach();
    }

    fn rename_failed(&mut self, message: String, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.file_op_dialog {
            dialog.stop_working(message);
        }
        cx.notify();
    }

    /// Applies the changes of a rename: open documents at once, other files on a thread.
    pub(super) fn apply_rename(
        &mut self,
        edit: WorkspaceEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if edit.unsupported {
            self.rename_failed(
                "The language server also wants to create, rename or delete files, which is not supported"
                    .to_owned(),
                cx,
            );
            return;
        }
        if edit.count() == 0 {
            self.rename_failed("There is nothing to rename".to_owned(), cx);
            return;
        }
        let (usages, files) = (edit.count(), edit.files.len());
        self.apply_workspace_edit(edit, window, cx, move |this, problems, window, cx| {
            this.file_op_dialog = None;
            this.show_message(summary(usages, files, &problems), cx);
            this.sync_focus(window, cx);
            cx.notify();
        });
    }

    /// Applies the changes of a `WorkspaceEdit`: open documents at once (one undo step per
    /// editor), other files on a thread. `finish` runs on the UI thread afterwards with the names
    /// of the files that could not be changed.
    pub(super) fn apply_workspace_edit(
        &mut self,
        edit: WorkspaceEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
        finish: impl FnOnce(&mut Self, Vec<String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let mut problems: Vec<String> = Vec::new();
        let mut on_disk: Vec<(PathBuf, Vec<TextEdit>)> = Vec::new();
        for file in edit.files {
            let editors: Vec<_> = self
                .tabs
                .all()
                .filter(|editor| editor.read(cx).path() == Some(file.path.as_path()))
                .cloned()
                .collect();
            if editors.is_empty() {
                on_disk.push((file.path, file.edits));
                continue;
            }
            // Every editor of the file shows the same document text; the first applies it.
            let mut applied = false;
            for editor in &editors {
                applied |= editor.update(cx, |editor, cx| editor.apply_text_edits(&file.edits, cx));
            }
            if !applied {
                problems.push(display_name(&file.path));
            }
        }
        cx.spawn_in(window, async move |this, cx| {
            let results = cx
                .background_spawn(async move {
                    on_disk
                        .into_iter()
                        .map(|(path, edits)| {
                            let result = apply_to_disk(&path, &edits);
                            (path, result)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                for (path, result) in results {
                    match result {
                        DiskResult::Written => {}
                        DiskResult::ChangedMeanwhile => {
                            problems.push(format!("{} (changed on disk)", display_name(&path)));
                        }
                        DiskResult::Failed(reason) => {
                            tracing::warn!(path = %path.display(), %reason, "rename could not change a file");
                            problems.push(format!("{} ({reason})", display_name(&path)));
                        }
                    }
                }
                finish(this, problems, window, cx);
            })
            .ok();
        })
        .detach();
    }
}

pub(super) fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use phpr_lsp::TextRange;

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

    fn temp_file(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("phpr-rename-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_default();
        let path = dir.join("A.php");
        std::fs::write(&path, text).unwrap_or_default();
        path
    }

    #[test]
    fn a_file_on_disk_is_changed_and_keeps_its_line_endings() {
        let path = temp_file("disk", "<?php\r\nclass Foo {}\r\n");
        let result = apply_to_disk(&path, &[edit(1, 6, 9, "Bar")]);
        assert_eq!(result, DiskResult::Written);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            "<?php\r\nclass Bar {}\r\n"
        );
        std::fs::remove_dir_all(path.parent().unwrap_or(Path::new("."))).unwrap_or_default();
    }

    #[test]
    fn edits_that_do_not_fit_leave_the_file_alone() {
        let path = temp_file("misfit", "<?php\n");
        let result = apply_to_disk(&path, &[edit(9, 0, 1, "x")]);
        assert!(matches!(result, DiskResult::Failed(_)), "{result:?}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            "<?php\n"
        );
        let missing = apply_to_disk(Path::new("/no/such/dir/A.php"), &[edit(0, 0, 1, "x")]);
        assert!(matches!(missing, DiskResult::Failed(_)));
        std::fs::remove_dir_all(path.parent().unwrap_or(Path::new("."))).unwrap_or_default();
    }

    #[test]
    fn the_message_counts_and_names_what_was_not_changed() {
        assert_eq!(summary(1, 1, &[]), "Renamed 1 usage in 1 file");
        assert_eq!(
            summary(5, 2, &["B.php (changed on disk)".to_owned()]),
            "Renamed 5 usages in 2 files; not changed: B.php (changed on disk)"
        );
    }
}
