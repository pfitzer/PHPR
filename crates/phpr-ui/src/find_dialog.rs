//! The `Find in Files` / `Replace in Files` dialog: text, replacement, file mask and options.

use gpui_kit::gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Render, SharedString, Styled, Window,
    div, px, rgba,
};
use phpr_project::SearchQuery;

use crate::metrics;
use crate::text_field::{FieldKey, TextField, pointer, text_children};
use crate::theme::Theme;
use crate::window::color;

/// Find only, or find and replace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FindMode {
    /// `Find in Files` (`Ctrl+Shift+F`).
    Find,
    /// `Replace in Files` (`Ctrl+Shift+R`).
    Replace,
}

/// What the user asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FindRequest {
    /// The search.
    pub(crate) query: SearchQuery,
    /// The replacement text in replace mode.
    pub(crate) replacement: Option<String>,
}

/// What the dialog tells its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FindDialogEvent {
    /// Enter: run the search.
    Submit(FindRequest),
    /// Escape or a click outside.
    Dismissed,
}

/// The key context of dialogs and popups; Tab and Ctrl+C reach them as key events (see `app.rs`).
pub(crate) const KEY_CONTEXT: &str = "Dialog";

const FIND: usize = 0;
const REPLACE: usize = 1;
const MASK: usize = 2;

/// The dialog entity.
pub(crate) struct FindDialog {
    theme: Theme,
    mode: FindMode,
    fields: [TextField; 3],
    focused: usize,
    case_sensitive: bool,
    whole_word: bool,
    regex: bool,
    focus: FocusHandle,
}

impl EventEmitter<FindDialogEvent> for FindDialog {}

impl Focusable for FindDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FindDialog {
    #[cfg(test)]
    pub(crate) fn file_mask(&self) -> String {
        self.fields[MASK].text()
    }

    /// Creates the dialog. `last` holds the options and mask of the previous search; `text` is the
    /// text to search for (the selection of the editor, or the previous text).
    pub(crate) fn new(
        theme: Theme,
        mode: FindMode,
        last: &SearchQuery,
        text: &str,
        replacement: &str,
        cx: &mut Context<Self>,
    ) -> FindDialog {
        FindDialog {
            theme,
            mode,
            fields: [
                TextField::with_text(text),
                TextField::with_text(replacement),
                TextField::with_text(&last.file_mask),
            ],
            focused: FIND,
            case_sensitive: last.case_sensitive,
            whole_word: last.whole_word,
            regex: last.regex,
            focus: cx.focus_handle(),
        }
    }

    /// The fields in tab order.
    fn order(&self) -> &'static [usize] {
        match self.mode {
            FindMode::Find => &[FIND, MASK],
            FindMode::Replace => &[FIND, REPLACE, MASK],
        }
    }

    fn move_focus(&mut self, step: isize) {
        let order = self.order();
        let position = order.iter().position(|&f| f == self.focused).unwrap_or(0);
        let next = (position as isize + step).rem_euclid(order.len() as isize) as usize;
        self.focused = order[next];
    }

    fn request(&self) -> FindRequest {
        FindRequest {
            query: SearchQuery {
                text: self.fields[FIND].text(),
                case_sensitive: self.case_sensitive,
                whole_word: self.whole_word,
                regex: self.regex,
                file_mask: self.fields[MASK].text(),
            },
            replacement: (self.mode == FindMode::Replace).then(|| self.fields[REPLACE].text()),
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let m = &event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(FindDialogEvent::Dismissed),
            "enter" if !self.fields[FIND].text().is_empty() => {
                cx.emit(FindDialogEvent::Submit(self.request()));
            }
            "tab" => {
                self.move_focus(if m.shift { -1 } else { 1 });
                cx.notify();
            }
            "c" if m.alt => {
                self.case_sensitive = !self.case_sensitive;
                cx.notify();
            }
            "w" if m.alt => {
                self.whole_word = !self.whole_word;
                cx.notify();
            }
            "x" if m.alt => {
                self.regex = !self.regex;
                cx.notify();
            }
            _ => {
                if self.fields[self.focused].handle_key(event, cx) != FieldKey::Ignored {
                    cx.notify();
                }
            }
        }
    }

    fn field_row(&self, index: usize, label: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let focused = self.focused == index;
        let border = if focused {
            rgba(ui.tab_selected_underline.to_rgba_u32())
        } else {
            rgba(ui.popup_border.to_rgba_u32())
        };
        let selector = format!("find-field-{index}");
        let mut content = div()
            .debug_selector(move || selector)
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .h(px(28.0))
            .px(px(8.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(border)
            .bg(color(ui.tree_background))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                    this.focused = index;
                    cx.notify();
                }),
            );
        content = pointer(
            content,
            &self.fields[index],
            self.fields[index].text(),
            cx,
            move |this| this.fields.get_mut(index),
        );
        content = text_children(
            content,
            &self.fields[index],
            ui,
            focused.then_some(px(16.0)),
        );
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .child(
                div()
                    .w(px(96.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(label.to_owned()),
            )
            .child(content)
    }

    fn toggle(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        flip: fn(&mut FindDialog),
    ) -> impl IntoElement {
        let ui = &self.theme.ui;
        div()
            .id(SharedString::from(id))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                    flip(this);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(14.0))
                    .h(px(14.0))
                    .rounded(px(3.0))
                    .border_1()
                    .border_color(color(ui.popup_border))
                    .bg(if on {
                        color(ui.tab_selected_underline)
                    } else {
                        color(ui.tree_background)
                    }),
            )
            .child(label)
    }
}

impl Render for FindDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.theme.ui.clone();
        let title = match self.mode {
            FindMode::Find => "Find in Files",
            FindMode::Replace => "Replace in Files",
        };
        let mut dialog = div()
            .id("find-dialog")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.key_down(event, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation()
            })
            .flex()
            .flex_col()
            .gap(px(6.0))
            .w(px(620.0))
            .pb(px(10.0))
            .rounded(px(metrics::MENU_POPUP_RADIUS))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(
                div()
                    .px(px(12.0))
                    .py(px(6.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(title),
            )
            .child(self.field_row(FIND, "Find:", cx));
        if self.mode == FindMode::Replace {
            dialog = dialog.child(self.field_row(REPLACE, "Replace with:", cx));
        }
        dialog.child(self.field_row(MASK, "File mask:", cx)).child(
            div()
                .flex()
                .flex_row()
                .gap(px(18.0))
                .px(px(12.0))
                .pt(px(4.0))
                .child(self.toggle(
                    "opt-case",
                    "Match case (Alt+C)",
                    self.case_sensitive,
                    cx,
                    |d| {
                        d.case_sensitive = !d.case_sensitive;
                    },
                ))
                .child(
                    self.toggle("opt-word", "Words (Alt+W)", self.whole_word, cx, |d| {
                        d.whole_word = !d.whole_word;
                    }),
                )
                .child(
                    self.toggle("opt-regex", "Regex (Alt+X)", self.regex, cx, |d| {
                        d.regex = !d.regex;
                    }),
                ),
        )
    }
}
