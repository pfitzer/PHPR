//! `Merge...` of a file in conflict: every conflict with the two versions side by side, a choice
//! for each one and `Apply`.

use std::path::PathBuf;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_vcs::{Choice, Operation, Repository, Segment, parse_conflicts, resolve};

use crate::theme::Theme;
use crate::window::color;

/// Lines of the surrounding text that are shown above and below a conflict.
const CONTEXT: usize = 2;

/// What the view tells the window.
pub(crate) enum MergeViewEvent {
    /// The file was written and marked as resolved.
    Resolved(String),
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
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn(async move {
                    let text = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
                    let rebasing = reader.branches().map_err(|err| err.to_string())?.operation
                        == Some(Operation::Rebasing);
                    Ok::<_, String>((text, rebasing))
                })
                .await;
            this.update(cx, |this, cx| {
                match loaded {
                    Ok((text, rebasing)) => {
                        this.segments = parse_conflicts(&text);
                        let conflicts = this
                            .segments
                            .iter()
                            .filter(|s| matches!(s, Segment::Conflict { .. }))
                            .count();
                        this.choices = vec![None; conflicts];
                        this.swapped = rebasing;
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
            problem: None,
            busy: false,
        }
    }

    /// Takes a side for one conflict. `yours` is relative to the sections as they are shown.
    pub(crate) fn choose(&mut self, conflict: usize, choice: Choice, cx: &mut Context<Self>) {
        if let Some(slot) = self.choices.get_mut(conflict) {
            *slot = Some(choice);
            cx.notify();
        }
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

    /// Lines of text to show above (`false`) or below a conflict.
    fn context(text: &str, below: bool) -> Vec<String> {
        let lines: Vec<&str> = text.lines().collect();
        let picked = if below {
            lines.iter().take(CONTEXT).copied().collect::<Vec<_>>()
        } else {
            lines
                .iter()
                .skip(lines.len().saturating_sub(CONTEXT))
                .copied()
                .collect()
        };
        picked.into_iter().map(str::to_owned).collect()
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
        let (done, total) = (self.choices.iter().flatten().count(), self.choices.len());
        let button = |id: SharedString, label: &'static str, chosen: bool| {
            let border = if chosen {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            };
            div()
                .id(id)
                .px(px(10.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(border))
                .whitespace_nowrap()
                .hover(move |style| style.bg(hover))
                .child(label)
        };
        let mut blocks: Vec<AnyElement> = Vec::new();
        match &self.state {
            State::Loading => blocks.push(div().p(px(8.0)).child("Loading...").into_any_element()),
            State::Failed(problem) => blocks.push(
                div()
                    .p(px(8.0))
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone()))
                    .into_any_element(),
            ),
            State::Ready if total == 0 => blocks.push(
                div()
                    .p(px(8.0))
                    .text_color(muted)
                    .child("There are no conflict markers left in this file. Apply marks it as resolved.")
                    .into_any_element(),
            ),
            State::Ready => {
                let mut index = 0;
                for (position, segment) in self.segments.iter().enumerate() {
                    let Segment::Conflict { first, second } = segment else {
                        continue;
                    };
                    let conflict = index;
                    index += 1;
                    let (yours, theirs) = if self.swapped { (second, first) } else { (first, second) };
                    // `First`/`Second` are the sections as written; the buttons say who owns them.
                    let (yours_choice, theirs_choice) = if self.swapped {
                        (Choice::Second, Choice::First)
                    } else {
                        (Choice::First, Choice::Second)
                    };
                    let chosen = self.choices.get(conflict).copied().flatten();
                    let before = match position.checked_sub(1).and_then(|p| self.segments.get(p)) {
                        Some(Segment::Text(text)) => Self::context(text, false),
                        _ => Vec::new(),
                    };
                    let after = match self.segments.get(position + 1) {
                        Some(Segment::Text(text)) => Self::context(text, true),
                        _ => Vec::new(),
                    };
                    let lines = |text: &str, highlight: bool| {
                        let mut column = div()
                            .flex_1()
                            .min_w(px(0.0))
                            .p(px(4.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(color(if highlight {
                                ui.tab_selected_underline
                            } else {
                                ui.popup_border
                            }));
                        for line in text.lines() {
                            column = column.child(SharedString::from(if line.is_empty() {
                                " ".to_owned()
                            } else {
                                line.to_owned()
                            }));
                        }
                        column
                    };
                    let yours_chosen = matches!(chosen, Some(c) if c == yours_choice || c == Choice::Both);
                    let theirs_chosen = matches!(chosen, Some(c) if c == theirs_choice || c == Choice::Both);
                    let context = |lines: Vec<String>| {
                        div().text_color(muted).children(
                            lines
                                .into_iter()
                                .map(|line| div().child(SharedString::from(if line.is_empty() { " ".to_owned() } else { line }))),
                        )
                    };
                    blocks.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .p(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(8.0))
                                    .items_center()
                                    .child(SharedString::from(format!(
                                        "Conflict {} of {total}",
                                        conflict + 1
                                    )))
                                    .child(button(format!("accept-yours-{conflict}").into(), "Accept Yours", yours_chosen && !theirs_chosen)
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.choose(conflict, yours_choice, cx))))
                                    .child(button(format!("accept-theirs-{conflict}").into(), "Accept Theirs", theirs_chosen && !yours_chosen)
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.choose(conflict, theirs_choice, cx))))
                                    .child(button(format!("accept-both-{conflict}").into(), "Accept Both", yours_chosen && theirs_chosen)
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.choose(conflict, Choice::Both, cx)))),
                            )
                            .child(context(before))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(8.0))
                                    .child(div().flex_1().flex().flex_col().gap(px(2.0)).child(div().text_color(muted).child("Yours")).child(lines(yours, yours_chosen)))
                                    .child(div().flex_1().flex().flex_col().gap(px(2.0)).child(div().text_color(muted).child("Theirs")).child(lines(theirs, theirs_chosen))),
                            )
                            .child(context(after))
                            .into_any_element(),
                    );
                }
            }
        }
        let ready = matches!(self.state, State::Ready) && (total == 0 || done == total);
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(ui.tree_background))
            .text_color(color(ui.tree_foreground))
            .font_family("JetBrains Mono")
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(SharedString::from(self.relative.clone()))
                    .child(div().text_color(muted).child(SharedString::from(format!(
                        "{done} of {total} conflicts resolved"
                    ))))
                    .children(self.problem.clone().map(|problem| {
                        div()
                            .text_color(color(self.theme.editor.error))
                            .child(SharedString::from(problem))
                    }))
                    .child(
                        div().ml_auto().child(
                            button(
                                "merge-apply".into(),
                                if self.busy { "Applying..." } else { "Apply" },
                                ready,
                            )
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.apply(cx))),
                        ),
                    ),
            )
            .child(
                div()
                    .id("merge-blocks")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .children(blocks),
            )
    }
}
