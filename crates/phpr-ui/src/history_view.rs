//! `Show History` of a file: its commits, and the change each one made.

use std::path::PathBuf;

use gpui_kit::gpui::{
    AppContext as _, ClickEvent, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, div, px, uniform_list,
};
use jiff::{Timestamp, tz::TimeZone};
use phpr_syntax::SyntaxTheme;
use phpr_vcs::{FileCommit, Repository};

use crate::diff_view::{DiffFile, DiffView, Revisions};
use crate::theme::Theme;
use crate::window::color;

const ROW_HEIGHT: f32 = 24.0;

/// When a commit was written, as the list shows it.
pub(crate) fn date(seconds: i64) -> String {
    Timestamp::from_second(seconds).map_or_else(
        |_| String::new(),
        |time| {
            time.to_zoned_datetime(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        },
    )
}

enum State {
    Loading,
    Ready(Vec<FileCommit>),
    Failed(String),
}

/// The history of one file.
pub(crate) struct HistoryView {
    theme: Theme,
    syntax: SyntaxTheme,
    focus: FocusHandle,
    repository: Repository,
    state: State,
    selected: usize,
    diff: Option<Entity<DiffView>>,
    scroll: UniformListScrollHandle,
}

impl Focusable for HistoryView {
    fn focus_handle(&self, _cx: &gpui_kit::gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl HistoryView {
    pub(crate) fn new(
        theme: Theme,
        syntax: SyntaxTheme,
        repository: Repository,
        file: PathBuf,
        cx: &mut Context<Self>,
    ) -> HistoryView {
        let (reader, target) = (repository.clone(), file.clone());
        cx.spawn(async move |this, cx| {
            let commits = cx
                .background_spawn(async move { reader.file_history(&target) })
                .await;
            this.update(cx, |this, cx| {
                this.state = match commits {
                    Ok(commits) => State::Ready(commits),
                    Err(err) => State::Failed(err.to_string()),
                };
                this.select(0, cx);
            })
            .ok();
        })
        .detach();
        HistoryView {
            theme,
            syntax,
            focus: cx.focus_handle(),
            repository,
            state: State::Loading,
            selected: 0,
            diff: None,
            scroll: UniformListScrollHandle::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn subjects(&self) -> Option<Vec<String>> {
        match &self.state {
            State::Ready(commits) => Some(commits.iter().map(|c| c.subject.clone()).collect()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn has_diff(&self) -> bool {
        self.diff.is_some()
    }

    /// Shows what a commit changed in the file.
    pub(crate) fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let State::Ready(commits) = &self.state else {
            cx.notify();
            return;
        };
        let Some(commit) = commits.get(index) else {
            cx.notify();
            return;
        };
        self.selected = index;
        let root = self.repository.root().to_owned();
        let at = |name: &str| {
            name.split('/')
                .fold(root.clone(), |path, part| path.join(part))
        };
        // After a rename the parent has the file under its old name: the next entry's.
        let before = commits
            .get(index + 1)
            .map_or(commit.path.as_str(), |c| &c.path);
        let file = DiffFile {
            path: at(&commit.path),
            committed: at(&commit.path),
            name: commit.path.clone(),
            new: false,
            revisions: Some(Revisions {
                old: commit.parent.clone().map(|parent| (parent, at(before))),
                new: (commit.id.clone(), at(&commit.path)),
            }),
        };
        let (theme, syntax, repository) = (
            self.theme.clone(),
            self.syntax.clone(),
            self.repository.clone(),
        );
        self.diff = Some(cx.new(|cx| DiffView::embedded(theme, syntax, repository, file, cx)));
        cx.notify();
    }
}

impl Render for HistoryView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let editor = &self.theme.editor;
        let muted = color(ui.menu_disabled_foreground);
        let list: gpui_kit::gpui::AnyElement = match &self.state {
            State::Loading => div().p(px(8.0)).child("Loading...").into_any_element(),
            State::Failed(problem) => div()
                .p(px(8.0))
                .text_color(color(editor.error))
                .child(SharedString::from(problem.clone()))
                .into_any_element(),
            State::Ready(commits) if commits.is_empty() => div()
                .p(px(8.0))
                .text_color(muted)
                .child("This file has no commits yet")
                .into_any_element(),
            State::Ready(commits) => {
                let rows: Vec<(String, String, String)> = commits
                    .iter()
                    .map(|c| (c.subject.clone(), c.author.clone(), date(c.time)))
                    .collect();
                let selected = self.selected;
                let (select_bg, select_fg) = (
                    color(ui.selection_background),
                    color(ui.selection_foreground),
                );
                uniform_list(
                    "history-rows",
                    rows.len(),
                    cx.processor(
                        move |_this: &mut HistoryView, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|index| {
                                    let (subject, author, when) = &rows[index];
                                    let mut row = div()
                                        .id(SharedString::from(format!("commit-{index}")))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(12.0))
                                        .h(px(ROW_HEIGHT))
                                        .px(px(8.0))
                                        .whitespace_nowrap()
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, _, cx| {
                                                this.select(index, cx)
                                            },
                                        ))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .overflow_hidden()
                                                .child(SharedString::from(subject.clone())),
                                        )
                                        .child(SharedString::from(author.clone()))
                                        .child(SharedString::from(when.clone()));
                                    if index == selected {
                                        row = row.bg(select_bg).text_color(select_fg);
                                    }
                                    row
                                })
                                .collect()
                        },
                    ),
                )
                .track_scroll(&self.scroll)
                .size_full()
                .into_any_element()
            }
        };
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_row()
            .bg(color(editor.background))
            .child(
                div()
                    .w(px(430.0))
                    .flex_none()
                    .h_full()
                    .border_r_1()
                    .border_color(color(ui.border))
                    .child(list),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .children(self.diff.clone()),
            )
    }
}
