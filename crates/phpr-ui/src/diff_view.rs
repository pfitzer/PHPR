//! The diff of a changed file: the last commit beside the current version, or in one column.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, EventEmitter, FocusHandle, Focusable,
    FontFeatures, FontStyle, FontWeight, HighlightStyle, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Pixels, Render, ScrollEvent,
    ScrollStrategy, SharedString, StatefulInteractiveElement, Styled, StyledText,
    UniformListScrollHandle, Window, div, px, rgb, uniform_list,
};
use phpr_editor::{ChangeKind, DiffRow, diff_rows, slice_line, unified_rows};
use phpr_syntax::{Language, Syntax, SyntaxTheme};
use phpr_vcs::Repository;

use crate::editor_view::highlight::{LineCache, LineSpans};
use crate::theme::{Color, Theme};
use crate::window::color;

/// Larger files are not compared here.
const SIZE_LIMIT: usize = 2_500_000;
const ROW_HEIGHT: f32 = 20.0;
const NUMBER_WIDTH: f32 = 52.0;
/// Columns drawn from the horizontal scroll position.
const COLUMNS: usize = 400;
const TAB_WIDTH: usize = 4;
/// The column of the checkboxes that include blocks in a commit.
const PARTS_WIDTH: f32 = 24.0;

/// A file that can be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiffFile {
    /// The file on disk.
    pub(crate) path: PathBuf,
    /// Where the last commit has it (another path after a rename).
    pub(crate) committed: PathBuf,
    /// The path from the root of the repository, for the title.
    pub(crate) name: String,
    /// The last commit does not have it.
    pub(crate) new: bool,
    /// Compare two commits instead of the last commit and the file on disk.
    pub(crate) revisions: Option<Revisions>,
}

/// Two commits to compare: the older one with the path the file had there, and the newer one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Revisions {
    pub(crate) old: Option<(String, PathBuf)>,
    pub(crate) new: (String, PathBuf),
}

/// What the view asks the window to do.
pub(crate) enum DiffViewEvent {
    Close,
    /// Open the file at this line (from 0).
    Edit(PathBuf, usize),
    /// The blocks of a file that are to be committed changed; with its name (path from the root
    /// of the repository).
    Blocks(String, Blocks),
}

/// Which blocks of a file go into the commit.
pub(crate) enum Blocks {
    All,
    None,
    /// Which ones, and the text of the file they were chosen in.
    Some(Vec<bool>, String),
}

/// One side of the comparison with its colors.
#[derive(Default)]
struct Side {
    lines: Vec<String>,
    colors: LineCache,
}

impl Side {
    fn new(text: &str, language: Option<Language>) -> Side {
        let lines: Vec<String> = text
            .split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
            .collect();
        let mut colors = LineCache::default();
        if let Some(language) = language {
            // Offsets of the spans are bytes of the text as it was given.
            let mut starts = Vec::with_capacity(lines.len());
            let mut at = 0;
            for line in text.split('\n') {
                starts.push(at..at + line.strip_suffix('\r').unwrap_or(line).len());
                at += line.len() + 1;
            }
            let spans = Syntax::new(language).and_then(|mut syntax| {
                syntax.set_text(text)?;
                syntax.highlights(0..text.len())
            });
            match spans {
                Ok(spans) => colors.fill(0..lines.len(), |line| starts[line].clone(), &spans),
                Err(err) => tracing::warn!(%err, "cannot highlight the diff"),
            }
        }
        Side { lines, colors }
    }
}

struct Content {
    old: Side,
    new: Side,
    rows: Vec<DiffRow>,
    unified: Vec<DiffRow>,
    /// The first row of every block, in both kinds of rows.
    starts: Vec<usize>,
    unified_starts: Vec<usize>,
    /// The text of the file on disk.
    new_text: String,
    /// Single blocks can be left out of a commit: a file of the last commit that is neither
    /// renamed nor deleted, compared with the file on disk.
    parts: bool,
}

enum State {
    Loading,
    Ready(Box<Content>),
    Failed(String),
}

