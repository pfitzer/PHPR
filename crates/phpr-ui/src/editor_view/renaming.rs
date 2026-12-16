//! Applying the text edits of a rename to the document.

use gpui_kit::gpui::Context;
use phpr_lsp::TextEdit;

use super::EditorView;

impl EditorView {
    /// Applies the replacements of a rename as one undo step. Returns whether they were applied;
    /// nothing changes if the document is read-only or a range does not fit its text.
    pub(crate) fn apply_text_edits(&mut self, edits: &[TextEdit], cx: &mut Context<Self>) -> bool {
        if self.read_only {
            return false;
        }
        let text = self.document.buffer().text();
        let Some(edits) = phpr_lsp::char_edits(&text, edits) else {
            return false;
        };
        let result = self.document.replace_ranges(edits);
        let applied = result.is_ok();
        self.edited(result, cx);
        applied
    }
}
