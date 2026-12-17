//! The content of the Database tool window: the data sources of the project with a `+` to add one
//! (`docs/parity/database.md`).

use gpui_kit::gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_db::{DataSource, Kind};

use crate::metrics;
use crate::theme::Theme;
use crate::window::color;

/// What the view asks the window to do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum DatabaseEvent {
    /// The `+` was pressed: the menu to add a data source is wanted at this position.
    Add(Point<Pixels>),
    /// Edit the data source with this id (double click, `F4`, `Enter`).
    Edit(String),
    /// Remove the data source with this id (`Delete`).
    Remove(String),
    /// A right click on a data source (already selected).
    Menu {
        /// The id of the data source.
        id: String,
        /// Where the menu opens.
        position: Point<Pixels>,
    },
}

/// The Database view.
pub(crate) struct DatabaseView {
    theme: Theme,
    focus: FocusHandle,
    sources: Vec<DataSource>,
    selected: Option<String>,
}

impl EventEmitter<DatabaseEvent> for DatabaseView {}

impl Focusable for DatabaseView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// What a data source is, in one short line: `host:port` or the file.
fn detail(source: &DataSource) -> String {
    if source.kind == Kind::Sqlite {
        source.database.clone()
    } else {
        let mut text = format!("{}:{}", source.host, source.port);
        if !source.database.is_empty() {
            text.push('/');
            text.push_str(&source.database);
        }
        text
    }
}

impl DatabaseView {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Self>) -> DatabaseView {
        DatabaseView {
            theme,
            focus: cx.focus_handle(),
            sources: Vec::new(),
            selected: None,
        }
    }

    /// Takes the data sources of the project; the selection stays if its data source does.
    pub(crate) fn set_sources(&mut self, sources: Vec<DataSource>, cx: &mut Context<Self>) {
        if self
            .selected
            .as_ref()
            .is_none_or(|id| !sources.iter().any(|source| &source.id == id))
        {
            self.selected = sources.first().map(|source| source.id.clone());
        }
        self.sources = sources;
        cx.notify();
    }

    /// Selects a data source.
    pub(crate) fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        self.selected = Some(id.to_owned());
        cx.notify();
    }

    /// The names shown, for the tests.
    #[cfg(test)]
    pub(crate) fn names(&self) -> Vec<String> {
        self.sources.iter().map(|s| s.name.clone()).collect()
    }

    /// The id of the selected data source, for the tests.
    #[cfg(test)]
    pub(crate) fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let position = self
            .selected
            .as_ref()
            .and_then(|id| self.sources.iter().position(|source| &source.id == id));
        let next = match (position, down) {
            (None, _) => 0,
            (Some(at), true) => (at + 1).min(self.sources.len().saturating_sub(1)),
            (Some(at), false) => at.saturating_sub(1),
        };
        if let Some(source) = self.sources.get(next) {
            self.select(&source.id.clone(), cx);
        }
    }

    /// `F4` and `Enter` edit, `Delete` removes, the arrow keys move.
    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            return false;
        }
        match event.keystroke.key.as_str() {
            "up" => self.step(false, cx),
            "down" => self.step(true, cx),
            "f4" | "enter" => {
                let Some(id) = self.selected.clone() else {
                    return false;
                };
                cx.emit(DatabaseEvent::Edit(id));
            }
            "delete" => {
                let Some(id) = self.selected.clone() else {
                    return false;
                };
                cx.emit(DatabaseEvent::Remove(id));
            }
            _ => return false,
        }
        true
    }

    fn row(&self, source: &DataSource, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let selected = self.selected.as_deref() == Some(source.id.as_str());
        let id = source.id.clone();
        let mut row = div()
            .id(SharedString::from(format!("data-source-{}", source.id)))
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(8.0))
            .h(px(metrics::TREE_ROW_HEIGHT))
            .px(px(8.0))
            .whitespace_nowrap()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener({
                    let id = id.clone();
                    move |this, event: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        this.select(&id, cx);
                        if event.click_count >= 2 {
                            cx.emit(DatabaseEvent::Edit(id.clone()));
                        }
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.select(&id, cx);
                    cx.emit(DatabaseEvent::Menu {
                        id: id.clone(),
                        position: event.position,
                    });
                }),
            )
            .child(SharedString::from(source.name.clone()))
            .child(
                div()
                    .text_color(color(if selected && focused {
                        ui.selection_foreground
                    } else {
                        ui.menu_disabled_foreground
                    }))
                    .child(SharedString::from(format!(
                        "{}  {}",
                        source.kind.label(),
                        detail(source)
                    ))),
            );
        if selected {
            row = if focused {
                row.bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
            } else {
                row.bg(color(ui.hover_background))
            };
        }
        row.into_any_element()
    }
}

impl Render for DatabaseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.theme.ui.clone();
        let focused = self.focus.contains_focused(window, cx);
        let hover = color(ui.hover_background);
        let plus = div()
            .id("database-add")
            .flex()
            .items_center()
            .justify_center()
            .size(px(22.0))
            .rounded(px(4.0))
            .hover(move |style| style.bg(hover))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, event: &MouseDownEvent, _window, cx| {
                    cx.emit(DatabaseEvent::Add(event.position));
                }),
            )
            .child("+");
        let sources = self.sources.clone();
        let rows: Vec<AnyElement> = sources
            .iter()
            .map(|source| self.row(source, focused, cx))
            .collect();
        let mut list = div()
            .id("database-rows")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .flex()
            .flex_col();
        if rows.is_empty() {
            list = list.child(
                div()
                    .px(px(8.0))
                    .py(px(6.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("Create a data source with +"),
            );
        }
        div()
            .id("database-view")
            .size_full()
            .flex()
            .flex_col()
            .bg(color(ui.tree_background))
            .text_color(color(ui.tree_foreground))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if this.key_down(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .h(px(28.0))
                    .px(px(6.0))
                    .child(plus),
            )
            .child(list.children(rows))
    }
}
