//! What the data grids of the Database tool window have in common: sizes and how a cell value is
//! drawn (`NULL`, binary data, text), used by the table editor and the results of the SQL console.

use gpui_kit::gpui::{Div, ParentElement, Rgba, SharedString, Styled};
use phpr_db::Cell;

/// The width of a column.
pub(crate) const COLUMN_WIDTH: f32 = 160.0;
/// The width of the column with the row numbers.
pub(crate) const NUMBER_WIDTH: f32 = 56.0;
/// The height of a row.
pub(crate) const ROW_HEIGHT: f32 = 22.0;

/// `1234567` as `1,234,567`.
pub(crate) fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Puts the value into a cell: `NULL` in grey italics, `None` (a column of a new row that gets
/// its default) as `<default>`, binary data as its size, a text by its first line.
pub(crate) fn value_cell(cell: Div, muted: Rgba, value: Option<&Cell>) -> Div {
    match value {
        Some(Cell::Null) => cell.text_color(muted).italic().child("NULL"),
        None => cell.text_color(muted).italic().child("<default>"),
        Some(binary @ Cell::Binary(_)) => cell
            .text_color(muted)
            .child(SharedString::from(binary.to_text())),
        Some(Cell::Text(text)) => cell.child(SharedString::from(
            text.lines().next().unwrap_or_default().to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_grouped_by_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }
}
