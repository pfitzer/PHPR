//! The SQL console of the Database tool window: an editor for SQL on top, below it the tabs
//! `Output`, the result of each statement as a grid and the `History` of the data source
//! (`docs/parity/database.md`). Statements run on a connection that stays open, off the UI thread.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::gpui::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div,
    px, rgba, uniform_list,
};
use phpr_db::{Cell, Console, Outcome, RunReport};

use crate::editor_view::EditorView;
use crate::grid::{COLUMN_WIDTH, NUMBER_WIDTH, ROW_HEIGHT, grouped, value_cell};
use crate::merge_view::ResultStyle;
use crate::metrics;
use crate::theme::Theme;
use crate::window::color;

/// How many statements the history of a data source keeps.
const HISTORY_LIMIT: usize = 200;

/// What the view tells the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConsoleEvent {
    /// The console was closed (`x`).
    Close,
    /// The history changed: the new list, newest first, for the settings.
    History(Vec<String>),
}

enum Connection {
    Connecting,
    Ready(Arc<Console>),
    Failed(String),
}

/// One tab of the lower half.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Output,
    Result(usize),
    History,
}

struct ResultTab {
    title: String,
    columns: Vec<String>,
    rows: Vec<Vec<Cell>>,
    total: u64,
    scroll: UniformListScrollHandle,
}

struct OutputLine {
    text: String,
    error: bool,
}

/// A result tab for the tests: the title, the columns, the rows and the total.
#[cfg(test)]
pub(crate) type ResultSummary = (String, Vec<String>, Vec<Vec<Cell>>, u64);

/// The SQL console.
pub(crate) struct QueryConsole {
    theme: Theme,
    focus: FocusHandle,
    editor: Entity<EditorView>,
    source_name: String,
    connection: Connection,
    running: bool,
    manual: bool,
    tab: Tab,
    output: Vec<OutputLine>,
    results: Vec<ResultTab>,
    history: Vec<String>,
}

impl EventEmitter<ConsoleEvent> for QueryConsole {}

impl Focusable for QueryConsole {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The first line of a statement, shortened, for the output and the history.
fn one_line(sql: &str) -> String {
    const WIDTH: usize = 120;
    let flat: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > WIDTH {
        let mut shortened: String = flat.chars().take(WIDTH).collect();
        shortened.push('\u{2026}');
        shortened
    } else {
        flat
    }
}

fn rows_word(count: u64) -> String {
    format!(
        "{} row{}",
        grouped(count),
        if count == 1 { "" } else { "s" }
    )
}

impl QueryConsole {
    pub(crate) fn new(
        theme: Theme,
        style: ResultStyle,
        source_name: String,
        history: Vec<String>,
        cx: &mut Context<Self>,
    ) -> QueryConsole {
        let editor_theme = theme.clone();
        let editor = cx.new(|cx| {
            let mut editor = EditorView::scratch(
                editor_theme,
                style.kind,
                "",
                PathBuf::from("console.sql"),
                style.highlight_limit,
                cx,
            );
            editor.set_code_style(style.tab_width, style.indent);
            editor.set_appearance(style.appearance, cx);
            editor
        });
        // The caret and the text change what `Run` would do; draw again.
        cx.observe(&editor, |_, _, cx| cx.notify()).detach();
        QueryConsole {
            theme,
            focus: cx.focus_handle(),
            editor,
            source_name,
            connection: Connection::Connecting,
            running: false,
            manual: false,
            tab: Tab::Output,
            output: Vec::new(),
            results: Vec::new(),
            history,
        }
    }

    /// The editor, which takes the keyboard.
    pub(crate) fn editor(&self) -> &Entity<EditorView> {
        &self.editor
    }

    /// Whether the keyboard is in the console.
    pub(crate) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
            || self
                .editor
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
    }

    /// The connection was opened or refused.
    pub(crate) fn connected(&mut self, result: Result<Console, String>, cx: &mut Context<Self>) {
        match result {
            Ok(console) => {
                self.connection = Connection::Ready(Arc::new(console));
                self.say(format!("Connected to {}", self.source_name), false);
            }
            Err(text) => {
                self.say(text.clone(), true);
                self.connection = Connection::Failed(text);
            }
        }
        cx.notify();
    }

    fn say(&mut self, text: String, error: bool) {
        self.output.push(OutputLine { text, error });
    }

    fn console(&self) -> Option<Arc<Console>> {
        match &self.connection {
            Connection::Ready(console) => Some(Arc::clone(console)),
            _ => None,
        }
    }

