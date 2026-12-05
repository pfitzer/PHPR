//! Opening and closing the `Find` / `Replace` bar of an editor.

use gpui_kit::gpui::{AppContext as _, Context, Entity, Window};

use super::MainWindow;
use crate::search_bar::{SearchBar, SearchBarClosed};

/// The most search texts remembered.
const HISTORY: usize = 30;

impl MainWindow {
    /// The bar, if it belongs to the editor that is shown.
    pub(super) fn active_search_bar(&self, cx: &gpui_kit::gpui::App) -> Option<&Entity<SearchBar>> {
        let active = self.active_editor()?;
        self.search_bar
            .as_ref()
            .filter(|bar| bar.read(cx).editor() == active)
    }

    /// `Ctrl+F` / `Ctrl+R`.
    pub(super) fn open_search_bar(
        &mut self,
        replacing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        self.focus_search_bar = true;
        if let Some(bar) = self.active_search_bar(cx).cloned() {
            bar.update(cx, |bar, cx| bar.show(replacing, cx));
            return;
        }
        self.close_search_bar(window, cx);
        let theme = self.theme.clone();
        let history = self.search_history.clone();
        let bar = cx.new(|cx| SearchBar::new(theme, editor, replacing, history, cx));
        cx.subscribe_in(&bar, window, |this, _, _: &SearchBarClosed, window, cx| {
            this.close_search_bar(window, cx);
            this.sync_focus(window, cx);
        })
        .detach();
        self.search_bar = Some(bar);
        cx.notify();
    }

    /// Removes the bar and its highlights.
    pub(super) fn close_search_bar(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.search_bar.take() else {
            return;
        };
        let (editor, text) = {
            let bar = bar.read(cx);
            (bar.editor().clone(), bar.searched())
        };
        editor.update(cx, |editor, cx| {
            editor.set_search(None, None, cx);
        });
        if !text.is_empty() {
            self.search_history.retain(|earlier| *earlier != text);
            self.search_history.insert(0, text);
            self.search_history.truncate(HISTORY);
        }
        cx.notify();
    }

    /// `F3` / `Shift+F3` in the editor; opens the bar if there is none.
    pub(super) fn find_again(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_search_bar(cx).is_none() {
            self.open_search_bar(false, window, cx);
            return;
        }
        if let Some(editor) = self.active_editor().cloned() {
            editor.update(cx, |editor, cx| editor.search_step(forward, None, cx));
        }
    }
}
