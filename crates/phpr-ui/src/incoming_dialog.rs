//! `Incoming Connection From Xdebug`: asked when a script connects and no path mapping covers it.
//! The user says which file of the project is the file Xdebug reports, or ignores the connection.

use std::path::PathBuf;

use gpui_kit::gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, rgba,
};

use crate::find_dialog::KEY_CONTEXT;
use crate::metrics;
use crate::theme::Theme;
use crate::window::color;

/// A file of the project that could be the one Xdebug runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Candidate {
    /// The file.
    pub(crate) path: PathBuf,
}

/// What Xdebug and the request say about the connection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Details {
    /// The name of the server, as the request had it.
    pub(crate) server_name: String,
    /// The port of the request.
    pub(crate) server_port: String,
    /// The path and query of the request.
    pub(crate) request_uri: String,
    /// The entry script on the server.
    pub(crate) server_file: String,
}

/// What the user decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IncomingDialogEvent {
    /// `Accept`: this file of the project is the file of the server.
    Accept(PathBuf),
    /// `Ignore`: let the script run without the debugger, this once.
    Ignore,
    /// `Disable Debug Listening`: also stop listening.
    DisableListening,
}

/// The dialog entity.
pub(crate) struct IncomingDialog {
    theme: Theme,
    project: String,
    details: Details,
    candidates: Vec<Candidate>,
    selected: usize,
    focus: FocusHandle,
}

impl EventEmitter<IncomingDialogEvent> for IncomingDialog {}

impl Focusable for IncomingDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl IncomingDialog {
    /// Creates the dialog; the first candidate is chosen.
    pub(crate) fn new(
        theme: Theme,
        project: String,
        details: Details,
        candidates: Vec<Candidate>,
        cx: &mut Context<Self>,
    ) -> IncomingDialog {
        IncomingDialog {
            theme,
            project,
            details,
            candidates,
            selected: 0,
            focus: cx.focus_handle(),
        }
    }

    #[cfg(test)]
    pub(crate) fn candidates(&self) -> Vec<PathBuf> {
        self.candidates.iter().map(|c| c.path.clone()).collect()
    }

    #[cfg(test)]
    pub(crate) fn details(&self) -> &Details {
        &self.details
    }

    fn accept(&mut self, cx: &mut Context<Self>) {
        if let Some(candidate) = self.candidates.get(self.selected) {
            cx.emit(IncomingDialogEvent::Accept(candidate.path.clone()));
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(IncomingDialogEvent::Ignore),
            "enter" => self.accept(cx),
            "up" if self.selected > 0 => {
                self.selected -= 1;
                cx.notify();
            }
            "down" if self.selected + 1 < self.candidates.len() => {
                self.selected += 1;
                cx.notify();
            }
            _ => {}
        }
    }

