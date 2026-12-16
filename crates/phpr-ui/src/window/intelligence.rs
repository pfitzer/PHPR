//! Language intelligence in the main window: the language servers of the open project, the
//! synchronization of open documents with it, and Go to Declaration.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::gpui::{AppContext as _, Context};
use gpui_kit::gpui::{Entity, Window};
use phpr_editor::{Position, TextChange};
use phpr_lsp::{LanguageServer, Location, ServerHandle, ServerKind};

use super::MainWindow;
use crate::editor_view::EditorView;
use crate::navigation::{chooser_texts, without_self};
use crate::popup_list::PopupItem;

/// Documents up to this size are sent whole with every change batch, so that the server can
/// always be resynchronized. Larger ones rely on the incremental changes.
const FULL_TEXT_LIMIT: usize = 64 * 1024;

/// How long a message stays in the status bar.
const MESSAGE_DURATION: Duration = Duration::from_secs(6);

/// How long a request waits for the answer of the worker, which gives up on its own
/// after `phpr_lsp::REQUEST_TIMEOUT`.
const DECLARATION_TIMEOUT: Duration = Duration::from_secs(130);

/// After this long without an answer the status bar says that the window is waiting.
const BUSY_AFTER: Duration = Duration::from_secs(1);

/// The status bar text while the server has not answered.
const BUSY_TEXT: &str = "Waiting for the language server (it may still be indexing the project)...";

/// Where a Go to Declaration request came from.
struct Source {
    path: PathBuf,
    line: u32,
    word: std::ops::Range<u32>,
}

impl MainWindow {
    /// Starts the language servers for the project at `root`; previous ones are stopped. The PHP
    /// server is always started; the JavaScript/TypeScript server only if one is configured and
    /// the project is trusted (it may run code of the project, ADR 0006).
    pub(super) fn start_intelligence(&mut self, root: &Path, cx: &mut Context<Self>) {
        self.stop_intelligence();
        let Some(dir) = phpr_lsp::backend::install_dir() else {
            tracing::warn!("cannot locate the executable directory; no language server");
            return;
        };
        let settings = self.session.intelligence();
        // A project in WSL gets the server inside its distribution.
        match LanguageServer::for_project(&settings, &dir, root) {
            Ok(server) => self.add_server(ServerKind::Php, server),
            Err(err) => {
                tracing::warn!(%err, "PHP intelligence is unavailable");
                self.show_message(format!("PHP intelligence is unavailable: {err}"), cx);
            }
        }
        // The JavaScript/TypeScript server may load code of the project, so it runs only in
        // trusted projects (ADR 0006).
        if let Some(backend) = phpr_lsp::backend::resolve_typescript(&settings, &dir, root) {
            if self.session.is_trusted(root) {
                self.add_server(
                    ServerKind::TypeScript,
                    LanguageServer::for_typescript(&backend, root),
                );
            } else {
                tracing::info!(
                    "the JavaScript/TypeScript server is not started: untrusted project"
                );
            }
        }
        for editor in self.tabs.all() {
            let (path, text) = editor.update(cx, |editor, _| {
                // The text sent now contains every change so far.
                editor.take_lsp_changes();
                (
                    editor.path().map(Path::to_owned),
                    editor.document().buffer().text(),
                )
            });
            if let Some(path) = path {
                self.intelligence.open(path, text);
            }
        }
    }

    /// Runs `server` on its own thread and adds it to the running servers.
    fn add_server(&mut self, kind: ServerKind, server: LanguageServer) {
        match ServerHandle::spawn(server) {
            Ok(handle) => {
                handle.start();
                self.intelligence.insert(kind, handle);
            }
            Err(err) => {
                tracing::warn!(%err, ?kind, "cannot start the language server thread");
            }
        }
    }

    /// Stops the language servers without waiting for them on the UI thread.
    pub(super) fn stop_intelligence(&mut self) {
        let stopped = std::mem::take(&mut self.intelligence);
        if !stopped.is_empty() {
            crate::shutdown::in_background(stopped);
        }
    }

