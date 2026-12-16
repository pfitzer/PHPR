//! The content of the Find tool window: results of a project-wide search, grouped by file.

use std::ops::Range;
use std::path::PathBuf;

use gpui_kit::gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, HighlightStyle,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    Render, ScrollStrategy, SharedString, Styled, StyledText, UniformListScrollHandle, Window, div,
    px, uniform_list,
};
use phpr_project::FileMatches;

use crate::find_dialog::FindRequest;
use crate::metrics;
use crate::theme::Theme;
use crate::window::color;

/// What the results view asks the window to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FindViewEvent {
    /// Open a match (Enter or double click).
    Open {
        /// The file.
        path: PathBuf,
        /// The 1-based line.
        line: usize,
        /// The 1-based column.
        column: usize,
    },
    /// The user confirmed replacing all matches.
    ReplaceAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    File { file: usize },
    Match { file: usize, line: usize },
}

/// The results view.
pub(crate) struct FindView {
    theme: Theme,
    request: Option<FindRequest>,
    files: Vec<FileMatches>,
    rows: Vec<Row>,
    selected: usize,
    status: String,
    running: bool,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<FindViewEvent> for FindView {}

impl Focusable for FindView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FindView {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Self>) -> FindView {
        FindView {
            theme,
            request: None,
            files: Vec::new(),
            rows: Vec::new(),
            selected: 0,
            status: "Use Edit | Find in Files to search the project".to_owned(),
            running: false,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// The request whose results are shown.
    pub(crate) fn request(&self) -> Option<&FindRequest> {
        self.request.as_ref()
    }

    /// The files with matches.
    pub(crate) fn files(&self) -> &[FileMatches] {
        &self.files
    }

    /// Clears the results for a new search.
    pub(crate) fn begin(&mut self, request: FindRequest, cx: &mut Context<Self>) {
        self.status = format!("Searching for \"{}\"...", request.query.text);
        self.request = Some(request);
        self.files.clear();
        self.rows.clear();
        self.selected = 0;
        self.running = true;
        cx.notify();
    }

    /// Adds the matches of a file (kept sorted by path).
    pub(crate) fn push(&mut self, found: FileMatches, cx: &mut Context<Self>) {
        let at = self
            .files
            .partition_point(|file| file.display < found.display);
        self.files.insert(at, found);
        self.rebuild();
        self.update_status();
        cx.notify();
    }

    /// Reports the end of the search.
    pub(crate) fn finish(
        &mut self,
        searched: usize,
        truncated: bool,
        cancelled: bool,
        cx: &mut Context<Self>,
    ) {
        self.running = false;
        let matches: usize = self.files.iter().map(FileMatches::count).sum();
        self.status = if cancelled {
            format!("Search cancelled: {matches} matches so far")
        } else if matches == 0 {
            format!("No matches in {searched} files")
        } else if truncated {
            format!(
                "First {matches} matches in {} files (limit reached)",
                self.files.len()
            )
        } else {
            format!(
                "{matches} matches in {} files ({searched} searched)",
                self.files.len()
            )
        };
        cx.notify();
    }

    /// Shows the usages of a symbol (`Find Usages`) instead of the results of a search.
    pub(crate) fn show_usages(
        &mut self,
        name: &str,
        files: Vec<FileMatches>,
        cx: &mut Context<Self>,
    ) {
        let usages: usize = files.iter().map(FileMatches::count).sum();
        self.request = None;
        self.running = false;
        self.selected = 0;
        self.files = files;
        self.rebuild();
        self.status = match (usages, self.files.len()) {
            (0, _) => format!("No usages of \"{name}\" found"),
            (1, _) => format!("1 usage of \"{name}\" in 1 file"),
            (n, 1) => format!("{n} usages of \"{name}\" in 1 file"),
            (n, files) => format!("{n} usages of \"{name}\" in {files} files"),
        };
        cx.notify();
    }

    /// Shows a message instead of results (for example an invalid pattern).
    pub(crate) fn fail(&mut self, message: String, cx: &mut Context<Self>) {
        self.running = false;
        self.files.clear();
        self.rows.clear();
        self.status = message;
        cx.notify();
    }

    /// Shows a message and forgets the results (after a replacement).
    pub(crate) fn finished_with(&mut self, message: String, cx: &mut Context<Self>) {
        self.fail(message, cx);
        self.request = None;
    }

    fn update_status(&mut self) {
        let matches: usize = self.files.iter().map(FileMatches::count).sum();
        self.status = format!(
            "{matches} matches in {} files, searching...",
            self.files.len()
        );
    }

    fn rebuild(&mut self) {
        self.rows.clear();
        for (file, found) in self.files.iter().enumerate() {
            self.rows.push(Row::File { file });
            for line in 0..found.lines.len() {
                self.rows.push(Row::Match { file, line });
            }
        }
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.rows.len() {
            self.selected = index;
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index).copied() else {
            return;
        };
        let (file, line) = match row {
            Row::File { file } => (file, 0),
            Row::Match { file, line } => (file, line),
        };
        if let Some(found) = self.files.get(file)
            && let Some(first) = found.lines.get(line)
        {
            cx.emit(FindViewEvent::Open {
                path: found.path.clone(),
                line: first.line,
                column: first.column,
            });
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let m = &event.keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return false;
        }
        let last = self.rows.len().saturating_sub(1);
        match event.keystroke.key.as_str() {
            "up" => self.select(self.selected.saturating_sub(1), cx),
            "down" => self.select((self.selected + 1).min(last), cx),
            "pageup" => self.select(self.selected.saturating_sub(10), cx),
            "pagedown" => self.select((self.selected + 10).min(last), cx),
            "home" => self.select(0, cx),
            "end" => self.select(last, cx),
            "enter" => self.open(self.selected, cx),
            _ => return false,
        }
        true
    }

    fn match_text(&self, text: &str, ranges: &[Range<usize>]) -> StyledText {
        let emphasis = HighlightStyle {
            background_color: Some(color(self.theme.editor.selection_background).into()),
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        let offsets: Vec<usize> = text
            .char_indices()
            .map(|(offset, _)| offset)
            .chain(std::iter::once(text.len()))
            .collect();
        let highlights = ranges
            .iter()
            .filter_map(|range| {
                let start = *offsets.get(range.start)?;
                let end = *offsets.get(range.end)?;
                (start < end).then_some((start..end, emphasis))
            })
            .collect::<Vec<_>>();
        StyledText::new(SharedString::from(text.to_owned())).with_highlights(highlights)
    }

    fn render_row(&self, index: usize, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let Some(row) = self.rows.get(index).copied() else {
            return div().into_any_element();
        };
        let mut element = div()
            .id(SharedString::from(format!("find-row-{index}")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .h(px(metrics::TREE_ROW_HEIGHT))
            .w_full()
            .whitespace_nowrap()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.select(index, cx);
                    if event.click_count >= 2 {
                        this.open(index, cx);
                    }
                }),
            );
        element = match row {
            Row::File { file } => {
                let found = &self.files[file];
                element.pl(px(8.0)).child(found.display.clone()).child(
                    div().text_color(color(ui.menu_disabled_foreground)).child(
                        match found.count() {
                            1 => "1 match".to_owned(),
                            n => format!("{n} matches"),
                        },
                    ),
                )
            }
            Row::Match { file, line } => {
                let found = &self.files[file].lines[line];
                element
                    .pl(px(28.0))
                    .child(
                        div()
                            .w(px(48.0))
                            .flex_none()
                            .text_color(color(ui.menu_disabled_foreground))
                            .child(format!("{}:", found.line)),
                    )
                    .child(self.match_text(
                        found.text.trim_start(),
                        &shift_ranges(&found.text, &found.ranges),
                    ))
            }
        };
        if index == self.selected {
            element = if focused {
                element
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
            } else {
                element.bg(color(ui.hover_background))
            };
        }
        element.into_any_element()
    }
}

/// The ranges of a line after its leading whitespace is cut off.
fn shift_ranges(text: &str, ranges: &[Range<usize>]) -> Vec<Range<usize>> {
    let skipped = text.chars().count() - text.trim_start().chars().count();
    ranges
        .iter()
        .filter(|range| range.end > skipped)
        .map(|range| range.start.saturating_sub(skipped)..range.end - skipped)
        .collect()
}

impl Render for FindView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.theme.ui.clone();
        let focused = self.focus.contains_focused(window, cx);
        let replace_all = self
            .request
            .as_ref()
            .is_some_and(|request| request.replacement.is_some())
            && !self.running
            && !self.files.is_empty();
        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .flex_none()
            .h(px(28.0))
            .px(px(8.0))
            .text_color(color(ui.menu_disabled_foreground))
            .child(self.status.clone());
        if replace_all {
            let replacement = self
                .request
                .as_ref()
                .and_then(|request| request.replacement.clone())
                .unwrap_or_default();
            header = header.child(
                div()
                    .id("replace-all")
                    .px(px(10.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(color(ui.popup_border))
                    .text_color(color(ui.foreground))
                    .hover({
                        let hover = color(ui.hover_background);
                        move |style| style.bg(hover)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_this, _event: &MouseDownEvent, _window, cx| {
                            cx.emit(FindViewEvent::ReplaceAll);
                        }),
                    )
                    .child(format!("Replace all with \"{replacement}\"")),
            );
        }
        let count = self.rows.len();
        div()
            .id("find-view")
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
            .child(header)
            .child(
                div().flex_1().min_h(px(0.0)).child(
                    uniform_list(
                        "find-rows",
                        count,
                        cx.processor(
                            move |this: &mut FindView, range: Range<usize>, _window, cx| {
                                range
                                    .map(|index| this.render_row(index, focused, cx))
                                    .collect::<Vec<_>>()
                            },
                        ),
                    )
                    .track_scroll(&self.scroll)
                    .size_full(),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::single_range_in_vec_init, reason = "one range per case")]
    fn ranges_follow_the_trimmed_text() {
        assert_eq!(
            shift_ranges("    foo bar", &[4..7, 8..11]),
            vec![0..3, 4..7]
        );
        assert_eq!(shift_ranges("  x", &[0..1]), Vec::<Range<usize>>::new());
        assert_eq!(shift_ranges("abc", &[1..2]), vec![1..2]);
    }
}
