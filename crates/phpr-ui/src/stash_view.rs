//! The `Stash` tab of the Git tool window: the stashes of the repository, what the selected one
//! changed, and `Pop`, `Apply`, `Drop` and `Clear`.

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, div, px,
};
use phpr_vcs::{Repository, Stash, StashFile, Unstash};

use crate::history_view::date;
use crate::theme::Theme;
use crate::window::color;

const ROW_HEIGHT: f32 = 24.0;

/// What a toolbar button does to the selected stash (or to all of them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operation {
    /// `Git.Stash.Pop`
    Pop,
    /// `Git.Stash.Apply`
    Apply,
    /// `Git.Stash.Drop`
    Drop,
    /// `Git.Stash.Clear`
    Clear,
}

enum State {
    Loading,
    Ready,
    Failed(String),
}

/// The stashes of a repository.
pub(crate) struct StashView {
    theme: Theme,
    focus: FocusHandle,
    repository: Repository,
    state: State,
    stashes: Vec<Stash>,
    selected: Option<usize>,
    files: Vec<StashFile>,
    /// Identifies the latest list; answers of an older one are dropped.
    generation: u64,
    /// An operation is running.
    busy: bool,
    /// `Clear` was pressed once and waits for the second press.
    confirm_clear: bool,
    /// What the last operation said.
    notice: Option<(String, bool)>,
}