    // ----- what to run ----------------------------------------------------------------------

    /// The text and the caret of the editor as bytes: the whole text, the selection if there is
    /// one, and the caret.
    fn editor_state(&self, cx: &App) -> (String, Option<Range<usize>>, usize) {
        let editor = self.editor.read(cx);
        let document = editor.document();
        let buffer = document.buffer();
        let text = buffer.text();
        let selection = document.selections().primary();
        let range = selection.range();
        let selected = (range.start != range.end)
            .then(|| buffer.char_to_byte(range.start)..buffer.char_to_byte(range.end));
        (text, selected, buffer.char_to_byte(selection.head))
    }

    /// `Ctrl+Enter`: the selection, else the statement at the caret.
    pub(crate) fn run_statement(&mut self, cx: &mut Context<Self>) {
        let (text, selected, caret) = self.editor_state(cx);
        let chosen = selected
            .map(|range| text[range].to_owned())
            .or_else(|| phpr_db::statement_at(&text, caret).map(|range| text[range].to_owned()));
        match chosen {
            Some(sql) => self.run(sql, cx),
            None => self.say_now("There is no statement at the caret".to_owned(), cx),
        }
    }

    /// `Ctrl+Shift+Enter`: the selection, else everything in the console.
    pub(crate) fn run_script(&mut self, cx: &mut Context<Self>) {
        let (text, selected, _) = self.editor_state(cx);
        let sql = selected.map_or(text.clone(), |range| text[range].to_owned());
        self.run(sql, cx);
    }

    fn say_now(&mut self, text: String, cx: &mut Context<Self>) {
        self.say(text, false);
        self.tab = Tab::Output;
        cx.notify();
    }

