//! The `Find` / `Replace` bar above the editor (`Ctrl+F`, `Ctrl+R`).

use std::ops::Range;

use gpui_kit::gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Render, SharedString, Styled, Window,
    div, px,
};
use phpr_project::SearchQuery;

use crate::editor_view::{EditorView, MAX_MATCHES};
use crate::find_dialog::KEY_CONTEXT;
use crate::text_field::{FieldKey, TextField, pointer, text_children};
use crate::theme::Theme;
use crate::window::color;

/// The bar asks to be closed.
pub(crate) struct SearchBarClosed;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Find,
    Replace,
}

#[derive(Debug, Clone, Copy)]
enum Button {
    Case,
    Words,
    Regex,
    InSelection,
    Previous,
    Next,
    Replace,
    ReplaceAll,
    Close,
}

/// The bar of one editor.
pub(crate) struct SearchBar {
    theme: Theme,
    editor: Entity<EditorView>,
    find: TextField,
    replace: TextField,
    replacing: bool,
    focused: Field,
    query: SearchQuery,
    /// The selection when the bar opened, for `In Selection`.
    selection: Option<Range<usize>>,
    in_selection: bool,
    /// Where typing starts to search.
    origin: usize,
    /// Earlier searches, newest first, and which one is shown.
    history: Vec<String>,
    recalled: Option<usize>,
    error: Option<String>,
    focus: FocusHandle,
}

impl EventEmitter<SearchBarClosed> for SearchBar {}

impl Focusable for SearchBar {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SearchBar {
    pub(crate) fn new(
        theme: Theme,
        editor: Entity<EditorView>,
        replacing: bool,
        history: Vec<String>,
        cx: &mut Context<Self>,
    ) -> SearchBar {
        cx.observe(&editor, |_, _, cx| cx.notify()).detach();
        let view = editor.read(cx);
        let selected = view.selected_text();
        let range = view.document().selections().primary().range();
        let origin = range.start;
        // A selection of several lines is the area to search in, a short one the text to find.
        let in_selection = selected.is_none() && !range.is_empty();
        let text = selected.or_else(|| history.first().cloned());
        let mut bar = SearchBar {
            theme,
            editor,
            find: TextField::with_text(text.as_deref().unwrap_or_default()),
            replace: TextField::new(),
            replacing,
            focused: Field::Find,
            query: SearchQuery::default(),
            selection: (!range.is_empty()).then_some(range),
            in_selection,
            origin,
            history,
            recalled: None,
            error: None,
            focus: cx.focus_handle(),
        };
        bar.search(cx);
        bar
    }

    pub(crate) fn editor(&self) -> &Entity<EditorView> {
        &self.editor
    }

    /// The text that was searched for, to remember it.
    pub(crate) fn searched(&self) -> String {
        self.find.text()
    }

    /// `Ctrl+F` or `Ctrl+R` while the bar is open.
    pub(crate) fn show(&mut self, replacing: bool, cx: &mut Context<Self>) {
        self.replacing = replacing;
        self.focused = Field::Find;
        cx.notify();
    }

    /// Searches for the current text and goes to the first match from the origin.
    fn search(&mut self, cx: &mut Context<Self>) {
        self.query.text = self.find.text();
        let scope = self.selection.clone().filter(|_| self.in_selection);
        let origin = self.origin;
        let query = self.query.clone();
        self.error = self.editor.update(cx, |editor, cx| {
            let error = editor.set_search(Some(&query), scope, cx);
            editor.search_step(true, Some(origin), cx);
            error
        });
        cx.notify();
    }

    /// Goes through the earlier searches.
    fn recall(&mut self, older: bool, cx: &mut Context<Self>) {
        let next = match (self.recalled, older) {
            (None, true) => Some(0),
            (Some(index), true) => Some(index + 1),
            (Some(index), false) => index.checked_sub(1),
            (None, false) => None,
        };
        let Some(text) = next.and_then(|index| self.history.get(index)) else {
            return;
        };
        self.find = TextField::with_text(text);
        self.recalled = next;
        self.search(cx);
    }

