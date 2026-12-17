//! Reformatting and organizing imports in the document: what the language server needs to know
//! and how its answer is applied.

use gpui_kit::gpui::Context;
use phpr_lsp::{FormatOptions, TextEdit, TextRange};

use super::EditorView;

/// What became of the edits of a formatting or import request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reformatted {
    /// The text changed.
    Changed,
    /// The text is already as the server wants it.
    Unchanged,
    /// The text changed while the server was working; nothing was applied.
    Stale,
    /// The document is read-only or the edits do not fit its text.
    Failed,
}

impl EditorView {
    /// The indentation of the code style as the server wants it.
    pub(crate) fn format_options(&self) -> FormatOptions {
        FormatOptions {
            tab_size: u32::try_from(self.indent.indent_size).unwrap_or(4),
            insert_spaces: !self.indent.use_tab,
        }
    }

    /// The selected text as a range for the server; `None` without a selection.
    pub(crate) fn selection_lsp_range(&self) -> Option<TextRange> {
        let selection = self.document.selections().primary();
        if selection.is_empty() {
            return None;
        }
        let buffer = self.document.buffer();
        let start = self.lsp_position(buffer.offset_to_position(selection.start()).ok()?);
        let end = self.lsp_position(buffer.offset_to_position(selection.end()).ok()?);
        Some(TextRange {
            line: start.0,
            character: start.1,
            end_line: end.0,
            end_character: end.1,
        })
    }

    /// The whole text as a range for the server.
    pub(crate) fn whole_lsp_range(&self) -> TextRange {
        let buffer = self.document.buffer();
        let end = buffer
            .offset_to_position(buffer.len_chars())
            .map_or((0, 0), |position| self.lsp_position(position));
        TextRange {
            line: 0,
            character: 0,
            end_line: end.0,
            end_character: end.1,
        }
    }

    /// Applies the edits of the server as one undo step if the text is still `expected`, the text
    /// they were asked for. Only the lines that differ change, so the carets and folds stay.
    pub(crate) fn apply_reformatted(
        &mut self,
        expected: &str,
        edits: &[TextEdit],
        cx: &mut Context<Self>,
    ) -> Reformatted {
        if self.read_only {
            return Reformatted::Failed;
        }
        let text = self.document.buffer().text();
        if text != expected {
            return Reformatted::Stale;
        }
        if edits.is_empty() {
            return Reformatted::Unchanged;
        }
        let Some(new_text) = phpr_lsp::apply_edits(&text, edits) else {
            return Reformatted::Failed;
        };
        if new_text == text {
            return Reformatted::Unchanged;
        }
        let result = self.document.replace_text_keeping_carets(&new_text);
        let applied = result.is_ok();
        self.edited(result, cx);
        if applied {
            Reformatted::Changed
        } else {
            Reformatted::Failed
        }
    }
}
