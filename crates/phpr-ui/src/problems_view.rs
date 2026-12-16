//! The content of the Problems tool window: the problems of the language server for the current
//! file and for the project (`docs/parity/problems.md`).

use std::ops::Range;
use std::path::PathBuf;

use gpui_kit::gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Render, ScrollStrategy,
    SharedString, Styled, UniformListScrollHandle, Window, div, px, uniform_list,
};
use phpr_lsp::Severity;

use crate::metrics;
use crate::theme::{Color, Theme};
use crate::window::color;

/// The tabs of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProblemsTab {
    /// The problems of the file in the editor.
    CurrentFile,
    /// The problems of the files of the project.
    Project,
}

/// What the view asks the window to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProblemsEvent {
    /// Go to a problem (Enter or double click).
    Open {
        /// The file.
        path: PathBuf,
        /// The 1-based line.
        line: usize,
        /// The 1-based column.
        column: usize,
    },
    /// Another tab was chosen.
    TabChanged(ProblemsTab),
}

/// One problem as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProblemItem {
    /// The 1-based line.
    pub(crate) line: usize,
    /// The 1-based column.
    pub(crate) column: usize,
    /// How serious it is.
    pub(crate) severity: Severity,
    /// The message with its code.
    pub(crate) message: String,
}

/// The problems of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileProblems {
    /// The file.
    pub(crate) path: PathBuf,
    /// The path as shown (relative to the project).
    pub(crate) display: String,
    /// The problems, by position.
    pub(crate) items: Vec<ProblemItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    File(usize),
    Problem(usize, usize),
}

