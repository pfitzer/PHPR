//! The DDL of a table or view (`Ctrl+Q` on it, `SQL Scripts | Show DDL`): the `CREATE` statement
//! in a dialog with `Copy`, or copied straight away (`SQL Scripts | Copy DDL to Clipboard`).

use std::sync::Arc;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, ClipboardItem, Context, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_db::TableKind;

use super::{MainWindow, color};
use crate::metrics;

/// What the dialog shows.
enum State {
    Loading,
    Ready(String),
    Failed(String),
}

/// The open dialog.
pub(super) struct DdlDialog {
    title: String,
    state: State,
    /// Tells the answer of this dialog from an older one that arrives late.
    generation: u64,
}

impl MainWindow {
    /// Reads the DDL of a table or view off the UI thread and shows it (`copy`: puts it on the
    /// clipboard instead).
    pub(super) fn show_ddl(
        &mut self,
        source_id: &str,
        schema: &str,
        table: &str,
        is_view: bool,
        copy: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.data_source_key(cx).and_then(|key| {
            self.session
                .data_sources(&key)
                .into_iter()
                .find(|known| known.id == source_id)
        }) else {
            return;
        };
        let generation = self.ddl_generation + 1;
        self.ddl_generation = generation;
        if !copy {
            self.popup = None;
            self.ddl_dialog = Some(DdlDialog {
                title: format!("DDL: {table}"),
                state: State::Loading,
                generation,
            });
            cx.notify();
        }
        let (schema, table) = (schema.to_owned(), table.to_owned());
        let store = Arc::clone(&self.passwords);
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    let password = if source.kind.is_server() {
                        store.load(&source.id)?
                    } else {
                        None
                    };
                    let kind = if is_view {
                        TableKind::View
                    } else {
                        TableKind::Table
                    };
                    phpr_db::ddl(&source, password.as_ref(), &schema, &table, kind)
                })
                .await;
            this.update(cx, |this, cx| {
                match (copy, outcome) {
                    (true, Ok(text)) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        this.show_message("DDL copied to the clipboard".to_owned(), cx);
                    }
                    (true, Err(err)) => this.show_message(err.to_string(), cx),
                    (false, outcome) => {
                        if let Some(dialog) = &mut this.ddl_dialog
                            && dialog.generation == generation
                        {
                            dialog.state = match outcome {
                                Ok(text) => State::Ready(text),
                                Err(err) => State::Failed(err.to_string()),
                            };
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn close_ddl_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ddl_dialog.take().is_some() {
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    fn copy_ddl(&mut self, cx: &mut Context<Self>) {
        if let Some(DdlDialog {
            state: State::Ready(text),
            ..
        }) = &self.ddl_dialog
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        }
    }

    /// The dialog is modal: `Escape` and `Enter` close it, `Ctrl+C` copies. Returns whether it is
    /// open.
    pub(super) fn ddl_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.ddl_dialog.is_none() {
            return false;
        }
        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "escape" | "enter" => self.close_ddl_dialog(window, cx),
            "c" if modifiers.control => self.copy_ddl(cx),
            _ => {}
        }
        true
    }

    pub(super) fn ddl_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.ddl_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let mut text = div()
            .id("ddl-text")
            .flex()
            .flex_col()
            .h(px(360.0))
            .overflow_y_scroll()
            .overflow_x_scroll()
            .p(px(8.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.tree_background))
            .font_family("JetBrains Mono");
        match &dialog.state {
            State::Loading => {
                text = text.child(
                    div()
                        .text_color(color(ui.menu_disabled_foreground))
                        .child("Loading\u{2026}"),
                );
            }
            State::Failed(message) => {
                text = text.child(
                    div()
                        .text_color(color(self.theme.editor.console_error))
                        .child(SharedString::from(message.clone())),
                );
            }
            State::Ready(sql) => {
                for line in sql.lines() {
                    text = text.child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .child(SharedString::from(line.replace('\t', "    "))),
                    );
                }
            }
        }
        let button = |id: &'static str, label: &'static str, primary: bool| {
            let mut button = div()
                .id(id)
                .px(px(14.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .hover(move |style| style.bg(hover))
                .child(label);
            if primary {
                button = button
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            button
        };
        let panel = div()
            .id("ddl-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(720.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(
                div()
                    .text_size(px(15.0))
                    .child(SharedString::from(dialog.title.clone())),
            )
            .child(text)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .child(div().flex_1())
                    .child(
                        button("ddl-copy", "Copy", false)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.copy_ddl(cx))),
                    )
                    .child(button("ddl-close", "Close", true).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.close_ddl_dialog(window, cx),
                    ))),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        Some(
            div()
                .id("ddl-backdrop")
                .absolute()
                .top(px(metrics::MENU_BAR_HEIGHT))
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(80.0))
                .child(panel)
                .into_any_element(),
        )
    }

    /// The text of the dialog, for the tests.
    #[cfg(test)]
    pub(super) fn ddl_text(&self) -> Option<String> {
        match &self.ddl_dialog.as_ref()?.state {
            State::Ready(text) | State::Failed(text) => Some(text.clone()),
            State::Loading => None,
        }
    }
}
