//! `Cut`, `Copy` and `Paste` of files and folders in the Project view (`Ctrl+X`, `Ctrl+C`,
//! `Ctrl+V`). A paste into a folder that already has the name asks for a new one; the work runs off
//! the UI thread and never overwrites.

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{AppContext as _, Context, Window};
use phpr_project::{Transfer, free_name, transfer};

use super::MainWindow;
use crate::file_clipboard::{self, Copied};

/// A paste in progress: the files still to go into `folder`.
pub(super) struct PasteJob {
    folder: PathBuf,
    cut: bool,
    remaining: Vec<PathBuf>,
    /// The last file that arrived, to show in the tree.
    last: Option<PathBuf>,
    /// What went wrong with single files; the others went on.
    failures: Vec<String>,
}

impl MainWindow {
    /// `Cut` or `Copy` of the selected files and folders.
    pub(super) fn copy_files(&mut self, paths: Vec<PathBuf>, cut: bool, cx: &mut Context<Self>) {
        let copied = Copied { paths, cut };
        file_clipboard::write(cx, &copied);
        self.file_clipboard = Some(copied);
        cx.notify();
    }

    /// Whether the clipboard holds files to paste.
    pub(super) fn can_paste(&self, cx: &Context<Self>) -> bool {
        file_clipboard::paste_source(cx, self.file_clipboard.as_ref()).is_some()
    }

    /// `Paste` into the selected folder, or the folder of the selected file.
    pub(super) fn paste_files(
        &mut self,
        selected: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.paste_job.is_some() || self.file_op_dialog.is_some() {
            return;
        }
        let Some(folder) = file_clipboard::paste_folder(selected) else {
            return;
        };
        let Some(source) = file_clipboard::paste_source(cx, self.file_clipboard.as_ref()) else {
            return;
        };
        self.paste_job = Some(PasteJob {
            folder,
            cut: source.cut,
            remaining: source.paths,
            last: None,
            failures: Vec::new(),
        });
        self.paste_next(window, cx);
    }

    /// Moves files and folders into `folder`, as a paste of a cut does: the drop of a selection.
    pub(super) fn move_into_folder(
        &mut self,
        paths: Vec<PathBuf>,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.paste_job.is_some() || self.file_op_dialog.is_some() {
            return;
        }
        self.paste_job = Some(PasteJob {
            folder,
            cut: true,
            remaining: paths,
            last: None,
            failures: Vec::new(),
        });
        self.paste_next(window, cx);
    }

    /// Goes on with the next file of the paste: it arrives, or a dialog asks for another name.
    fn paste_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        loop {
            let Some(job) = &mut self.paste_job else {
                return;
            };
            if job.remaining.is_empty() {
                self.finish_paste(cx);
                return;
            }
            let source = job.remaining.remove(0);
            let (folder, cut) = (job.folder.clone(), job.cut);
            let Some(name) = source
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
            else {
                continue;
            };
            // Cut and pasted into the folder it is in: nothing to do.
            if cut && source.parent() == Some(folder.as_path()) {
                continue;
            }
            if std::fs::symlink_metadata(folder.join(&name)).is_ok() {
                let suggestion = free_name(&folder, &name);
                self.ask_paste_name(source, folder, cut, suggestion, window, cx);
            } else {
                self.run_paste_item(source, folder, name, cut, window, cx);
            }
            return;
        }
    }

    fn run_paste_item(
        &mut self,
        source: PathBuf,
        folder: PathBuf,
        name: String,
        cut: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.project_view.read(cx).project_root() else {
            self.paste_job = None;
            return;
        };
        let mode = if cut { Transfer::Move } else { Transfer::Copy };
        // What is written should be what the editors show.
        if cut {
            for editor in self.tabs.all().cloned().collect::<Vec<_>>() {
                if editor
                    .read(cx)
                    .path()
                    .is_some_and(|path| path.starts_with(&source))
                {
                    editor.update(cx, |editor, _cx| editor.save_now());
                }
            }
        }
        cx.spawn_in(window, async move |this, cx| {
            let from = source.clone();
            let result = cx
                .background_spawn(async move { transfer(&root, &from, &folder, &name, mode) })
                .await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(new_path) => this.paste_item_done(&source, &new_path, cut, window, cx),
                Err(err) => {
                    // The other files still go.
                    if let Some(job) = &mut this.paste_job {
                        job.failures.push(err.to_string());
                    }
                    this.paste_next(window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// One file of the paste arrived at `new_path`.
    pub(super) fn paste_item_done(
        &mut self,
        source: &Path,
        new_path: &Path,
        cut: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cut {
            self.after_move(source, new_path, window, cx);
        }
        if let Some(job) = &mut self.paste_job {
            job.last = Some(new_path.to_owned());
        }
        self.paste_next(window, cx);
    }

    /// The paste is done: shows what arrived. A cut is used up.
    fn finish_paste(&mut self, cx: &mut Context<Self>) {
        let Some(job) = self.paste_job.take() else {
            return;
        };
        // A cut is used up, unless something stayed where it was.
        if job.cut && job.failures.is_empty() {
            self.file_clipboard = None;
        }
        if !job.failures.is_empty() {
            self.show_message(job.failures.join("; "), cx);
        }
        if let Some(last) = job.last {
            self.project_view.update(cx, |view, cx| {
                view.reload(&job.folder, cx);
                view.reveal(&last, cx);
            });
        }
        cx.notify();
    }

    /// Whether no paste is in progress.
    #[cfg(test)]
    pub(super) fn paste_job_is_none(&self) -> bool {
        self.paste_job.is_none()
    }

    /// The paste was cancelled in the dialog: what is left is not pasted.
    pub(super) fn cancel_paste(&mut self) {
        self.paste_job = None;
    }
}
