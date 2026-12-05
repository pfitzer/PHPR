//! The rows of the editor view (folding and soft wrap) and moving between them.

use std::rc::Rc;

use phpr_editor::{
    Buffer, FoldRegion, Movement, Position, RowSpan, Rows, Selection, Selections,
    char_at_visual_column, visual_column,
};

use super::EditorView;

/// Room kept free right of wrapped text, for the scrollbar.
const WRAP_PADDING: f32 = 14.0;

/// What the rows depend on: text, folds, wrap width and tab width.
type Key = (u64, Vec<FoldRegion>, Option<usize>, usize);

/// The rows computed last.
pub(super) type Cache = std::cell::RefCell<Option<(Key, Rc<Rows>)>>;

/// The text of the chars of a line that a row shows.
pub(super) fn row_text(buffer: &Buffer, span: RowSpan) -> String {
    buffer
        .line_text(span.line)
        .unwrap_or_default()
        .chars()
        .skip(span.start)
        .take(span.end - span.start)
        .collect()
}

impl EditorView {
    /// The columns lines are wrapped to, if soft wrap is on and the view was laid out.
    fn wrap_width(&self) -> Option<usize> {
        let layout = self.layout?;
        if !self.appearance.soft_wrap {
            return None;
        }
        let width = f32::from(layout.bounds.size.width) - layout.text_left - WRAP_PADDING;
        Some((width / layout.char_width).floor().max(1.0) as usize)
    }

    /// The visible rows. Computed again only after the text, folds or width changed.
    pub(crate) fn rows(&self) -> Rc<Rows> {
        let key = (
            self.text_revision,
            self.folds.regions().to_vec(),
            self.wrap_width(),
            self.document.tab_width(),
        );
        if let Some((cached, rows)) = self.rows_cache.borrow().as_ref()
            && *cached == key
        {
            return Rc::clone(rows);
        }
        let rows = Rc::new(Rows::new(self.document.buffer(), &self.folds, key.2, key.3));
        *self.rows_cache.borrow_mut() = Some((key, Rc::clone(&rows)));
        rows
    }

    /// The position of the char `column` of `span`, at the visual column `x` of the row.
    pub(super) fn position_in_row(&self, span: RowSpan, x: f32) -> Position {
        let text = row_text(self.document.buffer(), span);
        let mut column = span.start + char_at_visual_column(&text, x, self.document.tab_width());
        // Behind the last char of a wrapped row is already the next row.
        if !span.last && column >= span.end {
            column = span.end.saturating_sub(1).max(span.start);
        }
        Position::new(span.line, column)
    }

    /// The row of a position and its visual column in that row.
    pub(super) fn row_and_column(&self, position: Position) -> (usize, usize) {
        let rows = self.rows();
        let row = rows.row_of(position.line, position.column);
        let buffer = self.document.buffer();
        let span = rows.span(buffer, row);
        let text = row_text(buffer, span);
        let column = visual_column(
            &text,
            position.column.saturating_sub(span.start),
            self.document.tab_width(),
        );
        (row, column)
    }

    /// Up, down and paging with soft wrap go by rows instead of lines. Returns whether it
    /// handled the movement.
    pub(super) fn move_by_rows(&mut self, movement: Movement, extend: bool) -> bool {
        let delta = match movement {
            Movement::Up => -1,
            Movement::Down => 1,
            Movement::PageUp(lines) => -isize::try_from(lines).unwrap_or(isize::MAX),
            Movement::PageDown(lines) => isize::try_from(lines).unwrap_or(isize::MAX),
            _ => return false,
        };
        let rows = self.rows();
        if !rows.is_wrapped() {
            return false;
        }
        let buffer = self.document.buffer();
        let last = rows.len().saturating_sub(1);
        let primary = self.document.selections().primary_index();
        let mut goal = self.goal_column;
        let items = self
            .document
            .selections()
            .iter()
            .enumerate()
            .map(|(index, &s)| {
                let Ok(position) = buffer.offset_to_position(s.head) else {
                    return s;
                };
                let (row, column) = self.row_and_column(position);
                let wanted = match self.goal_column {
                    Some(goal) if index == primary => goal,
                    _ => column,
                };
                if index == primary {
                    goal = Some(wanted);
                }
                let target = row.saturating_add_signed(delta).min(last);
                let found = self.position_in_row(rows.span(buffer, target), wanted as f32);
                let head = buffer.position_to_offset(found).unwrap_or(s.head);
                if extend {
                    Selection::new(s.anchor, head)
                } else {
                    Selection::caret(head)
                }
            })
            .collect();
        self.document
            .set_selections(Selections::new(items, primary));
        self.goal_column = goal;
        true
    }
}
