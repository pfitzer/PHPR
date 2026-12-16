//! The places of a symbol that `Highlight Usages in File` marked.

use std::ops::Range;

use gpui_kit::gpui::Context;
use phpr_lsp::Highlight;

use super::EditorView;

impl EditorView {
    /// Marks the places the language server gave, until `Escape` or the next edit.
    pub(crate) fn set_usage_highlights(&mut self, found: &[Highlight], cx: &mut Context<Self>) {
        let buffer = self.document.buffer();
        let last_line = buffer.len_lines().saturating_sub(1);
        let offset = |line: u32, character: u32| {
            let line = usize::try_from(line).unwrap_or(usize::MAX).min(last_line);
            let text = self.line_text(line);
            let column = crate::navigation::utf16_to_char_column(
                &text,
                usize::try_from(character).unwrap_or(usize::MAX),
            );
            let start = buffer.line_start(line).unwrap_or(0);
            start + column.min(text.trim_end_matches(['\n', '\r']).chars().count())
        };
        self.usage_highlights = found
            .iter()
            .map(|place| {
                let start = offset(place.line, place.character);
                start..offset(place.end_line, place.end_character).max(start)
            })
            .collect();
        cx.notify();
    }

    /// Takes the marks away; returns whether there were any.
    pub(crate) fn clear_usage_highlights(&mut self, cx: &mut Context<Self>) -> bool {
        if self.usage_highlights.is_empty() {
            return false;
        }
        self.usage_highlights.clear();
        cx.notify();
        true
    }

    /// The marked places, as char ranges.
    pub(crate) fn usage_highlights(&self) -> &[Range<usize>] {
        &self.usage_highlights
    }
}