/// Reads and compares both versions. Runs off the UI thread.
fn load(repository: &Repository, file: &DiffFile) -> Result<Content, String> {
    let text_at = |revision: &str, path: &Path| {
        repository
            .text_at(revision, path)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| "The version is not UTF-8 text".to_owned())
    };
    let old = if let Some(revisions) = &file.revisions {
        match &revisions.old {
            Some((revision, path)) => text_at(revision, path)?,
            None => String::new(),
        }
    } else if file.new {
        String::new()
    } else {
        repository
            .committed_text(&file.committed)
            .map_err(|err| err.to_string())?
            .ok_or("The committed version is not UTF-8 text")?
    };
    let new = if let Some(revisions) = &file.revisions {
        text_at(&revisions.new.0, &revisions.new.1)?
    } else {
        match std::fs::read(&file.path) {
            Ok(bytes) => String::from_utf8(bytes).map_err(|_| "The file is not UTF-8 text")?,
            // Deleted.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(err.to_string()),
        }
    };
    if old.len().max(new.len()) > SIZE_LIMIT {
        return Err("The file is too large to compare".to_owned());
    }
    let new = new.trim_start_matches(|c| u32::from(c) == 0xFEFF);
    let language = Language::from_path(&file.path);
    let rows = diff_rows(&old, new);
    let unified = unified_rows(&rows);
    let parts = file.revisions.is_none()
        && !file.new
        && file.path == file.committed
        && !new.is_empty()
        && !old.is_empty();
    Ok(Content {
        starts: difference_starts(&rows),
        unified_starts: difference_starts(&unified),
        new_text: new.to_owned(),
        parts,
        unified,
        rows,
        old: Side::new(&old, language),
        new: Side::new(new, language),
    })
}

/// The first row of every block of changed rows.
fn difference_starts(rows: &[DiffRow]) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter(|&(index, row)| {
            row.kind.is_some() && index.checked_sub(1).is_none_or(|i| rows[i].kind.is_none())
        })
        .map(|(index, _)| index)
        .collect()
}

/// The diff of one of the changed files.
pub(crate) struct DiffView {
    theme: Theme,
    syntax: SyntaxTheme,
    focus: FocusHandle,
    repository: Repository,
    files: Vec<DiffFile>,
    index: usize,
    state: State,
    unified: bool,
    /// Shown inside another view: no title, no stepping through files.
    embedded: bool,
    /// The difference last jumped to.
    difference: usize,
    /// Columns scrolled sideways.
    column: usize,
    scroll: UniformListScrollHandle,
    /// Identifies the latest load.
    revision: u64,
    /// The names of the files that go into the commit.
    checked: HashSet<String>,
    /// The included blocks per file name, of the checked files that are not included whole.
    parts: HashMap<String, Vec<bool>>,
    /// Which blocks of the shown file are included.
    included: Vec<bool>,
}

impl EventEmitter<DiffViewEvent> for DiffView {}

