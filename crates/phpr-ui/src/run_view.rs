//! The content of the Run tool window: what a PHP script writes, with the paths in it as links,
//! and the buttons to run it again and to stop it (`docs/parity/run.md`).

use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AnyElement, App, ClickEvent, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div, px, uniform_list,
};
use phpr_project::testing::{DiffKind, Status, TestNode, TestTree, parse_service_message};
use phpr_project::{OutputStream, PhpInterpreter, RunEvent, RunningProcess};

use crate::icons::{SMALL_ICON_SIZE, icon};
use crate::metrics;
use crate::run_output::{Link, links_in};
use crate::theme::{Color, Theme};
use crate::window::color;

/// How often the output of the program is looked at.
const POLL: Duration = Duration::from_millis(30);

/// The most lines that are kept; the oldest go first.
const MAX_LINES: usize = 50_000;

/// What the view asks the window to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunViewEvent {
    /// A path in the output was clicked.
    Open {
        /// The file.
        path: PathBuf,
        /// The 1-based line.
        line: usize,
        /// The 1-based column.
        column: Option<usize>,
    },
    /// The button to run it again was pressed.
    Rerun,
    /// The button to run the tests that failed again was pressed.
    RerunFailed,
    /// A test was opened (double click or `Enter`): its file and the name of its method.
    OpenTest {
        /// The file of the test class.
        path: PathBuf,
        /// The method, empty for a suite.
        method: String,
    },
}

/// What a line of the output is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Stdout,
    Stderr,
    /// What PHPR says (`Process finished with exit code 0`).
    Info,
    /// A line only the actual value of a failed comparison has.
    Added,
    /// A line only the expected value of a failed comparison has.
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RunLine {
    text: String,
    kind: Kind,
    links: Vec<Link>,
}

/// How the run stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunStatus {
    /// Nothing was run yet.
    Idle,
    /// The program runs.
    Running,
    /// It ended with this code.
    Finished(Option<i32>),
    /// It was stopped.
    Stopped,
    /// It could not be run.
    Failed,
}

/// The tree of a test run and what is chosen in it.
struct TestRun {
    tree: TestTree,
    /// The way to the chosen node, if one is chosen.
    selected: Option<Vec<usize>>,
    /// The first failure is chosen by itself until the user chooses.
    chosen_by_user: bool,
    show_passed: bool,
    /// Skipped and incomplete tests are shown (`Show Ignored`, as in PhpStorm by default).
    show_ignored: bool,
    /// What was typed to search the tree: the tests whose name has it, with their suites.
    filter: String,
    /// The suites that are closed, by their way.
    collapsed: HashSet<Vec<usize>>,
    /// The rows that are shown, as of the last frame.
    rows: Vec<(Vec<usize>, usize)>,
}

impl TestRun {
    fn new(tests: bool) -> Option<TestRun> {
        tests.then(|| TestRun {
            tree: TestTree::default(),
            selected: None,
            chosen_by_user: false,
            show_passed: true,
            show_ignored: true,
            filter: String::new(),
            collapsed: HashSet::new(),
            rows: Vec::new(),
        })
    }

    /// The rows of the tree: the root `Test Results` (an empty way) with the nodes below it.
    fn rows(&self) -> Vec<(Vec<usize>, usize)> {
        std::iter::once((Vec::new(), 0))
            .chain(
                self.visible()
                    .into_iter()
                    .map(|(path, depth)| (path, depth + 1)),
            )
            .collect()
    }

    /// The nodes that are shown now.
    fn visible(&self) -> Vec<(Vec<usize>, usize)> {
        visible_nodes(
            &self.tree.roots,
            &View {
                show_passed: self.show_passed,
                show_ignored: self.show_ignored,
                filter: &self.filter,
                collapsed: &self.collapsed,
            },
        )
    }
}

/// What decides which nodes of the tree are shown.
struct View<'a> {
    show_passed: bool,
    show_ignored: bool,
    filter: &'a str,
    collapsed: &'a HashSet<Vec<usize>>,
}

/// Whether the name of a node has what was typed, without regard to case.
fn matches_filter(node: &TestNode, filter: &str) -> bool {
    filter.is_empty() || node.name.to_lowercase().contains(&filter.to_lowercase())
}

/// Whether a node or something below it has what was typed.
fn subtree_matches(node: &TestNode, filter: &str) -> bool {
    matches_filter(node, filter)
        || node
            .children
            .iter()
            .any(|child| subtree_matches(child, filter))
}

