//! The `Worktrees` tab of the Git tool window: the worktrees of the repository with their
//! branches, and what to do with them (`Add`, `Open Worktree`, `Delete`, `Prune`, `Refresh`, and
//! `Lock` or `Unlock` in the context menu).

use std::path::PathBuf;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, EventEmitter, FocusHandle, Focusable,
    FontWeight, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    div, px,
};
use phpr_vcs::{Repository, Worktree};

use crate::theme::Theme;
use crate::window::color;

const ROW_HEIGHT: f32 = 40.0;

/// What the view asks the window to do.
pub(crate) enum WorktreesEvent {
    /// `New Worktree...`
    New,
    /// `Open Worktree`: the folder as the project.
    Open(PathBuf),
    /// `Delete...`
    Delete(PathBuf),
    /// `Prune`: the folders that are gone.
    Prune(Vec<PathBuf>),
    /// A right click on a row: its context menu.
    ContextMenu(Worktree, Point<Pixels>),
}

enum State {
    Loading,
    Ready,
    Failed(String),
}

/// The worktrees of a repository.
pub(crate) struct WorktreesView {
    theme: Theme,
    focus: FocusHandle,
    repository: Repository,
    state: State,
    trees: Vec<Worktree>,
    selected: Option<usize>,
    /// Identifies the latest list; answers of an older one are dropped.
    generation: u64,
}

impl EventEmitter<WorktreesEvent> for WorktreesView {}

