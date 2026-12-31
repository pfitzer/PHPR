//! The tabs of the Git tool window: the console and the history of files.

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, Entity, Focusable, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::{MainWindow, color};
use crate::history_view::HistoryView;
use crate::log_view::{LogView, SizesChanged};
use crate::stash_view::StashView;
use crate::worktrees_view::{WorktreesEvent, WorktreesView};

/// A tab other than the console.
pub(super) struct HistoryTab {
    pub(super) file: PathBuf,
    title: String,
    pub(super) view: Entity<HistoryView>,
}

/// The tabs and the one shown; neither `log_active` nor `active` is the console.
#[derive(Default)]
pub(super) struct GitTabs {
    pub(super) histories: Vec<HistoryTab>,
    active: Option<usize>,
    /// The log of the repository, made when it is first shown.
    pub(super) log: Option<Entity<LogView>>,
    log_active: bool,
    /// The stashes of the repository, made when first shown.
    pub(super) stash: Option<Entity<StashView>>,
    stash_active: bool,
    /// The worktrees of the repository, made when first shown.
    pub(super) worktrees: Option<Entity<WorktreesView>>,
    worktrees_active: bool,
    /// The commit `HEAD` had when the log was read; the log is read again when it moves.
    pub(super) head: Option<String>,
}

impl GitTabs {
    /// The history that is shown, if the console is not.
    pub(super) fn active_view(&self) -> Option<&Entity<HistoryView>> {
        self.active
            .and_then(|index| self.histories.get(index))
            .map(|tab| &tab.view)
    }

    /// The focus handle of the tab that is shown, if the console is not.
    pub(super) fn active_focus(
        &self,
        cx: &gpui_kit::gpui::App,
    ) -> Option<gpui_kit::gpui::FocusHandle> {
        if self.log_active
            && let Some(log) = &self.log
        {
            return Some(log.read(cx).focus_handle(cx));
        }
        if self.stash_active
            && let Some(stash) = &self.stash
        {
            return Some(stash.read(cx).focus_handle(cx));
        }
        if self.worktrees_active
            && let Some(worktrees) = &self.worktrees
        {
            return Some(worktrees.read(cx).focus_handle(cx));
        }
        self.active_view()
            .map(|view| view.read(cx).focus_handle(cx))
    }

    /// Forgets the log, for another repository.
    pub(super) fn drop_log(&mut self) {
        self.log = None;
        self.log_active = false;
        self.stash = None;
        self.stash_active = false;
        self.worktrees = None;
        self.worktrees_active = false;
        self.head = None;
    }

    #[cfg(test)]
    pub(super) fn log_view(&self) -> Option<&Entity<LogView>> {
        self.log.as_ref()
    }

    #[cfg(test)]
    pub(super) fn worktrees_view(&self) -> Option<&Entity<WorktreesView>> {
        self.worktrees.as_ref()
    }

    #[cfg(test)]
    pub(super) fn stash_view(&self) -> Option<&Entity<StashView>> {
        self.stash.as_ref()
    }

    #[cfg(test)]
    pub(super) fn count(&self) -> usize {
        self.histories.len()
    }
}

impl MainWindow {
    /// Shows the history of a file in the Git tool window.
    pub(super) fn show_file_history(
        &mut self,
        file: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.repository.clone() else {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        };
        let existing = self
            .git_tabs
            .histories
            .iter()
            .position(|tab| tab.file == file);
        let index = match existing {
            Some(index) => index,
            None => {
                let (theme, syntax) = (self.theme.clone(), self.kind.syntax_theme());
                let target = file.to_owned();
                let view = cx.new(|cx| HistoryView::new(theme, syntax, repository, target, cx));
                let name = file
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                self.git_tabs.histories.push(HistoryTab {
                    file: file.to_owned(),
                    title: format!("History: {name}"),
                    view,
                });
                self.git_tabs.histories.len() - 1
            }
        };
        self.git_tabs.active = Some(index);
        self.git_tabs.log_active = false;
        self.git_tabs.stash_active = false;
        self.git_tabs.worktrees_active = false;
        self.sync_git_view(cx);
        self.change_tool_windows(window, cx, |tool_windows| {
            tool_windows.show("Git");
            tool_windows.activate("Git");
        });
    }

