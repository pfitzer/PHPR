//! `Show Context Actions` (`Alt+Enter`) and the two extract refactorings that choose from the same
//! list (`Ctrl+Alt+M`, `Ctrl+Alt+V`) (`docs/parity/intentions.md`). The language server answers
//! `textDocument/codeAction` for the caret or the selection; the chosen action is applied like a
//! rename: one undo step per open document, other files on disk.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::gpui::{AppContext as _, Context, Window};
use phpr_lsp::{Intention, TextRange, WorkspaceEdit};

use super::MainWindow;
use super::symbol_rename::display_name;
use crate::popup_list::PopupItem;

/// How long a request waits for the worker, which gives up on its own after
/// `phpr_lsp::handle::REQUEST_TIMEOUT`.
const TIMEOUT: Duration = Duration::from_secs(130);

/// Why the list is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    /// `Alt+Enter`: show the list.
    List,
    /// `Ctrl+Alt+M`: apply the action that extracts a method.
    ExtractMethod,
    /// `Ctrl+Alt+V`: apply the action that extracts a variable.
    ExtractVariable,
}

/// The open `Alt+Enter` list.
pub(super) struct IntentionList {
    /// The file the actions are for.
    path: PathBuf,
    /// All actions, quick fixes first.
    all: Vec<Intention>,
    /// The ones that match the typed text, in the order of the rows.
    shown: Vec<Intention>,
}

/// The text of the title in lower case.
fn lower(action: &Intention) -> String {
    action.title.to_lowercase()
}

/// Whether the action extracts a method (the server calls it a function).
pub(super) fn is_extract_method(action: &Intention) -> bool {
    let title = lower(action);
    action.kind_is("refactor.extract")
        && title.contains("extract")
        && (title.contains("function") || title.contains("method"))
}

/// Whether the action puts an expression into a variable.
pub(super) fn is_extract_variable(action: &Intention) -> bool {
    let title = lower(action);
    action.kind_is("refactor.extract")
        && (title.contains("extract") || title.contains("introduce"))
        && title.contains("variable")
        && !title.contains("instance")
}

/// The actions in the order of the list: quick fixes before the rest, the ones the server prefers
/// first, otherwise as the server sent them.
fn ordered(mut actions: Vec<Intention>) -> Vec<Intention> {
    actions.sort_by_key(|action| (!action.is_quick_fix(), !action.preferred));
    actions
}

/// The letter and color before a title: the kind of the action.
fn badge(action: &Intention) -> (char, u32) {
    if action.is_quick_fix() {
        ('!', 0xE0_55_55)
    } else if action.kind_is("refactor") {
        ('R', 0x5B_9B_D5)
    } else {
        ('S', 0x9A_9A_9A)
    }
}

