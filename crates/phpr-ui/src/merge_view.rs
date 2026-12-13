//! `Merge...` of a file in conflict, like PhpStorm's dialog: yours on the left, the result in the
//! middle, theirs on the right. The result is an editor; a conflict is taken into it with the
//! arrows, at the place where its region is now. `Apply` writes the text of the result.

use std::ops::Range;
use std::path::PathBuf;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable,
    Hsla, InteractiveElement, IntoElement, ParentElement, PathBuilder, Render, Rgba, ScrollEvent,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, point, px,
};
use phpr_editor::{IndentStyle, TextChange};
use phpr_settings::EditorSettings;
use phpr_vcs::{
    Anchor, Choice, MergeResult, Operation, Repository, Segment, follow, parse_conflicts,
    three_way_conflicts,
};

use crate::editor_view::EditorView;
use crate::metrics;
use crate::theme::{Theme, ThemeKind};
use crate::window::color;

/// How the result is shown: like the other editors.
pub(crate) struct ResultStyle {
    pub kind: ThemeKind,
    pub highlight_limit: usize,
    pub tab_width: usize,
    pub indent: IndentStyle,
    pub appearance: EditorSettings,
}

/// What the view tells the window.
pub(crate) enum MergeViewEvent {
    /// The file was written and marked as resolved.
    Resolved(String),
    /// `Cancel`: nothing was changed.
    Cancelled,
    /// The editor of the result exists and can take the focus.
    Loaded,
}

enum State {
    Loading,
    Ready,
    Failed(String),
}

/// The lines of one side and where its conflicts are in them.
#[derive(Default)]
struct Column {
    lines: Vec<String>,
    /// The lines of each conflict.
    spans: Vec<Range<usize>>,
}

impl Column {
    fn push_text(&mut self, text: &str) {
        self.lines.extend(text.lines().map(str::to_owned));
    }

    fn push_conflict(&mut self, text: &str) {
        let start = self.lines.len();
        self.push_text(text);
        self.spans.push(start..self.lines.len());
    }
}

/// The conflicts of one file.
pub(crate) struct MergeView {
    theme: Theme,
    style: Option<ResultStyle>,
    focus: FocusHandle,
    repository: Repository,
    /// The path in the repository, with `/`.
    relative: String,
    state: State,
    segments: Vec<Segment>,
    /// The result, an editor of its own.
    editor: Option<Entity<EditorView>>,
    /// Where the conflicts are in the text of the result.
    result: MergeResult,
    /// The lines of each conflict in the result; kept up to date with the text.
    spans: Vec<Range<usize>>,
    /// The conflicts that are not dealt with yet.
    open: usize,
    left: Column,
    right: Column,
    /// During a rebase the first section is the other side's.
    swapped: bool,
    /// The text the conflicts started from, where it could be found.
    bases: Vec<Option<String>>,
    /// The conflict the toolbar is at.
    current: usize,
    /// The names of the left and the right side, from the conflict markers.
    labels: (String, String),
    problem: Option<String>,
    busy: bool,
}

impl EventEmitter<MergeViewEvent> for MergeView {}

