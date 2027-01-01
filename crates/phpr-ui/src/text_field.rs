//! A single-line text field model for popups and dialogs: text, caret and key handling.
//!
//! Text comes from key events (`key_char`), so input method composition is not supported yet.

use std::{cell::RefCell, rc::Rc};

use gpui_kit::gpui::{
    App, Canvas, ClipboardItem, Context, InteractiveElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, SharedString, Styled, Window, canvas,
    px,
};

/// What a key press did to a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldKey {
    /// The key is not for the field.
    Ignored,
    /// The caret moved or the key was consumed without changing the text.
    Moved,
    /// The text changed.
    Changed,
}

/// The text and the caret of a field.
#[derive(Debug, Clone, Default)]
pub(crate) struct TextField {
    chars: Vec<char>,
    /// The caret as a char index.
    cursor: usize,
    /// The other end of the selection, if text is selected: the caret is the first one.
    anchor: Option<usize>,
    /// Where the chars were drawn the last time, to map a click to a char.
    layout: Rc<RefCell<Option<Measured>>>,
}

/// The x positions of the char boundaries of a drawn field, from the left edge of the field.
#[derive(Debug, Clone, PartialEq)]
struct Measured {
    /// `boundaries[i]` is the x of the boundary before char `i`; the last one is the end.
    boundaries: Vec<f32>,
}

/// Makes the element that draws `field` (with 8 px of padding) take the pointer: a click puts the
/// caret there, a double click selects a word, a triple click all, `Shift+Click` extends and
/// dragging selects. `access` finds the field in the state of the view (`None` while the dialog
/// does not take input); it runs for each mouse event. `shown` is the text as drawn.
pub(crate) fn pointer<V: 'static, E: InteractiveElement + ParentElement>(
    element: E,
    field: &TextField,
    shown: String,
    cx: &mut Context<V>,
    access: impl Fn(&mut V) -> Option<&mut TextField> + Clone + 'static,
) -> E {
    let pressed = access.clone();
    element
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                if let Some(field) = pressed(this)
                    && let Some(index) = field.index_at(event.position.x)
                {
                    field.press(index, event.click_count, event.modifiers.shift);
                    cx.notify();
                }
            }),
        )
        .on_mouse_move(
            cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && let Some(field) = access(this)
                    && let Some(index) = field.index_at(event.position.x)
                {
                    field.drag_to(index);
                    cx.notify();
                }
            }),
        )
        .child(field.probe(shown, px(8.0)))
}

/// Adds the text of `field` to `element`: the chars before the selection, the selection in the
/// selection colors, the caret (`caret` is its height, `None` for a field without the keyboard) and
/// the rest.
pub(crate) fn text_children<E: ParentElement>(
    element: E,
    field: &TextField,
    ui: &crate::theme::UiColors,
    caret: Option<Pixels>,
) -> E {
    use crate::window::color;
    use gpui_kit::gpui::div;
    let (before, selected, after) = field.split3();
    let mut element = element.child(SharedString::from(before));
    if !selected.is_empty() {
        element = element.child(
            div()
                .bg(color(ui.selection_background))
                .text_color(color(ui.selection_foreground))
                .child(SharedString::from(selected)),
        );
    }
    if let Some(height) = caret {
        element = element.child(div().w(px(1.0)).h(height).bg(color(ui.foreground)));
    }
    element.child(SharedString::from(after))
}

/// The char boundary nearest to `x`, for the boundary positions `boundaries` (ascending).
pub(crate) fn nearest_boundary(boundaries: &[f32], x: f32) -> usize {
    let mut best = 0;
    let mut distance = f32::INFINITY;
    for (index, &at) in boundaries.iter().enumerate() {
        let d = (at - x).abs();
        if d < distance {
            best = index;
            distance = d;
        }
    }
    best
}

impl TextField {
    /// An empty field.
    pub(crate) fn new() -> TextField {
        TextField::default()
    }

    /// A field with `text` and the caret at its end.
    pub(crate) fn with_text(text: &str) -> TextField {
        let chars: Vec<char> = text.chars().collect();
        TextField {
            cursor: chars.len(),
            chars,
            anchor: None,
            layout: Rc::default(),
        }
    }

