//! The `Log` tab of the Git tool window: the commits of all branches, newest first, and what the
//! selected one changed.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, Bounds, ClickEvent, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, canvas, div, px, uniform_list,
};
use phpr_syntax::SyntaxTheme;
use phpr_vcs::{
    Branches, CommitChange, CommitRef, GraphBuilder, GraphRow, LogCommit, RefKind, Repository,
};

use crate::diff_view::{DiffFile, DiffView, Revisions};
use crate::graph_view;
use crate::history_view::date;
use crate::log_filters::{Field, Filters, Revision};
use crate::text_field::TextField;
use crate::theme::Theme;
use crate::window::color;

/// The key context of the view (`Tab` moves between its fields).
pub(crate) const KEY_CONTEXT: &str = "Log";

const ROW_HEIGHT: f32 = 24.0;
/// The width of the tree of branches and tags.
const TREE_WIDTH: f32 = 230.0;
/// The authors offered under the `User` field.
const AUTHOR_CHOICES: usize = 6;
/// The share of the width the details (the changes of the commit) start with.
const DETAILS_SHARE: f32 = 0.5;
/// The smallest and the largest share the divider can be dragged to.
const DETAILS_SHARES: (f32, f32) = (0.2, 0.8);
/// Commits read at once.
const PAGE: usize = 300;
/// Pages that are read at most to find a commit that was asked for.
const REVEAL_PAGES: usize = 40;

enum State {
    Loading,
    Ready,
    Failed(String),
}

/// The log of a repository.
pub(crate) struct LogView {
    theme: Theme,
    syntax: SyntaxTheme,
    focus: FocusHandle,
    repository: Repository,
    state: State,
    commits: Vec<LogCommit>,
    /// The graph of the commits, one row each; empty while a search narrows the list (the commits
    /// found are not connected).
    graph: Arc<Vec<GraphRow>>,
    builder: GraphBuilder,
    /// The lanes of the widest row so far.
    lanes: usize,
    /// There may be more commits than are loaded.
    more: bool,
    loading_more: bool,
    /// Identifies the latest list; answers of an older one are dropped.
    generation: u64,
    filters: Filters,
    /// Branches, tags and authors for the tree and the `User` field.
    branches: Branches,
    tags: Vec<String>,
    authors: Vec<String>,
    /// Groups of the tree that are folded (`Local`, `Remote`, `Tags`).
    folded: Vec<&'static str>,
    /// Why the filters could not be applied (a regular expression that is not valid); the list
    /// before stays.
    filter_error: Option<String>,
    selected: Option<usize>,
    changes: Vec<CommitChange>,
    selected_file: usize,
    diff: Option<Entity<DiffView>>,
    scroll: UniformListScrollHandle,
    /// The share of the width that the details take.
    details_share: f32,
    /// Where the view was drawn last, for dragging the divider.
    area: Rc<Cell<Bounds<Pixels>>>,
    /// The divider is being dragged.
    resizing: bool,
    /// A commit to select as soon as it is loaded.
    reveal: Option<(String, usize)>,
}