    /// Tells the server about a newly opened document.
    pub(super) fn sync_open(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        if self.intelligence.is_empty() {
            return;
        }
        // A file open in two groups is one document for the server.
        let path = editor.read(cx).path().map(Path::to_owned);
        if path.is_some_and(|path| {
            self.tabs
                .all()
                .any(|other| other != editor && other.read(cx).path() == Some(path.as_path()))
        }) {
            return;
        }
        let (path, text) = editor.update(cx, |editor, _| {
            editor.take_lsp_changes();
            (
                editor.path().map(Path::to_owned),
                editor.document().buffer().text(),
            )
        });
        if let Some(path) = path {
            self.intelligence.open(path.clone(), text);
            self.schedule_problems(&path, cx);
        }
    }

    /// Sends the changes of an editor since the last call to the server.
    pub(super) fn sync_changes(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        let changes = editor.update(cx, |editor, _| editor.take_lsp_changes());
        self.note_changes(editor, &changes, cx);
        self.sync_siblings(editor, &changes, cx);
        let servers = &self.intelligence;
        let pending = editor.update(cx, |editor, _| {
            if changes.is_empty() || servers.is_empty() {
                return None;
            }
            let path = editor.path()?.to_owned();
            let buffer = editor.document().buffer();
            let with_text = changes.iter().any(|c| matches!(c, TextChange::Reset))
                || buffer.len_bytes() <= FULL_TEXT_LIMIT;
            Some((path, changes, with_text.then(|| buffer.text())))
        });
        if let Some((path, changes, text)) = pending {
            servers.change(path.clone(), changes, text);
            self.schedule_problems(&path, cx);
        }
    }

    /// Tells the server that a document was closed.
    pub(super) fn sync_close(&self, path: &Path, cx: &Context<Self>) {
        // Another group may still show the file.
        if self
            .tabs
            .all()
            .any(|editor| editor.read(cx).path() == Some(path))
        {
            return;
        }
        self.intelligence.close(path.to_owned());
    }

    /// Says that no server handles `path`, if one could (a file kind that has servers).
    fn note_no_server(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(kind) = ServerKind::of_path(path) {
            self.show_message(format!("{} intelligence is not available", kind.name()), cx);
        }
    }

    /// Shows a message in the status bar for a few seconds.
    pub(super) fn show_message(&mut self, text: String, cx: &mut Context<Self>) {
        self.message_seq += 1;
        let seq = self.message_seq;
        self.message = Some((seq, text));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MESSAGE_DURATION).await;
            this.update(cx, |this, cx| {
                if this
                    .message
                    .as_ref()
                    .is_some_and(|(shown, _)| *shown == seq)
                {
                    this.message = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Shows a message that stays until [`Self::clear_busy`].
    fn show_busy(&mut self, text: &str, cx: &mut Context<Self>) {
        self.message_seq += 1;
        self.message = Some((self.message_seq, text.to_owned()));
        self.busy_message = Some(self.message_seq);
        cx.notify();
    }

    /// Removes the message of [`Self::show_busy`], unless another message replaced it.
    fn clear_busy(&mut self, cx: &mut Context<Self>) {
        if let Some(seq) = self.busy_message.take()
            && self
                .message
                .as_ref()
                .is_some_and(|(shown, _)| *shown == seq)
        {
            self.message = None;
            cx.notify();
        }
    }

    /// Numbers a new request to the server (it supersedes the older ones) and says in the status
    /// bar if the answer takes long.
    fn begin_request(&mut self, cx: &mut Context<Self>) -> u64 {
        self.nav_seq += 1;
        let seq = self.nav_seq;
        self.clear_busy(cx);
        self.waiting_nav = Some(seq);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BUSY_AFTER).await;
            this.update(cx, |this, cx| {
                if this.waiting_nav == Some(seq) {
                    this.show_busy(BUSY_TEXT, cx);
                }
            })
            .ok();
        })
        .detach();
        seq
    }

