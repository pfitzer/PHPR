//! Code folding in the editor view: finding the regions, folding them and keeping the caret out
//! of hidden lines.

use gpui_kit::gpui::{AppContext as _, Context};
use phpr_editor::{CommentLanguage, FoldRegion, Position, Selection, Selections};
use phpr_syntax::fold_regions;

use super::{EditorView, EditorViewEvent};

impl EditorView {
    /// Computes the foldable regions of the current text on a background thread.
    pub(super) fn request_fold_regions(&mut self, cx: &mut Context<Self>) {
        self.fold_revision += 1;
        let buffer = self.document.buffer();
        if self.language() != Some(CommentLanguage::Php)
            || buffer.len_bytes() > self.highlight_limit
        {
            self.foldable.clear();
            return;
        }
        let text = buffer.text();
        let revision = self.fold_revision;
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move { fold_regions(&text) })
                .await;
            this.update(cx, |this, cx| {
                if this.fold_revision != revision {
                    return;
                }
                this.foldable = found
                    .into_iter()
                    .map(|(header, last)| FoldRegion { header, last })
                    .collect();
                for header in std::mem::take(&mut this.folds_to_restore) {
                    if let Some(region) = this.region_at(header) {
                        this.folds.fold(region);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The foldable region that starts at `line`.
    pub(crate) fn region_at(&self, line: usize) -> Option<FoldRegion> {
        self.foldable.iter().copied().find(|r| r.header == line)
    }

    pub(crate) fn folds(&self) -> &phpr_editor::Folds {
        &self.folds
    }

    /// The header lines of the folded regions, to remember them.
    pub(crate) fn folded_headers(&self) -> Vec<usize> {
        self.folds.regions().iter().map(|r| r.header).collect()
    }

    /// Folds these regions once the regions of the file are known.
    pub(crate) fn restore_folds(&mut self, headers: Vec<usize>) {
        self.folds_to_restore = headers;
    }

    fn folds_changed(&mut self, cx: &mut Context<Self>) {
        // Carets in lines that are now hidden go to the end of the header.
        let buffer = self.document.buffer();
        let selections = self.document.selections();
        let mut moved = false;
        let items = selections
            .iter()
            .map(|&s| {
                let Ok(position) = buffer.offset_to_position(s.head) else {
                    return s;
                };
                if !self.folds.is_hidden(position.line) {
                    return s;
                }
                moved = true;
                let header = self.folds.line_of(self.folds.row_of(position.line));
                buffer
                    .line_range(header)
                    .map_or(s, |range| Selection::caret(range.end))
            })
            .collect();
        if moved {
            let primary = selections.primary_index();
            self.document
                .set_selections(Selections::new(items, primary));
        }
        self.activity(cx);
        cx.emit(EditorViewEvent::FoldsChanged);
    }

    /// Folds or unfolds the region that starts at `line` (the gutter mark).
    pub(super) fn toggle_fold(&mut self, line: usize, cx: &mut Context<Self>) {
        if self.folds.is_folded(line) {
            self.folds.unfold(line);
        } else if let Some(region) = self.region_at(line) {
            self.folds.fold(region);
        }
        self.folds_changed(cx);
    }

    /// `Collapse`: the innermost open region around the caret.
    pub(super) fn collapse_region(&mut self, cx: &mut Context<Self>) {
        let line = self.caret_position().line;
        let region = self
            .foldable
            .iter()
            .copied()
            .filter(|r| r.header <= line && line <= r.last + 1 && !self.folds.is_folded(r.header))
            .max_by_key(|r| r.header);
        if let Some(region) = region {
            self.folds.fold(region);
            // The closing line stays visible; the caret still goes to the header.
            let end = self.document.buffer().line_len(region.header).unwrap_or(0);
            let result = self
                .document
                .set_caret_at(Position::new(region.header, end));
            self.report(result);
            self.folds_changed(cx);
        }
    }

    /// `Expand` the region of the caret line.
    pub(super) fn expand_region(&mut self, cx: &mut Context<Self>) {
        let line = self.caret_position().line;
        self.folds.unfold(line);
        self.folds_changed(cx);
    }

    pub(super) fn collapse_all(&mut self, cx: &mut Context<Self>) {
        for &region in &self.foldable {
            self.folds.fold(region);
        }
        self.folds_changed(cx);
    }

    pub(super) fn expand_all(&mut self, cx: &mut Context<Self>) {
        self.folds.clear();
        self.folds_changed(cx);
    }

    /// Moves carets that a movement put into a folded region past it: forward to the next
    /// visible line, backward to the header.
    pub(super) fn skip_folds(&mut self, forward: bool, extend: bool) {
        if self.folds.is_empty() {
            return;
        }
        let buffer = self.document.buffer();
        let last = buffer.len_lines().saturating_sub(1);
        let selections = self.document.selections();
        let items = selections
            .iter()
            .map(|&s| {
                let Ok(position) = buffer.offset_to_position(s.head) else {
                    return s;
                };
                if !self.folds.is_hidden(position.line) {
                    return s;
                }
                let row = self.folds.row_of(position.line);
                let mut line = self.folds.line_of(row + usize::from(forward));
                if line > last {
                    line = self.folds.line_of(row);
                }
                let head = buffer
                    .line_range(line)
                    .map_or(s.head, |r| r.start + position.column.min(r.len()));
                if extend {
                    Selection::new(s.anchor, head)
                } else {
                    Selection::caret(head)
                }
            })
            .collect();
        let primary = selections.primary_index();
        self.document
            .set_selections(Selections::new(items, primary));
    }

    /// Opens the folds that hide a caret (after a jump, a search or an undo).
    pub(super) fn reveal_folded_carets(&mut self) {
        if self.folds.is_empty() {
            return;
        }
        let buffer = self.document.buffer();
        for selection in self.document.selections().iter() {
            if let Ok(position) = buffer.offset_to_position(selection.head) {
                self.folds.reveal(position.line);
            }
        }
    }
}