    /// The tool window shows the console or the history that is active.
    pub(super) fn sync_git_view(&mut self, cx: &Context<Self>) {
        let log = self
            .git_tabs
            .log
            .clone()
            .filter(|_| self.git_tabs.log_active);
        let stash = self
            .git_tabs
            .stash
            .clone()
            .filter(|_| self.git_tabs.stash_active);
        let worktrees = self
            .git_tabs
            .worktrees
            .clone()
            .filter(|_| self.git_tabs.worktrees_active);
        let view = match (
            log,
            stash,
            worktrees,
            self.git_tabs
                .active
                .and_then(|i| self.git_tabs.histories.get(i)),
        ) {
            (Some(log), _, _, _) => log.into(),
            (None, Some(stash), _, _) => stash.into(),
            (None, None, Some(worktrees), _) => worktrees.into(),
            (None, None, None, Some(tab)) => tab.view.clone().into(),
            (None, None, None, None) => self.console_view.clone().into(),
        };
        self.tool_windows.set_view("Git", Some(view));
        let _ = cx;
    }

    fn select_git_tab(&mut self, tab: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.git_tabs.active = tab;
        self.git_tabs.log_active = false;
        self.git_tabs.stash_active = false;
        self.git_tabs.worktrees_active = false;
        self.sync_git_view(cx);
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// Shows the `Log` tab, reading it first if it has not been shown yet.
    pub(super) fn show_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repository) = self.repository.clone() else {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        };
        if self.git_tabs.log.is_none() {
            let (theme, syntax) = (self.theme.clone(), self.kind.syntax_theme());
            let sizes = self.session.git_log();
            let log = cx.new(|cx| LogView::new(theme, syntax, repository, sizes, cx));
            cx.subscribe(&log, |this, _log, SizesChanged(sizes), _cx| {
                if this.session.git_log() != *sizes {
                    this.session.set_git_log(*sizes);
                    this.session.save();
                }
            })
            .detach();
            self.git_tabs.log = Some(log);
        }
        self.git_tabs.log_active = true;
        self.git_tabs.stash_active = false;
        self.git_tabs.worktrees_active = false;
        self.git_tabs.active = None;
        self.sync_git_view(cx);
        self.change_tool_windows(window, cx, |tool_windows| {
            tool_windows.show("Git");
            tool_windows.activate("Git");
        });
    }

    /// Shows the `Stash` tab; its list is read again when it is shown.
    pub(super) fn show_stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repository) = self.repository.clone() else {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        };
        match self.git_tabs.stash.clone() {
            Some(stash) => stash.update(cx, |stash, cx| stash.reload(cx)),
            None => {
                let theme = self.theme.clone();
                self.git_tabs.stash = Some(cx.new(|cx| StashView::new(theme, repository, cx)));
            }
        }
        self.git_tabs.stash_active = true;
        self.git_tabs.worktrees_active = false;
        self.git_tabs.log_active = false;
        self.git_tabs.active = None;
        self.sync_git_view(cx);
        self.change_tool_windows(window, cx, |tool_windows| {
            tool_windows.show("Git");
            tool_windows.activate("Git");
        });
        self.sync_focus(window, cx);
    }

    /// Shows the `Worktrees` tab; its list is read again when it is shown.
    pub(super) fn show_worktrees(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repository) = self.repository.clone() else {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        };
        match self.git_tabs.worktrees.clone() {
            Some(worktrees) => worktrees.update(cx, |view, cx| view.reload(cx)),
            None => {
                let theme = self.theme.clone();
                let view = cx.new(|cx| WorktreesView::new(theme, repository, cx));
                cx.subscribe_in(
                    &view,
                    window,
                    |this, _view, event, window, cx| match event {
                        WorktreesEvent::New => this.open_new_worktree(window, cx),
                        WorktreesEvent::Open(path) => this.open_project(path, window, cx),
                        WorktreesEvent::Delete(path) => {
                            this.ask_delete_worktree(path.clone(), window, cx);
                        }
                        WorktreesEvent::Prune(paths) => {
                            this.ask_prune_worktrees(paths.clone(), window, cx);
                        }
                        WorktreesEvent::ContextMenu(tree, position) => {
                            this.open_worktree_menu(tree.clone(), *position, cx);
                        }
                    },
                )
                .detach();
                self.git_tabs.worktrees = Some(view);
            }
        }
        self.git_tabs.worktrees_active = true;
        self.git_tabs.stash_active = false;
        self.git_tabs.log_active = false;
        self.git_tabs.active = None;
        self.sync_git_view(cx);
        self.change_tool_windows(window, cx, |tool_windows| {
            tool_windows.show("Git");
            tool_windows.activate("Git");
        });
        self.sync_focus(window, cx);
    }

    /// A click on an annotation: the commit is selected in the log.
    pub(super) fn show_commit_in_log(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_log(window, cx);
        if let Some(log) = self.git_tabs.log.clone() {
            log.update(cx, |log, cx| log.reveal_commit(id, cx));
        }
    }

    fn close_git_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.git_tabs.histories.len() {
            return;
        }
        self.git_tabs.histories.remove(index);
        self.git_tabs.active = match self.git_tabs.active {
            Some(active) if active == index => None,
            Some(active) if active > index => Some(active - 1),
            other => other,
        };
        self.sync_git_view(cx);
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// The tabs in the header of the Git tool window.
    pub(super) fn git_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let selected = color(ui.tab_selected_background);
        let tab = |id: SharedString, label: String, active: bool| {
            let mut tab = div()
                .id(id)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .px(px(8.0))
                .rounded(px(4.0))
                .hover(move |style| style.bg(hover))
                .child(SharedString::from(label));
            if active {
                tab = tab.bg(selected);
            }
            tab
        };
        let console_active = self.git_tabs.active.is_none()
            && !self.git_tabs.log_active
            && !self.git_tabs.stash_active
            && !self.git_tabs.worktrees_active;
        let mut header = div().flex().flex_row().items_center().gap(px(4.0));
        if self.repository.is_some() {
            header = header.child(
                tab("git-log".into(), "Log".to_owned(), self.git_tabs.log_active).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.show_log(window, cx)),
                ),
            );
            header = header.child(
                tab(
                    "git-stash".into(),
                    "Stash".to_owned(),
                    self.git_tabs.stash_active,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.show_stash(window, cx);
                })),
            );
            header = header.child(
                tab(
                    "git-worktrees".into(),
                    "Worktrees".to_owned(),
                    self.git_tabs.worktrees_active,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.show_worktrees(window, cx);
                })),
            );
        }
        let mut header = header.child(
            tab("git-console".into(), "Console".to_owned(), console_active).on_click(cx.listener(
                |this, _: &ClickEvent, window, cx| {
                    this.select_git_tab(None, window, cx);
                },
            )),
        );
        for (index, history) in self.git_tabs.histories.iter().enumerate() {
            let active = self.git_tabs.active == Some(index);
            header = header.child(
                tab(
                    SharedString::from(format!("git-history-{index}")),
                    history.title.clone(),
                    active,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.select_git_tab(Some(index), window, cx);
                }))
                .child(
                    div()
                        .id(SharedString::from(format!("git-history-close-{index}")))
                        .px(px(3.0))
                        .rounded(px(4.0))
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.close_git_tab(index, window, cx);
                        }))
                        .child("\u{00d7}"),
                ),
            );
        }
        header.into_any_element()
    }
}