/// The nodes that are shown, with their way and depth. Passed tests are left out unless
/// `show_passed`, skipped ones unless `show_ignored`. With something typed only the nodes whose
/// name has it are shown, with the suites around them and what is below a suite that has it; the
/// closed suites are open then. Below a closed suite nothing is shown.
fn visible_nodes(nodes: &[TestNode], view: &View) -> Vec<(Vec<usize>, usize)> {
    fn walk(
        nodes: &[TestNode],
        prefix: &[usize],
        depth: usize,
        inside_match: bool,
        view: &View,
        out: &mut Vec<(Vec<usize>, usize)>,
    ) {
        for (index, node) in nodes.iter().enumerate() {
            if !node.is_suite && node.status == Status::Passed && !view.show_passed {
                continue;
            }
            if !node.is_suite && node.status == Status::Skipped && !view.show_ignored {
                continue;
            }
            let own = matches_filter(node, view.filter);
            if !view.filter.is_empty() && !inside_match && !subtree_matches(node, view.filter) {
                continue;
            }
            let mut path = prefix.to_vec();
            path.push(index);
            out.push((path.clone(), depth));
            let closed = view.filter.is_empty() && view.collapsed.contains(&path);
            if !closed {
                let inside = inside_match || (own && !view.filter.is_empty());
                walk(&node.children, &path, depth + 1, inside, view, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(nodes, &[], 0, false, view, &mut out);
    out
}

/// The node at a way from the top.
fn node_at<'a>(nodes: &'a [TestNode], path: &[usize]) -> Option<&'a TestNode> {
    let (first, rest) = path.split_first()?;
    let mut node = nodes.get(*first)?;
    for index in rest {
        node = node.children.get(*index)?;
    }
    Some(node)
}

/// The first test that failed, in the order of the tree.
fn first_failure(nodes: &[TestNode]) -> Option<Vec<usize>> {
    fn walk(nodes: &[TestNode], prefix: &[usize]) -> Option<Vec<usize>> {
        for (index, node) in nodes.iter().enumerate() {
            let mut path = prefix.to_vec();
            path.push(index);
            if !node.is_suite && node.status == Status::Failed {
                return Some(path);
            }
            if let Some(found) = walk(&node.children, &path) {
                return Some(found);
            }
        }
        None
    }
    walk(nodes, &[])
}

/// The Run view.
pub(crate) struct RunView {
    theme: Theme,
    focus: FocusHandle,
    title: String,
    lines: Vec<RunLine>,
    /// The line that is being written, without its line break so far.
    open: Option<RunLine>,
    interpreter: Option<PhpInterpreter>,
    process: Option<RunningProcess>,
    status: RunStatus,
    /// The tests of a PHPUnit or Pest run, as a tree.
    tests: Option<TestRun>,
    /// How many runs were shown, started or failed.
    runs: u64,
    scroll: UniformListScrollHandle,
    test_scroll: UniformListScrollHandle,
}

impl EventEmitter<RunViewEvent> for RunView {}

impl Focusable for RunView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl RunView {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Self>) -> RunView {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                if this.update(cx, RunView::drain).is_err() {
                    break;
                }
            }
        })
        .detach();
        RunView {
            theme,
            focus: cx.focus_handle(),
            title: String::new(),
            lines: Vec::new(),
            open: None,
            interpreter: None,
            process: None,
            status: RunStatus::Idle,
            tests: None,
            runs: 0,
            scroll: UniformListScrollHandle::new(),
            test_scroll: UniformListScrollHandle::new(),
        }
    }

    /// How the run stands.
    #[cfg(test)]
    pub(crate) fn status(&self) -> &RunStatus {
        &self.status
    }

    /// The names of the rows of the tree, indented by their depth, for tests.
    #[cfg(test)]
    pub(crate) fn test_rows(&self) -> Vec<String> {
        let Some(run) = &self.tests else {
            return Vec::new();
        };
        run.visible()
            .iter()
            .filter_map(|(path, depth)| {
                node_at(&run.tree.roots, path)
                    .map(|node| format!("{}{}", "  ".repeat(*depth), node.name))
            })
            .collect()
    }

    /// The text of the pane at the right, for tests.
    #[cfg(test)]
    pub(crate) fn detail_texts(&self) -> Vec<String> {
        self.detail_lines()
            .into_iter()
            .map(|line| line.text)
            .collect()
    }

    /// Chooses the root, the whole result, for tests.
    #[cfg(test)]
    pub(crate) fn choose_overall(&mut self, cx: &mut Context<Self>) {
        self.select_test(Vec::new(), cx);
    }

    /// Whether the whole result is what the pane at the right shows, for tests.
    #[cfg(test)]
    pub(crate) fn shows_overall(&self) -> bool {
        self.tests
            .as_ref()
            .is_some_and(|run| run.selected.is_none())
    }

    /// Chooses the row with this name, for tests.
    #[cfg(test)]
    pub(crate) fn choose_test(&mut self, name: &str, cx: &mut Context<Self>) {
        let path = self.tests.as_ref().and_then(|run| {
            run.visible()
                .into_iter()
                .find(|(path, _)| node_at(&run.tree.roots, path).is_some_and(|n| n.name == name))
                .map(|(path, _)| path)
        });
        if let Some(path) = path {
            self.select_test(path, cx);
        }
    }

    /// Types into the search, closes or opens suites, as the keys and buttons do, for tests.
    #[cfg(test)]
    pub(crate) fn type_search(&mut self, text: &str, cx: &mut Context<Self>) {
        for c in text.chars() {
            self.search_key(&c.to_string(), Some(&c.to_string()), cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn press(&mut self, key: &str, cx: &mut Context<Self>) {
        self.search_key(key, None, cx);
    }

    #[cfg(test)]
    pub(crate) fn collapse_all_for_test(&mut self, cx: &mut Context<Self>) {
        self.collapse_all(cx);
    }

    #[cfg(test)]
    pub(crate) fn expand_all_for_test(&mut self, cx: &mut Context<Self>) {
        self.expand_all(cx);
    }

    #[cfg(test)]
    pub(crate) fn toggle_ignored_for_test(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.tests {
            run.show_ignored = !run.show_ignored;
            cx.notify();
        }
    }

    /// How many runs were shown so far, to tell a new one from the one before.
    #[cfg(test)]
    pub(crate) fn runs(&self) -> u64 {
        self.runs
    }

    /// Whether the run shown is a test run.
    pub(crate) fn is_test_run(&self) -> bool {
        self.tests.is_some()
    }

    /// The names of the methods that failed in the run shown.
    pub(crate) fn failed_methods(&self) -> Vec<String> {
        self.tests
            .as_ref()
            .map(|run| run.tree.failed_methods())
            .unwrap_or_default()
    }

    /// How the tests of the run ended.
    #[cfg(test)]
    pub(crate) fn test_counts(&self) -> Option<phpr_project::testing::Counts> {
        self.tests.as_ref().map(|run| run.tree.counts())
    }

    /// Whether a program is running.
    pub(crate) fn is_running(&self) -> bool {
        self.status == RunStatus::Running
    }

    /// The text of the output, line by line, for tests.
    #[cfg(test)]
    pub(crate) fn texts(&self) -> Vec<String> {
        self.lines
            .iter()
            .chain(self.open.iter())
            .map(|line| line.text.clone())
            .collect()
    }

    /// Starts showing a run: clears the output and takes the process, which an earlier one gives
    /// way to (it is ended).
    pub(crate) fn begin(
        &mut self,
        title: String,
        command_line: String,
        interpreter: PhpInterpreter,
        process: RunningProcess,
        tests: bool,
        cx: &mut Context<Self>,
    ) {
        self.tests = TestRun::new(tests);
        self.title = title;
        self.lines.clear();
        self.open = None;
        self.interpreter = Some(interpreter);
        // Dropping the old process ends it.
        self.process = Some(process);
        self.status = RunStatus::Running;
        self.runs += 1;
        self.push(Kind::Info, &format!("{command_line}\n"));
        cx.notify();
    }

    /// Shows that a run could not be started.
    pub(crate) fn fail(&mut self, title: String, message: &str, cx: &mut Context<Self>) {
        self.title = title;
        self.lines.clear();
        self.open = None;
        self.process = None;
        self.tests = None;
        self.status = RunStatus::Failed;
        self.runs += 1;
        self.push(Kind::Stderr, &format!("{message}\n"));
        cx.notify();
    }

    /// Whether the run shown could not be started or failed.
    pub(crate) fn has_failed(&self) -> bool {
        self.status == RunStatus::Failed
    }

    /// Adds a message of PHPR to the output of the run that is shown.
    pub(crate) fn note(&mut self, message: &str, cx: &mut Context<Self>) {
        self.push(Kind::Info, &format!("{message}\n"));
        cx.notify();
    }

    /// Ends the program (the Stop button).
    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(process) = &self.process
            && self.status == RunStatus::Running
        {
            process.stop();
            cx.notify();
        }
    }

    fn line_of(&self, kind: Kind, text: String) -> RunLine {
        let shown = match (&self.interpreter, kind) {
            (Some(interpreter), Kind::Stdout | Kind::Stderr) => interpreter.local_paths_in(&text),
            _ => text,
        };
        RunLine {
            links: if matches!(kind, Kind::Info | Kind::Added | Kind::Removed) {
                Vec::new()
            } else {
                links_in(&shown)
            },
            text: shown,
            kind,
        }
    }

    /// A line that is complete. In a test run the service messages of the runner go into the tree
    /// and are not shown as text.
    fn complete(&mut self, line: RunLine) {
        if let Some(run) = &mut self.tests
            && line.kind == Kind::Stdout
            && let Some(message) = parse_service_message(&line.text)
        {
            run.tree.apply(&message);
            return;
        }
        self.lines.push(line);
    }

    /// Adds text to the output: complete lines are kept, the rest waits for its line break.
    fn push(&mut self, kind: Kind, text: &str) {
        for piece in text.split_inclusive('\n') {
            // A line of the other stream cuts the open one off.
            if self.open.as_ref().is_some_and(|open| open.kind != kind)
                && let Some(open) = self.open.take()
            {
                self.complete(open);
            }
            let mut open = self
                .open
                .take()
                .unwrap_or_else(|| self.line_of(kind, String::new()));
            // The paths are translated and found in the whole line, so that one cut in two pieces
            // is still a path.
            let whole = format!("{}{}", open.text, piece.trim_end_matches(['\r', '\n']));
            open = self.line_of(kind, whole);
            if piece.ends_with('\n') {
                self.complete(open);
            } else {
                self.open = Some(open);
            }
        }
        if self.lines.len() > MAX_LINES {
            let excess = self.lines.len() - MAX_LINES;
            self.lines.drain(..excess);
        }
    }

    /// Takes over what the program has written.
    fn drain(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        while let Some(process) = &self.process {
            match process.events().try_recv() {
                Ok(RunEvent::Output { stream, text }) => {
                    let kind = match stream {
                        OutputStream::Stdout => Kind::Stdout,
                        OutputStream::Stderr => Kind::Stderr,
                    };
                    self.push(kind, &text);
                    changed = true;
                }
                Ok(RunEvent::Finished { code }) => {
                    let stopped = process.was_stopped();
                    self.finish(code, stopped);
                    changed = true;
                }
                Ok(RunEvent::Failed(message)) => {
                    self.push(Kind::Stderr, &format!("{message}\n"));
                    self.finish_with(RunStatus::Failed, "Process failed");
                    changed = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.process = None;
                    self.status = RunStatus::Idle;
                    changed = true;
                }
            }
        }
        if changed {
            if let Some(open) = self.open.take() {
                // What is still open at the end is a line of its own.
                if !self.is_running() {
                    self.complete(open);
                } else {
                    self.open = Some(open);
                }
            }
            if let Some(run) = &mut self.tests
                && !run.chosen_by_user
            {
                // The first failure is chosen until the user chooses something.
                run.selected = first_failure(&run.tree.roots);
            }
            if self.tests.is_none() && (!self.lines.is_empty() || self.open.is_some()) {
                let last = self.lines.len() + usize::from(self.open.is_some()) - 1;
                self.scroll
                    .scroll_to_item(last, gpui_kit::gpui::ScrollStrategy::Bottom);
            }
            cx.notify();
        }
    }

    fn finish(&mut self, code: Option<i32>, stopped: bool) {
        if stopped {
            self.finish_with(RunStatus::Stopped, "Process finished (stopped)");
        } else {
            let text = match code {
                Some(code) => format!("Process finished with exit code {code}"),
                None => "Process finished (ended by a signal)".to_owned(),
            };
            self.finish_with(RunStatus::Finished(code), &text);
        }
    }

    fn finish_with(&mut self, status: RunStatus, text: &str) {
        if let Some(open) = self.open.take() {
            self.complete(open);
        }
        self.push(Kind::Info, &format!("\n{text}\n"));
        self.status = status;
        self.process = None;
    }

    fn button(
        &self,
        id: &'static str,
        name: IconName,
        enabled: bool,
    ) -> gpui_kit::gpui::Stateful<gpui_kit::gpui::Div> {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let tint = if enabled {
            ui.foreground
        } else {
            ui.menu_disabled_foreground
        };
        let mut button = div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .w(px(26.0))
            .h(px(26.0))
            .rounded(px(4.0))
            .child(icon(name, SMALL_ICON_SIZE, color(tint)));
        if enabled {
            button = button.hover(move |style| style.bg(hover));
        }
        button
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let line = self.lines.get(index).or(self.open.as_ref());
        match line {
            Some(line) => self.render_line(&format!("run-link-{index}"), line, cx),
            None => div().into_any_element(),
        }
    }

    /// A line of text with its paths as links; `id` makes the ids of the links unique.
    fn render_line(&self, id: &str, line: &RunLine, cx: &mut Context<Self>) -> AnyElement {
        let editor = &self.theme.editor;
        let ui = &self.theme.ui;
        let tint = match line.kind {
            Kind::Stdout => editor.foreground,
            Kind::Stderr | Kind::Removed => editor.console_error,
            Kind::Added => Color::rgb(0x0062_B543),
            Kind::Info => ui.menu_disabled_foreground,
        };
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .h(px(metrics::TREE_ROW_HEIGHT))
            .px(px(8.0))
            .whitespace_nowrap()
            .font_family("JetBrains Mono")
            .text_color(color(tint));
        // The text in pieces: plain ones and the links.
        let chars: Vec<char> = line.text.chars().collect();
        let piece = |range: Range<usize>| -> SharedString {
            chars[range.start.min(chars.len())..range.end.min(chars.len())]
                .iter()
                .collect::<String>()
                .into()
        };
        let mut at = 0;
        for (number, link) in line.links.iter().enumerate() {
            if link.range.start > at {
                row = row.child(piece(at..link.range.start));
            }
            let target = link.clone();
            let link_color = color(self.theme.ui.tab_selected_underline);
            row = row.child(
                div()
                    .id(SharedString::from(format!("{id}-{number}")))
                    .text_color(link_color)
                    .underline()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_this, _event: &MouseDownEvent, _window, cx| {
                            cx.emit(RunViewEvent::Open {
                                path: target.path.clone(),
                                line: target.line,
                                column: target.column,
                            });
                        }),
                    )
                    .child(piece(link.range.clone())),
            );
            at = link.range.end;
        }
        if at < chars.len() || line.links.is_empty() {
            row = row.child(piece(at..chars.len()));
        }
        row.into_any_element()
    }

    /// The text of the pane at the right of the tree: the chosen test with its message, its stack
    /// trace and its output; without a choice what the runner itself wrote.
    fn detail_lines(&self) -> Vec<RunLine> {
        let Some(run) = &self.tests else {
            return Vec::new();
        };
        let Some(node) = run
            .selected
            .as_ref()
            .and_then(|path| node_at(&run.tree.roots, path))
        else {
            return self
                .lines
                .iter()
                .skip(self.lines.len().saturating_sub(300))
                .cloned()
                .collect();
        };
        let mut lines = Vec::new();
        let mut add = |this: &Self, kind: Kind, text: &str| {
            for line in text.lines() {
                lines.push(this.line_of(kind, line.to_owned()));
            }
        };
        let timing = node
            .millis
            .map_or_else(String::new, |millis| format!("  ({millis} ms)"));
        add(self, Kind::Info, &format!("{}{timing}", node.name));
        match node.status {
            Status::Failed => add(self, Kind::Stderr, &node.message),
            Status::Skipped => add(self, Kind::Info, &node.message),
            _ => {}
        }
        // The difference of a failed comparison: what is only expected (-) and only actual (+).
        if let Some(comparison) = node.comparison.as_ref().filter(|c| c.expected != c.actual) {
            add(self, Kind::Info, "Expected (-) and actual (+):");
            for line in comparison.diff() {
                let (kind, mark) = match line.kind {
                    DiffKind::Same => (Kind::Stdout, "  "),
                    DiffKind::Removed => (Kind::Removed, "- "),
                    DiffKind::Added => (Kind::Added, "+ "),
                };
                add(self, kind, &format!("{mark}{}", line.text));
            }
        }
        add(self, Kind::Stdout, &node.details);
        add(self, Kind::Stdout, &node.output);
        lines
    }

    /// Chooses a node; the empty way is the root, which shows the whole result.
    fn select_test(&mut self, path: Vec<usize>, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.tests {
            run.selected = (!path.is_empty()).then_some(path);
            run.chosen_by_user = true;
            cx.notify();
        }
    }

    fn open_test(&mut self, path: &[usize], cx: &mut Context<Self>) {
        let Some(run) = &self.tests else {
            return;
        };
        if let Some((file, method)) =
            node_at(&run.tree.roots, path).and_then(|n| n.location.clone())
        {
            cx.emit(RunViewEvent::OpenTest { path: file, method });
        }
    }

    /// Moves the choice in the tree by `delta` rows.
    fn move_test_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(run) = &self.tests else {
            return;
        };
        let rows = run.rows();
        let current = run
            .selected
            .as_ref()
            .and_then(|path| rows.iter().position(|(row, _)| row == path))
            .unwrap_or(0);
        let next = current.saturating_add_signed(delta).min(rows.len() - 1);
        self.select_test(rows[next].0.clone(), cx);
    }

    fn test_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(run) = &self.tests else {
            return div().into_any_element();
        };
        let ui = &self.theme.ui;
        let Some((path, depth)) = run.rows.get(index).cloned() else {
            return div().into_any_element();
        };
        if path.is_empty() {
            return self.root_row(index, cx);
        }
        let Some(node) = node_at(&run.tree.roots, &path) else {
            return div().into_any_element();
        };
        let tint = match node.status {
            Status::Passed => Color::rgb(0x0062_B543),
            Status::Failed => self.theme.editor.error,
            Status::Skipped => ui.menu_disabled_foreground,
            Status::Running => ui.tab_selected_underline,
        };
        let selected = run.selected.as_ref() == Some(&path);
        let millis = node
            .millis
            .map_or_else(String::new, |millis| format!("{millis} ms"));
        let target = path.clone();
        let mut row = div()
            .id(SharedString::from(format!("test-row-{index}")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .h(px(metrics::TREE_ROW_HEIGHT))
            .w_full()
            .pl(px(8.0 + 16.0 * depth as f32))
            .pr(px(8.0))
            .whitespace_nowrap()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.select_test(target.clone(), cx);
                    if event.click_count >= 2 {
                        this.open_test(&target, cx);
                    }
                }),
            )
            .child(self.fold_mark(index, &path, node.is_suite, cx))
            .child(
                div()
                    .flex_none()
                    .size(px(8.0))
                    .rounded(px(4.0))
                    .bg(color(tint)),
            )
            .child(SharedString::from(node.name.clone()));
        if !millis.is_empty() {
            row = row.child(
                div()
                    .text_color(color(if selected {
                        ui.selection_foreground
                    } else {
                        ui.menu_disabled_foreground
                    }))
                    .child(SharedString::from(millis)),
            );
        }
        if selected {
            row = row
                .bg(color(ui.selection_background))
                .text_color(color(ui.selection_foreground));
        }
        row.into_any_element()
    }

    /// The first row of the tree, `Test Results`: it shows the whole result of the run (the output
    /// of the runner with its summary), which is what the pane at the right shows until a test
    /// is chosen.
    fn root_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let Some(run) = &self.tests else {
            return div().into_any_element();
        };
        let counts = run.tree.counts();
        let tint = if counts.failed > 0 {
            self.theme.editor.error
        } else if counts.running > 0 || self.status == RunStatus::Running {
            ui.tab_selected_underline
        } else {
            Color::rgb(0x0062_B543)
        };
        let selected = run.selected.is_none();
        let summary = format!(
            "{} passed, {} failed, {} skipped",
            counts.passed, counts.failed, counts.skipped
        );
        let mut row = div()
            .id(SharedString::from(format!("test-row-{index}")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .h(px(metrics::TREE_ROW_HEIGHT))
            .w_full()
            .pl(px(8.0))
            .pr(px(8.0))
            .whitespace_nowrap()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.select_test(Vec::new(), cx);
                }),
            )
            .child(div().flex_none().w(px(10.0)))
            .child(
                div()
                    .flex_none()
                    .size(px(8.0))
                    .rounded(px(4.0))
                    .bg(color(tint)),
            )
            .child("Test Results")
            .child(
                div()
                    .text_color(color(if selected {
                        ui.selection_foreground
                    } else {
                        ui.menu_disabled_foreground
                    }))
                    .child(SharedString::from(summary)),
            );
        if selected {
            row = row
                .bg(color(ui.selection_background))
                .text_color(color(ui.selection_foreground));
        }
        row.into_any_element()
    }

    /// The arrow in front of a suite that closes and opens it; a test has an empty place of the
    /// same width, so that the names line up.
    fn fold_mark(
        &self,
        index: usize,
        path: &[usize],
        is_suite: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let place = div().flex_none().w(px(10.0));
        let Some(run) = self.tests.as_ref().filter(|_| is_suite) else {
            return place.into_any_element();
        };
        let closed = run.filter.is_empty() && run.collapsed.contains(path);
        let target = path.to_vec();
        place
            .id(SharedString::from(format!("test-fold-{index}")))
            .child(if closed { "▸" } else { "▾" })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _window, cx| {
                    this.toggle_suite(&target, cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    /// Opens a closed suite and closes an open one.
    fn toggle_suite(&mut self, path: &[usize], cx: &mut Context<Self>) {
        if let Some(run) = &mut self.tests
            && node_at(&run.tree.roots, path).is_some_and(|node| node.is_suite)
        {
            if !run.collapsed.remove(path) {
                run.collapsed.insert(path.to_vec());
            }
            cx.notify();
        }
    }

    /// `Collapse All`: every suite is closed; the choice goes to the suite that holds it.
    fn collapse_all(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.tests {
            fn walk(nodes: &[TestNode], prefix: &[usize], out: &mut HashSet<Vec<usize>>) {
                for (index, node) in nodes.iter().enumerate() {
                    if node.is_suite {
                        let mut path = prefix.to_vec();
                        path.push(index);
                        walk(&node.children, &path, out);
                        out.insert(path);
                    }
                }
            }
            let mut closed = HashSet::new();
            walk(&run.tree.roots, &[], &mut closed);
            // A chosen test below a closed suite would be out of sight: its suite is chosen.
            if let Some(selected) = run.selected.clone() {
                let top = (1..selected.len())
                    .map(|length| selected[..length].to_vec())
                    .find(|ancestor| closed.contains(ancestor));
                if let Some(ancestor) = top {
                    run.selected = Some(ancestor);
                }
            }
            run.collapsed = closed;
            cx.notify();
        }
    }

    /// `Expand All`.
    fn expand_all(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.tests {
            run.collapsed.clear();
            cx.notify();
        }
    }

    /// Takes a typed character into the search of the tree, or a key that edits it. Returns
    /// whether the key was for the search.
    fn search_key(&mut self, key: &str, text: Option<&str>, cx: &mut Context<Self>) -> bool {
        let Some(run) = &mut self.tests else {
            return false;
        };
        match (key, text) {
            ("escape", _) if !run.filter.is_empty() => run.filter.clear(),
            ("backspace", _) if !run.filter.is_empty() => {
                run.filter.pop();
            }
            (_, Some(text)) if !text.chars().any(char::is_control) && !text.is_empty() => {
                run.filter.push_str(text);
            }
            _ => return false,
        }
        // What is chosen may be gone from the rows: the first row that is left takes its place. The
        // whole result (no choice) is always there.
        let rows = run.visible();
        let chosen_shown = run
            .selected
            .as_ref()
            .is_none_or(|path| rows.iter().any(|(row, _)| row == path));
        if !chosen_shown {
            run.selected = rows.first().map(|(path, _)| path.clone());
        }
        cx.notify();
        true
    }

    /// A text button of the toolbar of a test run.
    fn text_button(
        &self,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        on: bool,
    ) -> gpui_kit::gpui::Stateful<gpui_kit::gpui::Div> {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let mut button = div()
            .id(id)
            .px(px(8.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .child(label);
        if !enabled {
            return button.text_color(color(ui.menu_disabled_foreground));
        }
        button = button.hover(move |style| style.bg(hover));
        if on {
            button = button.bg(color(ui.pressed_background));
        }
        button
    }
}

impl Render for RunView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.theme.ui.clone();
        let running = self.is_running();
        let counts = self.tests.as_ref().map(|run| run.tree.counts());
        let status = match (&self.status, counts) {
            (RunStatus::Idle, _) => "Use Run | Run... (Shift+F10) to run the file".to_owned(),
            (RunStatus::Failed, _) => "Could not run".to_owned(),
            (state, Some(counts)) => {
                let text = format!(
                    "{} passed, {} failed, {} skipped",
                    counts.passed, counts.failed, counts.skipped
                );
                match state {
                    RunStatus::Running => format!("Running... {text}"),
                    RunStatus::Stopped => format!("Stopped. {text}"),
                    _ => text,
                }
            }
            (RunStatus::Running, None) => "Running...".to_owned(),
            (RunStatus::Finished(Some(code)), None) => format!("Exit code {code}"),
            (RunStatus::Finished(None), None) => "Ended by a signal".to_owned(),
            (RunStatus::Stopped, None) => "Stopped".to_owned(),
        };
        let can_rerun = self.status != RunStatus::Idle;
        let mut toolbar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .flex_none()
            .h(px(30.0))
            .px(px(8.0))
            .child(
                self.button("run-rerun", IconName::RotateCcwClock, can_rerun && !running)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        if this.status != RunStatus::Idle && !this.is_running() {
                            cx.emit(RunViewEvent::Rerun);
                        }
                    })),
            )
            .child(
                self.button("run-stop", IconName::Square, running)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| this.stop(cx))),
            );
        if let Some(run) = &self.tests {
            let failed = counts.is_some_and(|counts| counts.failed > 0);
            toolbar = toolbar
                .child(
                    self.text_button(
                        "test-rerun-failed",
                        "Rerun Failed",
                        failed && !running,
                        false,
                    )
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, _window, cx| {
                            if !this.is_running() {
                                cx.emit(RunViewEvent::RerunFailed);
                            }
                        },
                    )),
                )
                .child(
                    self.text_button("test-show-passed", "Show Passed", true, run.show_passed)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            if let Some(run) = &mut this.tests {
                                run.show_passed = !run.show_passed;
                                cx.notify();
                            }
                        })),
                )
                .child(
                    self.text_button("test-show-ignored", "Show Ignored", true, run.show_ignored)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            if let Some(run) = &mut this.tests {
                                run.show_ignored = !run.show_ignored;
                                cx.notify();
                            }
                        })),
                )
                .child(
                    self.text_button("test-collapse-all", "Collapse All", true, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.collapse_all(cx);
                        })),
                )
                .child(
                    self.text_button("test-expand-all", "Expand All", true, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.expand_all(cx);
                        })),
                );
            if !run.filter.is_empty() {
                toolbar = toolbar.child(
                    div()
                        .ml(px(8.0))
                        .px(px(6.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(color(ui.popup_border))
                        .child(SharedString::from(format!("Search: {}", run.filter))),
                );
            }
        }
        toolbar = toolbar
            .child(div().ml(px(8.0)).child(self.title.clone()))
            .child(
                div()
                    .ml(px(8.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(status),
            );
        let body = if self.tests.is_some() {
            self.test_body(window, cx)
        } else {
            let count = self.lines.len() + usize::from(self.open.is_some());
            div()
                .flex_1()
                .min_h(px(0.0))
                .child(
                    uniform_list(
                        "run-rows",
                        count,
                        cx.processor(
                            move |this: &mut RunView, range: Range<usize>, _window, cx| {
                                range.map(|index| this.row(index, cx)).collect::<Vec<_>>()
                            },
                        ),
                    )
                    .track_scroll(&self.scroll)
                    .size_full(),
                )
                .into_any_element()
        };
        div()
            .id("run-view")
            .size_full()
            .flex()
            .flex_col()
            .bg(color(ui.tree_background))
            .text_color(color(ui.tree_foreground))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if this.tests.is_none() || event.keystroke.modifiers.modified() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "up" => this.move_test_selection(-1, cx),
                    "down" => this.move_test_selection(1, cx),
                    // With nothing typed in the search, `Escape` goes back to the whole result.
                    "escape"
                        if this
                            .tests
                            .as_ref()
                            .is_some_and(|run| run.filter.is_empty() && run.selected.is_some()) =>
                    {
                        this.select_test(Vec::new(), cx);
                    }
                    "left" | "right" => {
                        let selected = this.tests.as_ref().and_then(|run| run.selected.clone());
                        let closed = event.keystroke.key == "left";
                        if let Some(path) = selected
                            && let Some(run) = &mut this.tests
                            && node_at(&run.tree.roots, &path).is_some_and(|node| node.is_suite)
                            && run.collapsed.contains(&path) == !closed
                        {
                            this.toggle_suite(&path, cx);
                        }
                    }
                    "enter" => {
                        let selected = this.tests.as_ref().and_then(|run| run.selected.clone());
                        if let Some(path) = selected {
                            this.open_test(&path, cx);
                        }
                    }
                    key => {
                        let text = event.keystroke.key_char.as_deref();
                        if !this.search_key(key, text, cx) {
                            return;
                        }
                    }
                }
                cx.stop_propagation();
            }))
            .child(toolbar)
            .child(body)
    }
}

impl RunView {
    /// The tree of the tests at the left and what the chosen one says at the right.
    fn test_body(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = self.theme.ui.clone();
        if let Some(run) = &mut self.tests {
            run.rows = run.rows();
        }
        let count = self.tests.as_ref().map_or(0, |run| run.rows.len());
        let detail: Vec<AnyElement> = self
            .detail_lines()
            .iter()
            .enumerate()
            .map(|(number, line)| self.render_line(&format!("detail-{number}"), line, cx))
            .collect();
        div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .child(
                div()
                    .w(px(380.0))
                    .flex_none()
                    .h_full()
                    .border_r_1()
                    .border_color(color(ui.border))
                    .child(
                        uniform_list(
                            "test-rows",
                            count,
                            cx.processor(
                                move |this: &mut RunView, range: Range<usize>, _window, cx| {
                                    range
                                        .map(|index| this.test_row(index, cx))
                                        .collect::<Vec<_>>()
                                },
                            ),
                        )
                        .track_scroll(&self.test_scroll)
                        .size_full(),
                    ),
            )
            .child(
                div()
                    .id("test-detail")
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .overflow_y_scroll()
                    .children(detail),
            )
            .into_any_element()
    }
}