impl Focusable for MergeView {
    fn focus_handle(&self, _cx: &gpui_kit::gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl MergeView {
    pub(crate) fn new(
        theme: Theme,
        style: ResultStyle,
        repository: Repository,
        relative: String,
        cx: &mut Context<Self>,
    ) -> MergeView {
        let (reader, path) = (repository.clone(), file_of(&repository, &relative));
        let relative_path = relative.clone();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn(async move {
                    let text = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
                    let branches = reader.branches().map_err(|err| err.to_string())?;
                    let rebasing = branches.operation == Some(Operation::Rebasing);
                    // `HEAD` is the checked out branch; the other label is what git was given.
                    let label = |prefix: &str| {
                        let found = text
                            .lines()
                            .find_map(|line| line.strip_prefix(prefix))
                            .map(str::trim);
                        match found {
                            Some("HEAD") | None => branches
                                .current
                                .clone()
                                .unwrap_or_else(|| "HEAD".to_owned()),
                            Some(name) => name.to_owned(),
                        }
                    };
                    let (first, second) = (label("<<<<<<< "), label(">>>>>>> "));
                    let labels = if rebasing {
                        (second, first)
                    } else {
                        (first, second)
                    };
                    // The base of each conflict, as far as a comparison finds the same ones.
                    let [base, ours, theirs] = reader
                        .conflict_stages(&relative_path)
                        .map_err(|err| err.to_string())?;
                    let found = match (base, ours, theirs) {
                        (Some(base), Some(ours), Some(theirs)) => {
                            three_way_conflicts(&base, &ours, &theirs)
                        }
                        _ => Vec::new(),
                    };
                    Ok::<_, String>((text, rebasing, labels, found))
                })
                .await;
            this.update(cx, |this, cx| {
                match loaded {
                    Ok((text, rebasing, labels, found)) => {
                        this.segments = parse_conflicts(&text);
                        // In order: each conflict of the file takes the next comparison that
                        // has the same two sides.
                        let mut next = 0;
                        this.bases = this
                            .segments
                            .iter()
                            .filter_map(|segment| match segment {
                                Segment::Conflict { first, second } => Some((first, second)),
                                Segment::Text(_) => None,
                            })
                            .map(|(first, second)| {
                                let at = found
                                    .iter()
                                    .skip(next)
                                    .position(|c| &c.ours == first && &c.theirs == second)?;
                                next += at + 1;
                                Some(found[next - 1].base.clone())
                            })
                            .collect();
                        this.swapped = rebasing;
                        this.labels = labels;
                        this.fill_columns();
                        this.open_editor(cx);
                        this.state = State::Ready;
                        cx.emit(MergeViewEvent::Loaded);
                    }
                    Err(problem) => this.state = State::Failed(problem),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        MergeView {
            theme,
            style: Some(style),
            focus: cx.focus_handle(),
            repository,
            relative,
            state: State::Loading,
            segments: Vec::new(),
            editor: None,
            result: MergeResult::default(),
            spans: Vec::new(),
            open: 0,
            left: Column::default(),
            right: Column::default(),
            swapped: false,
            bases: Vec::new(),
            current: 0,
            labels: (String::from("yours"), String::from("theirs")),
            problem: None,
            busy: false,
        }
    }

    /// The lines of the left and the right column.
    fn fill_columns(&mut self) {
        let (mut left, mut right) = (Column::default(), Column::default());
        for segment in &self.segments {
            match segment {
                Segment::Text(text) => {
                    left.push_text(text);
                    right.push_text(text);
                }
                Segment::Conflict { first, second } => {
                    let (yours, theirs) = if self.swapped {
                        (second, first)
                    } else {
                        (first, second)
                    };
                    left.push_conflict(yours);
                    right.push_conflict(theirs);
                }
            }
        }
        (self.left, self.right) = (left, right);
    }

    /// Creates the editor with the text the result starts with.
    fn open_editor(&mut self, cx: &mut Context<Self>) {
        let Some(style) = self.style.take() else {
            return;
        };
        let (text, result) = MergeResult::start(&self.segments, &self.bases);
        self.result = result;
        let theme = self.theme.clone();
        let path = file_of(&self.repository, &self.relative);
        let appearance = EditorSettings {
            // The columns at the sides are lined up by lines.
            soft_wrap: false,
            show_line_numbers: true,
            ..style.appearance
        };
        let editor = cx.new(|cx| {
            let mut editor =
                EditorView::scratch(theme, style.kind, &text, path, style.highlight_limit, cx);
            editor.set_code_style(style.tab_width, style.indent);
            editor.set_appearance(appearance, cx);
            editor
        });
        cx.observe(&editor, |this, _, cx| {
            this.sync_regions(cx);
            cx.notify();
        })
        .detach();
        self.editor = Some(editor);
        self.refresh(cx);
    }

    /// Lets the regions of the conflicts follow what was typed.
    fn sync_regions(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let changes = editor.update(cx, |editor, _| editor.take_lsp_changes());
        if changes.is_empty() {
            return;
        }
        for change in changes {
            if let TextChange::Replace {
                start, end, text, ..
            } = change
            {
                self.result.changed(start, end, text.len());
            }
        }
        self.refresh(cx);
    }

    /// Reads the places and the state of the conflicts from the text.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let editor_colors = &self.theme.editor;
        let open_tint: Hsla = Rgba {
            a: 0.18,
            ..color(editor_colors.error)
        }
        .into();
        let done_tint: Hsla = Rgba {
            a: 0.10,
            ..color(self.theme.ui.menu_disabled_foreground)
        }
        .into();
        let (spans, open, tints) = {
            let editor = editor.read(cx);
            let buffer = editor.document().buffer();
            let text = buffer.text();
            let line_of = |byte: usize| {
                buffer
                    .offset_to_position(buffer.byte_to_char(byte.min(text.len())))
                    .map(|position| (position.line, position.column))
                    .unwrap_or_default()
            };
            let spans: Vec<Range<usize>> = self
                .result
                .regions()
                .iter()
                .map(|region| {
                    let (first, _) = line_of(region.start);
                    let (last, column) = line_of(region.end);
                    // The end is behind the line break: that line is not part of it.
                    first..if region.end > region.start && column > 0 {
                        last + 1
                    } else {
                        last
                    }
                })
                .collect();
            let tints = spans
                .iter()
                .enumerate()
                .map(|(index, span)| {
                    let tint = if self.result.is_resolved(index, &text) {
                        done_tint
                    } else {
                        open_tint
                    };
                    (span.clone(), tint)
                })
                .collect::<Vec<_>>();
            (spans, self.result.open(&text), tints)
        };
        self.spans = spans;
        self.open = open;
        editor.update(cx, |editor, cx| editor.set_tints(tints, cx));
    }

    /// The editor of the result, once the file is read.
    pub(crate) fn editor(&self) -> Option<&Entity<EditorView>> {
        self.editor.as_ref()
    }

    /// Puts text where conflict `index` is in the result; `applied` is the side it came from.
    fn put(&mut self, index: usize, text: &str, applied: Option<Choice>, cx: &mut Context<Self>) {
        let (Some(editor), Some(region)) = (
            self.editor.clone(),
            self.result.regions().get(index).cloned(),
        ) else {
            return;
        };
        editor.update(cx, |editor, cx| {
            editor.replace_bytes(region.start..region.end, text, cx);
        });
        self.sync_regions(cx);
        self.result.set_applied(index, applied);
        self.refresh(cx);
        cx.notify();
    }

    /// The arrow of a column: takes that side into the result; taking the other side too keeps
    /// both.
    fn take(&mut self, conflict: usize, mine: Choice, other: Choice, cx: &mut Context<Self>) {
        if let Some((choice, text)) = self
            .result
            .after_arrow(&self.segments, conflict, mine, other)
        {
            self.put(conflict, &text, Some(choice), cx);
        }
    }

    /// The cross of a column: ignores that side, so the other one is the result.
    fn set(&mut self, conflict: usize, choice: Choice, cx: &mut Context<Self>) {
        if let Some(text) = self.result.side(&self.segments, conflict, choice) {
            self.put(conflict, &text, Some(choice), cx);
        }
    }

    /// The cross in the result: takes the change back to where the conflict started.
    fn revert(&mut self, conflict: usize, cx: &mut Context<Self>) {
        if let Some(text) = self.result.initial(conflict).map(str::to_owned) {
            self.put(conflict, &text, None, cx);
        }
    }

    /// The toolbar arrows: scrolls to the next or the previous conflict.
    fn go_to_conflict(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.spans.len();
        if count == 0 {
            return;
        }
        self.current = if forward {
            (self.current + 1) % count
        } else {
            (self.current + count - 1) % count
        };
        let Some((editor, span)) = self
            .editor
            .clone()
            .zip(self.spans.get(self.current).cloned())
        else {
            return;
        };
        editor.update(cx, |editor, cx| {
            let top = span.start.saturating_sub(2) as f32 * editor.text_line_height();
            editor.set_scroll_top(top, cx);
        });
        cx.notify();
    }

    /// `Accept Left` and `Accept Right`: the same side for every conflict.
    pub(crate) fn take_all(&mut self, choice: Choice, cx: &mut Context<Self>) {
        // Backwards: the places of the conflicts above stay where they are.
        for conflict in (0..self.spans.len()).rev() {
            self.set(conflict, choice, cx);
        }
    }

    /// The sides as the choices call them: (yours, theirs).
    fn sides(&self) -> (Choice, Choice) {
        if self.swapped {
            (Choice::Second, Choice::First)
        } else {
            (Choice::First, Choice::Second)
        }
    }

    /// The text conflict `index` started from, for the tests.
    #[cfg(test)]
    pub(crate) fn base_of(&self, index: usize) -> Option<String> {
        self.bases.get(index).cloned().flatten()
    }

    /// The number of conflicts that are dealt with and of all, for the tests.
    #[cfg(test)]
    pub(crate) fn progress(&self) -> (usize, usize) {
        (self.spans.len() - self.open, self.spans.len())
    }

    /// The text of the result, for the tests.
    #[cfg(test)]
    pub(crate) fn result_text(&self, cx: &gpui_kit::gpui::App) -> Option<String> {
        self.editor
            .as_ref()
            .map(|editor| editor.read(cx).document().buffer().text())
    }

    /// The lines of each conflict in the result, for the tests.
    #[cfg(test)]
    pub(crate) fn result_spans(&self) -> Vec<Range<usize>> {
        self.spans.clone()
    }

    /// Takes the side with this arrow, for the tests.
    #[cfg(test)]
    pub(crate) fn press(&mut self, conflict: usize, yours: bool, cx: &mut Context<Self>) {
        let (yours_choice, theirs_choice) = self.sides();
        if yours {
            self.take(conflict, yours_choice, theirs_choice, cx);
        } else {
            self.take(conflict, theirs_choice, yours_choice, cx);
        }
    }

    /// Takes the change in the result back, for the tests.
    #[cfg(test)]
    pub(crate) fn take_back(&mut self, conflict: usize, cx: &mut Context<Self>) {
        self.revert(conflict, cx);
    }

    /// Writes the result and marks the file as resolved.
    pub(crate) fn apply(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let none_left = self.segments.iter().all(|s| matches!(s, Segment::Text(_)));
        let text = if none_left {
            None
        } else if self.open > 0 {
            self.problem = Some("Resolve every conflict first".to_owned());
            cx.notify();
            return;
        } else {
            self.editor
                .as_ref()
                .map(|editor| editor.read(cx).document().buffer().text())
        };
        self.busy = true;
        self.problem = None;
        let (repository, relative) = (self.repository.clone(), self.relative.clone());
        let path = file_of(&repository, &relative);
        cx.spawn(async move |this, cx| {
            let target = relative.clone();
            let result = cx
                .background_spawn(async move {
                    if let Some(text) = text {
                        std::fs::write(&path, text).map_err(|err| err.to_string())?;
                    }
                    repository
                        .mark_resolved(&target)
                        .map_err(|err| err.to_string())
                })
                .await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => cx.emit(MergeViewEvent::Resolved(relative)),
                    Err(problem) => this.problem = Some(problem),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Sends the mouse wheel over a side column to the result: the columns scroll together.
    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.clone() {
            editor.update(cx, |editor, cx| editor.scroll_wheel(event, cx));
        }
    }

    /// The correspondence between the lines of the three columns.
    fn anchors(&self) -> Vec<Anchor> {
        let mut anchors = Vec::new();
        for ((mid, left), right) in self
            .spans
            .iter()
            .zip(&self.left.spans)
            .zip(&self.right.spans)
        {
            anchors.push(Anchor {
                left: left.start as f32,
                middle: mid.start as f32,
                right: right.start as f32,
            });
            anchors.push(Anchor {
                left: left.end as f32,
                middle: mid.end as f32,
                right: right.end as f32,
            });
        }
        anchors
    }
}

/// The file on disk.
fn file_of(repository: &Repository, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(repository.root().to_owned(), |path, part| path.join(part))
}

/// The width of the strip between two columns, where the conflicts are connected.
const CONNECTOR_WIDTH: f32 = 28.0;

/// One conflict in a strip: the vertical extent at its left and at its right edge.
struct Link {
    from: (f32, f32),
    to: (f32, f32),
    done: bool,
}

/// What a side column shows and does.
struct SideView<'a> {
    column: &'a Column,
    /// The line at the top.
    top: f32,
    line_height: f32,
    height: f32,
    font_size: f32,
    /// Which side of the dialog it is on.
    left: bool,
}

impl MergeView {
    /// The strip between two columns: a band from each conflict of one column to its place in the
    /// other.
    fn connector(&self, links: Vec<Link>) -> AnyElement {
        let open: Hsla = Rgba {
            a: 0.25,
            ..color(self.theme.editor.error)
        }
        .into();
        let done: Hsla = Rgba {
            a: 0.14,
            ..color(self.theme.ui.menu_disabled_foreground)
        }
        .into();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let (left, right) = (bounds.left(), bounds.right());
                let middle = (left + right) / 2.0;
                let at = |x, y: f32| point(x, bounds.top() + px(y));
                for link in &links {
                    let mut path = PathBuilder::fill();
                    path.move_to(at(left, link.from.0));
                    path.cubic_bezier_to(
                        at(right, link.to.0),
                        at(middle, link.from.0),
                        at(middle, link.to.0),
                    );
                    path.line_to(at(right, link.to.1));
                    path.cubic_bezier_to(
                        at(left, link.from.1),
                        at(middle, link.to.1),
                        at(middle, link.from.1),
                    );
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, if link.done { done } else { open });
                    }
                }
            },
        )
        .w(px(CONNECTOR_WIDTH))
        .h_full()
        .flex_none()
        .into_any_element()
    }

    /// One of the columns at the sides: the lines in view, tinted where a conflict is, and the
    /// arrows at the top of each conflict.
    fn side_column(&self, side: &SideView<'_>, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let tint = Rgba {
            a: 0.18,
            ..color(self.theme.editor.error)
        };
        let pad = metrics::EDITOR_TEXT_TOP_PADDING;
        let height = if side.height > 0.0 {
            side.height
        } else {
            1200.0
        };
        let first = (side.top.floor() as usize).saturating_sub(1);
        let last = ((side.top + height / side.line_height).ceil() as usize + 1)
            .min(side.column.lines.len());
        let y_of = |line: usize| pad + (line as f32 - side.top) * side.line_height;
        let mut column = div()
            .id(if side.left {
                "merge-left-column"
            } else {
                "merge-right-column"
            })
            .relative()
            .flex_1()
            .min_w(px(0.0))
            .overflow_hidden()
            .bg(color(self.theme.editor.background))
            .text_size(px(side.font_size))
            .font_family("JetBrains Mono")
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| this.wheel(event, cx)));
        for line in first..last {
            let Some(text) = side.column.lines.get(line) else {
                break;
            };
            let in_conflict = side.column.spans.iter().any(|span| span.contains(&line));
            let mut row = div()
                .absolute()
                .top(px(y_of(line)))
                .left(px(0.0))
                .w_full()
                .h(px(side.line_height))
                .flex()
                .flex_row()
                .gap(px(10.0))
                .whitespace_nowrap()
                .child(
                    div()
                        .w(px(metrics::GUTTER_WIDTH - 12.0))
                        .flex_none()
                        .text_right()
                        .text_color(muted)
                        .child(SharedString::from((line + 1).to_string())),
                )
                .child(SharedString::from(text.clone()));
            if in_conflict {
                row = row.bg(tint);
            }
            column = column.child(row);
        }
        let (yours, theirs) = self.sides();
        for (conflict, span) in side.column.spans.iter().enumerate() {
            let y = y_of(span.start);
            if y < -side.line_height || y > height {
                continue;
            }
            let arrow = |id: String, label: &'static str| {
                div()
                    .id(SharedString::from(id))
                    .flex_none()
                    .px(px(6.0))
                    .rounded(px(3.0))
                    .border_1()
                    .border_color(color(ui.popup_border))
                    .bg(color(ui.popup_background))
                    .hover(move |style| style.bg(color(ui.selection_background)))
                    .child(label)
            };
            let mut arrows = div().absolute().top(px(y)).flex().flex_row().gap(px(4.0));
            arrows = if side.left {
                arrows.right(px(6.0))
            } else {
                arrows.left(px(6.0))
            };
            let ignore_id = format!(
                "ignore-{}-{conflict}",
                if side.left { "yours" } else { "theirs" }
            );
            let take_id = format!(
                "take-{}-{conflict}",
                if side.left { "yours" } else { "theirs" }
            );
            let (mine, other) = if side.left {
                (yours, theirs)
            } else {
                (theirs, yours)
            };
            let ignore = arrow(ignore_id, "\u{00d7}").on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.set(conflict, other, cx)),
            );
            let take = arrow(take_id, if side.left { "\u{00bb}" } else { "\u{00ab}" }).on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.take(conflict, mine, other, cx);
                }),
            );
            // Next to the result: yours has `»` at the right, theirs `«` at the left.
            arrows = if side.left {
                arrows.child(ignore).child(take)
            } else {
                arrows.child(take).child(ignore)
            };
            column = column.child(arrows);
        }
        column.into_any_element()
    }
}