impl Focusable for DiffView {
    fn focus_handle(&self, _cx: &gpui_kit::gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DiffView {
    pub(crate) fn new(
        theme: Theme,
        syntax: SyntaxTheme,
        repository: Repository,
        files: Vec<DiffFile>,
        index: usize,
        cx: &mut Context<Self>,
    ) -> DiffView {
        let mut view = DiffView {
            theme,
            syntax,
            focus: cx.focus_handle(),
            repository,
            files,
            index,
            state: State::Loading,
            unified: false,
            embedded: false,
            difference: 0,
            column: 0,
            scroll: UniformListScrollHandle::new(),
            revision: 0,
            checked: HashSet::new(),
            parts: HashMap::new(),
            included: Vec::new(),
        };
        view.show(index, cx);
        view
    }

    /// A diff inside another view, of the one file in `files`.
    pub(crate) fn embedded(
        theme: Theme,
        syntax: SyntaxTheme,
        repository: Repository,
        file: DiffFile,
        cx: &mut Context<Self>,
    ) -> DiffView {
        let mut view = DiffView::new(theme, syntax, repository, vec![file], 0, cx);
        view.embedded = true;
        view
    }

    /// Takes what goes into the commit: the checked files, and the chosen blocks of those that
    /// are not included whole (file name to included blocks).
    pub(crate) fn set_included(
        &mut self,
        checked: HashSet<String>,
        parts: HashMap<String, Vec<bool>>,
        cx: &mut Context<Self>,
    ) {
        if self.checked != checked || self.parts != parts {
            self.checked = checked;
            self.parts = parts;
            self.included = self.included_for_shown();
            cx.notify();
        }
    }

    /// The included blocks of the shown file: none if it is not checked, else the chosen ones,
    /// else all.
    fn included_for_shown(&self) -> Vec<bool> {
        let blocks = self.starts().len();
        let Some(file) = self.files.get(self.index) else {
            return Vec::new();
        };
        if !self.checked.contains(&file.name) {
            return vec![false; blocks];
        }
        self.parts
            .get(&file.name)
            .filter(|chosen| chosen.len() == blocks)
            .cloned()
            .unwrap_or_else(|| vec![true; blocks])
    }

    /// Forgets the choice for the shown file if its blocks are others now: all are shown as
    /// included, so all have to be.
    fn drop_outdated_choice(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.files.get(self.index) else {
            return;
        };
        let outdated = self.parts_enabled()
            && self
                .parts
                .get(&file.name)
                .is_some_and(|chosen| chosen.len() != self.included.len());
        if outdated {
            let name = file.name.clone();
            self.parts.remove(&name);
            cx.emit(DiffViewEvent::Blocks(name, Blocks::All));
        }
    }

    /// The first rows of the blocks of what is shown.
    fn starts(&self) -> &[usize] {
        match &self.state {
            State::Ready(content) if self.unified => &content.unified_starts,
            State::Ready(content) => &content.starts,
            _ => &[],
        }
    }

    /// Whether the checkboxes of the blocks are shown.
    fn parts_enabled(&self) -> bool {
        !self.embedded && matches!(&self.state, State::Ready(content) if content.parts)
    }

    /// Includes or leaves out one block of the file in the commit.
    pub(crate) fn toggle_block(&mut self, block: usize, cx: &mut Context<Self>) {
        let (State::Ready(content), Some(file)) = (&self.state, self.files.get(self.index)) else {
            return;
        };
        if !content.parts || block >= self.included.len() {
            return;
        }
        self.included[block] = !self.included[block];
        let name = file.name.clone();
        let blocks = if self.included.iter().all(|&on| on) {
            Blocks::All
        } else if self.included.contains(&true) {
            Blocks::Some(self.included.clone(), content.new_text.clone())
        } else {
            Blocks::None
        };
        // The window answers with `set_included`.
        cx.emit(DiffViewEvent::Blocks(name, blocks));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn included(&self) -> &[bool] {
        &self.included
    }

    /// Loads another file of the list.
    fn show(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(file) = self.files.get(index).cloned() else {
            return;
        };
        self.index = index;
        self.state = State::Loading;
        self.difference = 0;
        self.column = 0;
        self.revision += 1;
        let (revision, repository) = (self.revision, self.repository.clone());
        cx.spawn(async move |this, cx| {
            let content = cx
                .background_spawn(async move { load(&repository, &file) })
                .await;
            this.update(cx, |this, cx| {
                if this.revision != revision {
                    return;
                }
                this.state = match content {
                    Ok(content) => State::Ready(Box::new(content)),
                    Err(problem) => State::Failed(problem),
                };
                this.included = this.included_for_shown();
                this.drop_outdated_choice(cx);
                this.jump(0);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn rows(&self) -> &[DiffRow] {
        match &self.state {
            State::Ready(content) if self.unified => &content.unified,
            State::Ready(content) => &content.rows,
            _ => &[],
        }
    }

    /// How many blocks of changes the file has.
    pub(crate) fn differences(&self) -> usize {
        difference_starts(self.rows()).len()
    }

    #[cfg(test)]
    pub(crate) fn name(&self) -> &str {
        self.files.get(self.index).map_or("", |file| &file.name)
    }

    #[cfg(test)]
    pub(crate) fn difference(&self) -> usize {
        self.difference
    }

    /// Scrolls to a difference.
    fn jump(&mut self, difference: usize) {
        if let Some(&row) = difference_starts(self.rows()).get(difference) {
            self.difference = difference;
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    fn step_difference(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.differences();
        if count > 0 {
            let step = if forward { 1 } else { count - 1 };
            self.jump((self.difference + step) % count);
            cx.notify();
        }
    }

    fn step_file(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.files.len();
        let step = if forward { 1 } else { count.saturating_sub(1) };
        if count > 1 {
            self.show((self.index + step) % count, cx);
        }
    }

    /// `F4`: the current version in the editor, at the shown difference.
    fn edit(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows();
        let line = difference_starts(rows)
            .get(self.difference)
            .and_then(|&start| rows[start..].iter().find_map(|row| row.right))
            .unwrap_or(0);
        if let Some(file) = self.files.get(self.index) {
            cx.emit(DiffViewEvent::Edit(file.path.clone(), line));
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let m = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "f7" => self.step_difference(!m.shift, cx),
            "right" | "left" if m.alt && m.shift => {
                self.step_file(event.keystroke.key == "right", cx);
            }
            "f4" if !m.modified() => self.edit(cx),
            // The block last jumped to goes into the commit or stays out of it.
            "space" if !m.modified() && self.parts_enabled() => {
                self.toggle_block(self.difference, cx);
            }
            "escape" if !m.modified() => cx.emit(DiffViewEvent::Close),
            _ => return false,
        }
        true
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(ROW_HEIGHT));
        let sideways = if event.modifiers.shift {
            f32::from(delta.y) + f32::from(delta.x)
        } else {
            f32::from(delta.x)
        };
        if sideways != 0.0 {
            let columns = (sideways.abs() / 8.0).ceil() as usize;
            self.column = if sideways < 0.0 {
                self.column + columns
            } else {
                self.column.saturating_sub(columns)
            };
            cx.notify();
        }
    }

    fn highlight(
        &self,
        spans: Option<&LineSpans>,
        original: &[usize],
        shown: &[usize],
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        spans
            .into_iter()
            .flatten()
            .filter_map(|(range, group)| {
                // From bytes of the line to bytes of what is drawn.
                let chars = original.len().saturating_sub(1);
                let from = original[..chars].partition_point(|&b| b < range.start);
                let to = original[..chars].partition_point(|&b| b < range.end);
                let range = shown[from]..shown[to];
                if range.is_empty() {
                    return None;
                }
                let style = self.syntax.style(*group);
                Some((
                    range,
                    HighlightStyle {
                        color: Some(rgb(style.foreground.to_hex()).into()),
                        font_weight: style.bold.then_some(FontWeight::BOLD),
                        font_style: style.italic.then_some(FontStyle::Italic),
                        ..HighlightStyle::default()
                    },
                ))
            })
            .collect()
    }

    /// Line number and text of one side of a row.
    fn cell(&self, side: &Side, line: Option<usize>, background: Option<Color>) -> AnyElement {
        let ui = &self.theme.editor;
        let mut cell = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(0.0))
            .h(px(ROW_HEIGHT))
            .overflow_hidden();
        if let Some(background) = background {
            cell = cell.bg(color(background));
        }
        let number = line.map_or_else(String::new, |line| (line + 1).to_string());
        cell = cell.child(
            div()
                .w(px(NUMBER_WIDTH))
                .flex_none()
                .pr(px(8.0))
                .flex()
                .justify_end()
                .text_color(color(ui.line_numbers))
                .child(SharedString::from(number)),
        );
        if let Some(line) = line
            && let Some(text) = side.lines.get(line)
        {
            let slice = slice_line(text, self.column, COLUMNS, TAB_WIDTH);
            let highlights = self.highlight(
                side.colors.get(line),
                &slice.original_bytes,
                &slice.expanded_bytes,
            );
            cell = cell.child(
                div()
                    .whitespace_nowrap()
                    .child(StyledText::new(slice.text.clone()).with_highlights(highlights)),
            );
        }
        cell.into_any_element()
    }

    /// The checkbox of the block that starts in this row, or room for it.
    fn block_box(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let gutter = div()
            .w(px(PARTS_WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .items_center();
        let Some(block) = self.starts().binary_search(&index).ok() else {
            return gutter.into_any_element();
        };
        let on = self.included.get(block).copied().unwrap_or(true);
        let ui = &self.theme.ui;
        gutter
            .justify_center()
            .child(
                div()
                    .id(SharedString::from(format!("block-{block}")))
                    .w(px(13.0))
                    .h(px(13.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(2.0))
                    .border_1()
                    .border_color(color(ui.popup_border))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.toggle_block(block, cx);
                    }))
                    .child(if on { "\u{2713}" } else { "" }),
            )
            .into_any_element()
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let (State::Ready(content), Some(row)) = (&self.state, self.rows().get(index).copied())
        else {
            return div().into_any_element();
        };
        let editor = &self.theme.editor;
        let shade = |side_added: bool| {
            row.kind.map(|kind| match kind {
                ChangeKind::Added => editor.diff_inserted,
                ChangeKind::Deleted => editor.diff_deleted,
                // In one column the two versions of a changed line tell old from new.
                ChangeKind::Modified if self.unified && side_added => editor.diff_inserted,
                ChangeKind::Modified if self.unified => editor.diff_deleted,
                ChangeKind::Modified => editor.diff_modified,
            })
        };
        let mut element = div().flex().flex_row().w_full().h(px(ROW_HEIGHT));
        if self.parts_enabled() {
            element = element.child(self.block_box(index, cx));
        }
        if self.unified {
            let (side, line) = match row.right {
                Some(line) => (&content.new, Some(line)),
                None => (&content.old, row.left),
            };
            return element
                .child(self.cell(side, line, shade(row.right.is_some())))
                .into_any_element();
        }
        let divider = div().w(px(1.0)).h_full().bg(color(self.theme.ui.border));
        element
            .child(self.cell(&content.old, row.left, row.left.and(shade(false))))
            .child(divider)
            .child(self.cell(&content.new, row.right, row.right.and(shade(true))))
            .into_any_element()
    }

    fn button(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
    ) -> gpui_kit::gpui::Stateful<gpui_kit::gpui::Div> {
        let hover = color(self.theme.ui.hover_background);
        div()
            .id(id)
            .px(px(8.0))
            .rounded(px(4.0))
            .hover(move |style| style.bg(hover))
            .child(label.into())
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let count = self.differences();
        let differences = if count == 1 {
            "1 difference".to_owned()
        } else {
            format!("{count} differences")
        };
        let included = self.included.iter().filter(|&&on| on).count();
        let included = self.parts_enabled().then(|| {
            format!(
                "{included} of {} changes in the commit",
                self.included.len()
            )
        });
        let position = format!("{}/{} files", self.index + 1, self.files.len());
        let viewer = if self.unified {
            "Unified viewer"
        } else {
            "Side-by-side viewer"
        };
        div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(4.0))
            .px(px(8.0))
            .py(px(4.0))
            .border_b_1()
            .border_color(color(ui.border))
            .child(self.button("previous-difference", "\u{2191}").on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| this.step_difference(false, cx)),
            ))
            .child(self.button("next-difference", "\u{2193}").on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| this.step_difference(true, cx)),
            ))
            .children((!self.embedded).then(|| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        self.button("edit-source", "Edit")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.edit(cx))),
                    )
                    .child(self.button("previous-file", "\u{2190}").on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.step_file(false, cx)),
                    ))
                    .child(SharedString::from(position))
                    .child(self.button("next-file", "\u{2192}").on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.step_file(true, cx)),
                    ))
            }))
            .child(div().flex_1())
            .children(included.map(|text| div().px(px(8.0)).child(SharedString::from(text))))
            .child(
                div()
                    .px(px(8.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(SharedString::from(differences)),
            )
            .child(self.button("viewer-kind", viewer).on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| {
                    this.unified = !this.unified;
                    this.jump(this.difference);
                    cx.notify();
                },
            )))
            .into_any_element()
    }
}

