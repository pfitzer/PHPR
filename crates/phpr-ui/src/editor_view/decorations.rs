//! What the editor draws beside the text: indent guides and whitespace marks.

/// The column the text of a line starts at, or `None` for a blank line.
pub(super) fn indent_columns(line: &str, tab_width: usize) -> Option<usize> {
    let mut column = 0;
    for c in line.chars() {
        match c {
            ' ' => column += 1,
            '\t' => column += tab_width - column % tab_width,
            _ => return Some(column),
        }
    }
    None
}

/// The columns of the indent guides of a line indented by `indent`.
pub(super) fn guide_columns(indent: usize, step: usize) -> impl Iterator<Item = usize> {
    (0..indent).step_by(step.max(1))
}

/// The indentation to draw guides for on a blank line: that of the less indented neighbor.
pub(super) fn blank_indent(above: Option<usize>, below: Option<usize>) -> usize {
    above.unwrap_or(0).min(below.unwrap_or(0))
}

/// The visual column and width of every space and tab of a line.
pub(super) fn whitespace(line: &str, tab_width: usize) -> Vec<(usize, usize, bool)> {
    let mut column = 0;
    let mut found = Vec::new();
    for c in line.chars() {
        let width = if c == '\t' {
            tab_width - column % tab_width
        } else {
            1
        };
        if matches!(c, ' ' | '\t') {
            found.push((column, width, c == '\t'));
        }
        column += width;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guides_follow_the_indentation() {
        assert_eq!(indent_columns("        x", 4), Some(8));
        assert_eq!(indent_columns("\t  x", 4), Some(6));
        assert_eq!(indent_columns("   ", 4), None);
        assert_eq!(guide_columns(8, 4).collect::<Vec<_>>(), [0, 4]);
        assert_eq!(guide_columns(0, 4).count(), 0);
        assert_eq!(blank_indent(Some(8), Some(4)), 4);
        assert_eq!(blank_indent(Some(8), None), 0);
    }

    #[test]
    fn whitespace_marks_expand_tabs() {
        assert_eq!(whitespace("a \tb", 4), [(1, 1, false), (2, 2, true)]);
    }
}
