//! What PHPR remembers about copied texts: whether they are whole lines, and the history for
//! `Paste from History`. The history lives as long as the application and is not saved.

use gpui_kit::gpui::{App, ClipboardItem, Global};

/// Marks clipboard content that consists of whole lines (copied without a selection).
const LINES_MARK: &str = "phpr:lines";

/// The most entries kept.
const MAX_ENTRIES: usize = 100;

/// The most bytes all entries may take together.
const MAX_BYTES: usize = 16 * 1024 * 1024;

/// One copied text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClipEntry {
    pub(crate) text: String,
    /// Whole lines: pasted above the caret line.
    pub(crate) lines: bool,
}

/// The copied texts, newest first.
#[derive(Debug, Default)]
pub(crate) struct History {
    entries: Vec<ClipEntry>,
}

impl Global for History {}

impl History {
    /// Puts an entry in front; an equal text moves up instead of appearing twice. A text larger
    /// than the history may hold is not kept.
    pub(crate) fn push(&mut self, entry: ClipEntry) {
        if entry.text.is_empty() || entry.text.len() > MAX_BYTES {
            return;
        }
        self.entries.retain(|e| e.text != entry.text);
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_ENTRIES);
        let mut bytes = 0;
        let keep = self
            .entries
            .iter()
            .take_while(|e| {
                bytes += e.text.len();
                bytes <= MAX_BYTES
            })
            .count();
        self.entries.truncate(keep);
    }

    pub(crate) fn entries(&self) -> &[ClipEntry] {
        &self.entries
    }

    /// Forgets the entry at `index`.
    pub(crate) fn remove(&mut self, index: usize) {
        if index < self.entries.len() {
            self.entries.remove(index);
        }
    }
}

/// The first line of an entry for the chooser, shortened.
pub(crate) fn preview(text: &str) -> String {
    const WIDTH: usize = 80;
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let first = lines.next().unwrap_or_default().trim();
    let mut shown: String = first.chars().take(WIDTH).collect();
    if first.chars().count() > WIDTH || lines.next().is_some() {
        shown.push('\u{2026}');
    }
    shown
}

/// Writes to the system clipboard and the history.
pub(crate) fn write(entry: ClipEntry, cx: &mut App) {
    let item = if entry.lines {
        ClipboardItem::new_string_with_metadata(entry.text.clone(), LINES_MARK.to_owned())
    } else {
        ClipboardItem::new_string(entry.text.clone())
    };
    cx.write_to_clipboard(item);
    cx.default_global::<History>().push(entry);
}

/// The text of the system clipboard.
pub(crate) fn read(cx: &mut App) -> Option<ClipEntry> {
    let item = cx.read_from_clipboard()?;
    let text = item.text()?;
    let lines = item.metadata().is_some_and(|mark| mark == LINES_MARK);
    Some(ClipEntry { text, lines })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(text: &str) -> ClipEntry {
        ClipEntry {
            text: text.to_owned(),
            lines: false,
        }
    }

    fn texts(history: &History) -> Vec<&str> {
        history.entries().iter().map(|e| e.text.as_str()).collect()
    }

    #[test]
    fn newest_first_without_duplicates() {
        let mut history = History::default();
        for text in ["a", "b", "", "a"] {
            history.push(entry(text));
        }
        assert_eq!(texts(&history), ["a", "b"]);
        history.remove(0);
        history.remove(9);
        assert_eq!(texts(&history), ["b"]);
    }

    #[test]
    fn the_history_is_bounded() {
        let mut history = History::default();
        for number in 0..MAX_ENTRIES + 5 {
            history.push(entry(&number.to_string()));
        }
        assert_eq!(history.entries().len(), MAX_ENTRIES);
        history.push(entry(&"x".repeat(MAX_BYTES)));
        assert_eq!(history.entries().len(), 1);
        history.push(entry(&"y".repeat(MAX_BYTES + 1)));
        assert_eq!(history.entries().len(), 1);
    }

    #[test]
    fn previews_show_one_line() {
        assert_eq!(preview("\n  one\ntwo"), "one\u{2026}");
        assert_eq!(preview("one\n"), "one");
        assert_eq!(preview(&"a".repeat(100)).chars().count(), 81);
    }
}