    /// Selects the chars from `start` to `end` (char indexes), with the caret at the end. Typing
    /// replaces the selection.
    pub(crate) fn select(&mut self, start: usize, end: usize) {
        let length = self.chars.len();
        let (start, end) = (start.min(length), end.min(length));
        self.anchor = (start != end).then_some(start);
        self.cursor = end;
    }

    /// A probe to put into the element that draws `shown` (the text as drawn, one char per char of
    /// the field; dots for a password) with `inset` between its left edge and the text. It records
    /// where each char is, so that [`TextField::index_at`] can map a click to a char.
    pub(crate) fn probe(&self, shown: String, inset: Pixels) -> Canvas<Pixels> {
        let layout = Rc::clone(&self.layout);
        canvas(
            |bounds, _, _| bounds.origin.x,
            move |bounds, _, window: &mut Window, _| {
                let style = window.text_style();
                let size = style.font_size.to_pixels(window.rem_size());
                let run = style.to_run(shown.len());
                let line = window.text_system().shape_line(
                    SharedString::from(shown.clone()),
                    size,
                    &[run],
                    None,
                );
                let mut boundaries: Vec<f32> = shown
                    .char_indices()
                    .map(|(at, _)| f32::from(bounds.origin.x + inset + line.x_for_index(at)))
                    .collect();
                boundaries.push(f32::from(
                    bounds.origin.x + inset + line.x_for_index(shown.len()),
                ));
                *layout.borrow_mut() = Some(Measured { boundaries });
            },
        )
        .absolute()
        .size_full()
    }

    /// The char index for a pointer at window x `x`, if the field was drawn with a probe.
    pub(crate) fn index_at(&self, x: Pixels) -> Option<usize> {
        let layout = self.layout.borrow();
        let measured = layout.as_ref()?;
        let index = nearest_boundary(&measured.boundaries, f32::from(x));
        Some(index.min(self.chars.len()))
    }

    /// A left click at char boundary `index`: `clicks` is 1 for a click (caret there, `extend` keeps
    /// the selection's other end), 2 for a double click (the word) and more for all of the text.
    pub(crate) fn press(&mut self, index: usize, clicks: usize, extend: bool) {
        let index = index.min(self.chars.len());
        match clicks {
            0 | 1 => {
                if !extend || self.anchor.is_none() {
                    self.anchor = Some(if extend { self.cursor } else { index });
                }
                self.cursor = index;
            }
            2 => {
                let is_word = |c: char| c.is_alphanumeric();
                let mut start = index;
                let mut end = index;
                // The boundary between a word and something else belongs to the word; a click
                // between two non-word chars selects the run of such chars, as Swing does.
                let word_at = |i: usize| self.chars.get(i).map(|&c| is_word(c));
                let before = index.checked_sub(1).and_then(word_at);
                let kind = match (before, word_at(index)) {
                    (Some(true), _) | (_, Some(true)) => Some(true),
                    (_, Some(false)) | (Some(false), None) => Some(false),
                    (None, None) => None,
                };
                if let Some(kind) = kind {
                    while start > 0 && is_word(self.chars[start - 1]) == kind {
                        start -= 1;
                    }
                    while end < self.chars.len() && is_word(self.chars[end]) == kind {
                        end += 1;
                    }
                }
                self.select(start, end);
            }
            _ => self.select(0, self.chars.len()),
        }
    }

    /// The pointer moved to char boundary `index` with the button held: extends the selection from
    /// where the click started.
    pub(crate) fn drag_to(&mut self, index: usize) {
        self.cursor = index.min(self.chars.len());
    }

