//! `Debug Path Mappings`: the mappings between paths on the server and the project that the
//! debugger uses. They are added when a connection is accepted; here they can be removed. (PhpStorm
//! has `Settings | PHP | Servers` for this; PHPR has no settings dialog yet.)

use gpui_kit::gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Render, SharedString, Styled, Window,
    div, px,
};

use crate::find_dialog::KEY_CONTEXT;
use crate::metrics;
use crate::theme::Theme;
use crate::window::color;

/// What the dialog tells its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MappingsDialogEvent {
    /// The mapping at this index was removed.
    Removed(usize),
    /// Escape, Enter or a click outside.
    Closed,
}

/// The dialog entity.
pub(crate) struct MappingsDialog {
    theme: Theme,
    /// `server path` and `project path` of each mapping.
    mappings: Vec<(String, String)>,
    focus: FocusHandle,
}

impl EventEmitter<MappingsDialogEvent> for MappingsDialog {}

impl Focusable for MappingsDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl MappingsDialog {
    pub(crate) fn new(
        theme: Theme,
        mappings: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) -> MappingsDialog {
        MappingsDialog {
            theme,
            mappings,
            focus: cx.focus_handle(),
        }
    }

    /// Takes the mappings that are left.
    pub(crate) fn set_mappings(&mut self, mappings: Vec<(String, String)>, cx: &mut Context<Self>) {
        self.mappings = mappings;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn mappings(&self) -> &[(String, String)] {
        &self.mappings
    }

    #[cfg(test)]
    pub(crate) fn remove(&mut self, index: usize, cx: &mut Context<Self>) {
        cx.emit(MappingsDialogEvent::Removed(index));
    }
}

impl Render for MappingsDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.theme.ui.clone();
        let muted = color(ui.menu_disabled_foreground);
        let rows = self
            .mappings
            .iter()
            .enumerate()
            .map(|(index, (server, local))| {
                div()
                    .id(SharedString::from(format!("mapping-{index}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .min_h(px(24.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .whitespace_nowrap()
                            .child(SharedString::from(server.clone()))
                            .child(div().text_color(muted).child("\u{2192}"))
                            .child(SharedString::from(local.clone())),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("unmap-{index}")))
                            .px(px(6.0))
                            .text_color(muted)
                            .child("\u{00D7}")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_this, _event: &MouseDownEvent, _window, cx| {
                                    cx.emit(MappingsDialogEvent::Removed(index));
                                }),
                            ),
                    )
            });
        div()
            .id("mappings-dialog")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_this, event: &KeyDownEvent, _window, cx| {
                if matches!(event.keystroke.key.as_str(), "escape" | "enter") {
                    cx.emit(MappingsDialogEvent::Closed);
                }
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .flex()
            .flex_col()
            .gap(px(4.0))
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
                    .text_color(muted)
                    .child("Debug Path Mappings: path on the server \u{2192} path in the project"),
            )
            .children(rows)
            .children(self.mappings.is_empty().then(|| {
                div()
                    .px(px(12.0))
                    .text_color(muted)
                    .child("None yet. They are added when a debug connection is accepted.")
            }))
    }
}
