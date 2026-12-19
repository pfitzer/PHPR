//! The SQL console in the main window: opening it for a data source, its keys and its place in
//! the focus chain. The connection is opened off the UI thread.

use std::sync::Arc;

use gpui_kit::gpui::{AppContext as _, Context, Entity, KeyDownEvent, Window};
use phpr_db::Console;

use super::{MainWindow, ToolWindows};
use crate::editor_view::EditorView;
use crate::merge_view::ResultStyle;
use crate::query_console::{ConsoleEvent, QueryConsole};

impl MainWindow {
    /// Whether the table editor may be replaced: not while it holds changes nobody submitted.
    pub(super) fn release_table(&mut self, cx: &mut Context<Self>) -> bool {
        let pending = self
            .table
            .as_ref()
            .is_some_and(|table| table.read(cx).has_pending());
        if pending {
            self.show_message(
                "Submit or revert the changes of the table first".to_owned(),
                cx,
            );
            return false;
        }
        self.table = None;
        true
    }

    /// `Query Console` of a data source: a console in place of the editor area.
    pub(super) fn open_console(
        &mut self,
        source_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.data_source_key(cx) else {
            return;
        };
        let Some(source) = self
            .session
            .data_sources(&key)
            .into_iter()
            .find(|known| known.id == source_id)
        else {
            return;
        };
        if !self.release_table(cx) {
            return;
        }
        let (tab_width, indent) = self.session.code_style();
        let style = ResultStyle {
            kind: self.kind,
            highlight_limit: self.session.highlight_limit(),
            tab_width,
            indent,
            appearance: self.session.editor_settings(),
        };
        let theme = self.theme.clone();
        let history = self.session.query_history(&source.id);
        let name = source.name.clone();
        let view = cx.new(|cx| QueryConsole::new(theme, style, name, history, cx));
        let id = source.id.clone();
        cx.subscribe_in(
            &view,
            window,
            move |this, _view, event, window, cx| match event {
                ConsoleEvent::Close => this.close_console(window, cx),
                ConsoleEvent::History(history) => {
                    this.session.set_query_history(id.clone(), history.clone());
                    this.session.save_throttled();
                }
            },
        )
        .detach();
        let store = Arc::clone(&self.passwords);
        let target = view.clone();
        cx.spawn(async move |_this, cx| {
            let opened = cx
                .background_spawn(async move {
                    let password = if source.kind.is_server() {
                        store.load(&source.id).map_err(|err| err.to_string())?
                    } else {
                        None
                    };
                    Console::open(&source, password.as_ref()).map_err(|err| err.to_string())
                })
                .await;
            target.update(cx, |view, cx| view.connected(opened, cx));
        })
        .detach();
        self.diff = None;
        self.diagram = None;
        self.sql_console = Some(view);
        self.change_tool_windows(window, cx, ToolWindows::deactivate);
    }

    pub(super) fn close_console(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sql_console = None;
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// The editor of the open console.
    pub(super) fn console_editor(&self, cx: &gpui_kit::gpui::App) -> Option<Entity<EditorView>> {
        self.sql_console
            .as_ref()
            .map(|console| console.read(cx).editor().clone())
    }

    /// Whether the keyboard is in the console.
    pub(super) fn console_focused(&self, window: &Window, cx: &gpui_kit::gpui::App) -> bool {
        self.sql_console
            .as_ref()
            .is_some_and(|console| console.read(cx).has_focus(window, cx))
    }

    /// The keys of the console (`Ctrl+Enter` and the others), before the shortcuts of the window.
    pub(super) fn console_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.console_focused(window, cx) {
            return false;
        }
        let Some(console) = self.sql_console.clone() else {
            return false;
        };
        console.update(cx, |console, cx| console.key_down(event, cx))
    }
}
