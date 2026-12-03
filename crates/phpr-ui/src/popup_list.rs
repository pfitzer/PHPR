//! A popup with a text field and a result list, the base of Go to File and the other navigation
//! popups. The owner supplies the items for the query; the popup handles typing, selection and
//! confirmation and reports them as events.
//!
//! Text comes from key events (`key_char`), so input method composition is not supported in the
//! popup yet.

use std::ops::Range;

use gpui_kit::gpui::{
    App, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, FontWeight, HighlightStyle,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    Render, ScrollStrategy, SharedString, Styled, StyledText, UniformListScrollHandle, Window, div,
    px, rgba, uniform_list,
};

use crate::metrics;
use crate::theme::Theme;
use crate::window::color;

/// Rows shown at most before the list scrolls.
const MAX_VISIBLE_ROWS: usize = 12;

/// Width of the popup.
const WIDTH: f32 = 640.0;

/// One entry of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PopupItem {
    /// The main text.
    pub(crate) title: String,
    /// Secondary text after the title (a directory), shown muted.
    pub(crate) detail: String,
    /// Char positions in `title` to emphasize (the matched characters).
    pub(crate) highlights: Vec<usize>,
}

/// What the popup tells its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PopupEvent {
    /// The text in the field changed.
    QueryChanged(String),
    /// An item was chosen (Enter or a click).
    Confirmed(usize),
    /// The popup was dismissed (Escape).
    Dismissed,
}