    fn run(&mut self, sql: String, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let Some(console) = self.console() else {
            let text = match &self.connection {
                Connection::Failed(text) => format!("Not connected: {text}"),
                _ => "Still connecting".to_owned(),
            };
            self.say_now(text, cx);
            return;
        };
        let statements = phpr_db::statement_ranges(&sql);
        if statements.is_empty() {
            self.say_now("There is nothing to run".to_owned(), cx);
            return;
        }
        self.remember(&sql, &statements, cx);
        self.running = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let report = cx.background_spawn(async move { console.run(&sql) }).await;
            this.update(cx, |this, cx| this.finished(report, cx)).ok();
        })
        .detach();
    }

    /// Puts the statements at the top of the history, once each.
    fn remember(&mut self, sql: &str, statements: &[Range<usize>], cx: &mut Context<Self>) {
        for range in statements {
            let statement = sql[range.clone()].to_owned();
            self.history.retain(|known| *known != statement);
            self.history.insert(0, statement);
        }
        self.history.truncate(HISTORY_LIMIT);
        cx.emit(ConsoleEvent::History(self.history.clone()));
    }

    fn finished(&mut self, report: RunReport, cx: &mut Context<Self>) {
        self.running = false;
        self.results.clear();
        let mut shown = 0;
        for result in report.results {
            self.say(format!("> {}", one_line(&result.sql)), false);
            let millis = result.elapsed.as_millis();
            match result.outcome {
                Outcome::Affected { rows } => {
                    self.say(
                        format!("{} affected in {millis} ms", rows_word(rows)),
                        false,
                    );
                }
                Outcome::Rows {
                    columns,
                    rows,
                    total,
                } => {
                    let cut = if total > rows.len() as u64 {
                        format!(", the first {} are shown", grouped(rows.len() as u64))
                    } else {
                        String::new()
                    };
                    self.say(
                        format!("{} retrieved in {millis} ms{cut}", rows_word(total)),
                        false,
                    );
                    shown += 1;
                    self.results.push(ResultTab {
                        title: format!("Result {shown}"),
                        columns,
                        rows,
                        total,
                        scroll: UniformListScrollHandle::new(),
                    });
                }
            }
        }
        if let Some((sql, err)) = report.error {
            self.say(format!("> {}", one_line(&sql)), false);
            self.say(err.to_string(), true);
        }
        self.tab = if self.results.is_empty() {
            Tab::Output
        } else {
            Tab::Result(0)
        };
        cx.notify();
    }

    // ----- transactions and cancelling ------------------------------------------------------

    /// `Auto` or `Manual`: in the manual mode the statements form a transaction until `Commit` or
    /// `Rollback`.
    pub(crate) fn toggle_manual(&mut self, cx: &mut Context<Self>) {
        let (Some(console), false) = (self.console(), self.running) else {
            return;
        };
        let manual = !self.manual;
        self.transaction(
            cx,
            move |console| console.set_manual(manual),
            move |this| {
                this.manual = manual;
                let mode = if manual { "Manual" } else { "Auto" };
                format!("Transaction mode: {mode}")
            },
            console,
        );
    }

    pub(crate) fn commit(&mut self, cx: &mut Context<Self>) {
        if let (Some(console), true, false) = (self.console(), self.manual, self.running) {
            self.transaction(
                cx,
                |console| console.commit(),
                |_| "Committed".to_owned(),
                console,
            );
        }
    }

    pub(crate) fn rollback(&mut self, cx: &mut Context<Self>) {
        if let (Some(console), true, false) = (self.console(), self.manual, self.running) {
            self.transaction(
                cx,
                |console| console.rollback(),
                |_| "Rolled back".to_owned(),
                console,
            );
        }
    }

    fn transaction(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Console) -> Result<(), phpr_db::DbError> + Send + 'static,
        done: impl FnOnce(&mut Self) -> String + 'static,
        console: Arc<Console>,
    ) {
        self.running = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = cx.background_spawn(async move { work(&console) }).await;
            this.update(cx, |this, cx| {
                this.running = false;
                match outcome {
                    Ok(()) => {
                        let text = done(this);
                        this.say(text, false);
                    }
                    Err(err) => this.say(err.to_string(), true),
                }
                this.tab = Tab::Output;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Stops the running statement.
    pub(crate) fn cancel(&mut self, cx: &mut Context<Self>) {
        let (Some(console), true) = (self.console(), self.running) else {
            return;
        };
        self.say("Cancelling\u{2026}".to_owned(), false);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = cx.background_spawn(async move { console.cancel() }).await;
            if let Err(err) = outcome {
                this.update(cx, |this, cx| {
                    this.say(format!("Cannot cancel: {err}"), true);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    // ----- history --------------------------------------------------------------------------

    /// Adds a statement of the history at the end of the console.
    fn use_history(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(statement) = self.history.get(index).cloned() else {
            return;
        };
        self.editor.update(cx, |editor, cx| {
            let end = editor.document().buffer().text().len();
            let separator = if end == 0 { "" } else { "\n\n" };
            editor.replace_bytes(end..end, &format!("{separator}{statement};"), cx);
        });
        cx.notify();
    }

    /// `Ctrl+Alt+E`: shows the history.
    pub(crate) fn show_history(&mut self, cx: &mut Context<Self>) {
        self.tab = Tab::History;
        cx.notify();
    }

    /// The keys of the console that the editor would take otherwise. Returns whether it was one.
    pub(crate) fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let modifiers = event.keystroke.modifiers;
        if modifiers.platform {
            return false;
        }
        match (
            event.keystroke.key.as_str(),
            modifiers.control,
            modifiers.shift,
            modifiers.alt,
        ) {
            ("enter", true, false, false) => self.run_statement(cx),
            ("enter", true, true, false) => self.run_script(cx),
            ("e", true, false, true) => self.show_history(cx),
            _ => return false,
        }
        true
    }

    // ----- test access ----------------------------------------------------------------------

    /// Sets the text of the console, for the tests.
    #[cfg(test)]
    pub(crate) fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            let end = editor.document().buffer().text().len();
            editor.replace_bytes(0..end, text, cx);
        });
    }

    /// Whether the connection is open, for the tests.
    #[cfg(test)]
    pub(crate) fn is_ready(&self) -> bool {
        matches!(self.connection, Connection::Ready(_))
    }

    /// Whether a statement or a transaction command is running, for the tests.
    #[cfg(test)]
    pub(crate) fn is_running(&self) -> bool {
        self.running
    }

    /// Whether the manual mode is on, for the tests.
    #[cfg(test)]
    pub(crate) fn is_manual(&self) -> bool {
        self.manual
    }

    /// The lines of the output, errors with a `!` in front, for the tests.
    #[cfg(test)]
    pub(crate) fn output_lines(&self) -> Vec<String> {
        self.output
            .iter()
            .map(|line| {
                if line.error {
                    format!("! {}", line.text)
                } else {
                    line.text.clone()
                }
            })
            .collect()
    }

    /// The tabs of the results as `(title, columns, rows, total)`, for the tests.
    #[cfg(test)]
    pub(crate) fn result_tabs(&self) -> Vec<ResultSummary> {
        self.results
            .iter()
            .map(|tab| {
                (
                    tab.title.clone(),
                    tab.columns.clone(),
                    tab.rows.clone(),
                    tab.total,
                )
            })
            .collect()
    }

    /// The history, newest first, for the tests.
    #[cfg(test)]
    pub(crate) fn history(&self) -> &[String] {
        &self.history
    }

    /// Adds the statement of the history to the console, for the tests.
    #[cfg(test)]
    pub(crate) fn use_history_for_test(&mut self, index: usize, cx: &mut Context<Self>) {
        self.use_history(index, cx);
    }

    /// The text of the console, for the tests.
    #[cfg(test)]
    pub(crate) fn text(&self, cx: &App) -> String {
        self.editor.read(cx).document().buffer().text()
    }

    // ----- drawing --------------------------------------------------------------------------

    fn button(
        &self,
        id: &'static str,
        label: &str,
        enabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let mut button = div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .h(px(22.0))
            .min_w(px(22.0))
            .px(px(6.0))
            .rounded(px(4.0))
            .child(SharedString::from(label.to_owned()));
        if enabled {
            button = button.hover(move |style| style.bg(hover)).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                    action(this, cx);
                }),
            );
        } else {
            button = button.text_color(color(ui.menu_disabled_foreground));
        }
        button.into_any_element()
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let ready = matches!(self.connection, Connection::Ready(_));
        let idle = ready && !self.running;
        let separator = || {
            div()
                .w(px(1.0))
                .h(px(16.0))
                .mx(px(4.0))
                .bg(color(self.theme.ui.popup_border))
        };
        let mode = if self.manual {
            "Tx: Manual"
        } else {
            "Tx: Auto"
        };
        div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .h(px(30.0))
            .px(px(6.0))
            .gap(px(2.0))
            .child(self.button("console-run", "Execute", idle, cx, |this, cx| {
                this.run_statement(cx);
            }))
            .child(
                self.button("console-cancel", "Cancel", self.running, cx, |this, cx| {
                    this.cancel(cx);
                }),
            )
            .child(separator())
            .child(self.button("console-mode", mode, idle, cx, |this, cx| {
                this.toggle_manual(cx);
            }))
            .child(self.button(
                "console-commit",
                "Commit",
                idle && self.manual,
                cx,
                |this, cx| this.commit(cx),
            ))
            .child(self.button(
                "console-rollback",
                "Rollback",
                idle && self.manual,
                cx,
                |this, cx| this.rollback(cx),
            ))
            .child(separator())
            .child(
                self.button("console-history", "History", true, cx, |this, cx| {
                    this.show_history(cx);
                }),
            )
            .child(div().flex_1())
            .child(
                div()
                    .px(px(6.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(SharedString::from(format!("{} console", self.source_name))),
            )
            .child(self.button("console-close", "\u{00d7}", true, cx, |_, cx| {
                cx.emit(ConsoleEvent::Close);
            }))
            .into_any_element()
    }

    fn tab_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let mut tabs = vec![(Tab::Output, "Output".to_owned())];
        for (index, result) in self.results.iter().enumerate() {
            tabs.push((Tab::Result(index), result.title.clone()));
        }
        tabs.push((Tab::History, "History".to_owned()));
        let mut strip = div()
            .flex()
            .flex_row()
            .flex_none()
            .items_end()
            .h(px(26.0))
            .px(px(6.0))
            .gap(px(4.0))
            .border_b_1()
            .border_color(color(ui.popup_border));
        for (tab, title) in tabs {
            let active = self.tab == tab;
            let mut label = div()
                .id(SharedString::from(format!("console-tab-{title}")))
                .px(px(8.0))
                .h_full()
                .flex()
                .items_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                        this.tab = tab;
                        cx.notify();
                    }),
                )
                .child(SharedString::from(title));
            label = if active {
                label
                    .border_b_2()
                    .border_color(rgba(ui.tab_selected_underline.to_rgba_u32()))
            } else {
                label.text_color(color(ui.menu_disabled_foreground))
            };
            strip = strip.child(label);
        }
        strip.into_any_element()
    }

    fn output_view(&self) -> AnyElement {
        let ui = &self.theme.ui;
        let mut lines = div()
            .id("console-output")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .px(px(8.0))
            .py(px(4.0))
            .font_family("JetBrains Mono");
        for line in &self.output {
            lines = lines.child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_color(if line.error {
                        color(self.theme.editor.console_error)
                    } else if line.text.starts_with('>') {
                        color(ui.tree_foreground)
                    } else {
                        color(ui.menu_disabled_foreground)
                    })
                    .child(SharedString::from(line.text.clone())),
            );
        }
        lines.into_any_element()
    }

    fn history_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let mut list = div()
            .id("console-history-list")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .py(px(2.0));
        if self.history.is_empty() {
            list = list.child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("The statements you run are listed here"),
            );
        }
        let hover = color(ui.hover_background);
        for (index, statement) in self.history.iter().enumerate() {
            list = list.child(
                div()
                    .id(SharedString::from(format!("console-history-{index}")))
                    .flex_none()
                    .h(px(metrics::TREE_ROW_HEIGHT))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .font_family("JetBrains Mono")
                    .hover(move |style| style.bg(hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                            this.use_history(index, cx);
                        }),
                    )
                    .child(SharedString::from(one_line(statement))),
            );
        }
        list.into_any_element()
    }

    fn result_view(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let Some(result) = self.results.get(index) else {
            return div().flex_1().into_any_element();
        };
        let width = NUMBER_WIDTH + COLUMN_WIDTH * result.columns.len() as f32;
        let mut header = div()
            .flex()
            .flex_row()
            .flex_none()
            .h(px(ROW_HEIGHT + 2.0))
            .border_b_1()
            .border_color(color(ui.popup_border))
            .child(div().w(px(NUMBER_WIDTH)).flex_none());
        for name in &result.columns {
            header = header.child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .w(px(COLUMN_WIDTH))
                    .h_full()
                    .px(px(6.0))
                    .border_l_1()
                    .border_color(color(ui.popup_border))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(SharedString::from(name.clone())),
            );
        }
        let list = uniform_list(
            SharedString::from(format!("console-rows-{index}")),
            result.rows.len(),
            cx.processor(
                move |this: &mut QueryConsole, range: Range<usize>, _, _cx| {
                    range
                        .map(|row| this.result_row(index, row))
                        .collect::<Vec<_>>()
                },
            ),
        )
        .track_scroll(&result.scroll)
        .flex_1();
        let cut = if result.total > result.rows.len() as u64 {
            format!(
                "{} rows, the first {} are shown",
                grouped(result.total),
                grouped(result.rows.len() as u64)
            )
        } else {
            rows_word(result.total)
        };
        div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .id(SharedString::from(format!("console-grid-{index}")))
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_x_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .h_full()
                            .w(px(width.max(1.0)))
                            .min_w_full()
                            .child(header)
                            .child(list),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(8.0))
                    .h(px(metrics::TREE_ROW_HEIGHT))
                    .flex()
                    .items_center()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(SharedString::from(cut)),
            )
            .into_any_element()
    }

    fn result_row(&self, tab: usize, row: usize) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let Some(cells) = self
            .results
            .get(tab)
            .and_then(|result| result.rows.get(row))
        else {
            return div().into_any_element();
        };
        let mut line = div()
            .flex()
            .flex_row()
            .flex_none()
            .h(px(ROW_HEIGHT))
            .w_full()
            .child(
                div()
                    .flex_none()
                    .w(px(NUMBER_WIDTH))
                    .px(px(6.0))
                    .flex()
                    .justify_end()
                    .text_color(muted)
                    .child(SharedString::from(grouped(row as u64 + 1))),
            );
        for cell in cells {
            let frame = div()
                .flex_none()
                .w(px(COLUMN_WIDTH))
                .h_full()
                .px(px(6.0))
                .flex()
                .items_center()
                .border_l_1()
                .border_color(color(ui.popup_border))
                .overflow_hidden()
                .whitespace_nowrap();
            line = line.child(value_cell(frame, muted, Some(cell)));
        }
        line.into_any_element()
    }
}

impl Render for QueryConsole {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.theme.ui.clone();
        let lower = match self.tab {
            Tab::Output => self.output_view(),
            Tab::Result(index) => self.result_view(index, cx),
            Tab::History => self.history_view(cx),
        };
        div()
            .id("query-console")
            .size_full()
            .flex()
            .flex_col()
            .bg(color(ui.tree_background))
            .text_color(color(ui.tree_foreground))
            .track_focus(&self.focus)
            .child(self.toolbar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h(px(120.0))
                    .border_y_1()
                    .border_color(color(ui.popup_border))
                    .child(self.editor.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .h(px(280.0))
                    .child(self.tab_strip(cx))
                    .child(lower),
            )
    }
}
