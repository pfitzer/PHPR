//! The main window: menu bar, tool window stripes, project panel, editor tabs, status bar.
//!
//! This is the static skeleton of the PhpStorm window layout. The buttons, tabs and tree rows are
//! placeholders (letters instead of icons, sample code instead of an opened file); behavior
//! comes with the tickets for the project view, editor view and action system.

use std::ops::Range;

use gpui_kit::gpui::{
    AnyElement, Context, FocusHandle, FontStyle, FontWeight, HighlightStyle, InteractiveElement,
    IntoElement, KeyDownEvent, ModifiersChangedEvent, ParentElement, Render, SharedString, Styled,
    StyledText, Window, div, px, rgba,
};
use phpr_syntax::{PhpSyntax, SyntaxTheme};

use crate::metrics;
use crate::shortcuts::Shortcuts;
use crate::theme::{Color, Theme, ThemeKind};

/// Font family of the editor and code samples.
pub const EDITOR_FONT: &str = "JetBrains Mono";

/// Top-level menus of the PhpStorm main menu bar.
const MENUS: [&str; 11] = [
    "File", "Edit", "View", "Navigate", "Code", "Refactor", "Run", "Tools", "Git", "Window", "Help",
];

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
}

impl MainWindow {
    /// Creates the window view for `theme`.
    pub fn new(theme: Theme, kind: ThemeKind, cx: &mut Context<Self>) -> Self {
        let sample = sample_lines(&kind.syntax_theme());
        let shortcuts = Shortcuts::new().unwrap_or_else(|err| {
            // The data is embedded and covered by tests, so this is not expected to happen.
            tracing::error!(%err, "failed to load the action catalog or keymap; shortcuts are disabled");
            Shortcuts::empty()
        });
        Self {
            theme,
            sample,
            shortcuts,
            focus: cx.focus_handle(),
        }
    }

    /// The focus handle of the window root; it receives the keyboard shortcuts.
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    fn menu_bar(&self) -> impl IntoElement {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        div()
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .h(px(metrics::MENU_BAR_HEIGHT))
            .px(px(8.0))
            .bg(color(ui.menu_bar_background))
            .text_color(color(ui.menu_bar_foreground))
            .border_b_1()
            .border_color(color(ui.menu_bar_border))
            .children(MENUS.iter().map(move |title| {
                div()
                    .id(SharedString::from(format!("menu-{title}")))
                    .px(px(10.0))
                    .h(px(28.0))
                    .flex()
                    .items_center()
                    .rounded(px(4.0))
                    .hover(move |style| style.bg(hover))
                    .child(*title)
            }))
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
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, _cx| {
                this.shortcuts.on_key_down(&event.keystroke);
            }))
            .on_modifiers_changed(cx.listener(
                |this, event: &ModifiersChangedEvent, _window, _cx| {
                    this.shortcuts.on_modifiers_changed(&event.modifiers);
                },
            ))
            .size_full()
            .flex()
            .flex_col()
            .bg(color(ui.background))
            .text_color(color(ui.foreground))
            .text_size(px(metrics::UI_FONT_SIZE))
            .child(self.menu_bar())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(self.stripe(&STRIPE_LEFT_TOP, &STRIPE_LEFT_BOTTOM))
                    .child(self.project_panel())
                    .child(self.editor_area())
                    .child(self.stripe(&[], &STRIPE_RIGHT)),
            )
            .child(self.status_bar())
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
