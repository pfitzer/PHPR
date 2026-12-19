//! The element that paints the visible part of the editor and registers the text input handler.

use std::ops::Range;

use gpui_kit::gpui::{
    App, Bounds, ContentMask, Element, ElementId, ElementInputHandler, Entity, Font, FontFeatures,
    FontStyle, FontWeight, GlobalElementId, Hsla, InspectorElementId, LayoutId, PaintQuad,
    PathBuilder, Pixels, Point, ShapedLine, SharedString, Style, TextAlign, TextRun, Window, fill,
    point, px, relative, rgba, size,
};
use phpr_editor::{ChangeKind, LineSlice, Scroll, gutter_digits, slice_line, visual_column};
use phpr_syntax::TextStyle;

use super::decorations::{blank_indent, guide_columns, indent_columns, whitespace};
use super::wrapping::row_text;
use super::{EditorView, LayoutInfo};
use crate::metrics;
use crate::theme::Color;

/// The width of the error stripe at the right edge.
pub(super) const STRIPE_WIDTH: f32 = 12.0;

/// How far left of the text the fold marks start.
pub(super) const FOLD_MARK_OFFSET: f32 = 14.0;

/// Width of a change marker.
const CHANGE_MARKER_WIDTH: f32 = 4.0;

/// Where the change markers are: between the line numbers and the fold marks of a gutter this
/// wide. A little wider than the mark, to be easy to hit.
pub(super) fn change_marker_zone(gutter_width: f32) -> std::ops::Range<f32> {
    gutter_width - 11.0..gutter_width - 5.0
}

/// The breakpoint area at the left edge of the gutter: a click there toggles a breakpoint.
pub(super) const BREAKPOINT_ZONE: f32 = 16.0;
/// Diameter of the breakpoint mark.
const BREAKPOINT_SIZE: f32 = 11.0;
/// Height of the run icon of a test (the green triangle), and its width.
const RUN_ICON_HEIGHT: f32 = 11.0;
const RUN_ICON_WIDTH: f32 = 9.0;
/// The green of the run icon, as in PhpStorm's gutter (`#62B543`).
const RUN_ICON_COLOR: u32 = 0x62B5_43FF;

/// Space between the line numbers and the gutter edges.
const GUTTER_PADDING: f32 = 12.0;
/// Space between the gutter and the text.
pub(super) const TEXT_LEFT_PADDING: f32 = 8.0;
/// Width of the caret.
const CARET_WIDTH: f32 = 2.0;
/// Width of the scrollbar thumb.
const SCROLLBAR_WIDTH: f32 = 8.0;

/// Paints an [`EditorView`].
pub(super) struct EditorElement {
    view: Entity<EditorView>,
}

impl EditorElement {
    pub(super) fn new(view: Entity<EditorView>) -> EditorElement {
        EditorElement { view }
    }
}

/// Everything to paint, measured and shaped before painting.
pub(super) struct PrepaintState {
    background: PaintQuad,
    gutter_background: PaintQuad,
    text_bounds: Bounds<Pixels>,
    /// Row highlight, selections and the underline of composed text (below the text).
    under_text: Vec<PaintQuad>,
    lines: Vec<(Point<Pixels>, ShapedLine)>,
    carets: Vec<PaintQuad>,
    gutter_lines: Vec<(Point<Pixels>, ShapedLine)>,
    /// The marks of the error stripe, painted over the scrollbar.
    stripe: Vec<PaintQuad>,
    /// Bookmark marks, painted on the gutter background.
    marks: Vec<PaintQuad>,
    /// The run icons of tests: the corner of each triangle's box.
    run_icons: Vec<Point<Pixels>>,
    scrollbar: Option<PaintQuad>,
    line_height: Pixels,
}

/// The smallest height of the scrollbar thumb, in pixels.
const MIN_THUMB: f32 = 24.0;

