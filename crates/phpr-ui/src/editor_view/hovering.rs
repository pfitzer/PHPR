//! The value of a variable under the mouse while the script is stopped: which expression the
//! mouse points at, and when to ask for its value.

use std::time::Duration;

use gpui_kit::gpui::{Context, MouseMoveEvent, Pixels, Point};

use super::{EditorView, EditorViewEvent, element};

/// How long the mouse rests on a word before its value is asked for.
const REST: Duration = Duration::from_millis(400);

/// What the mouse points at and has not left yet.
#[derive(Default)]
pub(super) struct Hover {
    /// Is a stopped script there to ask?
    pub(super) enabled: bool,
    /// The expression the mouse rests on, and where.
    current: Option<(String, Point<Pixels>)>,
    /// Identifies the latest wait.
    seq: u64,
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The variable expression at `column` (a char index) of a line: `$name`, or a property chain
/// `$a->b->c` that ends at the hovered word. `None` for anything that could run code or is not a
/// variable: a function or method call, a constant, a word of the language.
pub(super) fn expression_at(line: &str, column: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let at = *chars.get(column)?;
    if !is_name(at) && at != '$' {
        return None;
    }
    // The hovered word, with its `$`.
    let mut start = column;
    while start > 0 && is_name(chars[start - 1]) {
        start -= 1;
    }
    if start > 0 && chars[start - 1] == '$' {
        start -= 1;
    }
    let mut end = column.max(start);
    while end < chars.len() && (is_name(chars[end]) || (end == start && chars[end] == '$')) {
        end += 1;
    }
    // A call runs code; hovering must not.
    if chars[end..].iter().find(|c| !c.is_whitespace()) == Some(&'(') {
        return None;
    }
    let word: String = chars[start..end].iter().collect();
    if let Some(name) = word.strip_prefix('$') {
        return (!name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()))
            .then_some(word);
    }
    // `$a->b`: walk left over `->name` segments to the variable.
    let mut chain = vec![word];
    let mut head = start;
    loop {
        let arrow = if head >= 3 && chars[head - 3..head] == ['?', '-', '>'] {
            3
        } else if head >= 2 && chars[head - 2..head] == ['-', '>'] {
            2
        } else {
            return None;
        };
        let arrow_text: String = chars[head - arrow..head].iter().collect();
        let name_end = head - arrow;
        let mut name_start = name_end;
        while name_start > 0 && is_name(chars[name_start - 1]) {
            name_start -= 1;
        }
        if name_start == name_end {
            return None;
        }
        let mut segment_start = name_start;
        let is_variable = segment_start > 0 && chars[segment_start - 1] == '$';
        if is_variable {
            segment_start -= 1;
        }
        let name: String = chars[segment_start..name_end].iter().collect();
        chain.push(arrow_text);
        chain.push(name);
        if is_variable {
            chain.reverse();
            return Some(chain.concat());
        }
        head = segment_start;
    }
}

impl EditorView {
    /// Turns the value on hover on while a script is stopped.
    pub(crate) fn set_value_hover(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.hover.enabled != enabled {
            self.hover.enabled = enabled;
            self.end_hover(cx);
        }
    }

    fn end_hover(&mut self, cx: &mut Context<Self>) {
        self.hover.seq += 1;
        if self.hover.current.take().is_some() {
            cx.emit(EditorViewEvent::ValueHoverEnded);
        }
    }

    /// The mouse left the editor.
    pub(super) fn hover_left(&mut self, cx: &mut Context<Self>) {
        self.end_hover(cx);
    }

    /// Follows the mouse: after it rested on a variable for a moment the window is asked to show
    /// its value.
    pub(super) fn hover_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.hover.enabled || event.pressed_button.is_some() {
            return;
        }
        let expression = self.expression_under(event.position);
        if expression.as_ref() == self.hover.current.as_ref().map(|(e, _)| e) {
            return;
        }
        self.end_hover(cx);
        let Some(expression) = expression else {
            return;
        };
        self.hover.current = Some((expression.clone(), event.position));
        let (seq, at) = (self.hover.seq, event.position);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            this.update(cx, |this, cx| {
                if this.hover.seq == seq && this.hover.current.is_some() {
                    cx.emit(EditorViewEvent::ValueHover { expression, at });
                }
            })
            .ok();
        })
        .detach();
    }

    /// The variable the mouse points at; `None` outside the text and past the end of a line.
    fn expression_under(&self, point: Point<Pixels>) -> Option<String> {
        let layout = self.layout?;
        let x = f32::from(point.x - layout.bounds.left());
        if x < layout.text_left - element::TEXT_LEFT_PADDING {
            return None;
        }
        let grid = self.grid_point_at(point)?;
        let text = self.line_text(grid.line);
        // The grid column counts screen columns; a tab is wider than one char.
        let column = phpr_editor::char_at_visual_column(
            &text,
            grid.column as f32,
            self.document.tab_width(),
        );
        expression_at(&text, column)
    }
}

#[cfg(test)]
mod tests {
    use super::expression_at;

    fn at(line: &str, needle: &str, offset: usize) -> Option<String> {
        let byte = line.find(needle).unwrap() + offset;
        expression_at(line, line[..byte].chars().count())
    }

    #[test]
    fn a_variable_is_found_anywhere_in_its_name() {
        assert_eq!(at("$sku = 1;", "$sku", 0).as_deref(), Some("$sku"));
        assert_eq!(at("$sku = 1;", "$sku", 2).as_deref(), Some("$sku"));
        assert_eq!(at("$sku = 1;", "$sku", 3).as_deref(), Some("$sku"));
    }

    #[test]
    fn properties_are_followed_back_to_their_variable() {
        let line = "return $this->items[$sku]->name;";
        assert_eq!(at(line, "items", 1).as_deref(), Some("$this->items"));
        assert_eq!(at(line, "$this", 2).as_deref(), Some("$this"));
        assert_eq!(at("$a->b->c", "c", 0).as_deref(), Some("$a->b->c"));
        assert_eq!(at("$a->b->c", "b", 0).as_deref(), Some("$a->b"));
        assert_eq!(at("$a?->b", "b", 0).as_deref(), Some("$a?->b"));
    }

    #[test]
    fn nothing_that_runs_code_or_is_not_a_variable_is_found() {
        assert_eq!(at("count($a);", "count", 1), None);
        assert_eq!(at("$a->count();", "count", 1), None);
        assert_eq!(at("$a->b()->c;", "c", 0), None);
        assert_eq!(at("if ($a) {", "if", 0), None);
        assert_eq!(at("Foo::BAR;", "BAR", 0), None);
        assert_eq!(at("$a = 1;", " = ", 0), None);
        assert_eq!(at("$1 = 1;", "$1", 0), None);
        assert_eq!(expression_at("$a", 5), None);
        assert_eq!(expression_at("", 0), None);
    }
}
