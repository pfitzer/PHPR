//! The `Evaluate` dialog (`Alt+F8`): an expression, run in the stopped script, and its value. Also
//! used to type the expression of a new watch.

use gpui_kit::gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, rgba,
};
use phpr_debug::Property;

use crate::debug_view::{Node, ValueColors, spans_element};
use crate::find_dialog::KEY_CONTEXT;
use crate::metrics;
use crate::text_field::{FieldKey, TextField, pointer, text_children};
use crate::theme::Theme;
use crate::window::color;

/// Lines of the result that are shown.
const RESULT_LINES: usize = 200;

/// What the dialog is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EvaluateMode {
    /// `Evaluate Expression...`: run the expression and show its value.
    Evaluate,
    /// `+` in the Watches pane: only ask for the expression.
    AddWatch,
}

/// What the dialog tells its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EvaluateDialogEvent {
    /// Enter in the evaluate mode: run this expression.
    Submit(String),
    /// Enter in the watch mode, or the link in the evaluate mode: watch this expression.
    AddToWatches(String),
    /// Escape or a click outside.
    Dismissed,
}

/// The dialog entity.
pub(crate) struct EvaluateDialog {
    theme: Theme,
    colors: ValueColors,
    mode: EvaluateMode,
    field: TextField,
    /// The expression the result belongs to, and its value or the complaint.
    result: Option<(String, Result<Node, String>)>,
    /// An evaluation was asked for and has not come back.
    busy: bool,
    focus: FocusHandle,
}

impl EventEmitter<EvaluateDialogEvent> for EvaluateDialog {}

impl Focusable for EvaluateDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EvaluateDialog {
    /// Creates the dialog; `text` is the selected text of the editor, if any.
    pub(crate) fn new(
        theme: Theme,
        colors: ValueColors,
        mode: EvaluateMode,
        text: &str,
        cx: &mut Context<Self>,
    ) -> EvaluateDialog {
        EvaluateDialog {
            theme,
            colors,
            mode,
            field: TextField::with_text(text),
            result: None,
            busy: false,
            focus: cx.focus_handle(),
        }
    }

    /// Takes the answer to the expression that was submitted.
    pub(crate) fn set_result(
        &mut self,
        expression: &str,
        result: Result<&Property, String>,
        context: u32,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        self.result = Some((
            expression.to_owned(),
            result.map(|property| Node::from_result(expression, property, context)),
        ));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn type_text(&mut self, text: &str) {
        self.field.insert(text);
    }

    #[cfg(test)]
    pub(crate) fn result_lines(&self) -> Vec<String> {
        match &self.result {
            Some((_, Ok(node))) => node
                .lines(RESULT_LINES)
                .into_iter()
                .map(|(_, spans)| spans.into_iter().map(|span| span.text).collect())
                .collect(),
            Some((_, Err(message))) => vec![message.clone()],
            None => Vec::new(),
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(EvaluateDialogEvent::Dismissed),
            "enter" => {
                let text = self.field.text().trim().to_owned();
                if text.is_empty() {
                    return;
                }
                match self.mode {
                    EvaluateMode::Evaluate => {
                        self.busy = true;
                        cx.emit(EvaluateDialogEvent::Submit(text));
                    }
                    EvaluateMode::AddWatch => cx.emit(EvaluateDialogEvent::AddToWatches(text)),
                }
                cx.notify();
            }
            _ => {
                if self.field.handle_key(event, cx) != FieldKey::Ignored {
                    cx.notify();
                }
            }
        }
    }
}

impl Render for EvaluateDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.theme.ui.clone();
        let editor = self.theme.editor.clone();
        let title = match self.mode {
            EvaluateMode::Evaluate => "Evaluate",
            EvaluateMode::AddWatch => "Add Watch",
        };
        let field = div()
            .flex()
            .flex_row()
            .items_center()
            .h(px(28.0))
            .px(px(8.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(rgba(ui.tab_selected_underline.to_rgba_u32()))
            .bg(color(ui.tree_background))
            .font_family("JetBrains Mono");
        let field = pointer(
            field,
            &self.field,
            self.field.text(),
            cx,
            |this: &mut EvaluateDialog| Some(&mut this.field),
        );
        let field = text_children(field, &self.field, &ui, Some(px(16.0)));
        let mut dialog = div()
            .id("evaluate-dialog")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.key_down(event, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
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
            .child(
                div()
                    .px(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_color(color(ui.menu_disabled_foreground))
                            .child("Expression:"),
                    )
                    .child(field),
            );
        if self.mode == EvaluateMode::AddWatch {
            return dialog;
        }
        let mut result = div()
            .id("evaluate-result")
            .flex()
            .flex_col()
            .px(px(12.0))
            .max_h(px(260.0))
            .overflow_y_scroll()
            .font_family("JetBrains Mono");
        let mut watch = None;
        match &self.result {
            _ if self.busy => {
                result = result
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("Evaluating...");
            }
            Some((expression, Ok(node))) => {
                watch = Some(expression.clone());
                for (depth, spans) in node.lines(RESULT_LINES) {
                    result = result.child(
                        div()
                            .pl(px(14.0 * depth as f32))
                            .child(spans_element(&spans, &self.colors)),
                    );
                }
            }
            Some((_, Err(message))) => {
                result = result
                    .text_color(color(editor.error))
                    .child(SharedString::from(message.clone()));
            }
            None => {}
        }
        dialog = dialog
            .child(
                div()
                    .px(px(12.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("Result:"),
            )
            .child(result);
        if let Some(expression) = watch {
            dialog = dialog.child(
                div()
                    .id("evaluate-add-watch")
                    .px(px(12.0))
                    .pt(px(4.0))
                    .text_color(color(ui.tab_selected_underline))
                    .child("Add to Watches")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_this, _event: &MouseDownEvent, _window, cx| {
                            cx.emit(EvaluateDialogEvent::AddToWatches(expression.clone()));
                        }),
                    ),
            );
        }
        dialog
    }
}
