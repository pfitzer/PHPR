//! The main window: menu bar, tool window stripes, project panel, editor tabs, status bar.
//!
//! This is the static skeleton of the PhpStorm window layout. The buttons, tabs and tree rows are
//! placeholders (letters instead of icons, sample code instead of an opened file); behavior
//! comes with the tickets for the project view, editor view and action system.

use std::ops::Range;

use gpui_kit::gpui::{
    AnyElement, ClickEvent, Context, FocusHandle, FontStyle, FontWeight, HighlightStyle,
    InteractiveElement, IntoElement, KeyDownEvent, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Window, div, px, rgba,
};
use phpr_keymap::{ActionId, MainMenu, MenuNavigator};
use phpr_settings::LayoutState;
use phpr_syntax::{PhpSyntax, SyntaxTheme};

mod menu_bar;

use crate::metrics;
use crate::session::Session;
use crate::shortcuts::{Focus, Shortcuts};
use crate::theme::{Color, Theme, ThemeKind};
use crate::tool_window::{self, Anchor, ToolWindows};

/// A running drag of a tool window edge.
struct ResizeDrag {
    id: String,
    anchor: Anchor,
    /// The pointer position when the drag started.
    start: (f32, f32),
    /// The size of the tool window when the drag started.
    start_size: f32,
}

/// Font family of the editor and code samples.
pub const EDITOR_FONT: &str = "JetBrains Mono";

/// Sample file shown until the editor view exists.
const SAMPLE_PHP: &str = "<?php\n\nnamespace App;\n\n/** Greets a user. */\nfunction greet(string $name): string\n{\n    // Build the message\n    $count = 3;\n    return \"Hello, {$name}! \" . $count;\n}\n";

/// Index of the sample line that carries the caret.
const CARET_LINE: usize = 8;

/// A line of the sample file with its highlight ranges (relative to the line).
struct SampleLine {
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
}

/// The main window view.
pub struct MainWindow {
    theme: Theme,
    sample: Vec<SampleLine>,
    shortcuts: Shortcuts,
    focus: FocusHandle,
    main_menu: MainMenu,
    navigator: MenuNavigator,
    /// Alt went down and nothing else happened since: releasing it activates the menu bar.
    alt_pending: bool,
    alt_held: bool,
    tool_windows: ToolWindows,
    drag: Option<ResizeDrag>,
    show_status_bar: bool,
    session: Session,
}