impl MainWindow {
    /// `Show Context Actions` (`Alt+Enter`).
    pub(super) fn show_context_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_intentions(Purpose::List, window, cx);
    }

    /// `Extract Method` (`Ctrl+Alt+M`).
    pub(super) fn extract_method(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_intentions(Purpose::ExtractMethod, window, cx);
    }

    /// `Introduce Variable` (`Ctrl+Alt+V`).
    pub(super) fn introduce_variable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_intentions(Purpose::ExtractVariable, window, cx);
    }

    /// Asks the server for the actions at the caret or the selection.
    fn ask_intentions(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() || self.find_dialog.is_some() || self.intentions.is_some() {
            return;
        }
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        // The server must know every change before it answers.
        self.sync_changes(&editor, cx);
        let request = editor.update(cx, |editor, _| {
            let path = editor.path()?.to_owned();
            let range = editor.selection_lsp_range().unwrap_or_else(|| {
                let (line, character) = editor.caret_lsp_position();
                TextRange {
                    line,
                    character,
                    end_line: line,
                    end_character: character,
                }
            });
            Some((path, range))
        });
        let Some((path, range)) = request else {
            return;
        };
        let Some(reply) = self.intelligence.intentions(path.clone(), range) else {
            self.show_message("No actions are available for this file".to_owned(), cx);
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(TIMEOUT) })
                .await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(actions)) => this.intentions_found(purpose, path, actions, window, cx),
                Ok(Err(err)) => {
                    tracing::debug!(%err, "context actions failed");
                    this.show_message(format!("Cannot get the actions: {err}"), cx);
                }
                Err(_) => this.show_message("The language server did not answer".to_owned(), cx),
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn intentions_found(
        &mut self,
        purpose: Purpose,
        path: PathBuf,
        actions: Vec<Intention>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let actions = ordered(actions);
        match purpose {
            Purpose::List => {
                if actions.is_empty() {
                    self.show_message(
                        "No context actions available at this location".to_owned(),
                        cx,
                    );
                    return;
                }
                if self.popup.is_some() || self.find_dialog.is_some() {
                    return;
                }
                self.intentions = Some(IntentionList {
                    path,
                    shown: actions.clone(),
                    all: actions,
                });
                self.show_popup("Context Actions", window, cx);
            }
            Purpose::ExtractMethod | Purpose::ExtractVariable => {
                let wanted = if purpose == Purpose::ExtractMethod {
                    is_extract_method
                } else {
                    is_extract_variable
                };
                match actions.into_iter().find(wanted) {
                    Some(action) => self.apply_intention(path, action, window, cx),
                    None => self.show_message(
                        if purpose == Purpose::ExtractMethod {
                            "Cannot extract a method from this selection"
                        } else {
                            "Cannot introduce a variable for this selection"
                        }
                        .to_owned(),
                        cx,
                    ),
                }
            }
        }
    }

    /// Fills the list with the actions that match the typed text.
    pub(super) fn refresh_intention_popup(&mut self, cx: &mut Context<Self>) {
        let (Some(popup), Some(list)) = (self.popup.clone(), self.intentions.as_mut()) else {
            return;
        };
        let query = popup.read(cx).query().to_lowercase();
        list.shown = list
            .all
            .iter()
            .filter(|action| query.is_empty() || lower(action).contains(&query))
            .cloned()
            .collect();
        let items = list
            .shown
            .iter()
            .map(|action| PopupItem {
                title: action.title.clone(),
                detail: String::new(),
                highlights: Vec::new(),
                badge: Some(badge(action)),
            })
            .collect();
        popup.update(cx, |popup, cx| {
            popup.set_status(Some("No matching actions".to_owned()), cx);
            popup.set_items(items, cx);
        });
    }

    /// `Enter` on a row of the list.
    pub(super) fn confirm_intention(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(list) = &self.intentions else {
            return;
        };
        let (Some(action), path) = (list.shown.get(index).cloned(), list.path.clone()) else {
            return;
        };
        self.close_popup(window, cx);
        self.apply_intention(path, action, window, cx);
    }

    /// Applies an action: its changes if it came with them, else those that
    /// `codeAction/resolve` answers with.
    fn apply_intention(
        &mut self,
        path: PathBuf,
        action: Intention,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(edit) = action.edit {
            self.apply_intention_edit(action.title, edit, window, cx);
            return;
        }
        let Some(raw) = action.unresolved else {
            return;
        };
        let Some(reply) = self.intelligence.resolve_intention(&path, raw) else {
            self.show_message("No actions are available for this file".to_owned(), cx);
            return;
        };
        let title = action.title;
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(TIMEOUT) })
                .await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(edit))) => this.apply_intention_edit(title, edit, window, cx),
                Ok(Ok(None)) => this.show_message(format!("\"{title}\" changes nothing"), cx),
                Ok(Err(err)) => {
                    tracing::debug!(%err, "resolving a context action failed");
                    this.show_message(format!("\"{title}\" failed: {err}"), cx);
                }
                Err(_) => this.show_message("The language server did not answer".to_owned(), cx),
            })
            .ok();
        })
        .detach();
    }

    fn apply_intention_edit(
        &mut self,
        title: String,
        edit: WorkspaceEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if edit.unsupported {
            self.show_message(
                "The language server also wants to create, rename or delete files, which is not supported"
                    .to_owned(),
                cx,
            );
            return;
        }
        let files = edit.files.len();
        let single = edit.files.first().map(|file| display_name(&file.path));
        self.apply_workspace_edit(edit, window, cx, move |this, problems, _, cx| {
            let message = if problems.is_empty() {
                match (files, single) {
                    (1, Some(name)) => format!("{title}: changed {name}"),
                    _ => format!("{title}: changed {files} files"),
                }
            } else {
                format!("{title}; not changed: {}", problems.join(", "))
            };
            this.show_message(message, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(title: &str, kind: &str, preferred: bool) -> Intention {
        Intention {
            title: title.to_owned(),
            kind: Some(kind.to_owned()),
            preferred,
            edit: None,
            unresolved: None,
        }
    }

    #[test]
    fn quick_fixes_come_first_and_the_preferred_one_leads() {
        let list = ordered(vec![
            action("Inline variable $y", "refactor.inline", false),
            action("Alias", "quickfix", false),
            action("Remove unused import", "quickfix", true),
        ]);
        let titles: Vec<&str> = list.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Remove unused import", "Alias", "Inline variable $y"]
        );
    }

    #[test]
    fn the_extract_actions_are_found_by_what_they_do() {
        assert!(is_extract_method(&action(
            "Extract function",
            "refactor.extract",
            false
        )));
        assert!(is_extract_method(&action(
            "Extract method",
            "refactor.extract",
            false
        )));
        assert!(!is_extract_method(&action(
            "Extract function",
            "quickfix",
            false
        )));
        assert!(is_extract_variable(&action(
            "Extract variable",
            "refactor.extract",
            false
        )));
        // Not an extract of a variable: a variable that becomes a property.
        assert!(!is_extract_variable(&action(
            "Convert $y to instance variable",
            "refactor.extract",
            false
        )));
    }
}