impl Render for DiffView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let editor = &self.theme.editor;
        let name = self
            .files
            .get(self.index)
            .map(|file| file.name.clone())
            .unwrap_or_default();
        let file_name = Path::new(&name)
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let tab =
            div()
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(8.0))
                .h(px(crate::metrics::TAB_BAR_HEIGHT))
                .px(px(12.0))
                .bg(color(ui.tab_bar_background))
                .child(SharedString::from(format!("Commit: {file_name}")))
                .child(self.button("close-diff", "\u{d7}").on_click(
                    cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(DiffViewEvent::Close)),
                ));
        let heading = |text: SharedString| {
            div()
                .flex_1()
                .min_w(px(0.0))
                .px(px(12.0))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_color(color(ui.menu_disabled_foreground))
                .child(text)
        };
        let mut headings = div().flex().flex_row().flex_none().py(px(2.0));
        if self.parts_enabled() {
            headings = headings.child(div().w(px(PARTS_WIDTH)).flex_none());
        }
        // Two commits are compared as before and after; else the last commit and the file.
        let compares_commits = self
            .files
            .get(self.index)
            .is_some_and(|file| file.revisions.is_some());
        let (left, right) = if compares_commits {
            (format!("Before  {name}"), "After")
        } else {
            (format!("Last commit  {name}"), "Current version")
        };
        headings = headings.child(heading(left.into()));
        if !self.unified {
            headings = headings.child(heading(right.into()));
        }
        let body: AnyElement = match &self.state {
            State::Loading => div().p(px(12.0)).child("Loading...").into_any_element(),
            State::Failed(problem) => div()
                .p(px(12.0))
                .child(SharedString::from(problem.clone()))
                .into_any_element(),
            State::Ready(_) => uniform_list(
                "diff-rows",
                self.rows().len(),
                cx.processor(|this: &mut DiffView, range: Range<usize>, _, cx| {
                    range.map(|index| this.row(index, cx)).collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .flex_1()
            .into_any_element(),
        };
        let size: Pixels = px(crate::metrics::EDITOR_FONT_SIZE);
        // As in the editor: `->` stays two characters.
        let mut font = gpui_kit::gpui::font("JetBrains Mono");
        font.features = FontFeatures::disable_ligatures();
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(editor.background))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if this.key_down(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| this.wheel(event, cx)))
            .children((!self.embedded).then_some(tab))
            .child(self.toolbar(cx))
            .child(headings)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .font(font)
                    .text_size(size)
                    .text_color(color(editor.foreground))
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use phpr_syntax::HighlightGroup;

    use super::*;

    const TEMPLATE: &str =
        "const html = `\n<div class=\"a\">\n  <option value=\"1\">Jan</option>\n</div>\n`;\n";

    fn groups(side: &Side, line: usize) -> Vec<HighlightGroup> {
        side.colors
            .get(line)
            .map(|spans| spans.iter().map(|(_, group)| *group).collect())
            .unwrap_or_default()
    }

    #[test]
    fn the_lines_of_a_template_literal_are_colored_in_the_diff() {
        let side = Side::new(TEMPLATE, Some(Language::JavaScript));
        // Inside the literal there is a tag, an attribute and the string around them.
        let middle = groups(&side, 1);
        assert!(middle.contains(&HighlightGroup::Tag), "{middle:?}");
        assert!(middle.contains(&HighlightGroup::Attribute), "{middle:?}");
        let option = groups(&side, 2);
        assert!(option.contains(&HighlightGroup::Tag), "{option:?}");
        assert!(option.contains(&HighlightGroup::String), "{option:?}");
    }
}