impl Focusable for StashView {
    fn focus_handle(&self, _cx: &gpui_kit::gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl StashView {
    pub(crate) fn new(theme: Theme, repository: Repository, cx: &mut Context<Self>) -> StashView {
        let mut view = StashView {
            theme,
            focus: cx.focus_handle(),
            repository,
            state: State::Loading,
            stashes: Vec::new(),
            selected: None,
            files: Vec::new(),
            generation: 0,
            busy: false,
            confirm_clear: false,
            notice: None,
        };
        view.reload(cx);
        view
    }

    /// `Refresh Stashes`: reads the list again, keeping the selected position.
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let repository = self.repository.clone();
        cx.spawn(async move |this, cx| {
            let stashes = cx
                .background_spawn(async move { repository.stashes() })
                .await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                match stashes {
                    Ok(stashes) => {
                        let keep = this.selected.unwrap_or(0);
                        this.stashes = stashes;
                        this.state = State::Ready;
                        match this.stashes.len() {
                            0 => {
                                this.selected = None;
                                this.files.clear();
                            }
                            count => this.select(keep.min(count - 1), cx),
                        }
                    }
                    Err(err) => {
                        this.stashes.clear();
                        this.files.clear();
                        this.state = State::Failed(err.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Selects a stash and reads its files.
    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(stash) = self.stashes.get(index) else {
            return;
        };
        let name = stash.name.clone();
        self.selected = Some(index);
        self.files.clear();
        self.confirm_clear = false;
        let repository = self.repository.clone();
        let reader = name.clone();
        cx.spawn(async move |this, cx| {
            let files = cx
                .background_spawn(async move { repository.stash_files(&reader) })
                .await;
            this.update(cx, |this, cx| {
                let current = this
                    .selected
                    .and_then(|i| this.stashes.get(i))
                    .map(|s| &s.name);
                if current == Some(&name) {
                    this.files = files.unwrap_or_default();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn selected_name(&self) -> Option<String> {
        self.selected
            .and_then(|i| self.stashes.get(i))
            .map(|stash| stash.name.clone())
    }

    /// Runs an operation off the UI thread, then reads the list again.
    pub(crate) fn run(&mut self, operation: Operation, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let name = self.selected_name();
        if operation != Operation::Clear && name.is_none() {
            return;
        }
        // Clearing cannot be undone: it needs a second press.
        if operation == Operation::Clear {
            if self.stashes.is_empty() {
                return;
            }
            if !self.confirm_clear {
                self.confirm_clear = true;
                cx.notify();
                return;
            }
        }
        self.confirm_clear = false;
        self.busy = true;
        self.notice = None;
        let repository = self.repository.clone();
        let target = name.clone().unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    match operation {
                        Operation::Pop => repository.unstash(
                            &target,
                            &Unstash {
                                pop: true,
                                ..Unstash::default()
                            },
                        ),
                        Operation::Apply => repository.unstash(&target, &Unstash::default()),
                        Operation::Drop => repository.drop_stash(&target),
                        Operation::Clear => repository.clear_stashes(),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                this.busy = false;
                this.notice = Some(match result {
                    Ok(()) => (
                        match (operation, name) {
                            (Operation::Pop, Some(name)) => format!("Popped {name}"),
                            (Operation::Apply, Some(name)) => format!("Applied {name}"),
                            (Operation::Drop, Some(name)) => format!("Dropped {name}"),
                            _ => "Cleared all stashes".to_owned(),
                        },
                        false,
                    ),
                    Err(err) => (err.to_string(), true),
                });
                this.reload(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn messages(&self) -> Vec<String> {
        self.stashes.iter().map(|s| s.message.clone()).collect()
    }

    #[cfg(test)]
    pub(crate) fn selected_index(&self) -> Option<usize> {
        self.selected
    }

    #[cfg(test)]
    pub(crate) fn file_paths(&self) -> Vec<String> {
        self.files.iter().map(|f| f.path.clone()).collect()
    }

    #[cfg(test)]
    pub(crate) fn notice(&self) -> Option<&(String, bool)> {
        self.notice.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn is_confirming_clear(&self) -> bool {
        self.confirm_clear
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let count = self.stashes.len();
        match event.keystroke.key.as_str() {
            "down" if count > 0 => {
                let next = self.selected.map_or(0, |i| (i + 1).min(count - 1));
                self.select(next, cx);
            }
            "up" if count > 0 => {
                let previous = self.selected.map_or(0, |i| i.saturating_sub(1));
                self.select(previous, cx);
            }
            // `Git.Stash.Drop` uses the shortcut of `$Delete`.
            "delete" => self.run(Operation::Drop, cx),
            "escape" => {
                self.confirm_clear = false;
                cx.notify();
            }
            _ => {}
        }
    }
}

impl Render for StashView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let editor = &self.theme.editor;
        let muted = color(ui.menu_disabled_foreground);
        let hover = color(ui.hover_background);
        let (select_bg, select_fg) = (
            color(ui.selection_background),
            color(ui.selection_foreground),
        );
        let has_selection = self.selected.is_some() && !self.busy;
        let button = |id: &'static str, label: &'static str, enabled: bool| {
            let mut button = div().id(id).px(px(8.0)).py(px(2.0)).rounded(px(4.0));
            button = if enabled {
                button.hover(move |style| style.bg(hover))
            } else {
                button.text_color(muted)
            };
            button.child(label)
        };
        let clear_label = if self.confirm_clear {
            "Clear all?"
        } else {
            "Clear"
        };
        let toolbar =
            div()
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(4.0))
                .px(px(6.0))
                .py(px(4.0))
                .child(button("stash-pop", "Pop", has_selection).on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| this.run(Operation::Pop, cx)),
                ))
                .child(button("stash-apply", "Apply", has_selection).on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| this.run(Operation::Apply, cx)),
                ))
                .child(button("stash-drop", "Drop", has_selection).on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| this.run(Operation::Drop, cx)),
                ))
                .child(
                    button(
                        "stash-clear",
                        clear_label,
                        !self.stashes.is_empty() && !self.busy,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.run(Operation::Clear, cx);
                    })),
                )
                .child(
                    button("stash-refresh", "Refresh", !self.busy)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reload(cx))),
                );
        let list: AnyElement = match &self.state {
            State::Loading => div().p(px(8.0)).child("Loading...").into_any_element(),
            State::Failed(problem) => div()
                .p(px(8.0))
                .text_color(color(editor.error))
                .child(SharedString::from(problem.clone()))
                .into_any_element(),
            State::Ready if self.stashes.is_empty() => div()
                .p(px(8.0))
                .text_color(muted)
                .child("No stashes found")
                .into_any_element(),
            State::Ready => {
                let mut rows = div()
                    .id("stash-rows")
                    .flex()
                    .flex_col()
                    .size_full()
                    .overflow_y_scroll();
                for (index, stash) in self.stashes.iter().enumerate() {
                    let mut row = div()
                        .id(SharedString::from(format!("stash-{index}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .h(px(ROW_HEIGHT))
                        .flex_none()
                        .px(px(8.0))
                        .whitespace_nowrap()
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            window.focus(&this.focus, cx);
                            this.select(index, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .overflow_hidden()
                                .child(SharedString::from(stash.message.clone())),
                        )
                        .child(SharedString::from(stash.branch.clone()))
                        .child(SharedString::from(date(stash.time)));
                    if self.selected == Some(index) {
                        row = row.bg(select_bg).text_color(select_fg);
                    }
                    rows = rows.child(row);
                }
                rows.into_any_element()
            }
        };
        let mut files = div()
            .id("stash-files")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll();
        if self.selected.is_none() {
            files = files.child(
                div()
                    .p(px(8.0))
                    .text_color(muted)
                    .child("Select stash to view changes"),
            );
        }
        for file in &self.files {
            let tint = match file.status {
                'A' => color(self.theme.vcs.added),
                'D' => color(self.theme.vcs.deleted),
                'R' | 'C' => color(self.theme.vcs.renamed),
                _ => color(self.theme.vcs.modified),
            };
            let name = file.path.rsplit('/').next().unwrap_or(&file.path);
            let folder = file.path.rsplit_once('/').map_or("", |(folder, _)| folder);
            files = files.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .gap(px(8.0))
                    .px(px(8.0))
                    .whitespace_nowrap()
                    .child(
                        div()
                            .text_color(tint)
                            .child(SharedString::from(name.to_owned())),
                    )
                    .child(
                        div()
                            .text_color(muted)
                            .child(SharedString::from(folder.to_owned())),
                    ),
            );
        }
        let mut left = div()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(color(ui.border))
            .child(toolbar);
        if let Some((text, failed)) = &self.notice {
            left = left.child(
                div()
                    .px(px(8.0))
                    .pb(px(4.0))
                    .text_color(if *failed { color(editor.error) } else { muted })
                    .child(SharedString::from(text.clone())),
            );
        }
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_row()
            .bg(color(editor.background))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.focus.is_focused(window) {
                    this.key_down(event, cx);
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .child(left.child(div().flex_1().min_h(px(0.0)).child(list)))
            .child(div().w(px(360.0)).flex_none().h_full().child(files))
    }
}