impl Focusable for WorktreesView {
    fn focus_handle(&self, _cx: &gpui_kit::gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl WorktreesView {
    pub(crate) fn new(
        theme: Theme,
        repository: Repository,
        cx: &mut Context<Self>,
    ) -> WorktreesView {
        let mut view = WorktreesView {
            theme,
            focus: cx.focus_handle(),
            repository,
            state: State::Loading,
            trees: Vec::new(),
            selected: None,
            generation: 0,
        };
        view.reload(cx);
        view
    }

    /// `Refresh`: reads the list again, keeping the selected folder if it is still there.
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let repository = self.repository.clone();
        cx.spawn(async move |this, cx| {
            let trees = cx
                .background_spawn(async move { repository.worktrees() })
                .await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                match trees {
                    Ok(trees) => {
                        let keep = this.selected_path();
                        this.trees = trees;
                        this.state = State::Ready;
                        this.selected = keep
                            .and_then(|path| this.trees.iter().position(|tree| tree.path == path))
                            .or_else(|| this.trees.iter().position(|tree| tree.current));
                    }
                    Err(err) => {
                        this.trees.clear();
                        this.selected = None;
                        this.state = State::Failed(err.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn selected_path(&self) -> Option<PathBuf> {
        self.selected
            .and_then(|i| self.trees.get(i))
            .map(|tree| tree.path.clone())
    }

    /// The folders git would prune.
    fn prunable(&self) -> Vec<PathBuf> {
        self.trees
            .iter()
            .filter(|tree| tree.prunable.is_some())
            .map(|tree| tree.path.clone())
            .collect()
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.selected_path() {
            cx.emit(WorktreesEvent::Open(path));
        }
    }

    fn delete_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.selected_path() {
            cx.emit(WorktreesEvent::Delete(path));
        }
    }

    /// A right click on a row: selects it and asks for its context menu.
    fn row_menu(
        &mut self,
        index: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tree) = self.trees.get(index).cloned() else {
            return;
        };
        window.focus(&self.focus, cx);
        self.selected = Some(index);
        cx.emit(WorktreesEvent::ContextMenu(tree, event.position));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn locked(&self) -> Vec<bool> {
        self.trees
            .iter()
            .map(|tree| tree.locked.is_some())
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn paths(&self) -> Vec<PathBuf> {
        self.trees.iter().map(|tree| tree.path.clone()).collect()
    }

    #[cfg(test)]
    pub(crate) fn branches(&self) -> Vec<Option<String>> {
        self.trees.iter().map(|tree| tree.branch.clone()).collect()
    }

    #[cfg(test)]
    pub(crate) fn current_index(&self) -> Option<usize> {
        self.trees.iter().position(|tree| tree.current)
    }

    #[cfg(test)]
    pub(crate) fn prunable_paths(&self) -> Vec<PathBuf> {
        self.prunable()
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let count = self.trees.len();
        match event.keystroke.key.as_str() {
            "down" if count > 0 => {
                self.selected = Some(self.selected.map_or(0, |i| (i + 1).min(count - 1)));
            }
            "up" if count > 0 => {
                self.selected = Some(self.selected.map_or(0, |i| i.saturating_sub(1)));
            }
            "enter" if !event.is_held => self.open_selected(cx),
            "delete" => self.delete_selected(cx),
            _ => {}
        }
    }
}

impl Render for WorktreesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let editor = &self.theme.editor;
        let muted = color(ui.menu_disabled_foreground);
        let hover = color(ui.hover_background);
        let (select_bg, select_fg) = (
            color(ui.selection_background),
            color(ui.selection_foreground),
        );
        let button = |id: &'static str, label: &'static str, enabled: bool| {
            let mut button = div().id(id).px(px(8.0)).py(px(2.0)).rounded(px(4.0));
            button = if enabled {
                button.hover(move |style| style.bg(hover))
            } else {
                button.text_color(muted)
            };
            button.child(label)
        };
        let selected = self.selected.and_then(|i| self.trees.get(i));
        // The open one and the one with the repository cannot be deleted.
        let can_delete = selected.is_some_and(|tree| !tree.main && !tree.current);
        let can_open = selected.is_some_and(|tree| !tree.current && tree.prunable.is_none());
        let toolbar = div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(4.0))
            .px(px(6.0))
            .py(px(4.0))
            .child(
                button("worktree-add", "Add", true)
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(WorktreesEvent::New))),
            )
            .child(
                button("worktree-open", "Open Worktree", can_open)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_selected(cx))),
            )
            .child(
                button("worktree-delete", "Delete\u{2026}", can_delete)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.delete_selected(cx))),
            )
            .child(
                button("worktree-prune", "Prune", true).on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| cx.emit(WorktreesEvent::Prune(this.prunable())),
                )),
            )
            .child(
                button("worktree-refresh", "Refresh", true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reload(cx))),
            );
        let list: AnyElement = match &self.state {
            State::Loading => div().p(px(8.0)).child("Loading...").into_any_element(),
            State::Failed(problem) => div()
                .p(px(8.0))
                .text_color(color(editor.error))
                .child(SharedString::from(problem.clone()))
                .into_any_element(),
            State::Ready if self.trees.len() < 2 => div()
                .p(px(8.0))
                .text_color(muted)
                .child("No linked worktrees")
                .into_any_element(),
            State::Ready => {
                let mut rows = div()
                    .id("worktree-rows")
                    .flex()
                    .flex_col()
                    .size_full()
                    .overflow_y_scroll();
                for (index, tree) in self.trees.iter().enumerate() {
                    let name = tree
                        .path
                        .file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                    let branch = tree
                        .branch
                        .clone()
                        .unwrap_or_else(|| "<detached>".to_owned());
                    let mut notes = Vec::new();
                    if tree.main {
                        notes.push("Main worktree");
                    }
                    if tree.locked.is_some() {
                        notes.push("Locked");
                    }
                    if tree.prunable.is_some() {
                        notes.push("Prunable");
                    }
                    let is_selected = self.selected == Some(index);
                    let (text, subtext) = if is_selected {
                        (select_fg, select_fg)
                    } else {
                        (color(ui.foreground), muted)
                    };
                    let mut title = div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .text_color(text)
                        .child(SharedString::from(name));
                    if tree.current {
                        title = title.font_weight(FontWeight::BOLD).child("\u{2713}");
                    }
                    let mut row =
                        div()
                            .id(SharedString::from(format!("worktree-{index}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .h(px(ROW_HEIGHT))
                            .flex_none()
                            .px(px(8.0))
                            .whitespace_nowrap()
                            .debug_selector(move || format!("worktree-{index}"))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                    this.row_menu(index, event, window, cx);
                                }),
                            )
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                window.focus(&this.focus, cx);
                                this.selected = Some(index);
                                if event.click_count() >= 2 {
                                    this.open_selected(cx);
                                }
                                cx.notify();
                            }))
                            .child(
                                div().flex().flex_col().min_w(px(0.0)).child(title).child(
                                    div().text_color(subtext).child(SharedString::from(branch)),
                                ),
                            )
                            .child(
                                div()
                                    .text_color(subtext)
                                    .child(SharedString::from(notes.join(", "))),
                            );
                    if is_selected {
                        row = row.bg(select_bg);
                    }
                    rows = rows.child(row);
                }
                rows.into_any_element()
            }
        };
        let path = self
            .selected
            .and_then(|i| self.trees.get(i))
            .map(|tree| tree.path.to_string_lossy().into_owned())
            .unwrap_or_default();
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(editor.background))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.focus.is_focused(window) {
                    this.key_down(event, cx);
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .child(toolbar)
            .child(div().flex_1().min_h(px(0.0)).child(list))
            .child(
                div()
                    .flex_none()
                    .px(px(8.0))
                    .py(px(2.0))
                    .text_color(muted)
                    .child(SharedString::from(path)),
            )
    }
}