    /// `Code | Code Completion | Basic` (Ctrl+Space): asks for suggestions at the caret and shows
    /// them in the editor. `explicit` is false when an open list that was cut off asks again.
    pub(super) fn complete(
        &mut self,
        editor: &Entity<EditorView>,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        // The server must know every change before it is asked.
        self.sync_changes(editor, cx);
        let (path, asked, (line, character)) = editor.update(cx, |editor, _| {
            let asked = editor.caret_position();
            let path = editor.path().map(Path::to_owned);
            (path, asked, editor.lsp_position(asked))
        });
        let Some(path) = path else {
            return;
        };
        // HTML and CSS are completed from static data, without a server.
        if let Some(items) = editor.update(cx, |editor, _| editor.web_completion()) {
            let shown = editor.update(cx, |editor, cx| {
                editor.show_completion(items, false, asked, explicit, cx)
            });
            if explicit && !shown {
                self.show_message("No suggestions".to_owned(), cx);
            }
            return;
        }
        let Some(reply) = self.intelligence.completion(path.clone(), line, character) else {
            self.note_no_server(&path, cx);
            return;
        };
        let seq = self.begin_request(cx);
        let editor = editor.downgrade();
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(DECLARATION_TIMEOUT) })
                .await;
            this.update(cx, |this, cx| {
                // A newer request replaced this one.
                if this.nav_seq != seq {
                    return;
                }
                this.waiting_nav = None;
                this.clear_busy(cx);
                match answer {
                    Ok(Ok(list)) => {
                        let shown = editor.update(cx, |editor, cx| {
                            editor.show_completion(list.items, list.incomplete, asked, explicit, cx)
                        });
                        if explicit && shown.is_ok_and(|shown| !shown) {
                            this.show_message("No suggestions".to_owned(), cx);
                        }
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(%err, "code completion failed");
                        this.show_message(format!("Code completion failed: {err}"), cx);
                    }
                    Err(_) => {
                        this.show_message("The language server did not answer".to_owned(), cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// `Navigate | Declaration or Usages` (Ctrl+B, Ctrl+click): goes to the declaration of the
    /// symbol at `at`, or at the caret.
    pub(super) fn go_to_declaration(
        &mut self,
        editor: &Entity<EditorView>,
        at: Option<Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The server must know every change before it is asked.
        self.sync_changes(editor, cx);
        let request = editor.update(cx, |editor, _| {
            let path = editor.path()?.to_owned();
            let position = at.unwrap_or_else(|| editor.caret_position());
            let word = editor.word_at(position)?;
            let (line, character) = editor.lsp_position(position);
            Some((path, line, character, word))
        });
        let Some((path, line, character, word)) = request else {
            return;
        };
        let Some(reply) = self.intelligence.definition(path.clone(), line, character) else {
            self.note_no_server(&path, cx);
            return;
        };
        let seq = self.begin_request(cx);
        let source = Source { path, line, word };
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(DECLARATION_TIMEOUT) })
                .await;
            this.update_in(cx, |this, window, cx| {
                // A newer request replaced this one.
                if this.nav_seq != seq {
                    return;
                }
                this.waiting_nav = None;
                this.clear_busy(cx);
                match answer {
                    Ok(Ok(targets)) => this.apply_declarations(targets, &source, window, cx),
                    Ok(Err(err)) => {
                        tracing::warn!(%err, "Go to Declaration failed");
                        this.show_message(format!("Go to Declaration failed: {err}"), cx);
                    }
                    Err(_) => {
                        this.show_message("The language server did not answer".to_owned(), cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// `Show Usages` (`Ctrl+Alt+F7`): where the symbol at the caret is used, in a popup.
    pub(super) fn show_usages(
        &mut self,
        editor: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.is_some() || self.find_dialog.is_some() {
            return;
        }
        self.sync_changes(editor, cx);
        let request = editor.update(cx, |editor, _| {
            let path = editor.path()?.to_owned();
            let position = editor.caret_position();
            let word = editor.word_at(position)?;
            let name = editor.word_text_at(position)?;
            let (line, _) = editor.lsp_position(position);
            Some((path, line, word.start, name))
        });
        let Some((path, line, start, name)) = request else {
            self.show_message("Cannot find usages: no name at the caret".to_owned(), cx);
            return;
        };
        let Some(reply) = self.intelligence.references(path.clone(), line, start) else {
            self.note_no_server(&path, cx);
            return;
        };
        let seq = self.begin_request(cx);
        let root = self.project_view.read(cx).project_root();
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .background_spawn(async move {
                    let usages = reply.recv_timeout(DECLARATION_TIMEOUT)?;
                    // The lines are read off the UI thread.
                    Ok::<_, std::sync::mpsc::RecvTimeoutError>(usages.map(|usages| {
                        let files = crate::navigation::usages_by_file(
                            &usages,
                            |path| phpr_project::read_file(path).ok().map(|file| file.text),
                            |path| match &root {
                                Some(root) => path
                                    .strip_prefix(root)
                                    .unwrap_or(path)
                                    .to_string_lossy()
                                    .replace('\\', "/"),
                                None => path.to_string_lossy().into_owned(),
                            },
                        );
                        crate::navigation::usage_rows(&files)
                    }))
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                if this.nav_seq != seq {
                    return;
                }
                this.waiting_nav = None;
                this.clear_busy(cx);
                match answer {
                    Ok(Ok(rows)) if rows.is_empty() => {
                        this.show_message(format!("No usages of \"{name}\" found"), cx);
                    }
                    Ok(Ok(rows)) => {
                        this.open_usages_popup(&format!("Usages of {name}"), rows, window, cx);
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(%err, "Show Usages failed");
                        this.show_message(format!("Show Usages failed: {err}"), cx);
                    }
                    Err(_) => {
                        this.show_message("The language server did not answer".to_owned(), cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// `Highlight Usages in File` (`Ctrl+Shift+F7`): marks the places of the symbol at the caret
    /// in the editor until `Escape` or the next edit.
    pub(super) fn highlight_usages(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        self.sync_changes(editor, cx);
        let request = editor.update(cx, |editor, _| {
            let path = editor.path()?.to_owned();
            let position = editor.caret_position();
            editor.word_at(position)?;
            let (line, character) = editor.lsp_position(position);
            Some((path, line, character))
        });
        let Some((path, line, character)) = request else {
            self.show_message(
                "Cannot highlight usages: no name at the caret".to_owned(),
                cx,
            );
            return;
        };
        let Some(reply) = self
            .intelligence
            .document_highlights(path.clone(), line, character)
        else {
            self.note_no_server(&path, cx);
            return;
        };
        let seq = self.begin_request(cx);
        let editor = editor.clone();
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(DECLARATION_TIMEOUT) })
                .await;
            this.update(cx, |this, cx| {
                if this.nav_seq != seq {
                    return;
                }
                this.waiting_nav = None;
                this.clear_busy(cx);
                match answer {
                    Ok(Ok(found)) if found.is_empty() => {
                        this.show_message("No usages found".to_owned(), cx);
                    }
                    Ok(Ok(found)) => {
                        editor.update(cx, |editor, cx| editor.set_usage_highlights(&found, cx));
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(%err, "Highlight Usages failed");
                        this.show_message(format!("Highlight Usages failed: {err}"), cx);
                    }
                    Err(_) => {
                        this.show_message("The language server did not answer".to_owned(), cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// `Find Usages` (`Alt+F7`): where the symbol at the caret is used, in the Find window.
    pub(super) fn find_usages(
        &mut self,
        editor: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_changes(editor, cx);
        let request = editor.update(cx, |editor, _| {
            let path = editor.path()?.to_owned();
            let position = editor.caret_position();
            let word = editor.word_at(position)?;
            let name = editor.word_text_at(position)?;
            let (line, _) = editor.lsp_position(position);
            Some((path, line, word.start, name))
        });
        let Some((path, line, start, name)) = request else {
            self.show_message("Cannot find usages: no name at the caret".to_owned(), cx);
            return;
        };
        let Some(reply) = self.intelligence.references(path.clone(), line, start) else {
            self.note_no_server(&path, cx);
            return;
        };
        let seq = self.begin_request(cx);
        let root = self.project_view.read(cx).project_root();
        self.find_view.update(cx, |view, cx| {
            view.fail(format!("Searching for usages of \"{name}\"..."), cx);
        });
        self.change_tool_windows(window, cx, |tool_windows| tool_windows.show("Find"));
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .background_spawn(async move {
                    let usages = reply.recv_timeout(DECLARATION_TIMEOUT)?;
                    // The lines are read off the UI thread.
                    Ok::<_, std::sync::mpsc::RecvTimeoutError>(usages.map(|usages| {
                        crate::navigation::usages_by_file(
                            &usages,
                            |path| phpr_project::read_file(path).ok().map(|file| file.text),
                            |path| match &root {
                                Some(root) => path
                                    .strip_prefix(root)
                                    .unwrap_or(path)
                                    .to_string_lossy()
                                    .replace('\\', "/"),
                                None => path.to_string_lossy().into_owned(),
                            },
                        )
                    }))
                })
                .await;
            this.update_in(cx, |this, _window, cx| {
                if this.nav_seq != seq {
                    return;
                }
                this.waiting_nav = None;
                this.clear_busy(cx);
                match answer {
                    Ok(Ok(files)) => {
                        this.find_view
                            .update(cx, |view, cx| view.show_usages(&name, files, cx));
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(%err, "Find Usages failed");
                        this.find_view.update(cx, |view, cx| {
                            view.fail(format!("Find Usages failed: {err}"), cx)
                        });
                    }
                    Err(_) => this.find_view.update(cx, |view, cx| {
                        view.fail("The language server did not answer".to_owned(), cx);
                    }),
                }
            })
            .ok();
        })
        .detach();
    }

    fn apply_declarations(
        &mut self,
        targets: Vec<Location>,
        source: &Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answered = !targets.is_empty();
        let mut targets = without_self(targets, &source.path, source.line, source.word.clone());
        match targets.len() {
            0 if answered => self.show_message(
                "This is the declaration; showing usages is not supported yet".to_owned(),
                cx,
            ),
            0 => self.show_message("Cannot find declaration to go to".to_owned(), cx),
            1 => {
                if let Some(target) = targets.pop() {
                    self.navigate_to(&target, window, cx);
                }
            }
            _ => self.open_declaration_chooser(targets, window, cx),
        }
    }

    /// Opens the file of a target and moves the caret there.
    pub(super) fn navigate_to(
        &mut self,
        target: &Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_goto = None;
        self.pending_goto_lsp = Some((target.path.clone(), target.line, target.character));
        self.open_file(&target.path, window, cx);
    }

    /// Moves the caret to the target that waits for its file.
    pub(super) fn apply_pending_lsp_goto(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((path, line, character)) = self.pending_goto_lsp.take() else {
            return false;
        };
        if let Some(editor) = self
            .tabs
            .iter()
            .find(|editor| editor.read(cx).path() == Some(path.as_path()))
        {
            editor.update(cx, |editor, cx| editor.goto_lsp(line, character, cx));
        }
        true
    }

    /// The popup that lists several declarations (PhpStorm: "Choose Declaration").
    fn open_declaration_chooser(
        &mut self,
        targets: Vec<Location>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.is_some() || self.find_dialog.is_some() {
            return;
        }
        self.declaration_targets = targets;
        self.show_popup("Choose Declaration", window, cx);
    }

    /// Fills the chooser with the targets that match the typed text.
    pub(super) fn refresh_declaration_popup(&mut self, cx: &mut Context<Self>) {
        let Some(popup) = self.popup.clone() else {
            return;
        };
        let query = popup.read(cx).query().to_lowercase();
        let root = self.project_view.read(cx).project_root();
        let mut choices = Vec::new();
        let mut items = Vec::new();
        for target in &self.declaration_targets {
            let (title, detail) = chooser_texts(target, root.as_deref());
            if query.is_empty()
                || title.to_lowercase().contains(&query)
                || detail.to_lowercase().contains(&query)
            {
                choices.push(target.clone());
                items.push(PopupItem {
                    title,
                    detail,
                    highlights: Vec::new(),
                    badge: None,
                });
            }
        }
        self.popup_choices = choices;
        popup.update(cx, |popup, cx| {
            popup.set_status(Some("No matching declarations".to_owned()), cx);
            popup.set_items(items, cx);
        });
    }
}
