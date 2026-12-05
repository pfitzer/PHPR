//! The editor as assistive technology sees it: a multiline text input whose children are the
//! shown lines, with the caret and selection.

use gpui_kit::gpui::A11ySubtreeBuilder;
use gpui_kit::gpui::accesskit::{Node, Role, TextDirection, TextPosition, TextSelection};
use phpr_editor::Position;

use super::EditorView;

/// The most lines published.
const MAX_LINES: usize = 500;

/// One line as it is published.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    number: usize,
    /// The text with `\n` if another line follows.
    text: String,
}

/// What the editor publishes.
pub(super) struct Snapshot {
    lines: Vec<Line>,
    anchor: Position,
    head: Position,
}

/// The line index and char index of a position within the published lines; positions outside are
/// moved to the nearest end.
fn locate(lines: &[Line], position: Position) -> Option<(usize, usize)> {
    let first = lines.first()?;
    let last = lines.last()?;
    if position.line < first.number {
        return Some((0, 0));
    }
    // The newline is not a place for the caret.
    let end = |line: &Line| line.text.trim_end_matches('\n').chars().count();
    match lines.iter().position(|line| line.number == position.line) {
        Some(index) => Some((index, position.column.min(end(&lines[index])))),
        None => Some((lines.len() - 1, end(last))),
    }
}

/// The UTF-8 length of every char, as accessibility trees describe text.
fn character_lengths(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| u8::try_from(c.len_utf8()).unwrap_or(1))
        .collect()
}

impl Snapshot {
    /// Adds the lines as text runs and the selection to the editor's node.
    pub(super) fn publish(self, builder: &mut A11ySubtreeBuilder) {
        let ids: Vec<_> = self
            .lines
            .iter()
            .map(|line| builder.synthetic_node_id(line.number))
            .collect();
        for (line, &id) in self.lines.iter().zip(&ids) {
            let mut node = Node::new(Role::TextRun);
            node.set_character_lengths(character_lengths(&line.text));
            node.set_value(line.text.clone());
            node.set_text_direction(TextDirection::LeftToRight);
            builder.push_child(id, node);
        }
        let position = |at: Position| {
            let (line, character_index) = locate(&self.lines, at)?;
            Some(TextPosition {
                node: *ids.get(line)?,
                character_index,
            })
        };
        if let (Some(anchor), Some(focus)) = (position(self.anchor), position(self.head)) {
            builder
                .parent_node()
                .set_text_selection(TextSelection { anchor, focus });
        }
    }
}

impl EditorView {
    /// The shown lines and the primary selection.
    pub(super) fn accessibility_snapshot(&self) -> Snapshot {
        let buffer = self.document.buffer();
        let total = buffer.len_lines();
        let shown = &self.visible_lines;
        let from = shown.start.min(total.saturating_sub(1));
        // Before the first paint there are no visible lines yet.
        let to = shown.end.max(from + 50).min(from + MAX_LINES).min(total);
        let lines = (from..to)
            .filter(|&number| !self.folds.is_hidden(number))
            .filter_map(|number| {
                let mut text = buffer.line_text(number).ok()?;
                if number + 1 < total {
                    text.push('\n');
                }
                Some(Line { number, text })
            })
            .collect();
        let selection = self.document.selections().primary();
        let at = |offset| {
            buffer
                .offset_to_position(offset)
                .unwrap_or(Position::new(0, 0))
        };
        Snapshot {
            lines,
            anchor: at(selection.anchor),
            head: at(selection.head),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_are_located_in_the_published_lines() {
        let line = |number, text: &str| Line {
            number,
            text: text.to_owned(),
        };
        let lines = [line(3, "ab\n"), line(5, "ä😀")];
        assert_eq!(locate(&lines, Position::new(3, 9)), Some((0, 2)));
        assert_eq!(locate(&lines, Position::new(5, 1)), Some((1, 1)));
        assert_eq!(locate(&lines, Position::new(0, 1)), Some((0, 0)));
        assert_eq!(locate(&lines, Position::new(9, 0)), Some((1, 2)));
        assert_eq!(locate(&[], Position::new(0, 0)), None);
        assert_eq!(character_lengths("aä😀\n"), [1, 2, 4, 1]);
    }
}
