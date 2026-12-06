//! `Merge...` of a file in conflict, like PhpStorm's dialog: yours on the left, the result in the
//! middle, theirs on the right. A conflict is taken into the result with the arrows; `Apply` writes
//! the result.

use std::path::PathBuf;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, Rgba, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_vcs::{
    Choice, Operation, Repository, Segment, parse_conflicts, resolve, three_way_conflicts,
};

use crate::theme::Theme;
use crate::window::color;

/// What the view tells the window.
pub(crate) enum MergeViewEvent {
    /// The file was written and marked as resolved.
    Resolved(String),
    /// `Cancel`: nothing was changed.
    Cancelled,
}

enum State {
    Loading,
    Ready,
    Failed(String),
}

/// The conflicts of one file.
pub(crate) struct MergeView {
    theme: Theme,
    focus: FocusHandle,
    repository: Repository,
    /// The path in the repository, with `/`.
    relative: String,
    state: State,
    segments: Vec<Segment>,
    choices: Vec<Option<Choice>>,
    /// During a rebase the first section is the other side's.
    swapped: bool,
    /// The text the conflicts started from, where it could be found.
    bases: Vec<Option<String>>,
    /// The conflict the toolbar is at.
    current: usize,
    /// The row of the list each conflict is in.
    conflict_rows: Vec<usize>,
    scroll: ScrollHandle,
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
                        let conflicts = this
                            .segments
                            .iter()
                            .filter(|s| matches!(s, Segment::Conflict { .. }))
                            .count();
                        this.choices = vec![None; conflicts];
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
                        this.state = State::Ready;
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
            focus: cx.focus_handle(),
            repository,
            relative,
            state: State::Loading,
            segments: Vec::new(),
            choices: Vec::new(),
            swapped: false,
            bases: Vec::new(),
            current: 0,
            conflict_rows: Vec::new(),
            scroll: ScrollHandle::new(),
            labels: (String::from("yours"), String::from("theirs")),
            problem: None,
            busy: false,
        }
    }

    /// The arrow of a column: takes that side into the result; taking the other side too keeps
    /// both.
    fn take(&mut self, conflict: usize, mine: Choice, other: Choice, cx: &mut Context<Self>) {
        let Some(slot) = self.choices.get_mut(conflict) else {
            return;
        };
        *slot = Some(if *slot == Some(other) {
            Choice::Both
        } else {
            mine
        });
        cx.notify();
    }

    /// The cross of a column: ignores that side, so the other one is the result.
    fn set(&mut self, conflict: usize, choice: Choice, cx: &mut Context<Self>) {
        if let Some(slot) = self.choices.get_mut(conflict) {
            *slot = Some(choice);
            cx.notify();
        }
    }

    /// The toolbar arrows: scrolls to the next or the previous conflict.
    fn go_to_conflict(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.conflict_rows.len();
        if count == 0 {
            return;
        }
        self.current = if forward {
            (self.current + 1) % count
        } else {
            (self.current + count - 1) % count
        };
        self.scroll.scroll_to_item(self.conflict_rows[self.current]);
        cx.notify();
    }

    /// `Accept Left` and `Accept Right`: the same side for every conflict.
    pub(crate) fn take_all(&mut self, choice: Choice, cx: &mut Context<Self>) {
        self.choices
            .iter_mut()
            .for_each(|slot| *slot = Some(choice));
        cx.notify();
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

    /// The number of conflicts and of the ones with a choice.
    #[cfg(test)]
    pub(crate) fn progress(&self) -> (usize, usize) {
        (self.choices.iter().flatten().count(), self.choices.len())
    }

    /// Writes the result and marks the file as resolved.
    pub(crate) fn apply(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let none_left = self.segments.iter().all(|s| matches!(s, Segment::Text(_)));
        let text = if none_left {
            None
        } else {
            match resolve(&self.segments, &self.choices) {
                Some(text) => Some(text),
                None => {
                    self.problem = Some("Resolve every conflict first".to_owned());
                    cx.notify();
                    return;
                }
            }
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
}

/// The file on disk.
fn file_of(repository: &Repository, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(repository.root().to_owned(), |path, part| path.join(part))
}

impl Render for MergeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let hover = color(ui.hover_background);
        let tint = Rgba {
            a: 0.18,
            ..color(self.theme.editor.error)
        };
        let (done, total) = (self.choices.iter().flatten().count(), self.choices.len());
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
        let lines = |text: &str, start: usize| {
            let mut column = div().flex().flex_col();
            for (offset, line) in text.lines().enumerate() {
                let shown = if line.is_empty() { " " } else { line };
                column = column.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(10.0))
                        .whitespace_nowrap()
                        .child(
                            div()
                                .w(px(28.0))
                                .flex_none()
                                .text_color(muted)
                                .child(SharedString::from((start + offset).to_string())),
                        )
                        .child(SharedString::from(shown.to_owned())),
                );
            }
            column
        };
        let cell = || div().flex_1().min_w(px(0.0)).overflow_hidden().px(px(6.0));
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut conflict_rows: Vec<usize> = Vec::new();
        match &self.state {
            State::Loading => rows.push(div().p(px(8.0)).child("Loading...").into_any_element()),
            State::Failed(problem) => rows.push(
                div()
                    .p(px(8.0))
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone()))
                    .into_any_element(),
            ),
            State::Ready => {
                let mut index = 0;
                // The next line number of each column.
                let (mut left, mut mid, mut right) = (1usize, 1usize, 1usize);
                for segment in &self.segments {
                    match segment {
                        Segment::Text(text) => {
                            rows.push(
                                div()
                                    .flex()
                                    .flex_row()
                                    .child(cell().child(lines(text, left)))
                                    .child(cell().child(lines(text, mid)))
                                    .child(cell().child(lines(text, right)))
                                    .into_any_element(),
                            );
                            let count = text.lines().count();
                            (left, mid, right) = (left + count, mid + count, right + count);
                        }
                        Segment::Conflict { first, second } => {
                            let conflict = index;
                            index += 1;
                            let (yours, theirs) = if self.swapped {
                                (second, first)
                            } else {
                                (first, second)
                            };
                            let chosen = self.choices.get(conflict).copied().flatten();
                            let result = chosen.and_then(|choice| {
                                resolve(
                                    &[Segment::Conflict {
                                        first: first.clone(),
                                        second: second.clone(),
                                    }],
                                    &[Some(choice)],
                                )
                            });
                            let arrow = |id: String, label: &'static str| {
                                div()
                                    .id(SharedString::from(id))
                                    .flex_none()
                                    .px(px(6.0))
                                    .rounded(px(3.0))
                                    .border_1()
                                    .border_color(color(ui.popup_border))
                                    .hover(move |style| style.bg(color(ui.selection_background)))
                                    .child(label)
                            };
                            let base = self.bases.get(conflict).cloned().flatten();
                            let middle = match &result {
                                Some(text) => div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .child(div().flex_1().min_w(px(0.0)).child(lines(text, mid)))
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("revert-{conflict}")))
                                            .flex_none()
                                            .px(px(4.0))
                                            .text_color(muted)
                                            .hover(move |style| style.bg(hover))
                                            .on_click(cx.listener(
                                                move |this, _: &ClickEvent, _, cx| {
                                                    if let Some(slot) =
                                                        this.choices.get_mut(conflict)
                                                    {
                                                        *slot = None;
                                                    }
                                                    cx.notify();
                                                },
                                            ))
                                            .child("\u{00d7}"),
                                    ),
                                None => match &base {
                                    Some(base) if !base.is_empty() => div().child(lines(base, mid)),
                                    _ => div().text_color(muted).child("Resolve this conflict"),
                                },
                            };
                            rows.push(
                                div()
                                    .flex()
                                    .flex_row()
                                    .bg(tint)
                                    .child(
                                        cell().child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w(px(0.0))
                                                        .child(lines(yours, left)),
                                                )
                                                .child(
                                                    arrow(
                                                        format!("ignore-yours-{conflict}"),
                                                        "\u{00d7}",
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _: &ClickEvent, _, cx| {
                                                            this.set(conflict, theirs_choice, cx);
                                                        },
                                                    )),
                                                )
                                                .child(
                                                    arrow(
                                                        format!("take-yours-{conflict}"),
                                                        "\u{00bb}",
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _: &ClickEvent, _, cx| {
                                                            this.take(
                                                                conflict,
                                                                yours_choice,
                                                                theirs_choice,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                                ),
                                        ),
                                    )
                                    .child(cell().child(middle))
                                    .child(
                                        cell().child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .gap(px(6.0))
                                                .child(
                                                    arrow(
                                                        format!("take-theirs-{conflict}"),
                                                        "\u{00ab}",
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _: &ClickEvent, _, cx| {
                                                            this.take(
                                                                conflict,
                                                                theirs_choice,
                                                                yours_choice,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                                )
                                                .child(
                                                    arrow(
                                                        format!("ignore-theirs-{conflict}"),
                                                        "\u{00d7}",
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _: &ClickEvent, _, cx| {
                                                            this.set(conflict, yours_choice, cx);
                                                        },
                                                    )),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w(px(0.0))
                                                        .child(lines(theirs, right)),
                                                ),
                                        ),
                                    )
                                    .into_any_element(),
                            );
                            left += yours.lines().count();
                            right += theirs.lines().count();
                            mid += match (&result, &base) {
                                (Some(text), _) | (None, Some(text)) => text.lines().count(),
                                (None, None) => 0,
                            };
                            conflict_rows.push(rows.len() - 1);
                        }
                    }
                }
            }
        }
        self.conflict_rows = conflict_rows;
        let ready = matches!(self.state, State::Ready) && (total == 0 || done == total);
        let header = |label: String| cell().text_color(muted).child(SharedString::from(label));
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
                        match total - done {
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
                    .child(header(format!("Result  {}", self.relative)))
                    .child(header(format!("Changes from {}", self.labels.1))),
            )
            .child(
                div()
                    .id("merge-rows")
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .px(px(4.0))
                    .font_family("JetBrains Mono")
                    .children(rows),
            )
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