impl MainWindow {
    /// `Show History` for the file of the active editor.
    pub(super) fn show_history_of_active_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self
            .active_editor()
            .and_then(|editor| editor.read(cx).path().map(Path::to_owned));
        match path {
            Some(path) => self.show_file_history(&path, window, cx),
            None => self.show_message("Open a file to see its history".to_owned(), cx),
        }
    }

    /// `Annotate with Git Blame`: shows the column, or hides it.
    pub(super) fn toggle_annotation(&mut self, cx: &mut Context<Self>) {
        let (Some(editor), Some(repository)) =
            (self.active_editor().cloned(), self.repository.clone())
        else {
            self.show_message(
                "Open a file in a Git repository to annotate it".to_owned(),
                cx,
            );
            return;
        };
        if editor.read(cx).is_annotated() {
            editor.update(cx, |editor, cx| editor.clear_annotation(cx));
            return;
        }
        let (Some(path), text) = (
            editor.read(cx).path().map(Path::to_owned),
            editor.read(cx).document().buffer().text(),
        ) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let target = text.clone();
            let blame = cx
                .background_spawn(async move { repository.blame(&path, &target) })
                .await;
            this.update(cx, |this, cx| match blame {
                Ok(Some(lines)) => {
                    editor.update(cx, |editor, cx| editor.set_annotation(text, lines, cx));
                }
                Ok(None) => {
                    this.show_message("This file is not in the repository yet".to_owned(), cx)
                }
                Err(err) => this.show_message(err.to_string(), cx),
            })
            .ok();
        })
        .detach();
    }
}