/// The Problems view.
pub(crate) struct ProblemsView {
    theme: Theme,
    tab: ProblemsTab,
    /// The file of the editor and its problems.
    current: Option<FileProblems>,
    project: Vec<FileProblems>,
    /// What the project tab says while it has no list (`None` once the list is there).
    project_note: Option<String>,
    rows: Vec<Row>,
    selected: usize,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<ProblemsEvent> for ProblemsView {}

impl Focusable for ProblemsView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// `1 error` / `3 errors`.
fn counted(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

impl ProblemsView {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Self>) -> ProblemsView {
        ProblemsView {
            theme,
            tab: ProblemsTab::CurrentFile,
            current: None,
            project: Vec::new(),
            project_note: Some("Choose this tab to check the project".to_owned()),
            rows: Vec::new(),
            selected: 0,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// The tab that is shown.
    pub(crate) fn tab(&self) -> ProblemsTab {
        self.tab
    }

    /// The titles of the rows, for tests.
    #[cfg(test)]
    pub(crate) fn texts(&self) -> Vec<String> {
        self.rows
            .iter()
            .map(|row| match *row {
                Row::File(file) => self.files()[file].display.clone(),
                Row::Problem(file, item) => self.files()[file].items[item].message.clone(),
            })
            .collect()
    }

    fn files(&self) -> &[FileProblems] {
        match self.tab {
            ProblemsTab::CurrentFile => self.current.as_slice(),
            ProblemsTab::Project => &self.project,
        }
    }

    /// Sets the file of the editor and its problems; `None` if no file is open.
    pub(crate) fn set_current(&mut self, file: Option<FileProblems>, cx: &mut Context<Self>) {
        if self.current != file {
            self.current = file;
            self.rebuild();
            cx.notify();
        }
    }

    /// Sets the problems of the project.
    pub(crate) fn set_project(&mut self, files: Vec<FileProblems>, cx: &mut Context<Self>) {
        self.project = files;
        self.project_note = None;
        self.rebuild();
        cx.notify();
    }

    /// Says why the project has no list (no server, the request failed).
    pub(crate) fn set_project_note(&mut self, note: String, cx: &mut Context<Self>) {
        self.project.clear();
        self.project_note = Some(note);
        self.rebuild();
        cx.notify();
    }

    pub(crate) fn choose_tab(&mut self, tab: ProblemsTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.selected = 0;
            self.rebuild();
            cx.emit(ProblemsEvent::TabChanged(tab));
            cx.notify();
        }
    }

    fn rebuild(&mut self) {
        let project = self.tab == ProblemsTab::Project;
        let mut rows = Vec::new();
        for (file, found) in self.files().iter().enumerate() {
            if project {
                rows.push(Row::File(file));
            }
            rows.extend((0..found.items.len()).map(|item| Row::Problem(file, item)));
        }
        self.rows = rows;
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
    }

    fn count(&self, severity: Severity) -> usize {
        self.files()
            .iter()
            .flat_map(|file| &file.items)
            .filter(|item| item.severity == severity)
            .count()
    }

    fn status(&self) -> String {
        if self.tab == ProblemsTab::Project
            && let Some(note) = &self.project_note
        {
            return note.clone();
        }
        let (errors, warnings) = (self.count(Severity::Error), self.count(Severity::Warning));
        match (self.tab, errors + warnings) {
            (ProblemsTab::CurrentFile, _) if self.current.is_none() => "No file is open".to_owned(),
            (_, 0) => "No problems found".to_owned(),
            _ => format!(
                "{}, {}",
                counted(errors, "error"),
                counted(warnings, "warning")
            ),
        }
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.rows.len() {
            self.selected = index;
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        let (file, item) = match self.rows.get(index).copied() {
            Some(Row::File(file)) => (file, 0),
            Some(Row::Problem(file, item)) => (file, item),
            None => return,
        };
        let Some(found) = self.files().get(file) else {
            return;
        };
        let (line, column) = found
            .items
            .get(item)
            .map_or((1, 1), |item| (item.line, item.column));
        cx.emit(ProblemsEvent::Open {
            path: found.path.clone(),
            line,
            column,
        });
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

    fn severity_color(&self, severity: Severity) -> Color {
        match severity {
            Severity::Error => self.theme.editor.error,
            Severity::Warning => self.theme.editor.warning,
            Severity::Information | Severity::Hint => self.theme.editor.weak_warning,
        }
    }

    fn render_row(&self, index: usize, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let Some(row) = self.rows.get(index).copied() else {
            return div().into_any_element();
        };
        let mut element = div()
            .id(SharedString::from(format!("problem-row-{index}")))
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
            Row::File(file) => {
                let found = &self.files()[file];
                element.pl(px(8.0)).child(found.display.clone()).child(
                    div()
                        .text_color(color(ui.menu_disabled_foreground))
                        .child(counted(found.items.len(), "problem")),
                )
            }
            Row::Problem(file, item) => {
                let found = &self.files()[file].items[item];
                let indent = if self.tab == ProblemsTab::Project {
                    28.0
                } else {
                    12.0
                };
                element
                    .pl(px(indent))
                    .child(
                        div()
                            .flex_none()
                            .size(px(8.0))
                            .rounded(px(4.0))
                            .bg(color(self.severity_color(found.severity))),
                    )
                    .child(found.message.clone())
                    .child(
                        div()
                            .text_color(color(ui.menu_disabled_foreground))
                            .child(format!("{}:{}", found.line, found.column)),
                    )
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

    fn tab_button(&self, tab: ProblemsTab, title: &str, cx: &mut Context<Self>) -> AnyElement {
        let mut button = div()
            .id(SharedString::from(title.to_owned()))
            .px(px(10.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                    this.choose_tab(tab, cx);
                }),
            )
            .child(title.to_owned());
        if self.tab == tab {
            button = button.bg(color(self.theme.ui.pressed_background));
        }
        button.into_any_element()
    }
}

impl Render for ProblemsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.theme.ui.clone();
        let focused = self.focus.contains_focused(window, cx);
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .flex_none()
            .h(px(28.0))
            .px(px(8.0))
            .child(self.tab_button(ProblemsTab::CurrentFile, "Current File", cx))
            .child(self.tab_button(ProblemsTab::Project, "Project Errors", cx))
            .child(
                div()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(self.status()),
            );
        let count = self.rows.len();
        div()
            .id("problems-view")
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
                        "problem-rows",
                        count,
                        cx.processor(
                            move |this: &mut ProblemsView, range: Range<usize>, _window, cx| {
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