/// The popup entity.
pub(crate) struct PopupList {
    theme: Theme,
    title: String,
    query: Vec<char>,
    /// The caret in `query`, as a char index.
    cursor: usize,
    items: Vec<PopupItem>,
    selected: usize,
    /// A line shown instead of the list while there is nothing to show ("Indexing...").
    status: Option<String>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<PopupEvent> for PopupList {}

impl Focusable for PopupList {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PopupList {
    pub(crate) fn new(theme: Theme, title: &str, cx: &mut Context<Self>) -> PopupList {
        PopupList {
            theme,
            title: title.to_owned(),
            query: Vec::new(),
            cursor: 0,
            items: Vec::new(),
            selected: 0,
            status: None,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// The current text of the field.
    pub(crate) fn query(&self) -> String {
        self.query.iter().collect()
    }

    /// Replaces the list; the selection goes back to the first item.
    pub(crate) fn set_items(&mut self, items: Vec<PopupItem>, cx: &mut Context<Self>) {
        self.items = items;
        self.selected = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// Sets the line shown when the list is empty (`None` clears it).
    pub(crate) fn set_status(&mut self, status: Option<String>, cx: &mut Context<Self>) {
        self.status = status;
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(PopupEvent::QueryChanged(self.query()));
        cx.notify();
    }

    fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        let text: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
        if text.is_empty() {
            return;
        }
        let count = text.len();
        self.query.splice(self.cursor..self.cursor, text);
        self.cursor += count;
        self.changed(cx);
    }

    fn delete(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        if range.is_empty() {
            return;
        }
        self.cursor = range.start;
        self.query.drain(range);
        self.changed(cx);
    }

    /// The start of the word before the cursor (for Ctrl+Backspace and Ctrl+Left).
    fn word_start(&self) -> usize {
        let mut position = self.cursor;
        while position > 0 && !self.query[position - 1].is_alphanumeric() {
            position -= 1;
        }
        while position > 0 && self.query[position - 1].is_alphanumeric() {
            position -= 1;
        }
        position
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        let last = self.items.len() - 1;
        let next = self.selected.saturating_add_signed(delta).min(last);
        self.selected = next;
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let m = &event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let plain = !m.control && !m.alt && !m.platform;
        match key {
            "escape" => cx.emit(PopupEvent::Dismissed),
            "enter" if !self.items.is_empty() => cx.emit(PopupEvent::Confirmed(self.selected)),
            "up" => self.move_selection(-1, cx),
            "down" => self.move_selection(1, cx),
            "pageup" => self.move_selection(-(MAX_VISIBLE_ROWS as isize), cx),
            "pagedown" => self.move_selection(MAX_VISIBLE_ROWS as isize, cx),
            "left" if m.control => {
                self.cursor = self.word_start();
                cx.notify();
            }
            "left" => {
                self.cursor = self.cursor.saturating_sub(1);
                cx.notify();
            }
            "right" => {
                self.cursor = (self.cursor + 1).min(self.query.len());
                cx.notify();
            }
            "home" => {
                self.cursor = 0;
                cx.notify();
            }
            "end" => {
                self.cursor = self.query.len();
                cx.notify();
            }
            "backspace" if m.control => {
                let start = self.word_start();
                self.delete(start..self.cursor, cx);
            }
            "backspace" => {
                let start = self.cursor.saturating_sub(1);
                self.delete(start..self.cursor, cx);
            }
            "delete" => {
                let end = (self.cursor + 1).min(self.query.len());
                self.delete(self.cursor..end, cx);
            }
            "v" if m.control => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.insert(&text.replace(['\r', '\n'], ""), cx);
                }
            }
            "a" if m.control => {
                let all = 0..self.query.len();
                self.delete(all, cx);
            }
            "c" if m.control => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.query()));
            }
            _ if plain => {
                if let Some(text) = &event.keystroke.key_char {
                    self.insert(text, cx);
                }
            }
            _ => {}
        }
    }

    fn title_element(&self, item: &PopupItem, selected: bool) -> StyledText {
        let accent = if selected {
            self.theme.ui.selection_foreground
        } else {
            self.theme.ui.tab_selected_underline
        };
        let emphasis = HighlightStyle {
            color: Some(color(accent).into()),
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        let byte_offsets: Vec<usize> = item
            .title
            .char_indices()
            .map(|(offset, _)| offset)
            .chain(std::iter::once(item.title.len()))
            .collect();
        let highlights = item
            .highlights
            .iter()
            .filter_map(|&position| {
                let start = *byte_offsets.get(position)?;
                let end = *byte_offsets.get(position + 1)?;
                Some((start..end, emphasis))
            })
            .collect::<Vec<_>>();
        StyledText::new(SharedString::from(item.title.clone())).with_highlights(highlights)
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> gpui_kit::gpui::AnyElement {
        let ui = &self.theme.ui;
        let Some(item) = self.items.get(index) else {
            return div().into_any_element();
        };
        let mut row = div()
            .id(SharedString::from(format!("popup-row-{index}")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .h(px(metrics::TREE_ROW_HEIGHT))
            .w_full()
            .px(px(12.0))
            .whitespace_nowrap()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_this, _event: &MouseDownEvent, _window, cx| {
                    cx.emit(PopupEvent::Confirmed(index));
                    cx.stop_propagation();
                }),
            )
            .child(self.title_element(item, index == self.selected));
        if !item.detail.is_empty() {
            row = row.child(
                div()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(item.detail.clone()),
            );
        }
        if index == self.selected {
            row = row
                .bg(color(ui.selection_background))
                .text_color(color(ui.selection_foreground));
        }
        row.into_any_element()
    }
}

impl Render for PopupList {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let before: String = self.query[..self.cursor].iter().collect();
        let after: String = self.query[self.cursor..].iter().collect();
        let rows = self.items.len().min(MAX_VISIBLE_ROWS);
        let mut list = div().flex_none().w_full();
        if rows > 0 {
            list = list.h(px(rows as f32 * metrics::TREE_ROW_HEIGHT)).child(
                uniform_list(
                    "popup-rows",
                    self.items.len(),
                    cx.processor(
                        move |this: &mut PopupList, range: Range<usize>, _window, cx| {
                            range.map(|index| this.row(index, cx)).collect::<Vec<_>>()
                        },
                    ),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            );
        } else if let Some(status) = &self.status {
            list = list
                .h(px(metrics::TREE_ROW_HEIGHT * 2.0))
                .flex()
                .items_center()
                .justify_center()
                .text_color(color(ui.menu_disabled_foreground))
                .child(status.clone());
        }
        div()
            .id("popup-list")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.key_down(event, cx);
                cx.stop_propagation();
            }))
            // Clicks inside do not reach the backdrop that closes the popup.
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation()
            })
            .flex()
            .flex_col()
            .w(px(WIDTH))
            .rounded(px(metrics::MENU_POPUP_RADIUS))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .overflow_hidden()
            .child(
                div()
                    .px(px(12.0))
                    .py(px(6.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .mx(px(8.0))
                    .mb(px(6.0))
                    .px(px(8.0))
                    .h(px(28.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(rgba(color_u32(ui.tab_selected_underline)))
                    .bg(color(ui.tree_background))
                    .child(before)
                    .child(div().w(px(1.0)).h(px(16.0)).bg(color(ui.foreground)))
                    .child(after),
            )
            .child(list)
    }
}

fn color_u32(c: crate::theme::Color) -> u32 {
    c.to_rgba_u32()
}
