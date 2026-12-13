//! A single-line text field model for popups and dialogs: text, caret and key handling.
//!
//! Text comes from key events (`key_char`), so input method composition is not supported yet.

use gpui_kit::gpui::{App, ClipboardItem, KeyDownEvent};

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
    fn multibyte_text_is_indexed_by_chars() {
        let mut field = TextField::with_text("\u{e4}\u{f6}\u{fc}");
        field.cursor = 1;
        assert!(field.insert("x"));
        assert_eq!(field.text(), "\u{e4}x\u{f6}\u{fc}");
        assert_eq!(field.split().0, "\u{e4}x");
    }
}
