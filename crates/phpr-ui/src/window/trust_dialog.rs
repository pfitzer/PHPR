//! PhpStorm's `Trust and Open Project?`: asked before a folder that is not trusted is opened.
//! Safe mode switches off git, the only thing that depends on trust (maintainer decision).

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::{MainWindow, color};
use crate::metrics;

/// The key context of the window while the question is open.
pub(crate) const KEY_CONTEXT: &str = "TrustDialog";

/// What the user can answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Answer {
    DontOpen,
    SafeMode,
    Trust,
}

/// The buttons from left to right.
const ANSWERS: [(Answer, &str); 3] = [
    (Answer::DontOpen, "Don't Open"),
    (Answer::SafeMode, "Preview in Safe Mode"),
    (Answer::Trust, "Trust Project"),
];

/// The question about one folder.
pub(super) struct TrustDialog {
    path: PathBuf,
    /// `Trust all projects in '<parent>' folder`.
    trust_parent: bool,
    /// The button with the keyboard focus. It starts on safe mode, so that a stray Enter does
    /// not grant trust.
    focused: usize,
}

impl TrustDialog {
    pub(super) fn new(path: PathBuf) -> TrustDialog {
        TrustDialog {
            path,
            trust_parent: false,
            focused: 1,
        }
    }

    /// The folder asked about.
    #[cfg(test)]
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    fn name(&self) -> String {
        folder_name(&self.path)
    }

    /// The parent folder, unless it is a whole drive or share: trusting that is too much.
    fn parent(&self) -> Option<&Path> {
        self.path
            .parent()
            .filter(|parent| parent.file_name().is_some())
    }
}

fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl MainWindow {
    /// Applies the answer: the folder is remembered as trusted, opened without, or not opened.
    pub(super) fn answer_trust(
        &mut self,
        answer: Answer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.trust_dialog.take() else {
            return;
        };
        if answer == Answer::Trust {
            let folder = match dialog.parent() {
                Some(parent) if dialog.trust_parent => parent,
                _ => dialog.path.as_path(),
            };
            self.session.trust(folder);
            self.session.save();
        }
        if answer != Answer::DontOpen {
            self.load_project(&dialog.path, window, cx);
        }
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn toggle_trust_parent(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.trust_dialog {
            dialog.trust_parent = !dialog.trust_parent;
            cx.notify();
        }
    }

    /// The dialog is modal: while it is open it takes every key. Returns whether it is open.
    pub(super) fn trust_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.trust_dialog else {
            return false;
        };
        let count = ANSWERS.len();
        let back = event.keystroke.modifiers.shift;
        match event.keystroke.key.as_str() {
            "escape" => self.answer_trust(Answer::DontOpen, window, cx),
            "enter" | "space" => {
                let answer = ANSWERS[dialog.focused].0;
                self.answer_trust(answer, window, cx);
            }
            "tab" => {
                dialog.focused = (dialog.focused + if back { count - 1 } else { 1 }) % count;
                cx.notify();
            }
            "left" => {
                dialog.focused = (dialog.focused + count - 1) % count;
                cx.notify();
            }
            "right" => {
                dialog.focused = (dialog.focused + 1) % count;
                cx.notify();
            }
            _ => {}
        }
        true
    }

    /// The dialog over the window below the menu bar, which keeps the window buttons usable.
    pub(super) fn trust_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.trust_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let title = format!("Trust and Open Project '{}'?", dialog.name());
        let mut panel = div()
            .id("trust-dialog")
            .flex()
            .flex_col()
            .gap(px(14.0))
            .w(px(520.0))
            .p(px(18.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .child(div().text_size(px(15.0)).child(SharedString::from(title)))
            .child(
                "PHPR provides features that may execute potentially malicious code from this \
                 folder. If you don\u{2019}t trust the source, preview the project in the safe \
                 mode to only browse its code.",
            )
            .child(
                div()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(SharedString::from(dialog.path.display().to_string())),
            );
        if let Some(parent) = dialog.parent() {
            let mark = if dialog.trust_parent { "\u{2713}" } else { "" };
            panel = panel.child(
                div()
                    .id("trust-parent")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        this.toggle_trust_parent(cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded(px(3.0))
                            .border_1()
                            .border_color(color(ui.popup_border))
                            .child(mark),
                    )
                    .child(SharedString::from(format!(
                        "Trust all projects in '{}' folder",
                        folder_name(parent)
                    ))),
            );
        }
        let buttons = ANSWERS.iter().enumerate().map(|(index, &(answer, label))| {
            let border = if index == dialog.focused {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            };
            div()
                .id(label)
                .px(px(14.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .border_2()
                .border_color(color(border))
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |this, _event: &ClickEvent, window, cx| {
                    this.answer_trust(answer, window, cx);
                }))
                .child(label)
        });
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(8.0))
                .children(buttons),
        );
        Some(
            div()
                .id("trust-backdrop")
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
                .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                    cx.stop_propagation();
                })
                .child(panel)
                .into_any_element(),
        )
    }
}