    fn press(&mut self, button: Button, cx: &mut Context<Self>) {
        let replacement = self.replace.text();
        match button {
            Button::Case => self.query.case_sensitive = !self.query.case_sensitive,
            Button::Words => self.query.whole_word = !self.query.whole_word,
            Button::Regex => self.query.regex = !self.query.regex,
            Button::InSelection => self.in_selection = !self.in_selection,
            Button::Previous | Button::Next => {
                let forward = matches!(button, Button::Next);
                self.editor
                    .update(cx, |editor, cx| editor.search_step(forward, None, cx));
                return;
            }
            Button::Replace => {
                self.editor
                    .update(cx, |editor, cx| editor.replace_current(&replacement, cx));
                return;
            }
            Button::ReplaceAll => {
                self.editor.update(cx, |editor, cx| {
                    editor.replace_all_matches(&replacement, cx);
                });
                return;
            }
            Button::Close => {
                cx.emit(SearchBarClosed);
                return;
            }
        }
        self.search(cx);
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let m = event.keystroke.modifiers;
        let button = match event.keystroke.key.as_str() {
            "escape" => Some(Button::Close),
            "enter" if m.control && m.alt => Some(Button::ReplaceAll),
            "enter" if m.shift => Some(Button::Previous),
            "enter" if self.focused == Field::Replace => Some(Button::Replace),
            "enter" => Some(Button::Next),
            "f3" if m.shift => Some(Button::Previous),
            "f3" => Some(Button::Next),
            "c" if m.alt => Some(Button::Case),
            "w" if m.alt => Some(Button::Words),
            "x" if m.alt => Some(Button::Regex),
            "e" if m.alt => Some(Button::InSelection),
            _ => None,
        };
        if let Some(button) = button {
            self.press(button, cx);
            return;
        }
        match event.keystroke.key.as_str() {
            "f" if m.control => self.show(self.replacing, cx),
            "r" if m.control => self.show(true, cx),
            "tab" if self.replacing => {
                self.focused = match self.focused {
                    Field::Find => Field::Replace,
                    Field::Replace => Field::Find,
                };
                cx.notify();
            }
            "up" | "down" if self.focused == Field::Find => {
                self.recall(event.keystroke.key == "up", cx);
            }
            _ => {
                let field = match self.focused {
                    Field::Find => &mut self.find,
                    Field::Replace => &mut self.replace,
                };
                let used = field.handle_key(event, cx);
                if used == FieldKey::Changed && self.focused == Field::Find {
                    self.recalled = None;
                    self.search(cx);
                } else if used != FieldKey::Ignored {
                    cx.notify();
                }
            }
        }
    }

    fn field(&self, field: Field, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ui = &self.theme.ui;
        let focused = self.focused == field;
        let text = match field {
            Field::Find => &self.find,
            Field::Replace => &self.replace,
        };
        let mut content = div()
            .flex()
            .flex_row()
            .items_center()
            .w(px(320.0))
            .h(px(24.0))
            .px(px(6.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .rounded(px(4.0))
            .border_1()
            .border_color(color(if focused {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            }))
            .bg(color(ui.tree_background))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.focused = field;
                    cx.notify();
                }),
            );
        content = pointer(content, text, text.text(), cx, move |this| {
            Some(match field {
                Field::Find => &mut this.find,
                Field::Replace => &mut this.replace,
            })
        });
        text_children(content, text, ui, focused.then_some(px(16.0)))
    }

    fn button(
        &self,
        label: &'static str,
        button: Button,
        on: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let mut element = div()
            .id(SharedString::from(label))
            .px(px(6.0))
            .h(px(24.0))
            .flex()
            .items_center()
            .rounded(px(4.0))
            .hover(move |style| style.bg(hover))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                    this.press(button, cx);
                    cx.stop_propagation();
                }),
            )
            .child(label);
        if on {
            element = element.bg(color(ui.pressed_background));
        }
        element
    }
}

impl Render for SearchBar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = match (&self.error, self.editor.read(cx).search_status()) {
            (Some(_), _) => "Bad pattern".to_owned(),
            (None, None) => String::new(),
            (None, Some(status)) if status.total == 0 => "0 results".to_owned(),
            (None, Some(status)) => {
                let more = if status.total == MAX_MATCHES { "+" } else { "" };
                match status.current {
                    Some(current) => format!("{current}/{}{more}", status.total),
                    None => format!("{}{more} results", status.total),
                }
            }
        };
        let row = || {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .px(px(8.0))
        };
        let mut options = row()
            .px(px(0.0))
            .child(self.field(Field::Find, cx))
            .child(self.button("Cc", Button::Case, self.query.case_sensitive, cx))
            .child(self.button("W", Button::Words, self.query.whole_word, cx))
            .child(self.button(".*", Button::Regex, self.query.regex, cx));
        if self.selection.is_some() {
            options = options.child(self.button(
                "In Selection",
                Button::InSelection,
                self.in_selection,
                cx,
            ));
        }
        let ui = &self.theme.ui;
        let first = row()
            .child(options)
            .child(
                div()
                    .px(px(8.0))
                    .min_w(px(90.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(status),
            )
            .child(self.button("\u{2191}", Button::Previous, false, cx))
            .child(self.button("\u{2193}", Button::Next, false, cx))
            .child(div().flex_1())
            .child(self.button("\u{d7}", Button::Close, false, cx));
        let ui = &self.theme.ui;
        let mut bar = div()
            .id("search-bar")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.key_down(event, cx);
                cx.stop_propagation();
            }))
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(4.0))
            .py(px(4.0))
            .bg(color(ui.background))
            .text_color(color(ui.foreground))
            .border_b_1()
            .border_color(color(ui.border))
            .child(first);
        if self.replacing {
            bar = bar.child(
                row()
                    .child(self.field(Field::Replace, cx))
                    .child(self.button("Replace", Button::Replace, false, cx))
                    .child(self.button("Replace All", Button::ReplaceAll, false, cx)),
            );
        }
        bar
    }
}
