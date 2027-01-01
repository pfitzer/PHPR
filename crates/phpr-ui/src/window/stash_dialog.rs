//! `Stash Changes...` (`Git.Stash`): a message and two options, then the stash is made off the UI
//! thread and the `Stash` tab shows it.

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};

use super::{MainWindow, color};
use crate::metrics;
use crate::text_field::{FieldKey, TextField, pointer};

/// The key context of the window while the dialog is open.
pub(crate) const KEY_CONTEXT: &str = "StashDialog";

/// The open dialog.
pub(super) struct StashDialog {
    message: TextField,
    /// `Keep index`: what is already staged stays staged.
    keep_index: bool,
    /// `Include untracked`.
    include_untracked: bool,
    running: bool,
    problem: Option<String>,
}

impl StashDialog {
    fn new() -> StashDialog {
        StashDialog {
            message: TextField::new(),
            keep_index: false,
            include_untracked: false,
            running: false,
            problem: None,
        }
    }

    #[cfg(test)]
    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    #[cfg(test)]
    pub(super) fn is_running(&self) -> bool {
        self.running
    }
}

impl MainWindow {
    /// `Stash Changes...`: opens the dialog.
    pub(super) fn open_stash_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stash_dialog.is_some() {
            return;
        }
        if self.repository.is_none() {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        }
        self.popup = None;
        self.find_dialog = None;
        self.stash_dialog = Some(StashDialog::new());
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn close_stash_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stash_dialog.as_ref().is_some_and(|d| !d.running) {
            self.stash_dialog = None;
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// `Create Stash`: saves the files, stashes the changes and shows the `Stash` tab.
    pub(super) fn run_stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(repository), Some(dialog)) = (self.repository.clone(), &mut self.stash_dialog)
        else {
            return;
        };
        if dialog.running {
            return;
        }
        dialog.running = true;
        dialog.problem = None;
        let (message, untracked, keep) = (
            dialog.message.text(),
            dialog.include_untracked,
            dialog.keep_index,
        );
        // What is in the editors goes into the stash.
        self.save_all_now(cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { repository.stash(&message, untracked, keep) })
                .await;
            this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => {
                        this.stash_dialog = None;
                        // The files on disk went back to the last commit.
                        for editor in this.tabs.all().cloned().collect::<Vec<_>>() {
                            editor.update(cx, |editor, cx| editor.reload(cx));
                        }
                        this.show_stash(window, cx);
                    }
                    Err(err) => {
                        if let Some(dialog) = &mut this.stash_dialog {
                            dialog.running = false;
                            dialog.problem = Some(err.to_string());
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn stash_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.stash_dialog else {
            return false;
        };
        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "escape" => self.close_stash_dialog(window, cx),
            "enter" if !event.is_held => self.run_stash(window, cx),
            // The mnemonics of `Keep &index` and `Include &untracked`.
            "i" if modifiers.alt && !dialog.running => dialog.keep_index = !dialog.keep_index,
            "u" if modifiers.alt && !dialog.running => {
                dialog.include_untracked = !dialog.include_untracked;
            }
            _ if dialog.running => {}
            _ => {
                let changed = match event
                    .keystroke
                    .key_char
                    .as_deref()
                    .filter(|_| modifiers.control && modifiers.alt)
                {
                    Some(text) => dialog.message.insert(text),
                    None => dialog.message.handle_key(event, cx) == FieldKey::Changed,
                };
                if changed {
                    dialog.problem = None;
                }
            }
        }
        cx.notify();
        true
    }

    pub(super) fn stash_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.stash_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let (before, selected, after) = dialog.message.split3();
        let mut input = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w(px(0.0))
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.tab_selected_underline));
        input = pointer(input, &dialog.message, dialog.message.text(), cx, |this| {
            this.stash_dialog.as_mut().map(|d| &mut d.message)
        })
        .child(SharedString::from(before));
        if !selected.is_empty() {
            input = input.child(
                div()
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
                    .child(SharedString::from(selected)),
            );
        }
        input = input
            .child(div().w(px(1.0)).h(px(15.0)).bg(color(ui.foreground)))
            .child(SharedString::from(after));
        let checkbox = |id: &'static str, label: &'static str, on: bool| {
            div()
                .id(id)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .w(px(14.0))
                        .h(px(14.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(3.0))
                        .border_1()
                        .border_color(color(ui.popup_border))
                        .child(if on { "\u{2713}" } else { "" }),
                )
                .child(label)
        };
        let button = |id: &'static str, text: &'static str, primary: bool| {
            let mut button = div()
                .id(id)
                .px(px(14.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .hover(move |style| style.bg(hover))
                .child(text);
            if primary {
                button = button
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            button
        };
        let mut panel = div()
            .id("stash-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(520.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(div().text_size(px(15.0)).child("Stash Changes"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_color(color(ui.menu_disabled_foreground))
                            .child("Message:"),
                    )
                    .child(input),
            )
            .child(
                checkbox("stash-keep-index", "Keep index (Alt+I)", dialog.keep_index).on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(dialog) = &mut this.stash_dialog {
                            dialog.keep_index = !dialog.keep_index;
                            cx.notify();
                        }
                    }),
                ),
            )
            .child(
                checkbox(
                    "stash-untracked",
                    "Include untracked (Alt+U)",
                    dialog.include_untracked,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(dialog) = &mut this.stash_dialog {
                        dialog.include_untracked = !dialog.include_untracked;
                        cx.notify();
                    }
                })),
            );
        if let Some(problem) = &dialog.problem {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(8.0))
                .child(
                    button("stash-cancel", "Cancel", false).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.close_stash_dialog(window, cx),
                    )),
                )
                .child(
                    button(
                        "stash-create",
                        if dialog.running {
                            "Stashing..."
                        } else {
                            "Create Stash"
                        },
                        true,
                    )
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.run_stash(window, cx);
                        },
                    )),
                ),
        );
        Some(
            div()
                .id("stash-backdrop")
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
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }
}
