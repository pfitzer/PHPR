//! The problems of the language server in the main window: asking for them after edits, the
//! Problems tool window, the message on hover and the count in the status bar.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement, Pixels, Point,
    Styled, div, px,
};
use phpr_lsp::{Diagnostic, FileDiagnostics, ServerKind};

use super::MainWindow;
use crate::editor_view::EditorView;
use crate::problems_view::{FileProblems, ProblemItem, ProblemsTab};

/// How long after the last edit the problems are asked for again.
const DELAY: Duration = Duration::from_millis(700);

/// How long a request waits for the worker, which gives up on its own after
/// `phpr_lsp::handle::REQUEST_TIMEOUT`.
const TIMEOUT: Duration = Duration::from_secs(130);

/// The message under the mouse and where to show it.
pub(super) struct ProblemTooltip {
    message: String,
    at: Point<Pixels>,
}

impl ProblemTooltip {
    pub(super) fn new(message: String, at: Point<Pixels>) -> ProblemTooltip {
        ProblemTooltip { message, at }
    }
}

/// Whether the file has problems of the PHP server.
fn is_php(path: &Path) -> bool {
    ServerKind::of_path(path) == Some(ServerKind::Php)
}

impl MainWindow {
    /// Asks for the problems of an edited or opened file after a short pause.
    pub(super) fn schedule_problems(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !is_php(path) || self.intelligence.is_empty() {
            return;
        }
        self.problems_seq += 1;
        let (seq, path) = (self.problems_seq, path.to_owned());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DELAY).await;
            this.update(cx, |this, cx| {
                if this.problems_seq == seq {
                    this.request_problems(path, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Asks the server for the problems of a file and shows them in its editors.
    fn request_problems(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(reply) = self.intelligence.diagnostics(path.clone()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(TIMEOUT) })
                .await;
            this.update(cx, |this, cx| match answer {
                Ok(Ok(Some(items))) => this.show_problems(&path, &items, cx),
                Ok(Ok(None)) => {}
                Ok(Err(err)) => tracing::debug!(%err, "no problems from the language server"),
                Err(_) => tracing::debug!("the language server did not send the problems"),
            })
            .ok();
        })
        .detach();
    }

    /// Hands the problems of `path` to every editor that shows it.
    fn show_problems(&mut self, path: &Path, items: &[Diagnostic], cx: &mut Context<Self>) {
        for editor in self.tabs.all() {
            if editor.read(cx).path() == Some(path) {
                editor.update(cx, |editor, cx| editor.set_problems(items, cx));
            }
        }
        self.sync_problems_view(cx);
        if self.problems_view.read(cx).tab() == ProblemsTab::Project {
            self.refresh_project_problems(cx);
        }
        cx.notify();
    }

    /// Shows the problems of the active editor in the tool window.
    pub(super) fn sync_problems_view(&mut self, cx: &mut Context<Self>) {
        let root = self.project_view.read(cx).project_root();
        let file = self.active_editor().and_then(|editor| {
            let editor = editor.read(cx);
            let path = editor.path()?.to_owned();
            Some(FileProblems {
                display: display_path(&path, root.as_deref()),
                items: editor.problem_items(),
                path,
            })
        });
        self.problems_view
            .update(cx, |view, cx| view.set_current(file, cx));
    }

    /// Asks for the problems of the whole project (the tab `Project Errors`).
    pub(super) fn refresh_project_problems(&mut self, cx: &mut Context<Self>) {
        // PHPStan and PHP_CodeSniffer look at the project at the same time.
        self.run_project_quality(cx);
        let Some(reply) = self.intelligence.workspace_diagnostics(ServerKind::Php) else {
            self.quality.server_project.clear();
            self.show_project_problems(cx);
            return;
        };
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(TIMEOUT) })
                .await;
            this.update(cx, |this, cx| match answer {
                Ok(Ok(files)) => {
                    this.quality.server_project = files;
                    this.show_project_problems(cx);
                }
                Ok(Err(err)) => {
                    this.project_problems_note(format!("The language server failed: {err}"), cx);
                }
                Err(_) => {
                    this.project_problems_note("The language server did not answer".to_owned(), cx)
                }
            })
            .ok();
        })
        .detach();
    }

    /// The note of the tab `Project Errors` when the language server gave no list.
    fn project_problems_note(&mut self, note: String, cx: &mut Context<Self>) {
        self.quality.server_project.clear();
        self.problems_view
            .update(cx, |view, cx| view.set_project_note(note, cx));
    }

    /// Shows the problems of the language server and of the quality tools in the tab `Project
    /// Errors`.
    pub(super) fn show_project_problems(&mut self, cx: &mut Context<Self>) {
        let root = self.project_view.read(cx).project_root();
        let mut files = self.quality.server_project.clone();
        for tool_file in &self.quality.project {
            match files.iter_mut().find(|file| file.path == tool_file.path) {
                Some(file) => file.items.extend(tool_file.items.iter().cloned()),
                None => files.push(tool_file.clone()),
            }
        }
        if files.is_empty() && !self.intelligence.has(ServerKind::Php) {
            self.problems_view.update(cx, |view, cx| {
                view.set_project_note("PHP intelligence is not available".to_owned(), cx);
            });
            return;
        }
        let files = project_files(files, root.as_deref());
        self.problems_view
            .update(cx, |view, cx| view.set_project(files, cx));
    }

    /// `Navigate | Next Highlighted Error` (`F2`) and `Previous Highlighted Error` (`Shift+F2`).
    pub(super) fn go_to_problem(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        if !editor.update(cx, |editor, cx| editor.goto_problem(forward, cx)) {
            self.show_message("No errors or warnings in this file".to_owned(), cx);
        }
    }

    /// The count of errors and warnings of the active file for the status bar.
    pub(super) fn problem_summary(&self, cx: &App) -> Option<String> {
        let (errors, warnings) = self.active_editor()?.read(cx).problem_counts();
        let part = |count: usize, noun: &str| match count {
            0 => None,
            1 => Some(format!("1 {noun}")),
            n => Some(format!("{n} {noun}s")),
        };
        let parts: Vec<String> = [part(errors, "error"), part(warnings, "warning")]
            .into_iter()
            .flatten()
            .collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }

    /// The message of a problem under the mouse.
    pub(super) fn problem_tooltip_overlay(&self) -> Option<AnyElement> {
        let tooltip = self.problem_tooltip.as_ref()?;
        let ui = &self.theme.ui;
        Some(
            div()
                .absolute()
                .left(tooltip.at.x)
                .top(tooltip.at.y + px(20.0))
                .max_w(px(640.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(crate::window::color(ui.popup_border))
                .bg(crate::window::color(ui.popup_background))
                .text_color(crate::window::color(ui.foreground))
                .child(tooltip.message.clone())
                .into_any_element(),
        )
    }

    /// Whether `editor` is the one in front.
    pub(super) fn is_active_editor(&self, editor: &Entity<EditorView>) -> bool {
        self.active_editor() == Some(editor)
    }
}

/// A path as the lists show it: relative to the project if it is inside.
fn display_path(path: &Path, root: Option<&Path>) -> String {
    match root.and_then(|root| path.strip_prefix(root).ok()) {
        Some(relative) => relative.to_string_lossy().replace('\\', "/"),
        None => path.to_string_lossy().into_owned(),
    }
}

/// The problems of the project as the list shows them, files in path order.
fn project_files(files: Vec<FileDiagnostics>, root: Option<&Path>) -> Vec<FileProblems> {
    let mut files: Vec<FileProblems> = files
        .into_iter()
        .map(|file| {
            let mut items: Vec<ProblemItem> = file
                .items
                .iter()
                .map(|item| ProblemItem {
                    line: item.line as usize + 1,
                    // UTF-16 units, which are chars in practice for the start of a name.
                    column: item.character as usize + 1,
                    severity: item.severity,
                    message: if item.code.is_empty() {
                        item.message.clone()
                    } else {
                        format!("{} ({})", item.message, item.code)
                    },
                })
                .collect();
            items.sort_by_key(|item| (item.line, item.column));
            FileProblems {
                display: display_path(&file.path, root),
                path: file.path,
                items,
            }
        })
        .collect();
    files.sort_by(|a, b| a.display.cmp(&b.display));
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use phpr_lsp::Severity;

    fn diagnostic(line: u32, message: &str, code: &str) -> Diagnostic {
        Diagnostic {
            line,
            character: 4,
            end_line: line,
            end_character: 9,
            severity: Severity::Warning,
            message: message.to_owned(),
            code: code.to_owned(),
        }
    }

    #[test]
    fn the_project_list_is_sorted_and_relative() {
        let files = vec![
            FileDiagnostics {
                path: PathBuf::from("/p/src/B.php"),
                items: vec![diagnostic(5, "b", "")],
            },
            FileDiagnostics {
                path: PathBuf::from("/p/src/A.php"),
                items: vec![
                    diagnostic(9, "late", "unknown_class"),
                    diagnostic(2, "early", ""),
                ],
            },
        ];
        let listed = project_files(files, Some(Path::new("/p")));
        assert_eq!(listed[0].display, "src/A.php");
        assert_eq!(listed[1].display, "src/B.php");
        assert_eq!(listed[0].items[0].message, "early");
        assert_eq!(listed[0].items[1].message, "late (unknown_class)");
        assert_eq!(
            (listed[0].items[1].line, listed[0].items[1].column),
            (10, 5)
        );
    }

    #[test]
    fn a_path_outside_the_project_stays_whole() {
        assert_eq!(
            display_path(Path::new("/x/A.php"), Some(Path::new("/p"))),
            "/x/A.php"
        );
        assert_eq!(
            display_path(Path::new("/p/a/A.php"), Some(Path::new("/p"))),
            "a/A.php"
        );
    }
}
