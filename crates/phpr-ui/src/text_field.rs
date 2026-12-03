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
        }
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
        self.chars.splice(self.cursor..self.cursor, text);
        self.cursor += count;
        true
    }

    fn delete(&mut self, from: usize, to: usize) -> FieldKey {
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
        match event.keystroke.key.as_str() {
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
                cx.write_to_clipboard(ClipboardItem::new_string(self.text()));
                FieldKey::Moved
            }
            "a" if m.control => {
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
    fn multibyte_text_is_indexed_by_chars() {
        let mut field = TextField::with_text("\u{e4}\u{f6}\u{fc}");
        field.cursor = 1;
        assert!(field.insert("x"));
        assert_eq!(field.text(), "\u{e4}x\u{f6}\u{fc}");
        assert_eq!(field.split().0, "\u{e4}x");
    }
}