impl MainWindow {
    /// Creates the window view for `theme`.
    pub(crate) fn new(
        theme: Theme,
        kind: ThemeKind,
        session: Session,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sample = sample_lines(&kind.syntax_theme());
        let mut shortcuts = Shortcuts::new().unwrap_or_else(|err| {
            // The data is embedded and covered by tests, so this is not expected to happen.
            tracing::error!(%err, "failed to load the action catalog or keymap; shortcuts are disabled");
            Shortcuts::empty()
        });
        let main_menu = MainMenu::builtin().unwrap_or_else(|err| {
            tracing::error!(%err, "failed to load the main menu; the menu bar is empty");
            MainMenu { menus: Vec::new() }
        });
        let layout = session.layout();
        if let Err(err) = shortcuts
            .registry_mut()
            .set_toggled(&ActionId::new("ViewStatusBar"), Some(layout.status_bar))
        {
            tracing::debug!(%err, "no Status Bar action to initialize");
        }
        // Persist the window rectangle when it changes (throttled) and when it closes.
        cx.observe_window_bounds(window, |this, window, _cx| {
            this.session.set_window(&window.window_bounds());
            this.session.save_throttled();
        })
        .detach();
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            view.update(cx, |this, _cx| this.persist(window)).ok();
            true
        });
        Self {
            theme,
            sample,
            shortcuts,
            session,
            focus: cx.focus_handle(),
            main_menu,
            navigator: MenuNavigator::new(),
            alt_pending: false,
            alt_held: false,
            tool_windows: ToolWindows::new(tool_window::builtin(), &layout),
            drag: None,
            show_status_bar: layout.status_bar,
        }
    }

    /// Saves the window rectangle and the layout.
    fn persist(&mut self, window: &Window) {
        self.session.set_window(&window.window_bounds());
        self.session.set_layout(LayoutState {
            tool_windows: self.tool_windows.to_state(),
            status_bar: self.show_status_bar,
        });
        self.session.save();
    }

    /// Tells the shortcut handler where the focus is after the tool windows changed.
    fn sync_focus(&mut self) {
        let focus = match self.tool_windows.active() {
            None => Focus::Editor,
            Some("Project") => Focus::ProjectView,
            Some(_) => Focus::ToolWindow,
        };
        self.shortcuts.set_focus(focus);
    }

    /// Runs `change` on the tool windows, then updates the focus context and saves the layout.
    fn change_tool_windows(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut ToolWindows),
    ) {
        change(&mut self.tool_windows);
        self.sync_focus();
        self.persist(window);
        cx.notify();
    }

    /// The window size in logical pixels.
    fn viewport(window: &Window) -> (f32, f32) {
        let size = window.viewport_size();
        (f32::from(size.width), f32::from(size.height))
    }

    /// Resizes the dragged tool window to the pointer position.
    fn drag_to(&mut self, position: (f32, f32), window: &Window) {
        let Some(drag) = &self.drag else {
            return;
        };
        let size = tool_window::dragged_size(
            drag.anchor,
            drag.start_size,
            position.0 - drag.start.0,
            position.1 - drag.start.1,
        );
        let (width, height) = Self::viewport(window);
        let available = if drag.anchor == Anchor::Bottom {
            height
        } else {
            width
        };
        let id = drag.id.clone();
        self.tool_windows.set_size(&id, size, available);
    }

    /// Runs an action chosen from a menu or typed as a shortcut, then applies the window actions
    /// it queued.
    fn perform(&mut self, action: &ActionId, window: &mut Window, cx: &mut Context<Self>) {
        self.shortcuts.perform(action);
        self.apply_performed(window, cx);
    }

    /// Applies the actions whose handlers ran since the last call.
    fn apply_performed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let performed = self.shortcuts.take_performed();
        if performed.is_empty() {
            return;
        }
        for action in performed {
            match action.as_str() {
                "Exit" => {
                    self.persist(window);
                    cx.quit();
                }
                "ShowSettings" => tracing::info!("Settings are not implemented yet"),
                "HideAllWindows" => self.tool_windows.toggle_hide_all(),
                "HideActiveWindow" => self.tool_windows.hide_active(),
                "ViewStatusBar" => {
                    self.show_status_bar = !self.show_status_bar;
                    let state = Some(self.show_status_bar);
                    if let Err(err) = self.shortcuts.registry_mut().set_toggled(&action, state) {
                        tracing::warn!(%err, "failed to update the Status Bar toggle");
                    }
                }
                other => match self.tool_windows.id_for_action(other).map(str::to_owned) {
                    Some(id) => self.tool_windows.toggle(&id),
                    None => tracing::debug!(action = other, "window action without behavior"),
                },
            }
        }
        self.sync_focus();
        // The layout may have changed; keep the file current without waiting for the window to close.
        self.persist(window);
        cx.notify();
    }

    /// The focus handle of the window root; it receives the keyboard shortcuts.
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    fn stripe_button(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let Some(tool_window) = self.tool_windows.windows().iter().find(|w| w.id() == id) else {
            return div().into_any_element();
        };
        let hover = color(ui.stripe_button_hover_background);
        let target = id.to_owned();
        let mut button = div()
            .id(SharedString::from(format!("stripe-{id}")))
            .w(px(metrics::STRIPE_BUTTON_SIZE))
            .h(px(metrics::STRIPE_BUTTON_SIZE))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.0))
            .text_size(px(11.0))
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |this, _event: &ClickEvent, window, cx| {
                let id = target.clone();
                this.change_tool_windows(window, cx, |tool_windows| tool_windows.toggle(&id));
            }))
            .child(tool_window.label().to_owned());
        if self.tool_windows.is_visible(id) {
            button = button.bg(color(ui.stripe_button_selected_background));
        }
        button.into_any_element()
    }

    /// A stripe with the buttons of the left-anchored windows on top and those of the bottom-anchored
    /// windows below, or the buttons of the right-anchored windows.
    fn stripe(
        &self,
        top: Option<Anchor>,
        bottom: Option<Anchor>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ui = &self.theme.ui;
        let mut group = |anchor: Option<Anchor>| {
            let ids: Vec<String> = anchor
                .map(|anchor| {
                    self.tool_windows
                        .windows()
                        .iter()
                        .filter(|w| w.anchor() == anchor)
                        .map(|w| w.id().to_owned())
                        .collect()
                })
                .unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(ids.iter().map(|id| self.stripe_button(id, cx)))
        };
        let top = group(top);
        let bottom = group(bottom);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .justify_between()
            .items_center()
            .w(px(metrics::STRIPE_WIDTH))
            .py(px(4.0))
            .gap(px(2.0))
            .bg(color(ui.stripe_background))
            .child(top)
            .child(bottom)
    }

    /// The panel of the visible tool window at `anchor` with its header and resize handle.
    fn tool_window_panel(
        &self,
        anchor: Anchor,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tool_window = self.tool_windows.visible_at(anchor)?;
        let ui = &self.theme.ui;
        let id = tool_window.id().to_owned();
        let (width, height) = Self::viewport(window);
        let horizontal = anchor != Anchor::Bottom;
        let size = self
            .tool_windows
            .size(&id, if horizontal { width } else { height });
        let focused = self.tool_windows.active() == Some(id.as_str());
        let header_background = if focused {
            ui.tool_window_header_background
        } else {
            ui.tool_window_header_inactive_background
        };
        let hide_target = id.clone();
        let focus_target = id.clone();
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .flex_none()
            .h(px(metrics::TOOL_WINDOW_HEADER_HEIGHT))
            .px(px(12.0))
            .bg(color(header_background))
            .child(tool_window.title().to_owned())
            .child(
                div()
                    .id(SharedString::from(format!("hide-{id}")))
                    .px(px(6.0))
                    .rounded(px(4.0))
                    .hover({
                        let hover = color(ui.hover_background);
                        move |style| style.bg(hover)
                    })
                    .on_click(cx.listener(move |this, _event: &ClickEvent, window, cx| {
                        let id = hide_target.clone();
                        this.change_tool_windows(window, cx, |tool_windows| tool_windows.hide(&id));
                    }))
                    .child("\u{2013}"),
            );
        let body = div()
            .flex_1()
            .min_h(px(0.0))
            .child(tool_window.content(&self.theme));
        let mut panel = div()
            .id(SharedString::from(format!("panel-{id}")))
            .flex()
            .flex_col()
            .flex_none()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                    let id = focus_target.clone();
                    this.change_tool_windows(window, cx, |tool_windows| tool_windows.activate(&id));
                }),
            )
            .child(header)
            .child(body);
        let border = color(ui.border);
        panel = match anchor {
            Anchor::Left => panel.w(px(size)).h_full().border_r_1().border_color(border),
            Anchor::Right => panel.w(px(size)).h_full().border_l_1().border_color(border),
            Anchor::Bottom => panel.h(px(size)).w_full().border_t_1().border_color(border),
        };
        let handle = self.resize_handle(&id, anchor, size, cx);
        let element = match anchor {
            Anchor::Left => div()
                .flex()
                .flex_row()
                .flex_none()
                .h_full()
                .child(panel)
                .child(handle),
            Anchor::Right => div()
                .flex()
                .flex_row()
                .flex_none()
                .h_full()
                .child(handle)
                .child(panel),
            Anchor::Bottom => div()
                .flex()
                .flex_col()
                .flex_none()
                .w_full()
                .child(handle)
                .child(panel),
        };
        Some(element.into_any_element())
    }

    /// The draggable edge between a tool window and the editor.
    fn resize_handle(
        &self,
        id: &str,
        anchor: Anchor,
        size: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = id.to_owned();
        let handle = div()
            .id(SharedString::from(format!("resize-{id}")))
            .flex_none()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                    this.drag = Some(ResizeDrag {
                        id: id.clone(),
                        anchor,
                        start: (f32::from(event.position.x), f32::from(event.position.y)),
                        start_size: size,
                    });
                    cx.stop_propagation();
                }),
            );
        let thickness = px(metrics::RESIZE_HANDLE_SIZE);
        match anchor {
            Anchor::Bottom => handle.h(thickness).w_full().cursor_row_resize(),
            Anchor::Left | Anchor::Right => handle.w(thickness).h_full().cursor_col_resize(),
        }
    }

    fn tab(&self, title: &'static str, selected: bool) -> impl IntoElement {
        let ui = &self.theme.ui;
        let hover = color(ui.tab_hover_background);
        let mut tab = div()
            .id(SharedString::from(format!("tab-{title}")))
            .flex()
            .items_center()
            .h_full()
            .px(px(16.0))
            .text_color(color(ui.tab_foreground))
            .child(title);
        if selected {
            tab = tab
                .bg(color(ui.tab_selected_background))
                .border_b(px(metrics::TAB_UNDERLINE_HEIGHT))
                .border_color(color(ui.tab_selected_underline));
        } else {
            tab = tab.hover(move |style| style.bg(hover));
        }
        tab
    }

    fn editor_area(&self) -> impl IntoElement {
        let ui = &self.theme.ui;
        let editor = &self.theme.editor;
        let lines = self.sample.iter().enumerate().map(|(index, line)| {
            let on_caret = index == CARET_LINE;
            let number_color = if on_caret {
                editor.line_numbers_caret_row
            } else {
                editor.line_numbers
            };
            let mut gutter_cell = div()
                .h(px(metrics::EDITOR_LINE_HEIGHT))
                .flex()
                .items_center()
                .justify_end()
                .pr(px(12.0))
                .text_color(color(number_color))
                .child(format!("{}", index + 1));
            let mut text_cell = div()
                .h(px(metrics::EDITOR_LINE_HEIGHT))
                .flex()
                .items_center()
                .pl(px(8.0))
                .whitespace_nowrap()
                .child(StyledText::new(line.text.clone()).with_highlights(line.highlights.clone()));
            if on_caret {
                text_cell = text_cell.bg(color(editor.caret_row));
                gutter_cell = gutter_cell.bg(color(editor.gutter_background));
            }
            (gutter_cell, text_cell)
        });
        let (gutter_cells, text_cells): (Vec<_>, Vec<_>) = lines.unzip();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .h(px(metrics::TAB_BAR_HEIGHT))
                    .bg(color(ui.tab_bar_background))
                    .border_b_1()
                    .border_color(color(ui.tab_border))
                    .child(self.tab("index.php", true))
                    .child(self.tab("composer.json", false)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .bg(color(editor.background))
                    .text_color(color(editor.foreground))
                    .font_family(EDITOR_FONT)
                    .text_size(px(metrics::EDITOR_FONT_SIZE))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(px(metrics::GUTTER_WIDTH))
                            .pt(px(4.0))
                            .bg(color(editor.gutter_background))
                            .children(gutter_cells),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .pt(px(4.0))
                            .children(text_cells),
                    ),
            )
    }

    fn status_bar(&self) -> impl IntoElement {
        let ui = &self.theme.ui;
        let hover = color(ui.status_bar_hover_background);
        let widget = move |text: &'static str| {
            div()
                .id(SharedString::from(format!("status-{text}")))
                .h_full()
                .flex()
                .items_center()
                .px(px(8.0))
                .hover(move |style| style.bg(hover))
                .child(text)
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .flex_none()
            .h(px(metrics::STATUS_BAR_HEIGHT))
            .px(px(4.0))
            .bg(color(ui.status_bar_background))
            .text_color(color(ui.status_bar_foreground))
            .border_t_1()
            .border_color(color(ui.status_bar_border))
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .px(px(8.0))
                    .child("PHPR  >  src  >  index.php"),
            )
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(widget("9:17"))
                    .child(widget("LF"))
                    .child(widget("UTF-8"))
                    .child(widget("4 spaces")),
            )
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let menu_bar = self.menu_bar(cx);
        let editor = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                    if this.tool_windows.has_focus() {
                        this.change_tool_windows(window, cx, ToolWindows::deactivate);
                    }
                }),
            )
            .child(self.editor_area());
        let mut center = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .child(editor);
        if let Some(panel) = self.tool_window_panel(Anchor::Bottom, window, cx) {
            center = center.child(panel);
        }
        let mut body = div().flex().flex_row().flex_1().min_h(px(0.0));
        body = body.child(self.stripe(Some(Anchor::Left), Some(Anchor::Bottom), cx));
        if let Some(panel) = self.tool_window_panel(Anchor::Left, window, cx) {
            body = body.child(panel);
        }
        body = body.child(center);
        if let Some(panel) = self.tool_window_panel(Anchor::Right, window, cx) {
            body = body.child(panel);
        }
        body = body.child(self.stripe(None, Some(Anchor::Right), cx));
        let mut root = div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.alt_pending = false;
                if this.menu_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.shortcuts.on_key_down(&event.keystroke).is_some() {
                    this.apply_performed(window, cx);
                }
            }))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    let alt = event.modifiers.alt;
                    let only_alt = alt
                        && !event.modifiers.control
                        && !event.modifiers.shift
                        && !event.modifiers.platform;
                    if alt && !this.alt_held {
                        this.alt_pending = only_alt;
                    } else if !alt && this.alt_held && this.alt_pending {
                        this.navigator.alt_pressed();
                        this.alt_pending = false;
                        cx.notify();
                    }
                    this.alt_held = alt;
                    if this
                        .shortcuts
                        .on_modifiers_changed(&event.modifiers)
                        .is_some()
                    {
                        this.apply_performed(window, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, _window, cx| {
                    if this.navigator.is_active() {
                        this.navigator.close_all();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if this.drag.is_none() {
                    return;
                }
                if event.pressed_button == Some(MouseButton::Left) {
                    let position = (f32::from(event.position.x), f32::from(event.position.y));
                    this.drag_to(position, window);
                    cx.notify();
                } else {
                    // The button was released outside the window.
                    this.drag = None;
                    this.persist(window);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, window, _cx| {
                    if this.drag.take().is_some() {
                        this.persist(window);
                    }
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(color(ui.background))
            .text_color(color(ui.foreground))
            .text_size(px(metrics::UI_FONT_SIZE))
            .child(menu_bar)
            .child(body);
        if self.show_status_bar {
            root = root.child(self.status_bar());
        }
        root
    }
}

/// Converts a theme color to a GPUI color.
pub(crate) fn color(color: Color) -> gpui_kit::gpui::Rgba {
    rgba(color.to_rgba_u32())
}

/// Highlights the sample file line by line with the syntax colors of `theme`.
fn sample_lines(theme: &SyntaxTheme) -> Vec<SampleLine> {
    let mut syntax = match PhpSyntax::new() {
        Ok(syntax) => syntax,
        Err(err) => {
            tracing::warn!(%err, "syntax highlighting unavailable; showing plain text");
            return plain_lines();
        }
    };
    if let Err(err) = syntax.set_text(SAMPLE_PHP) {
        tracing::warn!(%err, "failed to parse the sample; showing plain text");
        return plain_lines();
    }

    let mut lines = Vec::new();
    let mut start = 0;
    for text in SAMPLE_PHP.split_inclusive('\n') {
        let end = start + text.trim_end_matches('\n').len();
        let spans = syntax.highlights(start..end).unwrap_or_default();
        let highlights = spans
            .into_iter()
            .map(|span| {
                let style = theme.style(span.group);
                (
                    span.range.start - start..span.range.end - start,
                    HighlightStyle {
                        color: Some(rgba(style_rgba(style.foreground.to_hex())).into()),
                        font_weight: style.bold.then_some(FontWeight::BOLD),
                        font_style: style.italic.then_some(FontStyle::Italic),
                        ..HighlightStyle::default()
                    },
                )
            })
            .collect();
        lines.push(SampleLine {
            text: SharedString::from(text.trim_end_matches('\n').to_owned()),
            highlights,
        });
        start += text.len();
    }
    lines
}

/// `0xRRGGBB` to the `0xRRGGBBAA` format of `rgba()` (opaque).
const fn style_rgba(rgb: u32) -> u32 {
    (rgb << 8) | 0xFF
}

fn plain_lines() -> Vec<SampleLine> {
    SAMPLE_PHP
        .lines()
        .map(|text| SampleLine {
            text: SharedString::from(text.to_owned()),
            highlights: Vec::new(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_has_a_caret_line_and_highlights() {
        let lines = sample_lines(&ThemeKind::Darcula.syntax_theme());
        assert!(lines.len() > CARET_LINE);
        assert!(lines.iter().any(|line| !line.highlights.is_empty()));
        assert_eq!(lines[0].text.as_ref(), "<?php");
    }

    #[test]
    fn highlight_ranges_stay_inside_their_line() {
        for line in sample_lines(&ThemeKind::Light.syntax_theme()) {
            for (range, _) in &line.highlights {
                assert!(range.end <= line.text.len(), "{range:?} in {:?}", line.text);
                assert!(line.text.is_char_boundary(range.start));
                assert!(line.text.is_char_boundary(range.end));
            }
        }
    }

    #[test]
    fn rgba_conversion_is_opaque() {
        assert_eq!(style_rgba(0xCC7832), 0xCC7832FF);
    }
}
