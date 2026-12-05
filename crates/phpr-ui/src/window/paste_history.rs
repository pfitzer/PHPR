//! The `Paste from History` chooser (`Ctrl+Shift+V`).

use gpui_kit::gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement, SharedString, Styled, Window, deferred, div, px,
};

use super::{MainWindow, color};
use crate::clipboard::{History, preview};
use crate::metrics;

/// Rows visible at once.
const ROWS: usize = 12;

impl MainWindow {
    /// Opens the chooser if there is an editor to paste into and something to paste.
    pub(super) fn open_paste_history(&mut self, cx: &mut Context<Self>) {
        if self.active_editor().is_some() && !cx.default_global::<History>().entries().is_empty() {
            self.paste_history = Some(0);
            cx.notify();
        }
    }

    fn paste_chosen(&mut self, index: usize, cx: &mut Context<Self>) {
        self.paste_history = None;
        let Some(entry) = cx.default_global::<History>().entries().get(index).cloned() else {
            return;
        };
        if let Some(editor) = self.active_editor().cloned() {
            // The chosen text also becomes the clipboard content.
            crate::clipboard::write(entry.clone(), cx);
            editor.update(cx, |editor, cx| editor.paste_entry(&entry, cx));
        }
        cx.notify();
    }

    /// The keys of the open chooser. Returns whether it is open, as it takes all keys.
    pub(super) fn paste_history_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(selected) = self.paste_history else {
            return false;
        };
        let len = cx.default_global::<History>().entries().len().max(1);
        match event.keystroke.key.as_str() {
            "escape" => self.paste_history = None,
            "enter" => self.paste_chosen(selected, cx),
            "up" => self.paste_history = Some((selected + len - 1) % len),
            "down" => self.paste_history = Some((selected + 1) % len),
            "delete" => {
                let history = cx.default_global::<History>();
                history.remove(selected);
                let left = history.entries().len();
                self.paste_history = (left > 0).then(|| selected.min(left - 1));
            }
            _ => {}
        }
        cx.notify();
        true
    }

    /// The popup in the middle of the window.
    pub(super) fn paste_history_popup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let selected = self.paste_history?;
        let history = cx.try_global::<History>()?;
        let first = selected.saturating_sub(ROWS - 1);
        let shown: Vec<(usize, String)> = history
            .entries()
            .iter()
            .enumerate()
            .skip(first)
            .take(ROWS)
            .map(|(index, entry)| (index, preview(&entry.text)))
            .collect();
        let ui = &self.theme.ui;
        let mut list = div()
            .flex()
            .flex_col()
            .w(px(520.0))
            .rounded(px(metrics::MENU_POPUP_RADIUS))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .overflow_hidden()
            .child(
                div()
                    .px(px(12.0))
                    .py(px(6.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("Choose Content to Paste"),
            );
        for (index, text) in shown {
            let mut line = div()
                .id(SharedString::from(format!("clip-{index}")))
                .px(px(12.0))
                .h(px(metrics::TREE_ROW_HEIGHT))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .overflow_hidden()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                        this.paste_chosen(index, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(text);
            if index == selected {
                line = line
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            list = list.child(line);
        }
        Some(
            deferred(
                div()
                    .absolute()
                    .top(px(120.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(list),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}
