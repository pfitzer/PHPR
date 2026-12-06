//! The tabs of the Git tool window: the console and the history of files.

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::{MainWindow, color};
use crate::history_view::HistoryView;

/// A tab other than the console.
pub(super) struct HistoryTab {
    pub(super) file: PathBuf,
    title: String,
    pub(super) view: Entity<HistoryView>,
}

/// The tabs and the one shown; `None` is the console.
#[derive(Default)]
pub(super) struct GitTabs {
    pub(super) histories: Vec<HistoryTab>,
    active: Option<usize>,
}

impl GitTabs {
    /// The history that is shown, if the console is not.
    pub(super) fn active_view(&self) -> Option<&Entity<HistoryView>> {
        self.active
            .and_then(|index| self.histories.get(index))
            .map(|tab| &tab.view)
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
        self.sync_git_view(cx);
        self.change_tool_windows(window, cx, |tool_windows| {
            tool_windows.show("Git");
            tool_windows.activate("Git");
        });
    }

    /// The tool window shows the console or the history that is active.
    pub(super) fn sync_git_view(&mut self, cx: &Context<Self>) {
        let view = match self
            .git_tabs
            .active
            .and_then(|i| self.git_tabs.histories.get(i))
        {
            Some(tab) => tab.view.clone().into(),
            None => self.console_view.clone().into(),
        };
        self.tool_windows.set_view("Git", Some(view));
        let _ = cx;
    }

    fn select_git_tab(&mut self, tab: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.git_tabs.active = tab;
        self.sync_git_view(cx);
        self.sync_focus(window, cx);
        cx.notify();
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
        let mut header = div().flex().flex_row().items_center().gap(px(4.0)).child(
            tab(
                "git-console".into(),
                "Console".to_owned(),
                self.git_tabs.active.is_none(),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.select_git_tab(None, window, cx);
            })),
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
