//! The diagram of the Database tool window: the tables of a schema as boxes with their columns and
//! the foreign keys as lines, in place of the editor area. Scroll to move, `+` and `-` to zoom,
//! `Export SVG` to keep it as an image (`docs/parity/database.md`).

use gpui_kit::gpui::{
    AnyElement, App, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_db::{Diagram, HEADER_HEIGHT, ROW_HEIGHT};

use crate::theme::Theme;
use crate::window::color;

/// What the view asks the window to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DiagramEvent {
    /// Close the diagram.
    Close,
    /// Save it as an SVG file of the user's choice.
    Export,
}

const MIN_ZOOM: f32 = 0.4;
const MAX_ZOOM: f32 = 2.0;
const ZOOM_STEP: f32 = 1.25;

/// The diagram view.
pub(crate) struct DiagramView {
    theme: Theme,
    focus: FocusHandle,
    title: String,
    diagram: Diagram,
    zoom: f32,
    status: Option<String>,
}

impl EventEmitter<DiagramEvent> for DiagramView {}

impl Focusable for DiagramView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DiagramView {
    pub(crate) fn new(
        theme: Theme,
        title: String,
        diagram: Diagram,
        cx: &mut Context<Self>,
    ) -> DiagramView {
        DiagramView {
            theme,
            focus: cx.focus_handle(),
            title,
            diagram,
            zoom: 1.0,
            status: None,
        }
    }

    /// The diagram, for the export.
    pub(crate) fn diagram(&self) -> &Diagram {
        &self.diagram
    }

    /// The title, for the export.
    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    /// Says something in the status line.
    pub(crate) fn say(&mut self, text: String, cx: &mut Context<Self>) {
        self.status = Some(text);
        cx.notify();
    }

    /// The zoom, for the tests.
    #[cfg(test)]
    pub(crate) fn zoom(&self) -> f32 {
        self.zoom
    }

    /// The names of the boxes, for the tests.
    #[cfg(test)]
    pub(crate) fn box_names(&self) -> Vec<String> {
        self.diagram.boxes.iter().map(|b| b.name.clone()).collect()
    }

    /// The number of lines, for the tests.
    #[cfg(test)]
    pub(crate) fn link_count(&self) -> usize {
        self.diagram.links.len()
    }

    /// Zooms in (`true`) or out, within limits.
    pub(crate) fn zoom_by(&mut self, in_: bool, cx: &mut Context<Self>) {
        let factor = if in_ { ZOOM_STEP } else { 1.0 / ZOOM_STEP };
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        cx.notify();
    }

    fn reset_zoom(&mut self, cx: &mut Context<Self>) {
        self.zoom = 1.0;
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(DiagramEvent::Close),
            "+" | "=" | "plus" => self.zoom_by(true, cx),
            "-" | "minus" => self.zoom_by(false, cx),
            "0" => self.reset_zoom(cx),
            "c" if modifiers.control => {
                // The names of the tables, for a note or a ticket.
                let names: Vec<&str> = self.diagram.boxes.iter().map(|b| b.name.as_str()).collect();
                cx.write_to_clipboard(ClipboardItem::new_string(names.join("\n")));
            }
            _ => return false,
        }
        true
    }

    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let hover = color(self.theme.ui.hover_background);
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .h(px(22.0))
            .min_w(px(22.0))
            .px(px(6.0))
            .rounded(px(4.0))
            .hover(move |style| style.bg(hover))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    action(this, cx);
                }),
            )
            .child(label)
            .into_any_element()
    }

    /// A thin rectangle: a part of a line.
    fn segment(&self, from: (f32, f32), to: (f32, f32)) -> AnyElement {
        let z = self.zoom;
        let thickness = 1.5_f32.max(z);
        let (left, top, width, height) = if (from.1 - to.1).abs() < 0.5 {
            (
                from.0.min(to.0),
                from.1,
                (from.0 - to.0).abs(),
                thickness / z,
            )
        } else {
            (
                from.0,
                from.1.min(to.1),
                thickness / z,
                (from.1 - to.1).abs(),
            )
        };
        div()
            .absolute()
            .left(px(left * z))
            .top(px(top * z))
            .w(px(width * z))
            .h(px(height * z))
            .bg(color(self.theme.ui.menu_disabled_foreground))
            .into_any_element()
    }
}