/// The top and height of the scrollbar thumb inside a view `view_height` high, for a document
/// that scrolls `max_top` and is scrolled `scroll_top`. The thumb is as high as the view relative
/// to the document, at least [`MIN_THUMB`] but never higher than the view: the first layout can be
/// shorter than that, and a value that is not a number must not stop the program.
fn scrollbar_thumb(view_height: f32, max_top: f32, scroll_top: f32) -> (f32, f32) {
    let finite = |value: f32| {
        if value.is_finite() {
            value.max(0.0)
        } else {
            0.0
        }
    };
    let view = finite(view_height);
    let max_top = finite(max_top);
    let content = max_top + view;
    let thumb = if content > 0.0 {
        view * view / content
    } else {
        view
    };
    // `f32::clamp` panics when the minimum is above the maximum, so this is `max` then `min`.
    let thumb = thumb.max(MIN_THUMB.min(view)).min(view);
    let position = if max_top > 0.0 {
        (finite(scroll_top) / max_top).min(1.0)
    } else {
        0.0
    };
    (position * (view - thumb), thumb)
}

fn hsla(color: Color) -> Hsla {
    rgba(color.to_rgba_u32()).into()
}

/// Splits a slice into text runs with the highlight styles applied.
fn build_runs(
    slice: &LineSlice,
    highlights: &[(Range<usize>, TextStyle)],
    base: &Font,
    default_color: Hsla,
) -> Vec<TextRun> {
    let chars = slice.len_chars();
    let mut styles: Vec<Option<usize>> = vec![None; chars];
    let starts = &slice.original_bytes[..chars];
    for (index, (range, _)) in highlights.iter().enumerate() {
        let from = starts.partition_point(|byte| *byte < range.start);
        let to = starts.partition_point(|byte| *byte < range.end);
        for style in &mut styles[from..to] {
            *style = Some(index);
        }
    }
    let mut runs = Vec::new();
    let mut start = 0;
    while start < chars {
        let style = styles[start];
        let mut end = start + 1;
        while end < chars && styles[end] == style {
            end += 1;
        }
        let len = slice.expanded_bytes[end] - slice.expanded_bytes[start];
        let mut font = base.clone();
        let mut color = default_color;
        if let Some(index) = style {
            let text_style = &highlights[index].1;
            color = rgba((text_style.foreground.to_hex() << 8) | 0xFF).into();
            if text_style.bold {
                font.weight = FontWeight::BOLD;
            }
            if text_style.italic {
                font.style = FontStyle::Italic;
            }
        }
        runs.push(TextRun {
            len,
            font,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
        start = end;
    }
    runs
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let text_style = window.text_style();
        let mut font = text_style.font();
        let appearance = self.view.read(cx).appearance();
        if !appearance.ligatures {
            font.features = FontFeatures::disable_ligatures();
        }
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let font_id = window.text_system().resolve_font(&font);
        // The advance of `0`, i.e. the distance between two columns. `ch_width` would be the
        // width of the ink of the `0`, which is about a quarter narrower and put the caret,
        // selections and mouse columns off the text (#72).
        let char_width = window
            .text_system()
            .ch_advance(font_id, font_size)
            .map_or(f32::from(font_size) * 0.6, f32::from);
        let line_height = self.view.read(cx).text_line_height();

        let total_lines = self.view.read(cx).document().buffer().len_lines();
        let digits = if appearance.show_line_numbers {
            gutter_digits(total_lines)
        } else {
            0
        };
        let annotation_width = self.view.read(cx).annotation_columns() as f32 * char_width;
        let gutter_width = digits as f32 * char_width + 2.0 * GUTTER_PADDING + annotation_width;
        let text_left = gutter_width + TEXT_LEFT_PADDING;
        self.view.update(cx, |view, _cx| {
            view.set_layout(LayoutInfo {
                bounds,
                char_width,
                line_height,
                text_left,
            });
            if view.take_reveal_request() {
                view.reveal_caret_now();
            }
        });

        let visible_lines = {
            let view = self.view.read(cx);
            let rows = view.rows();
            let shown = Scroll {
                top: view.scroll_offsets().0,
            }
            .visible_lines(rows.len(), line_height, f32::from(bounds.size.height));
            let buffer = view.document().buffer();
            let first = rows.span(buffer, shown.start).line;
            let last = rows.span(buffer, shown.end.saturating_sub(1)).line;
            first..(last + 1).min(total_lines)
        };
        self.view
            .update(cx, |view, cx| view.note_visible_lines(visible_lines, cx));

        let view = self.view.read(cx);
        let theme = view.theme();
        let editor = &theme.editor;
        let document = view.document();
        let tab_width = document.tab_width();
        let buffer = document.buffer();
        let (scroll_top, scroll_left) = view.scroll_offsets();
        let view_width = f32::from(bounds.size.width);
        let view_height = f32::from(bounds.size.height);
        let text_width = (view_width - text_left).max(0.0);
        let first_visual = (scroll_left / char_width).floor().max(0.0) as usize;
        let cells = (text_width / char_width).ceil() as usize + 2;
        let folds = view.folds();
        let rows = view.rows();
        let total_rows = rows.len();
        let visible =
            Scroll { top: scroll_top }.visible_lines(total_rows, line_height, view_height);
        let visible_rows = visible.start..(visible.end + 1).min(total_rows);

        let primary = document.selections().primary();
        let caret = buffer.offset_to_position(primary.head).ok();
        let caret_line = caret.map_or(usize::MAX, |p| p.line);
        let caret_row = caret.map_or(usize::MAX, |p| rows.row_of(p.line, p.column));
        let marked = view.marked_range();
        let text_origin_x = bounds.left() + px(text_left - scroll_left);
        let row_top = |row: usize| {
            let row = row as f32;
            bounds.top() + px(metrics::EDITOR_TEXT_TOP_PADDING + row * line_height - scroll_top)
        };
        let foreground = hsla(editor.foreground);

        // A short text in one color.
        let shape = |window: &mut Window, text: &'static str, color: Color| {
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color: hsla(color),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(SharedString::from(text), font_size, &[run], None)
        };
        let mut under_text = Vec::new();
        let mut lines = Vec::new();
        let mut gutter_lines = Vec::new();
        let mut under_gutter = Vec::new();
        let mut run_icons = Vec::new();
        let margin = usize::from(appearance.right_margin);
        if margin > 0 {
            let x = text_origin_x + px(margin as f32 * char_width);
            under_text.push(fill(
                Bounds::new(point(x, bounds.top()), size(px(1.0), bounds.size.height)),
                hsla(editor.right_margin),
            ));
        }
        let indent_of = |line: usize| {
            buffer
                .line_text(line)
                .ok()
                .and_then(|text| indent_columns(&text, tab_width))
        };
        for row_index in visible_rows.clone() {
            // A row shows a whole line or, with soft wrap, a part of it.
            let span = rows.span(buffer, row_index);
            let line = span.line;
            let top = row_top(row_index);
            let Ok(full_range) = buffer.line_range(line) else {
                continue;
            };
            let text = row_text(buffer, span);
            let line_range = full_range.start + span.start..full_range.start + span.end;
            let first_row = span.start == 0;
            // The offset behind the row still belongs to it only at the end of the line.
            let past_end = usize::from(span.last);
            let on_caret = line == caret_line;
            let row = Bounds::new(
                point(bounds.left() + px(gutter_width), top),
                size(px(text_width + TEXT_LEFT_PADDING), px(line_height)),
            );
            if row_index == caret_row && primary.is_empty() {
                under_text.push(fill(row, hsla(editor.caret_row)));
            }
            if let Some(tint) = view.tint_of(line) {
                under_text.push(fill(row, tint));
            }
            if first_row && view.execution_line() == Some(line) {
                under_text.push(fill(row, hsla(editor.execution_line)));
            } else if first_row && view.has_breakpoint(line) {
                under_text.push(fill(row, hsla(editor.breakpoint_line)));
            }
            if appearance.show_indent_guides && first_row {
                let indent = indent_columns(&text, tab_width).unwrap_or_else(|| {
                    // The nearest lines with text, within a screen.
                    let above = (line.saturating_sub(100)..line).rev().find_map(indent_of);
                    let below = (line + 1..(line + 100).min(total_lines)).find_map(indent_of);
                    blank_indent(above, below)
                });
                for column in guide_columns(indent, view.indent_size()) {
                    let x = text_origin_x + px(column as f32 * char_width);
                    under_text.push(fill(
                        Bounds::new(point(x, top), size(px(1.0), px(line_height))),
                        hsla(editor.indent_guide),
                    ));
                }
            }
            // The bracket pair at the caret.
            if let Some((open, close)) = view.matched_braces() {
                for at in [open, close] {
                    if (line_range.start..line_range.end).contains(&at) {
                        let column = visual_column(&text, at - line_range.start, tab_width);
                        let x = text_origin_x + px(column as f32 * char_width);
                        under_text.push(fill(
                            Bounds::new(point(x, top), size(px(char_width), px(line_height))),
                            hsla(editor.matched_brace),
                        ));
                    }
                }
            }
            if appearance.show_whitespaces {
                for (column, width, tab) in whitespace(&text, tab_width) {
                    if column + width < first_visual || column > first_visual + cells {
                        continue;
                    }
                    let x = column as f32 * char_width;
                    let (left, wide) = if tab {
                        (x + 2.0, width as f32 * char_width - 4.0)
                    } else {
                        (x + char_width / 2.0 - 1.0, 2.0)
                    };
                    under_text.push(fill(
                        Bounds::new(
                            point(text_origin_x + px(left), top + px(line_height / 2.0)),
                            size(px(wide), px(if tab { 1.0 } else { 2.0 })),
                        ),
                        hsla(editor.whitespace),
                    ));
                }
            }
            // Matches of a search.
            let len = line_range.end - line_range.start;
            for found in view.matches_in(&line_range) {
                let from = found.start.max(line_range.start) - line_range.start;
                let to = found
                    .end
                    .min(line_range.end)
                    .saturating_sub(line_range.start);
                let v0 = visual_column(&text, from.min(len), tab_width);
                let v1 = visual_column(&text, to.min(len), tab_width);
                let x0 = text_origin_x + px(v0 as f32 * char_width);
                let x1 = text_origin_x + px(v1 as f32 * char_width);
                under_text.push(fill(
                    Bounds::new(point(x0, top), size(x1 - x0, px(line_height))),
                    hsla(editor.search_match),
                ));
            }
            // The places of a symbol (`Highlight Usages in File`).
            let len = line_range.end - line_range.start;
            for found in view.usage_highlights() {
                if found.start > line_range.end || found.end <= line_range.start {
                    continue;
                }
                let from = found.start.max(line_range.start) - line_range.start;
                let to = found
                    .end
                    .min(line_range.end)
                    .saturating_sub(line_range.start);
                let v0 = visual_column(&text, from.min(len), tab_width);
                let v1 = visual_column(&text, to.min(len), tab_width);
                let x0 = text_origin_x + px(v0 as f32 * char_width);
                let x1 = text_origin_x + px(v1 as f32 * char_width);
                under_text.push(fill(
                    Bounds::new(point(x0, top), size(x1 - x0, px(line_height))),
                    hsla(editor.usage_highlight),
                ));
            }
            // Selections.
            for selection in document.selections().iter().filter(|s| !s.is_empty()) {
                if selection.start() > line_range.end || selection.end() <= line_range.start {
                    continue;
                }
                let len = line_range.end - line_range.start;
                let from = selection.start().max(line_range.start) - line_range.start;
                let to = selection.end().min(line_range.end + past_end) - line_range.start;
                let v0 = visual_column(&text, from, tab_width);
                let v1 = visual_column(&text, to.min(len), tab_width) + usize::from(to > len);
                let x0 = text_origin_x + px(v0 as f32 * char_width);
                let x1 = text_origin_x + px(v1 as f32 * char_width);
                under_text.push(fill(
                    Bounds::new(point(x0, top), size(x1 - x0, px(line_height))),
                    hsla(editor.selection_background),
                ));
            }
            // Syntax errors and problems of the language server are underlined; a missing token
            // gets a short line.
            let underlined = view
                .syntax_errors()
                .iter()
                .map(|range| (range, editor.error))
                .chain(view.problems().iter().filter_map(|problem| {
                    let color = match problem.severity {
                        phpr_lsp::Severity::Error => editor.error,
                        phpr_lsp::Severity::Warning => editor.warning,
                        phpr_lsp::Severity::Information => editor.weak_warning,
                        phpr_lsp::Severity::Hint => return None,
                    };
                    Some((&problem.range, color))
                }));
            for (error, error_color) in underlined {
                let end = error.end.max(error.start + 1);
                if error.start > line_range.end || end <= line_range.start {
                    continue;
                }
                let from = error.start.max(line_range.start) - line_range.start;
                let to = end.min(line_range.end + past_end) - line_range.start;
                let len = line_range.end - line_range.start;
                let v0 = visual_column(&text, from.min(len), tab_width);
                let v1 = visual_column(&text, to.min(len), tab_width).max(v0 + 1);
                under_text.push(fill(
                    Bounds::new(
                        point(
                            text_origin_x + px(v0 as f32 * char_width),
                            top + px(line_height - 2.0),
                        ),
                        size(px((v1 - v0) as f32 * char_width), px(1.0)),
                    ),
                    hsla(error_color),
                ));
            }
            // Text composed by the input method is underlined.
            if let Some(marked) = marked
                .as_ref()
                .filter(|m| m.start < line_range.end + 1 && m.end > line_range.start)
            {
                let from = marked.start.max(line_range.start) - line_range.start;
                let to = (marked.end.min(line_range.end) - line_range.start).max(from);
                let v0 = visual_column(&text, from, tab_width);
                let v1 = visual_column(&text, to, tab_width);
                under_text.push(fill(
                    Bounds::new(
                        point(
                            text_origin_x + px(v0 as f32 * char_width),
                            top + px(line_height - 3.0),
                        ),
                        size(px((v1 - v0) as f32 * char_width), px(1.0)),
                    ),
                    foreground,
                ));
            }
            // Text.
            let slice = slice_line(&text, first_visual, cells, tab_width);
            if !slice.text.is_empty() {
                // The colors are byte ranges of the whole line.
                let full = buffer.line_text(line).unwrap_or_default();
                let from = full
                    .char_indices()
                    .nth(span.start)
                    .map_or(full.len(), |(at, _)| at);
                let highlights: Vec<_> = view
                    .line_highlights(line)
                    .into_iter()
                    .filter(|(range, _)| range.end > from && range.start < from + text.len())
                    .map(|(range, style)| {
                        let range = range.start.saturating_sub(from)..range.end - from;
                        (range.start..range.end.min(text.len()), style)
                    })
                    .collect();
                // Light text on the blue line; with the editor's own color the syntax colors stay.
                let on_execution_line = view.execution_line() == Some(line)
                    && editor.execution_text != editor.foreground;
                let (highlights, foreground) = if on_execution_line {
                    (Vec::new(), hsla(editor.execution_text))
                } else {
                    (highlights, foreground)
                };
                let runs = build_runs(&slice, &highlights, &font, foreground);
                let shaped = window.text_system().shape_line(
                    SharedString::from(slice.text.clone()),
                    font_size,
                    &runs,
                    None,
                );
                let x = text_origin_x + px(slice.first_visual as f32 * char_width);
                lines.push((point(x, top), shaped));
            }
            if let Some(hunk) = view.hunk_at(line).and_then(|i| view.hunks().get(i)) {
                let x = bounds.left() + px(change_marker_zone(gutter_width).start + 1.0);
                let mark = match hunk.kind() {
                    // A short mark where lines are gone, above the line behind them.
                    ChangeKind::Deleted if first_row => Some((
                        top,
                        px(4.0),
                        CHANGE_MARKER_WIDTH + 3.0,
                        editor.deleted_lines,
                    )),
                    ChangeKind::Deleted => None,
                    _ if view.only_whitespace_changed(line) => Some((
                        top,
                        px(line_height),
                        CHANGE_MARKER_WIDTH,
                        editor.whitespace_lines,
                    )),
                    ChangeKind::Added => Some((
                        top,
                        px(line_height),
                        CHANGE_MARKER_WIDTH,
                        editor.added_lines,
                    )),
                    ChangeKind::Modified => Some((
                        top,
                        px(line_height),
                        CHANGE_MARKER_WIDTH,
                        editor.modified_lines,
                    )),
                };
                if let Some((y, height, width, shade)) = mark {
                    under_gutter.push(fill(
                        Bounds::new(point(x, y), size(px(width), height)),
                        hsla(shade),
                    ));
                }
            }
            if first_row && view.has_breakpoint(line) {
                let mut dot = fill(
                    Bounds::new(
                        point(
                            bounds.left() + px(2.0),
                            top + px((line_height - BREAKPOINT_SIZE) / 2.0),
                        ),
                        size(px(BREAKPOINT_SIZE), px(BREAKPOINT_SIZE)),
                    ),
                    hsla(editor.breakpoint),
                );
                dot.corner_radii = px(BREAKPOINT_SIZE / 2.0).into();
                under_gutter.push(dot);
            }
            // The run icon of a test; a breakpoint on the line is drawn instead.
            if first_row && view.test_mark_at(line).is_some() && !view.has_breakpoint(line) {
                run_icons.push(point(
                    bounds.left() + px(3.0),
                    top + px((line_height - RUN_ICON_HEIGHT) / 2.0),
                ));
            }
            if first_row && view.is_bookmarked(line) {
                under_gutter.push(fill(
                    Bounds::new(
                        point(bounds.left() + px(2.0), top + px(4.0)),
                        size(px(5.0), px(line_height - 8.0)),
                    ),
                    hsla(editor.caret),
                ));
            }
            // The placeholder behind a folded header and the mark in the gutter.
            let folded = folds.is_folded(line);
            if first_row && (folded || view.region_at(line).is_some()) {
                let mark = if folded { "+" } else { "-" };
                let shaped = shape(window, mark, editor.line_numbers);
                let x = bounds.left() + px(text_left - FOLD_MARK_OFFSET);
                gutter_lines.push((point(x, top), shaped));
            }
            if folded && span.last {
                let end = visual_column(&text, text.chars().count(), tab_width);
                let shaped = shape(window, "...", editor.line_numbers);
                let x = text_origin_x + px((end + 1) as f32 * char_width);
                lines.push((point(x, top), shaped));
            }
            // Who wrote the line.
            if first_row
                && annotation_width > 0.0
                && let Some(label) = view.annotation_label(line).filter(|l| !l.is_empty())
            {
                let run = TextRun {
                    len: label.len(),
                    font: font.clone(),
                    color: hsla(editor.line_numbers),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(
                    SharedString::from(label),
                    font_size,
                    &[run],
                    None,
                );
                gutter_lines.push((point(bounds.left() + px(8.0), top), shaped));
            }
            // Line number.
            if !appearance.show_line_numbers || !first_row {
                continue;
            }
            let number = (line + 1).to_string();
            let number_color = if on_caret {
                editor.line_numbers_caret_row
            } else {
                editor.line_numbers
            };
            let width = number.len() as f32 * char_width;
            let run = TextRun {
                len: number.len(),
                font: font.clone(),
                color: hsla(number_color),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = window.text_system().shape_line(
                SharedString::from(number),
                font_size,
                &[run],
                None,
            );
            let x = bounds.left() + px(gutter_width - GUTTER_PADDING - width);
            gutter_lines.push((point(x, top), shaped));
        }

        // Carets.
        let mut carets = Vec::new();
        if view.caret_is_visible() {
            for selection in document.selections().iter() {
                let Ok(position) = buffer.offset_to_position(selection.head) else {
                    continue;
                };
                if folds.is_hidden(position.line) {
                    continue;
                }
                let (row, column) = view.row_and_column(position);
                if !visible_rows.contains(&row) {
                    continue;
                }
                carets.push(fill(
                    Bounds::new(
                        point(text_origin_x + px(column as f32 * char_width), row_top(row)),
                        size(px(CARET_WIDTH), px(line_height)),
                    ),
                    hsla(editor.caret),
                ));
            }
        }

        let stripe = view
            .stripe_marks()
            .into_iter()
            .map(|mark| {
                let y = view.stripe_y(mark.line, view_height - 3.0);
                let color = match mark.severity {
                    Some(phpr_lsp::Severity::Error) => editor.error,
                    Some(phpr_lsp::Severity::Warning) => editor.warning,
                    Some(_) => editor.weak_warning,
                    None if mark.error => editor.error,
                    None => editor.search_match,
                };
                fill(
                    Bounds::new(
                        point(bounds.right() - px(STRIPE_WIDTH), bounds.top() + px(y)),
                        size(px(STRIPE_WIDTH), px(3.0)),
                    ),
                    hsla(color),
                )
            })
            .collect();

        // Scrollbar thumb.
        let max_top = Scroll::max_top(total_rows, line_height);
        let scrollbar = (max_top > 0.0).then(|| {
            let (y, thumb) = scrollbar_thumb(view_height, max_top, scroll_top);
            fill(
                Bounds::new(
                    point(
                        bounds.right() - px(SCROLLBAR_WIDTH + 2.0),
                        bounds.top() + px(y),
                    ),
                    size(px(SCROLLBAR_WIDTH), px(thumb)),
                ),
                Hsla {
                    a: 0.35,
                    ..hsla(editor.foreground)
                },
            )
        });

        PrepaintState {
            background: fill(bounds, hsla(editor.background)),
            gutter_background: fill(
                Bounds::new(bounds.origin, size(px(gutter_width), bounds.size.height)),
                hsla(editor.gutter_background),
            ),
            text_bounds: Bounds::new(
                point(bounds.left() + px(gutter_width), bounds.top()),
                size(px(view_width - gutter_width), bounds.size.height),
            ),
            under_text,
            lines,
            carets,
            gutter_lines,
            marks: under_gutter,
            run_icons,
            stripe,
            scrollbar,
            line_height: px(line_height),
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );
        window.paint_quad(prepaint.background.clone());
        window.paint_quad(prepaint.gutter_background.clone());
        for quad in prepaint.marks.drain(..) {
            window.paint_quad(quad);
        }
        for corner in prepaint.run_icons.drain(..) {
            let mut triangle = PathBuilder::fill();
            triangle.move_to(corner);
            triangle.line_to(point(
                corner.x + px(RUN_ICON_WIDTH),
                corner.y + px(RUN_ICON_HEIGHT / 2.0),
            ));
            triangle.line_to(point(corner.x, corner.y + px(RUN_ICON_HEIGHT)));
            triangle.close();
            if let Ok(path) = triangle.build() {
                window.paint_path(path, rgba(RUN_ICON_COLOR));
            }
        }
        let line_height = prepaint.line_height;
        let text_mask = ContentMask {
            bounds: prepaint.text_bounds,
        };
        window.with_content_mask(Some(text_mask), |window| {
            for quad in prepaint.under_text.drain(..) {
                window.paint_quad(quad);
            }
            for (origin, line) in prepaint.lines.drain(..) {
                if let Err(err) = line.paint(origin, line_height, TextAlign::Left, None, window, cx)
                {
                    tracing::warn!(%err, "failed to paint a line");
                }
            }
            if focus.is_focused(window) {
                for quad in prepaint.carets.drain(..) {
                    window.paint_quad(quad);
                }
            }
        });
        for (origin, line) in prepaint.gutter_lines.drain(..) {
            if let Err(err) = line.paint(origin, line_height, TextAlign::Left, None, window, cx) {
                tracing::warn!(%err, "failed to paint a line number");
            }
        }
        if let Some(thumb) = prepaint.scrollbar.take() {
            window.paint_quad(thumb);
        }
        for quad in prepaint.stripe.drain(..) {
            window.paint_quad(quad);
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::gpui::font;
    use phpr_syntax::Rgb;

    use super::*;

    #[test]
    fn the_scrollbar_thumb_never_panics_and_stays_inside_the_view() {
        // The first layout can be shorter than the smallest thumb, or not a number at all.
        for view in [14.0, 0.0, 1.0, f32::NAN, f32::INFINITY, -5.0] {
            for (max_top, top) in [(100.0, 50.0), (100.0, f32::NAN), (f32::NAN, 0.0)] {
                let (y, height) = scrollbar_thumb(view, max_top, top);
                assert!(
                    y.is_finite() && height.is_finite(),
                    "{view} {max_top} {top}"
                );
                let view = if view.is_finite() { view.max(0.0) } else { 0.0 };
                assert!(y >= 0.0 && height >= 0.0 && y + height <= view + 0.001);
            }
        }
        // A small view gets a thumb as high as the view.
        assert_eq!(scrollbar_thumb(14.0, 100.0, 50.0), (0.0, 14.0));
        // The usual case: a long document has the smallest thumb, and the position follows.
        let (y, height) = scrollbar_thumb(600.0, 100_000.0, 50_000.0);
        assert_eq!(height, 24.0);
        assert!((y - 288.0).abs() < 0.01, "{y}");
        // A document a little longer than the view has a long thumb at the end.
        let (y, height) = scrollbar_thumb(600.0, 300.0, 300.0);
        assert!((height - 400.0).abs() < 0.01 && (y - 200.0).abs() < 0.01);
    }

    fn style(bold: bool) -> TextStyle {
        TextStyle {
            foreground: Rgb::from_hex(0xCC7832),
            bold,
            italic: false,
        }
    }

    fn lens(runs: &[TextRun]) -> Vec<usize> {
        runs.iter().map(|run| run.len).collect()
    }

    #[test]
    fn runs_cover_the_whole_expanded_text() {
        let slice = slice_line("\tab cd", 0, 20, 4);
        let runs = build_runs(
            &slice,
            &[(1..3, style(true))],
            &font("JetBrains Mono"),
            Hsla::default(),
        );
        // Four cells for the tab, the highlighted "ab", then " cd".
        assert_eq!(lens(&runs), vec![4, 2, 3]);
        assert_eq!(lens(&runs).iter().sum::<usize>(), slice.text.len());
        assert_eq!(runs[1].font.weight, FontWeight::BOLD);
        assert_eq!(runs[0].font.weight, FontWeight::NORMAL);
    }

    #[test]
    fn runs_follow_the_clipped_window() {
        // Highlight "bcd" (bytes 1..4) of "abcdef"; the window shows "cdef".
        let slice = slice_line("abcdef", 2, 10, 4);
        let runs = build_runs(
            &slice,
            &[(1..4, style(false))],
            &font("JetBrains Mono"),
            Hsla::default(),
        );
        assert_eq!(lens(&runs), vec![2, 2]);
    }

    #[test]
    fn plain_and_empty_slices() {
        let slice = slice_line("plain", 0, 10, 4);
        assert_eq!(
            lens(&build_runs(
                &slice,
                &[],
                &font("JetBrains Mono"),
                Hsla::default()
            )),
            vec![5]
        );
        let empty = slice_line("", 0, 10, 4);
        assert!(build_runs(&empty, &[], &font("JetBrains Mono"), Hsla::default()).is_empty());
    }
}