    /// The selected chars as `start..end`, if any.
    pub(crate) fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor.filter(|&anchor| anchor != self.cursor)?;
        Some((anchor.min(self.cursor), anchor.max(self.cursor)))
    }

    /// The text before the selection, the selection and the text after it. Without a selection
    /// the text is split at the caret and the middle is empty.
    pub(crate) fn split3(&self) -> (String, String, String) {
        let (start, end) = self.selection().unwrap_or((self.cursor, self.cursor));
        (
            self.chars[..start].iter().collect(),
            self.chars[start..end].iter().collect(),
            self.chars[end..].iter().collect(),
        )
    }

    /// Removes the selection, if any, and puts the caret where it was. Returns whether it did.
    fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        self.chars.drain(start..end);
        self.cursor = start;
        self.anchor = None;
        true
    }

    /// The text.
    pub(crate) fn text(&self) -> String {
        self.chars.iter().collect()
    }

    /// The text before and after the caret.
    pub(crate) fn split(&self) -> (String, String) {
        (
            self.chars[..self.cursor].iter().collect(),
            self.chars[self.cursor..].iter().collect(),
        )
    }

    /// Inserts text at the caret; control characters are dropped. Returns whether anything was
    /// inserted.
    pub(crate) fn insert(&mut self, text: &str) -> bool {
        let text: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
        if text.is_empty() {
            return false;
        }
        let count = text.len();
        self.delete_selection();
        self.chars.splice(self.cursor..self.cursor, text);
        self.cursor += count;
        true
    }

    fn delete(&mut self, from: usize, to: usize) -> FieldKey {
        // With a selection `Backspace` and `Delete` remove just that.
        if self.delete_selection() {
            return FieldKey::Changed;
        }
        if from >= to {
            return FieldKey::Moved;
        }
        self.chars.drain(from..to);
        self.cursor = from;
        FieldKey::Changed
    }

    /// The start of the word before the caret (for `Ctrl+Backspace` and `Ctrl+Left`).
    fn word_start(&self) -> usize {
        let mut position = self.cursor;
        while position > 0 && !self.chars[position - 1].is_alphanumeric() {
            position -= 1;
        }
        while position > 0 && self.chars[position - 1].is_alphanumeric() {
            position -= 1;
        }
        position
    }

    /// Applies an editing key: typing, deleting, caret movement, `Ctrl+V`/`C`/`A`.
    pub(crate) fn handle_key(&mut self, event: &KeyDownEvent, cx: &App) -> FieldKey {
        let m = &event.keystroke.modifiers;
        let plain = !m.control && !m.alt && !m.platform;
        // Moving the caret ends the selection: `Left` and `Right` go to its edges.
        let selection = self.selection();
        match event.keystroke.key.as_str() {
            "left" | "right" | "home" | "end" => self.anchor = None,
            _ => {}
        }
        match event.keystroke.key.as_str() {
            "left" if selection.is_some() => {
                self.cursor = selection.map_or(self.cursor, |(start, _)| start);
                FieldKey::Moved
            }
            "right" if selection.is_some() => {
                self.cursor = selection.map_or(self.cursor, |(_, end)| end);
                FieldKey::Moved
            }
            "left" if m.control => {
                self.cursor = self.word_start();
                FieldKey::Moved
            }
            "left" => {
                self.cursor = self.cursor.saturating_sub(1);
                FieldKey::Moved
            }
            "right" => {
                self.cursor = (self.cursor + 1).min(self.chars.len());
                FieldKey::Moved
            }
            "home" => {
                self.cursor = 0;
                FieldKey::Moved
            }
            "end" => {
                self.cursor = self.chars.len();
                FieldKey::Moved
            }
            "backspace" if m.control => self.delete(self.word_start(), self.cursor),
            "backspace" => self.delete(self.cursor.saturating_sub(1), self.cursor),
            "delete" => self.delete(self.cursor, (self.cursor + 1).min(self.chars.len())),
            "v" if m.control => cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .map_or(FieldKey::Moved, |text| {
                    if self.insert(&text.replace(['\r', '\n'], "")) {
                        FieldKey::Changed
                    } else {
                        FieldKey::Moved
                    }
                }),
            "c" if m.control => {
                let copied = match selection {
                    Some((start, end)) => self.chars[start..end].iter().collect(),
                    None => self.text(),
                };
                cx.write_to_clipboard(ClipboardItem::new_string(copied));
                FieldKey::Moved
            }
            "a" if m.control => {
                // Clears the field, whatever was selected.
                self.anchor = None;
                let length = self.chars.len();
                self.delete(0, length)
            }
            _ if plain => match &event.keystroke.key_char {
                Some(text) if self.insert(text) => FieldKey::Changed,
                _ => FieldKey::Ignored,
            },
            _ => FieldKey::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserting_moves_the_caret_and_drops_control_chars() {
        let mut field = TextField::new();
        assert!(field.insert("ab"));
        assert!(field.insert("c\n\td"));
        assert_eq!(field.text(), "abcd");
        assert!(!field.insert("\n"));
        assert_eq!(field.split(), ("abcd".to_owned(), String::new()));
    }

    #[test]
    fn deleting_works_around_the_caret() {
        let mut field = TextField::with_text("hello world");
        assert_eq!(field.word_start(), 6);
        assert_eq!(
            field.delete(field.word_start(), field.cursor),
            FieldKey::Changed
        );
        assert_eq!(field.text(), "hello ");
        assert_eq!(field.delete(0, 0), FieldKey::Moved);
        field.cursor = 3;
        assert_eq!(field.split(), ("hel".to_owned(), "lo ".to_owned()));
        assert_eq!(field.word_start(), 0);
    }

    #[test]
    fn typing_replaces_the_selection_and_deleting_removes_it() {
        let mut field = TextField::with_text("index.php");
        field.select(0, 5);
        assert_eq!(field.selection(), Some((0, 5)));
        assert_eq!(
            field.split3(),
            (String::new(), "index".to_owned(), ".php".to_owned())
        );
        assert!(field.insert("main"));
        assert_eq!(field.text(), "main.php");
        assert_eq!(field.selection(), None);
        assert_eq!(field.split(), ("main".to_owned(), ".php".to_owned()));

        field.select(0, 4);
        assert_eq!(
            field.delete(0, 0),
            FieldKey::Changed,
            "even from a caret at 0"
        );
        assert_eq!(field.text(), ".php");
        // An empty selection is none.
        field.select(2, 2);
        assert_eq!(field.selection(), None);
        // Selecting backwards works too.
        field.select(3, 1);
        assert_eq!(field.selection(), Some((1, 3)));
        assert_eq!(field.split3().1, "ph");
    }

    #[test]
    fn the_nearest_boundary_is_picked() {
        let boundaries = [10.0, 18.0, 30.0];
        assert_eq!(nearest_boundary(&boundaries, 0.0), 0);
        assert_eq!(nearest_boundary(&boundaries, 13.0), 0);
        assert_eq!(nearest_boundary(&boundaries, 15.0), 1);
        assert_eq!(nearest_boundary(&boundaries, 99.0), 2);
        assert_eq!(nearest_boundary(&[], 5.0), 0);
    }

    #[test]
    fn a_click_places_the_caret_and_typing_inserts_there() {
        let mut field = TextField::with_text("abcd");
        field.press(2, 1, false);
        assert!(field.insert("X"));
        assert_eq!(field.text(), "abXcd");
    }

    #[test]
    fn double_click_selects_a_word_and_triple_click_everything() {
        let mut field = TextField::with_text("foo bar.baz");
        field.press(5, 2, false);
        assert_eq!(field.selection(), Some((4, 7)));
        field.press(3, 2, false);
        assert_eq!(field.selection(), Some((0, 3)));
        field.press(7, 2, false);
        assert_eq!(field.selection(), Some((4, 7)));
        field.press(1, 3, false);
        assert_eq!(field.selection(), Some((0, 11)));
        let mut field = TextField::with_text("a  b");
        field.press(2, 2, false);
        assert_eq!(field.selection(), Some((1, 3)));
    }

    #[test]
    fn dragging_and_shift_click_select_a_range() {
        let mut field = TextField::with_text("abcdef");
        field.press(1, 1, false);
        field.drag_to(4);
        assert_eq!(field.selection(), Some((1, 4)));
        field.drag_to(0);
        assert_eq!(field.selection(), Some((0, 1)));
        let mut field = TextField::with_text("abcdef");
        field.press(2, 1, false);
        field.press(5, 1, true);
        assert_eq!(field.selection(), Some((2, 5)));
    }

    #[test]
    fn multibyte_text_is_indexed_by_chars() {
        let mut field = TextField::with_text("\u{e4}\u{f6}\u{fc}");
        field.cursor = 1;
        assert!(field.insert("x"));
        assert_eq!(field.text(), "\u{e4}x\u{f6}\u{fc}");
        assert_eq!(field.split().0, "\u{e4}x");
    }
}
