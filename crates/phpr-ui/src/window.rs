//! The main window: menu bar, tool window stripes, project panel, editor tabs, status bar.
//!
//! This is the static skeleton of the PhpStorm window layout. The buttons, tabs and tree rows are
//! placeholders (letters instead of icons, sample code instead of an opened file); behavior
//! comes with the tickets for the project view, editor view and action system.

use std::ops::Range;

use gpui_kit::gpui::{
    AnyElement, Context, FocusHandle, FontStyle, FontWeight, HighlightStyle, InteractiveElement,
    IntoElement, KeyDownEvent, ModifiersChangedEvent, MouseButton, MouseDownEvent, ParentElement,
    Render, SharedString, Styled, StyledText, Window, div, px, rgba,
};
use phpr_keymap::{ActionId, MainMenu, MenuNavigator};
use phpr_settings::LayoutState;
use phpr_syntax::{PhpSyntax, SyntaxTheme};

mod menu_bar;

use crate::metrics;
use crate::session::Session;
use crate::shortcuts::Shortcuts;
use crate::theme::{Color, Theme, ThemeKind};

/// Font family of the editor and code samples.
pub const EDITOR_FONT: &str = "JetBrains Mono";

/// Tool window buttons (placeholder letters until the icon set exists): top left, bottom left,
/// right.
const STRIPE_LEFT_TOP: [(&str, bool); 3] = [("Pr", true), ("Cm", false), ("St", false)];
const STRIPE_LEFT_BOTTOM: [(&str, bool); 3] = [("Tm", false), ("Pb", false), ("Gt", false)];
const STRIPE_RIGHT: [(&str, bool); 2] = [("Db", false), ("No", false)];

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
    show_project_panel: bool,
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
            show_project_panel: layout.project_panel,
            show_status_bar: layout.status_bar,
        }
    }

    /// Saves the window rectangle and the layout.
    fn persist(&mut self, window: &Window) {
        self.session.set_window(&window.window_bounds());
        self.session.set_layout(LayoutState {
            project_panel: self.show_project_panel,
            status_bar: self.show_status_bar,
        });
        self.session.save();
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
                "ActivateProjectToolWindow" => self.show_project_panel = !self.show_project_panel,
                "HideAllWindows" => self.show_project_panel = false,
                "ViewStatusBar" => {
                    self.show_status_bar = !self.show_status_bar;
                    let state = Some(self.show_status_bar);
                    if let Err(err) = self.shortcuts.registry_mut().set_toggled(&action, state) {
                        tracing::warn!(%err, "failed to update the Status Bar toggle");
                    }
                }
                other => tracing::debug!(action = other, "window action without behavior"),
            }
        }
        // The layout may have changed; keep the file current without waiting for the window to close.
        self.persist(window);
        cx.notify();
    }

    /// The focus handle of the window root; it receives the keyboard shortcuts.
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    fn stripe_button(&self, label: &'static str, selected: bool) -> AnyElement {
        let ui = &self.theme.ui;
        let hover = color(ui.stripe_button_hover_background);
        let mut button = div()
            .id(SharedString::from(format!("stripe-{label}")))
            .w(px(metrics::STRIPE_BUTTON_SIZE))
            .h(px(metrics::STRIPE_BUTTON_SIZE))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.0))
            .text_size(px(11.0))
            .hover(move |style| style.bg(hover))
            .child(label);
        if selected {
            button = button.bg(color(ui.stripe_button_selected_background));
        }
        button.into_any_element()
    }

    fn stripe(
        &self,
        top: &[(&'static str, bool)],
        bottom: &[(&'static str, bool)],
    ) -> impl IntoElement {
        let ui = &self.theme.ui;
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
            .child(
                div().flex().flex_col().gap(px(2.0)).children(
                    top.iter()
                        .map(|&(label, selected)| self.stripe_button(label, selected)),
                ),
            )
            .child(
                div().flex().flex_col().gap(px(2.0)).children(
                    bottom
                        .iter()
                        .map(|&(label, selected)| self.stripe_button(label, selected)),
                ),
            )
    }

    fn project_panel(&self) -> impl IntoElement {
        let ui = &self.theme.ui;
        let row = |indent: f32, text: &'static str, selected: bool| {
            let mut row = div()
                .h(px(metrics::TREE_ROW_HEIGHT))
                .flex()
                .items_center()
                .pl(px(8.0 + indent))
                .child(text);
            if selected {
                row = row
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            row
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(metrics::PROJECT_PANEL_WIDTH))
            .border_r_1()
            .border_color(color(ui.border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .h(px(metrics::TOOL_WINDOW_HEADER_HEIGHT))
                    .px(px(12.0))
                    .bg(color(ui.tool_window_header_background))
                    .child("Project"),
            )
            .child(
                div()
                    .flex_1()
                    .bg(color(ui.tree_background))
                    .text_color(color(ui.tree_foreground))
                    .py(px(4.0))
                    .child(row(0.0, "v  PHPR", false))
                    .child(row(16.0, "v  src", false))
                    .child(row(32.0, "index.php", true))
                    .child(row(16.0, "composer.json", false)),
            )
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let menu_bar = self.menu_bar(cx);
        let mut body = div().flex().flex_row().flex_1().min_h(px(0.0));
        body = body.child(self.stripe(&STRIPE_LEFT_TOP, &STRIPE_LEFT_BOTTOM));
        if self.show_project_panel {
            body = body.child(self.project_panel());
        }
        body = body
            .child(self.editor_area())
            .child(self.stripe(&[], &STRIPE_RIGHT));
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
fn color(color: Color) -> gpui_kit::gpui::Rgba {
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