impl Render for DiagramView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.theme.ui.clone();
        let z = self.zoom;
        let text_size = px(12.0 * z);
        let mut canvas = div()
            .relative()
            .w(px(self.diagram.width * z))
            .h(px(self.diagram.height * z))
            .text_size(text_size)
            .font_family("JetBrains Mono");
        for link in &self.diagram.links {
            for pair in link.points.windows(2) {
                canvas = canvas.child(self.segment(pair[0], pair[1]));
            }
            if let Some(&(x, y)) = link.points.last() {
                // The arrow head at the table that is pointed to.
                let towards_right = link
                    .points
                    .get(link.points.len().saturating_sub(2))
                    .is_some_and(|before| before.0 < x);
                canvas = canvas.child(
                    div()
                        .absolute()
                        .left(px((x - if towards_right { 9.0 } else { 0.0 }) * z))
                        .top(px((y - 7.0) * z))
                        .text_color(color(ui.menu_disabled_foreground))
                        .child(if towards_right {
                            "\u{25b6}"
                        } else {
                            "\u{25c0}"
                        }),
                );
            }
        }
        for table in &self.diagram.boxes {
            let mut rows = div().flex().flex_col();
            for row in &table.rows {
                rows = rows.child(
                    div()
                        .h(px(ROW_HEIGHT * z))
                        .px(px(10.0 * z))
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .when_bold(row.primary)
                        .child(SharedString::from(row.text.clone())),
                );
            }
            canvas = canvas.child(
                div()
                    .absolute()
                    .left(px(table.x * z))
                    .top(px(table.y * z))
                    .w(px(table.width * z))
                    .h(px(table.height * z))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(color(ui.popup_border))
                    .bg(color(ui.popup_background))
                    .overflow_hidden()
                    .child(
                        div()
                            .h(px(HEADER_HEIGHT * z))
                            .px(px(10.0 * z))
                            .flex()
                            .items_center()
                            .bg(color(ui.hover_background))
                            .font_weight(gpui_kit::gpui::FontWeight::BOLD)
                            .whitespace_nowrap()
                            .child(SharedString::from(if table.view {
                                format!("{}  (view)", table.name)
                            } else {
                                table.name.clone()
                            })),
                    )
                    .child(rows),
            );
        }
        let status = self.status.clone().unwrap_or_else(|| {
            format!(
                "{} tables, {} foreign keys  \u{b7}  zoom {:.0}%",
                self.diagram.boxes.len(),
                self.diagram.links.len(),
                self.zoom * 100.0
            )
        });
        div()
            .id("diagram-view")
            .size_full()
            .flex()
            .flex_col()
            .bg(color(ui.tree_background))
            .text_color(color(ui.tree_foreground))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if this.key_down(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .h(px(30.0))
                    .px(px(6.0))
                    .gap(px(2.0))
                    .child(self.button("diagram-out", "\u{2212}", cx, |this, cx| {
                        this.zoom_by(false, cx);
                    }))
                    .child(self.button("diagram-in", "+", cx, |this, cx| this.zoom_by(true, cx)))
                    .child(self.button("diagram-reset", "100%", cx, |this, cx| {
                        this.reset_zoom(cx);
                    }))
                    .child(self.button("diagram-export", "Export SVG", cx, |_, cx| {
                        cx.emit(DiagramEvent::Export);
                    }))
                    .child(div().flex_1())
                    .child(
                        div()
                            .px(px(6.0))
                            .text_color(color(ui.menu_disabled_foreground))
                            .child(SharedString::from(self.title.clone())),
                    )
                    .child(self.button("diagram-close", "\u{00d7}", cx, |_, cx| {
                        cx.emit(DiagramEvent::Close);
                    })),
            )
            .child(
                div()
                    .id("diagram-canvas")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_scroll()
                    .child(canvas),
            )
            .child(
                div()
                    .flex_none()
                    .h(px(22.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(color(ui.popup_border))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(SharedString::from(status)),
            )
    }
}

/// Bold text where a column is part of the primary key.
trait WhenBold {
    fn when_bold(self, bold: bool) -> Self;
}

impl<T: Styled> WhenBold for T {
    fn when_bold(self, bold: bool) -> Self {
        if bold {
            self.font_weight(gpui_kit::gpui::FontWeight::BOLD)
        } else {
            self
        }
    }
}