    fn row(&self, label: &str, value: &str) -> impl IntoElement {
        let ui = &self.theme.ui;
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .child(
                div()
                    .w(px(120.0))
                    .flex_none()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(SharedString::from(label.to_owned())),
            )
            .child(
                div()
                    .flex_1()
                    .h(px(28.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(rgba(ui.popup_border.to_rgba_u32()))
                    .bg(color(ui.tree_background))
                    .child(SharedString::from(value.to_owned())),
            )
    }

    fn radio(&self, label: &str, on: bool, enabled: bool) -> impl IntoElement {
        let ui = &self.theme.ui;
        let tint = if enabled {
            color(ui.foreground)
        } else {
            color(ui.menu_disabled_foreground)
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .text_color(tint)
            .child(
                div()
                    .w(px(14.0))
                    .h(px(14.0))
                    .rounded(px(7.0))
                    .border_1()
                    .border_color(color(ui.popup_border))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_selected(on, color(ui.tab_selected_underline)),
            )
            .child(SharedString::from(label.to_owned()))
    }

    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        default: bool,
        enabled: bool,
        cx: &mut Context<Self>,
        event: fn(&mut IncomingDialog, &mut Context<IncomingDialog>),
    ) -> impl IntoElement {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let mut button = div()
            .id(id)
            .px(px(14.0))
            .py(px(5.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(if default {
                color(ui.tab_selected_underline)
            } else {
                color(ui.popup_border)
            })
            .child(label);
        if default {
            button = button.bg(color(ui.tab_selected_underline));
        }
        if !enabled {
            return button.text_color(color(ui.menu_disabled_foreground));
        }
        button.hover(move |style| style.bg(hover)).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                event(this, cx);
                cx.stop_propagation();
            }),
        )
    }
}

/// `when`-like helper for the dot of a radio button.
trait WhenSelected: Sized {
    fn when_selected(self, on: bool, tint: gpui_kit::gpui::Rgba) -> Self;
}

impl WhenSelected for gpui_kit::gpui::Div {
    fn when_selected(self, on: bool, tint: gpui_kit::gpui::Rgba) -> Self {
        if on {
            self.child(div().w(px(8.0)).h(px(8.0)).rounded(px(4.0)).bg(tint))
        } else {
            self
        }
    }
}

impl Render for IncomingDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.theme.ui.clone();
        let selected_background = color(self.theme.editor.selection_background);
        let rows = self
            .candidates
            .iter()
            .enumerate()
            .map(|(index, candidate)| {
                let mut row = div()
                    .id(SharedString::from(format!("incoming-candidate-{index}")))
                    .flex()
                    .flex_row()
                    .px(px(24.0))
                    .min_h(px(22.0))
                    .items_center()
                    .whitespace_nowrap()
                    .child(SharedString::from(candidate.path.display().to_string()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            this.selected = index;
                            if event.click_count >= 2 {
                                this.accept(cx);
                            }
                            cx.notify();
                        }),
                    );
                if index == self.selected {
                    row = row.bg(selected_background);
                }
                row
            });
        let tree = div()
            .id("incoming-candidates")
            .flex()
            .flex_col()
            .h(px(180.0))
            .mx(px(12.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .overflow_y_scroll()
            .child(
                div()
                    .px(px(8.0))
                    .min_h(px(22.0))
                    .flex()
                    .items_center()
                    .child(SharedString::from(format!("\u{25BE} {}", self.project))),
            )
            .children(rows)
            .children(self.candidates.is_empty().then(|| {
                div()
                    .px(px(24.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("No file of the project has the name of the file on the server.")
            }));
        let can_accept = !self.candidates.is_empty();
        div()
            .id("incoming-dialog")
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
            .gap(px(8.0))
            .w(px(620.0))
            .pb(px(12.0))
            .rounded(px(metrics::MENU_POPUP_RADIUS))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .child("Incoming Connection From Xdebug"),
            )
            .child(self.row("Server name:", &self.details.server_name))
            .child(self.row("Server port:", &self.details.server_port))
            .child(self.row("Request URI:", &self.details.request_uri))
            .child(self.row("File path on server:", &self.details.server_file))
            .child(
                div()
                    .px(px(12.0))
                    .pt(px(6.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("Configure Local File Path"),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(24.0))
                    .px(px(24.0))
                    .child(self.radio("Import mappings from deployment", false, false))
                    .child(self.radio("Manually choose local file or project", true, true)),
            )
            .child(
                div()
                    .px(px(24.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("Select a project or a file to debug"),
            )
            .child(tree)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .px(px(12.0))
                    .pt(px(6.0))
                    .child(self.button(
                        "incoming-disable",
                        "Disable Debug Listening",
                        false,
                        true,
                        cx,
                        |_, cx| cx.emit(IncomingDialogEvent::DisableListening),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child(self.button(
                                "incoming-accept",
                                "Accept",
                                true,
                                can_accept,
                                cx,
                                IncomingDialog::accept,
                            ))
                            .child(self.button(
                                "incoming-ignore",
                                "Ignore",
                                false,
                                true,
                                cx,
                                |_, cx| cx.emit(IncomingDialogEvent::Ignore),
                            )),
                    ),
            )
    }
}