impl Render for MergeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let hover = color(ui.hover_background);
        let (yours_choice, theirs_choice) = self.sides();
        let button = |id: SharedString, label: &'static str, primary: bool| {
            let border = if primary {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            };
            let mut button = div()
                .id(id)
                .px(px(12.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(border))
                .whitespace_nowrap()
                .hover(move |style| style.bg(hover))
                .child(label);
            if primary {
                button = button
                    .bg(color(ui.tab_selected_underline))
                    .text_color(gpui_kit::gpui::white());
            }
            button
        };
        let header = |label: String| {
            div()
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .px(px(6.0))
                .text_color(muted)
                .child(SharedString::from(label))
        };
        let mut columns = div().flex().flex_row().flex_1().min_h(px(0.0)).px(px(4.0));
        match &self.state {
            State::Loading => columns = columns.child(div().p(px(8.0)).child("Loading...")),
            State::Failed(problem) => {
                columns = columns.child(
                    div()
                        .p(px(8.0))
                        .text_color(color(self.theme.editor.error))
                        .child(SharedString::from(problem.clone())),
                );
            }
            State::Ready => {
                if let Some(editor) = self.editor.clone() {
                    let (top, line_height, height, font_size) = {
                        let editor = editor.read(cx);
                        (
                            editor.scroll_offsets().0,
                            editor.text_line_height(),
                            editor.viewport_height(),
                            f32::from(editor.appearance().font_size),
                        )
                    };
                    let middle = top / line_height;
                    let (left_top, right_top) = follow(&self.anchors(), middle);
                    let view = |column, top, left| SideView {
                        column,
                        top,
                        line_height,
                        height,
                        font_size,
                        left,
                    };
                    let left = self.side_column(&view(&self.left, left_top, true), cx);
                    let right = self.side_column(&view(&self.right, right_top, false), cx);
                    // The crosses that take a change in the result back.
                    let mut reverts = div().absolute().top(px(0.0)).right(px(18.0));
                    let text = editor.read(cx).document().buffer().text();
                    let pad = metrics::EDITOR_TEXT_TOP_PADDING;
                    let y_at = |line: usize, top: f32| pad + (line as f32 - top) * line_height;
                    let (mut to_left, mut to_right) = (Vec::new(), Vec::new());
                    for (conflict, mid) in self.spans.iter().enumerate() {
                        let done = self.result.is_resolved(conflict, &text);
                        let middle_at = (y_at(mid.start, middle), y_at(mid.end, middle));
                        if let Some(side) = self.left.spans.get(conflict) {
                            to_left.push(Link {
                                from: (y_at(side.start, left_top), y_at(side.end, left_top)),
                                to: middle_at,
                                done,
                            });
                        }
                        if let Some(side) = self.right.spans.get(conflict) {
                            to_right.push(Link {
                                from: middle_at,
                                to: (y_at(side.start, right_top), y_at(side.end, right_top)),
                                done,
                            });
                        }
                    }
                    for (conflict, span) in self.spans.iter().enumerate() {
                        let y = metrics::EDITOR_TEXT_TOP_PADDING + span.start as f32 * line_height
                            - top;
                        if !self.result.is_resolved(conflict, &text)
                            || y < -line_height
                            || y > height.max(1200.0)
                        {
                            continue;
                        }
                        reverts = reverts.child(
                            div()
                                .id(SharedString::from(format!("revert-{conflict}")))
                                .absolute()
                                .top(px(y))
                                .right(px(0.0))
                                .px(px(6.0))
                                .rounded(px(3.0))
                                .border_1()
                                .border_color(color(ui.popup_border))
                                .bg(color(ui.popup_background))
                                .hover(move |style| style.bg(hover))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.revert(conflict, cx);
                                }))
                                .child("\u{00d7}"),
                        );
                    }
                    columns = columns
                        .child(left)
                        .child(self.connector(to_left))
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w(px(0.0))
                                .child(editor)
                                .child(reverts),
                        )
                        .child(self.connector(to_right))
                        .child(right);
                }
            }
        }
        let ready = matches!(self.state, State::Ready) && self.open == 0;
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(ui.popup_background))
            .text_color(color(ui.tree_foreground))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .child(SharedString::from(format!(
                        "Merge Revisions for {}",
                        self.relative
                    )))
                    .children(self.problem.clone().map(|problem| {
                        div()
                            .text_color(color(self.theme.editor.error))
                            .child(SharedString::from(problem))
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(10.0))
                    .pb(px(4.0))
                    .child(button("merge-previous".into(), "\u{2191}", false).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.go_to_conflict(false, cx)),
                    ))
                    .child(button("merge-next".into(), "\u{2193}", false).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.go_to_conflict(true, cx)),
                    ))
                    .child(div().ml_auto().text_color(muted).child(SharedString::from(
                        match self.open {
                            0 => "All conflicts resolved".to_owned(),
                            1 => "1 conflict".to_owned(),
                            left => format!("{left} conflicts"),
                        },
                    ))),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .px(px(4.0))
                    .child(header(format!("Changes from {}", self.labels.0)))
                    .child(div().w(px(CONNECTOR_WIDTH)).flex_none())
                    .child(header(format!("Result  {}", self.relative)))
                    .child(div().w(px(CONNECTOR_WIDTH)).flex_none())
                    .child(header(format!("Changes from {}", self.labels.1))),
            )
            .child(columns)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .gap(px(8.0))
                    .p(px(10.0))
                    .child(
                        button("merge-left".into(), "Accept Left", false).on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| this.take_all(yours_choice, cx),
                        )),
                    )
                    .child(
                        button("merge-right".into(), "Accept Right", false).on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| this.take_all(theirs_choice, cx),
                        )),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child(button("merge-cancel".into(), "Cancel", false).on_click(
                                cx.listener(|_, _: &ClickEvent, _, cx| {
                                    cx.emit(MergeViewEvent::Cancelled)
                                }),
                            ))
                            .child(
                                button(
                                    "merge-apply".into(),
                                    if self.busy {
                                        "Applying..."
                                    } else {
                                        "Apply Changes"
                                    },
                                    ready,
                                )
                                .on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| this.apply(cx)),
                                ),
                            ),
                    ),
            )
    }
}