impl Focusable for LogView {
    fn focus_handle(&self, _cx: &gpui_kit::gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl LogView {
    pub(crate) fn new(
        theme: Theme,
        syntax: SyntaxTheme,
        repository: Repository,
        cx: &mut Context<Self>,
    ) -> LogView {
        let mut view = LogView {
            theme,
            syntax,
            focus: cx.focus_handle(),
            repository,
            state: State::Loading,
            commits: Vec::new(),
            graph: Arc::new(Vec::new()),
            builder: GraphBuilder::new(),
            lanes: 0,
            more: false,
            loading_more: false,
            generation: 0,
            filters: Filters::new(),
            branches: Branches::default(),
            tags: Vec::new(),
            authors: Vec::new(),
            folded: Vec::new(),
            filter_error: None,
            selected: None,
            changes: Vec::new(),
            selected_file: 0,
            diff: None,
            scroll: UniformListScrollHandle::new(),
            details_share: DETAILS_SHARE,
            area: Rc::new(Cell::new(Bounds::default())),
            resizing: false,
            reveal: None,
        };
        view.reload(cx);
        view.load_refs(cx);
        view
    }

    /// Reads the branches, tags and authors for the tree and the `User` field.
    fn load_refs(&mut self, cx: &mut Context<Self>) {
        let repository = self.repository.clone();
        cx.spawn(async move |this, cx| {
            let (branches, tags, authors) = cx
                .background_spawn(async move {
                    (
                        repository.branches(),
                        repository.tags(),
                        repository.authors(),
                    )
                })
                .await;
            this.update(cx, |this, cx| {
                this.branches = branches.unwrap_or_default();
                this.tags = tags.unwrap_or_default();
                this.authors = authors.unwrap_or_default();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The log and the tree read again, after the repository changed.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.reload(cx);
        self.load_refs(cx);
    }

    /// Reads the first page again, for example after a commit or when a filter changed.
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let keep = self
            .selected
            .and_then(|i| self.commits.get(i))
            .map(|c| c.id.clone());
        let (repository, filter) = (self.repository.clone(), self.filters.log_filter());
        self.loading_more = false;
        cx.spawn(async move |this, cx| {
            let commits = cx
                .background_spawn(async move { repository.log_filtered(0, PAGE, &filter) })
                .await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                match commits {
                    Ok(commits) => {
                        this.filter_error = None;
                        this.more = commits.len() == PAGE;
                        this.commits = commits;
                        this.rebuild_graph();
                        this.state = State::Ready;
                        this.selected = None;
                        // The selection stays on the same commit if it is still there.
                        match keep.or_else(|| this.commits.first().map(|c| c.id.clone())) {
                            Some(id) => this.reveal_commit(&id, cx),
                            None => {
                                this.changes.clear();
                                this.diff = None;
                            }
                        }
                    }
                    // A filter that git does not accept (an expression that is not valid, while it
                    // is typed) keeps the list as it was.
                    Err(err) if this.filters.narrows() => {
                        this.filter_error = Some(err.to_string());
                    }
                    Err(err) => {
                        this.commits.clear();
                        this.state = State::Failed(err.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Makes the graph of the commits again, from the first.
    fn rebuild_graph(&mut self) {
        self.builder = GraphBuilder::new();
        self.graph = Arc::new(Vec::new());
        self.lanes = 0;
        self.extend_graph(0);
    }

    /// Adds the rows of the commits from `first` on. The rows made earlier stay as they are.
    fn extend_graph(&mut self, first: usize) {
        // Commits found by a search or a filter are not connected: no graph. Only the choice of a
        // branch keeps the history whole.
        if !self.filters.log_filter().keeps_history_connected() {
            self.graph = Arc::new(Vec::new());
            return;
        }
        let rows = Arc::make_mut(&mut self.graph);
        for commit in self.commits.iter().skip(first) {
            let row = self.builder.push(commit);
            self.lanes = self.lanes.max(row.width());
            rows.push(row);
        }
    }

    /// Reads the next page.
    fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading_more || !self.more {
            return;
        }
        self.loading_more = true;
        let generation = self.generation;
        let (repository, filter, skip) = (
            self.repository.clone(),
            self.filters.log_filter(),
            self.commits.len(),
        );
        cx.spawn(async move |this, cx| {
            let page = cx
                .background_spawn(async move { repository.log_filtered(skip, PAGE, &filter) })
                .await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading_more = false;
                match page {
                    Ok(page) => {
                        this.more = page.len() == PAGE;
                        let first = this.commits.len();
                        this.commits.extend(page);
                        this.extend_graph(first);
                    }
                    Err(_) => this.more = false,
                }
                if let Some((id, _)) = this.reveal.clone() {
                    this.reveal_commit(&id, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Selects the commit with this id and scrolls to it; pages are read until it is found.
    pub(crate) fn reveal_commit(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(index) = self
            .commits
            .iter()
            .position(|c| c.id == id || c.id.starts_with(id))
        {
            self.reveal = None;
            self.select(index, cx);
            self.scroll
                .scroll_to_item(index, gpui_kit::gpui::ScrollStrategy::Center);
            return;
        }
        let tries = self.reveal.as_ref().map_or(0, |(_, tries)| *tries);
        if !self.more || tries >= REVEAL_PAGES {
            self.reveal = None;
            // Not in the list (a filter hides it, or it is very old): show it on its own.
            self.filters.search = TextField::new();
            return;
        }
        self.reveal = Some((id.to_owned(), tries + 1));
        self.load_more(cx);
    }

    /// The commit of the list that is selected, if any.
    #[cfg(test)]
    pub(crate) fn selected_id(&self) -> Option<String> {
        self.selected
            .and_then(|i| self.commits.get(i))
            .map(|c| c.id.clone())
    }

    /// The lane of every commit and whether it is an ancestor of `HEAD`.
    #[cfg(test)]
    pub(crate) fn graph_nodes(&self) -> Vec<(usize, bool)> {
        self.graph
            .iter()
            .map(|row| (row.node, row.reachable))
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn graph_lanes(&self) -> usize {
        self.lanes
    }

    #[cfg(test)]
    pub(crate) fn subjects(&self) -> Vec<String> {
        self.commits.iter().map(|c| c.subject.clone()).collect()
    }

    #[cfg(test)]
    pub(crate) fn changed_paths(&self) -> Vec<String> {
        self.changes.iter().map(|c| c.path.clone()).collect()
    }

    #[cfg(test)]
    pub(crate) fn has_diff(&self) -> bool {
        self.diff.is_some()
    }

    /// Changes the filters and reads the list again.
    #[cfg(test)]
    pub(crate) fn apply(&mut self, change: impl FnOnce(&mut Filters), cx: &mut Context<Self>) {
        change(&mut self.filters);
        self.reload(cx);
    }

    #[cfg(test)]
    pub(crate) fn filter_error(&self) -> Option<&str> {
        self.filter_error.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn tree_names(&self) -> (Vec<String>, Vec<String>, Vec<String>, Vec<String>) {
        (
            self.branches.local.iter().map(|b| b.name.clone()).collect(),
            self.branches.remote.clone(),
            self.tags.clone(),
            self.authors.clone(),
        )
    }

    #[cfg(test)]
    pub(crate) fn set_search(&mut self, text: &str, cx: &mut Context<Self>) {
        self.filters.search = TextField::with_text(text);
        self.reload(cx);
    }

    /// Selects a commit and reads the files it changed.
    pub(crate) fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(commit) = self.commits.get(index) else {
            return;
        };
        let id = commit.id.clone();
        self.selected = Some(index);
        self.changes.clear();
        self.diff = None;
        let repository = self.repository.clone();
        let reader = id.clone();
        cx.spawn(async move |this, cx| {
            let changes = cx
                .background_spawn(async move { repository.commit_changes(&reader) })
                .await;
            this.update(cx, |this, cx| {
                // Another commit was selected meanwhile.
                if this
                    .selected
                    .and_then(|i| this.commits.get(i))
                    .map(|c| &c.id)
                    != Some(&id)
                {
                    return;
                }
                this.changes = changes.unwrap_or_default();
                this.select_file(0, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Shows the change of one file of the selected commit.
    fn select_file(&mut self, index: usize, cx: &mut Context<Self>) {
        let (Some(commit), Some(change)) = (
            self.selected.and_then(|i| self.commits.get(i)),
            self.changes.get(index),
        ) else {
            self.diff = None;
            return;
        };
        self.selected_file = index;
        let root = self.repository.root().to_owned();
        let at = |name: &str| {
            name.split('/')
                .fold(root.clone(), |path, part| path.join(part))
        };
        let parent = commit.parents.first().cloned();
        let file = DiffFile {
            path: at(&change.path),
            committed: at(&change.path),
            name: change.path.clone(),
            new: false,
            revisions: Some(Revisions {
                old: parent
                    .filter(|_| change.kind != 'A')
                    .map(|parent| (parent, at(&change.path))),
                new: (commit.id.clone(), at(&change.path)),
            }),
        };
        let (theme, syntax, repository) = (
            self.theme.clone(),
            self.syntax.clone(),
            self.repository.clone(),
        );
        self.diff = Some(cx.new(|cx| DiffView::embedded(theme, syntax, repository, file, cx)));
    }

    /// Moves the divider to the mouse.
    fn drag_divider(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let area = self.area.get();
        let width = f32::from(area.size.width);
        if width > 0.0 {
            let share = f32::from(area.right() - x) / width;
            self.details_share = share.clamp(DETAILS_SHARES.0, DETAILS_SHARES.1);
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn details_share(&self) -> f32 {
        self.details_share
    }

    #[cfg(test)]
    pub(crate) fn set_area(&self, area: Bounds<Pixels>) {
        self.area.set(area);
    }

    #[cfg(test)]
    pub(crate) fn drag_divider_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        self.drag_divider(x, cx);
    }

    /// Chooses what the tree limits the list to; choosing it again takes it back.
    fn choose_revision(&mut self, revision: Revision, cx: &mut Context<Self>) {
        if self.filters.revision.as_ref() == Some(&revision) {
            self.filters.revision = None;
        } else {
            self.filters.revision = Some(revision);
        }
        self.reload(cx);
    }

    /// Takes the author the user picked under the `User` field.
    fn choose_author(&mut self, name: String, cx: &mut Context<Self>) {
        self.filters.user = TextField::with_text(&name);
        self.reload(cx);
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let count = self.commits.len();
        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "down" if count > 0 => {
                let next = self.selected.map_or(0, |i| (i + 1).min(count - 1));
                self.select(next, cx);
                self.scroll
                    .scroll_to_item(next, gpui_kit::gpui::ScrollStrategy::Nearest);
            }
            "up" if count > 0 => {
                let previous = self.selected.map_or(0, |i| i.saturating_sub(1));
                self.select(previous, cx);
                self.scroll
                    .scroll_to_item(previous, gpui_kit::gpui::ScrollStrategy::Nearest);
            }
            "tab" => self.filters.focus_next(modifiers.shift),
            // The field first, then everything that narrows the list.
            "escape" => {
                if self.filters.clear_focused() || self.filters.clear_all() {
                    self.reload(cx);
                }
            }
            // The keys of the search of the editor: `Match Case` and `Regex`.
            "c" if modifiers.alt => {
                self.filters.case_sensitive = !self.filters.case_sensitive;
                self.reload(cx);
            }
            "x" if modifiers.alt => {
                self.filters.regex = !self.filters.regex;
                self.reload(cx);
            }
            _ => {
                let focused = self.filters.focused;
                // AltGr (Control and Alt) types characters on many layouts.
                let changed = match event
                    .keystroke
                    .key_char
                    .as_deref()
                    .filter(|_| modifiers.control && modifiers.alt)
                {
                    Some(text) => self.filters.field_mut(focused).insert(text),
                    None => {
                        self.filters.field_mut(focused).handle_key(event, cx)
                            == crate::text_field::FieldKey::Changed
                    }
                };
                // The search of the tree only narrows the tree.
                if changed && focused != Field::Branch {
                    self.reload(cx);
                }
            }
        }
        cx.notify();
    }

    fn chip(&self, reference: &CommitRef, selected: bool) -> AnyElement {
        let vcs = &self.theme.vcs;
        let tint = match reference.kind {
            RefKind::Branch => color(vcs.added),
            RefKind::Remote => color(vcs.modified),
            RefKind::Tag => color(vcs.renamed),
        };
        let tint = if selected {
            color(self.theme.ui.selection_foreground)
        } else {
            tint
        };
        let mut chip = div()
            .flex_none()
            .px(px(5.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(tint)
            .text_color(tint)
            .child(SharedString::from(reference.name.clone()));
        if reference.head {
            chip = chip.bg(gpui_kit::gpui::Rgba { a: 0.2, ..tint });
        }
        chip.into_any_element()
    }
}

impl LogView {
    /// One text field: its text with a caret when it has the keyboard, or what it is for.
    fn field_box(
        &self,
        field: Field,
        placeholder: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::gpui::Stateful<gpui_kit::gpui::Div> {
        let ui = &self.theme.ui;
        let text = self.filters.field(field);
        let active = self.filters.focused == field && self.focus.is_focused(window);
        let (before, after) = text.split();
        div()
            .id(SharedString::from(format!("log-field-{field:?}")))
            .flex()
            .flex_row()
            .items_center()
            .min_w(px(0.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .px(px(8.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(if active {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.filters.focused = field;
                    window.focus(&this.focus, cx);
                    cx.notify();
                }),
            )
            .child(SharedString::from(before))
            .children(active.then(|| div().w(px(1.0)).h(px(15.0)).bg(color(ui.foreground))))
            .child(SharedString::from(after))
            .children(text.text().is_empty().then(|| {
                div()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(placeholder)
            }))
    }

    /// `.*` and `Cc`.
    fn toggle_box(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        flip: fn(&mut Filters) -> &mut bool,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let mut toggle = div()
            .id(id)
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                let value = flip(&mut this.filters);
                *value = !*value;
                window.focus(&this.focus, cx);
                this.reload(cx);
            }))
            .child(label);
        toggle = if on {
            toggle
                .bg(color(ui.selection_background))
                .text_color(color(ui.selection_foreground))
        } else {
            toggle.hover(move |style| style.bg(hover))
        };
        toggle.into_any_element()
    }

    /// The fields above the list.
    fn filter_bar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let first = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .child(
                self.field_box(Field::Search, "Text or hash", window, cx)
                    .flex_1(),
            )
            .child(
                self.toggle_box("log-regex", ".*", self.filters.regex, cx, |filters| {
                    &mut filters.regex
                }),
            )
            .child(self.toggle_box(
                "log-case",
                "Cc",
                self.filters.case_sensitive,
                cx,
                |filters| &mut filters.case_sensitive,
            ));
        let second = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .child(
                self.field_box(Field::User, "User", window, cx)
                    .w(px(140.0))
                    .flex_none(),
            )
            .child(
                self.field_box(Field::Since, "From (2026-01-31)", window, cx)
                    .w(px(130.0))
                    .flex_none(),
            )
            .child(div().text_color(muted).child("\u{2013}"))
            .child(
                self.field_box(Field::Until, "To", window, cx)
                    .w(px(100.0))
                    .flex_none(),
            )
            .child(
                self.field_box(Field::Paths, "Paths (src, docs/a.md)", window, cx)
                    .flex_1(),
            );
        let mut bar = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(4.0))
            .mx(px(6.0))
            .my(px(4.0))
            .child(first)
            .child(second);
        // Authors that match what is typed, to pick from.
        if self.filters.focused == Field::User && self.focus.is_focused(window) {
            let typed = self.filters.user.text().to_lowercase();
            let mut choices = div().flex().flex_row().flex_wrap().gap(px(4.0));
            let matching = self
                .authors
                .iter()
                .filter(|name| name.to_lowercase().contains(&typed))
                .take(AUTHOR_CHOICES);
            let hover = color(ui.hover_background);
            for (index, name) in matching.enumerate() {
                let chosen = name.clone();
                choices = choices.child(
                    div()
                        .id(SharedString::from(format!("log-author-{index}")))
                        .px(px(6.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(color(ui.popup_border))
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.choose_author(chosen.clone(), cx);
                        }))
                        .child(SharedString::from(name.clone())),
                );
            }
            bar = bar.child(choices);
        }
        if let Some(problem) = &self.filter_error {
            bar = bar.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        bar.into_any_element()
    }

    /// The tree of `HEAD`, the local and remote branches and the tags at the left.
    fn branch_tree(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let hover = color(ui.hover_background);
        let typed = self.filters.branch.text().to_lowercase();
        let shown = |name: &str| typed.is_empty() || name.to_lowercase().contains(&typed);
        let chosen = self.filters.revision.clone();
        // One row of the tree: what it shows, and the revision a click chooses.
        let row = |id: String,
                   indent: f32,
                   revision: Option<Revision>,
                   label: String,
                   note: String,
                   bold: bool,
                   cx: &mut Context<Self>| {
            let selected = revision.is_some() && revision == chosen;
            let mut row = div()
                .id(SharedString::from(id))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .h(px(22.0))
                .flex_none()
                .pl(px(8.0 + indent))
                .pr(px(8.0))
                .whitespace_nowrap();
            if selected {
                row = row
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            } else {
                row = row.hover(move |style| style.bg(hover));
            }
            if let Some(revision) = revision {
                row = row.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.choose_revision(revision.clone(), cx);
                }));
            }
            let mut name = div()
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .child(SharedString::from(label));
            if bold {
                name = name.font_weight(gpui_kit::gpui::FontWeight::BOLD);
            }
            row.child(name).child(
                div()
                    .text_color(if selected {
                        color(ui.selection_foreground)
                    } else {
                        muted
                    })
                    .child(SharedString::from(note)),
            )
        };
        let group = |name: &'static str, folded: bool, cx: &mut Context<Self>| {
            div()
                .id(SharedString::from(format!("log-group-{name}")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .h(px(22.0))
                .flex_none()
                .px(px(8.0))
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    match this.folded.iter().position(|g| *g == name) {
                        Some(at) => {
                            this.folded.remove(at);
                        }
                        None => this.folded.push(name),
                    }
                    cx.notify();
                }))
                .child(if folded { "\u{25b8}" } else { "\u{25be}" })
                .child(name)
        };
        let mut items = div()
            .id("log-tree")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll();
        if shown("HEAD") {
            items = items.child(row(
                "log-head".to_owned(),
                0.0,
                Some(Revision::Head),
                "HEAD (Current Branch)".to_owned(),
                String::new(),
                false,
                cx,
            ));
        }
        let current = self.branches.current.clone();
        let local: Vec<_> = self
            .branches
            .local
            .iter()
            .filter(|b| shown(&b.name))
            .collect();
        let remote: Vec<_> = self.branches.remote.iter().filter(|b| shown(b)).collect();
        let tags: Vec<_> = self.tags.iter().filter(|t| shown(t)).collect();
        if !local.is_empty() {
            let folded = self.folded.contains(&"Local");
            items = items.child(group("Local", folded, cx));
            for (index, branch) in local.iter().enumerate().filter(|_| !folded) {
                let mut note = String::new();
                if branch.behind > 0 {
                    note.push_str(&format!("\u{2193}{} ", branch.behind));
                }
                if branch.ahead > 0 {
                    note.push_str(&format!("\u{2191}{}", branch.ahead));
                }
                // The branch that holds the main line is starred.
                if matches!(branch.name.as_str(), "main" | "master") {
                    note.push_str(" \u{2605}");
                }
                items = items.child(row(
                    format!("log-local-{index}"),
                    14.0,
                    Some(Revision::Branch(branch.name.clone())),
                    branch.name.clone(),
                    note.trim().to_owned(),
                    current.as_deref() == Some(branch.name.as_str()),
                    cx,
                ));
            }
        }
        if !remote.is_empty() {
            let folded = self.folded.contains(&"Remote");
            items = items.child(group("Remote", folded, cx));
            for (index, name) in remote.iter().enumerate().filter(|_| !folded) {
                items = items.child(row(
                    format!("log-remote-{index}"),
                    14.0,
                    Some(Revision::Remote((*name).clone())),
                    (*name).clone(),
                    String::new(),
                    false,
                    cx,
                ));
            }
        }
        if !tags.is_empty() {
            let folded = self.folded.contains(&"Tags");
            items = items.child(group("Tags", folded, cx));
            for (index, name) in tags.iter().enumerate().filter(|_| !folded) {
                items = items.child(row(
                    format!("log-tag-{index}"),
                    14.0,
                    Some(Revision::Tag((*name).clone())),
                    (*name).clone(),
                    String::new(),
                    false,
                    cx,
                ));
            }
        }
        div()
            .w(px(TREE_WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(color(ui.border))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .mx(px(6.0))
                    .my(px(4.0))
                    .child(self.field_box(Field::Branch, "Branch or tag", window, cx)),
            )
            .child(items)
            .into_any_element()
    }
}

impl Render for LogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let editor = &self.theme.editor;
        let muted = color(ui.menu_disabled_foreground);
        let (select_bg, select_fg) = (
            color(ui.selection_background),
            color(ui.selection_foreground),
        );
        let list: AnyElement = match &self.state {
            State::Loading => div().p(px(8.0)).child("Loading...").into_any_element(),
            State::Failed(problem) => div()
                .p(px(8.0))
                .text_color(color(editor.error))
                .child(SharedString::from(problem.clone()))
                .into_any_element(),
            State::Ready if self.commits.is_empty() => div()
                .p(px(8.0))
                .text_color(muted)
                .child("No commits found")
                .into_any_element(),
            State::Ready => {
                let rows: Vec<(String, String, String, Vec<CommitRef>)> = self
                    .commits
                    .iter()
                    .map(|c| {
                        (
                            c.subject.clone(),
                            c.author.clone(),
                            date(c.time),
                            c.refs.clone(),
                        )
                    })
                    .collect();
                let selected = self.selected;
                let count = rows.len();
                let graph = Arc::clone(&self.graph);
                let lanes = self.lanes;
                let background = color(self.theme.editor.background);
                uniform_list(
                    "log-rows",
                    count,
                    cx.processor(
                        move |this: &mut LogView, range: std::ops::Range<usize>, _, cx| {
                            // Near the end: the next page.
                            if range.end + 20 >= count {
                                this.load_more(cx);
                            }
                            range
                                .map(|index| {
                                    let chips: Vec<AnyElement> = rows[index]
                                        .3
                                        .iter()
                                        .map(|r| this.chip(r, selected == Some(index)))
                                        .collect();
                                    let (subject, author, when) = (
                                        rows[index].0.clone(),
                                        rows[index].1.clone(),
                                        rows[index].2.clone(),
                                    );
                                    let graph_row = graph.get(index);
                                    let mut row = div()
                                        .id(SharedString::from(format!("log-{index}")))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .h(px(ROW_HEIGHT))
                                        .px(px(8.0))
                                        .whitespace_nowrap()
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, window, cx| {
                                                window.focus(&this.focus, cx);
                                                this.select(index, cx);
                                            },
                                        ))
                                        .children(graph_row.map(|graph_row| {
                                            let is_head = rows[index].3.iter().any(|r| r.head);
                                            graph_view::cell(
                                                graph_row, lanes, ROW_HEIGHT, background, is_head,
                                            )
                                        }))
                                        .children(chips)
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .overflow_hidden()
                                                .child(SharedString::from(subject)),
                                        )
                                        .child(SharedString::from(author))
                                        .child(SharedString::from(when));
                                    if selected == Some(index) {
                                        row = row.bg(select_bg).text_color(select_fg);
                                    } else if graph_row
                                        .is_some_and(|graph_row| !graph_row.reachable)
                                    {
                                        // Not in the current branch.
                                        row = row.text_color(muted);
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
        let filter_bar = self.filter_bar(window, cx);
        let tree = self.branch_tree(window, cx);
        let details = match self.selected.and_then(|i| self.commits.get(i)) {
            None => div()
                .p(px(8.0))
                .text_color(muted)
                .child("Select commit to view changes")
                .into_any_element(),
            Some(commit) => {
                let mut files = div()
                    .id("log-files")
                    .flex()
                    .flex_col()
                    .flex_none()
                    .max_h(px(150.0))
                    .overflow_y_scroll();
                for (index, change) in self.changes.iter().enumerate() {
                    let tint = match change.kind {
                        'A' => color(self.theme.vcs.added),
                        'D' => color(self.theme.vcs.deleted),
                        'R' | 'C' => color(self.theme.vcs.renamed),
                        _ => color(self.theme.vcs.modified),
                    };
                    let name = change
                        .path
                        .rsplit('/')
                        .next()
                        .unwrap_or(&change.path)
                        .to_owned();
                    let folder = change
                        .path
                        .rsplit_once('/')
                        .map_or("", |(f, _)| f)
                        .to_owned();
                    let mut row = div()
                        .id(SharedString::from(format!("log-file-{index}")))
                        .flex()
                        .flex_row()
                        .gap(px(8.0))
                        .px(px(8.0))
                        .whitespace_nowrap()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.select_file(index, cx);
                            cx.notify();
                        }))
                        .child(div().text_color(tint).child(SharedString::from(name)))
                        .child(div().text_color(muted).child(SharedString::from(folder)));
                    if index == self.selected_file {
                        row = row.bg(select_bg).text_color(select_fg);
                    }
                    files = files.child(row);
                }
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_none()
                            .px(px(8.0))
                            .py(px(4.0))
                            .child(SharedString::from(commit.subject.clone()))
                            .child(div().text_color(muted).child(SharedString::from(format!(
                                "{}  {}  {}",
                                &commit.id[..commit.id.len().min(8)],
                                commit.author,
                                date(commit.time)
                            )))),
                    )
                    .child(files)
                    .child(div().flex_1().min_h(px(0.0)).children(self.diff.clone()))
                    .into_any_element()
            }
        };
        let area = Rc::clone(&self.area);
        let share = self.details_share;
        // The list and the details share the width; the divider moves the share.
        let mut list_pane = div().min_w(px(0.0)).h_full().flex().flex_col();
        list_pane.style().flex_grow = Some(1.0 - share);
        list_pane.style().flex_basis = Some(px(0.0).into());
        let mut details_pane = div().min_w(px(0.0)).h_full().overflow_hidden();
        details_pane.style().flex_grow = Some(share);
        details_pane.style().flex_basis = Some(px(0.0).into());
        div()
            .id("log")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_row()
            .relative()
            .bg(color(editor.background))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.focus.is_focused(window) {
                    this.key_down(event, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.resizing && event.dragging() {
                    this.drag_divider(event.position.x, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if std::mem::take(&mut this.resizing) {
                        cx.notify();
                    }
                }),
            )
            // Where the view is, for the divider.
            .child(
                canvas(move |bounds, _, _| area.set(bounds), |_, (), _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(tree)
            .child(
                list_pane
                    .child(filter_bar)
                    .child(div().flex_1().min_h(px(0.0)).child(list)),
            )
            .child(
                div()
                    .id("log-divider")
                    .w(px(5.0))
                    .h_full()
                    .flex_none()
                    .cursor_col_resize()
                    .border_l_1()
                    .border_color(color(ui.border))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                            this.resizing = true;
                            cx.stop_propagation();
                        }),
                    ),
            )
            .child(details_pane.child(details))
    }
}
