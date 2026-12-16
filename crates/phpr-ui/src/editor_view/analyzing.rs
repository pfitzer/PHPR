//! What the editor learns from the syntax tree: foldable regions, bracket pairs and syntax
//! errors, computed on a background thread, and the marks of the error stripe.

use std::ops::Range;

use gpui_kit::gpui::{AppContext as _, Context};
use phpr_editor::{CommentLanguage, FoldRegion};
use phpr_syntax::analyze_as;

use super::EditorView;

/// The bracket pair next to the caret at `at`: the one closed in front of it, else the one with
/// a bracket behind it, else the one with a bracket in front of it. `pairs` are sorted by their
/// opening offset.
fn pair_at(pairs: &[(usize, usize)], at: usize) -> Option<(usize, usize)> {
    let before = at.checked_sub(1);
    let find = |test: &dyn Fn(&(usize, usize)) -> bool| pairs.iter().copied().find(|p| test(p));
    find(&|p| Some(p.1) == before)
        .or_else(|| find(&|p| p.0 == at || p.1 == at))
        .or_else(|| find(&|p| Some(p.0) == before))
}

/// A mark on the error stripe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StripeMark {
    pub(crate) line: usize,
    /// A syntax error, else a search match.
    pub(crate) error: bool,
    /// The severity of a problem of the language server.
    pub(crate) severity: Option<phpr_lsp::Severity>,
}

impl EditorView {
    /// Analyzes the current text on a background thread.
    pub(super) fn request_analysis(&mut self, cx: &mut Context<Self>) {
        self.analysis_revision += 1;
        // The offsets of the last result no longer fit.
        self.brackets.clear();
        let buffer = self.document.buffer();
        let language = self.highlight_language();
        let Some(language) = language.filter(|_| buffer.len_bytes() <= self.highlight_limit) else {
            self.foldable.clear();
            self.errors.clear();
            return;
        };
        let text = buffer.text();
        let revision = self.analysis_revision;
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move { analyze_as(language, &text) })
                .await;
            this.update(cx, |this, cx| {
                if this.analysis_revision != revision {
                    return;
                }
                let buffer = this.document.buffer();
                let chars =
                    |(a, b): (usize, usize)| (buffer.byte_to_char(a), buffer.byte_to_char(b));
                this.brackets = found.brackets.into_iter().map(chars).collect();
                this.errors = found
                    .errors
                    .into_iter()
                    .map(chars)
                    .map(|(start, end)| start..end)
                    .collect();
                this.foldable = found
                    .folds
                    .into_iter()
                    .map(|(header, last)| FoldRegion { header, last })
                    .collect();
                for header in std::mem::take(&mut this.folds_to_restore) {
                    if let Some(region) = this.region_at(header) {
                        this.folds.fold(region);
                    }
                }
                this.update_braces();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Finds the bracket pair to highlight at the caret.
    pub(super) fn update_braces(&mut self) {
        let selection = self.document.selections().primary();
        let buffer = self.document.buffer();
        self.braces = match self.language() {
            _ if !selection.is_empty() || buffer.len_bytes() > self.highlight_limit => None,
            // PHP has a syntax tree; other languages are scanned.
            Some(CommentLanguage::Php) => pair_at(&self.brackets, selection.head),
            Some(language) => self.document.matching_brackets(language),
            None => None,
        };
    }

    /// The char ranges with syntax errors.
    pub(crate) fn syntax_errors(&self) -> &[Range<usize>] {
        &self.errors
    }

    /// The marks of the error stripe: search matches, with the errors on top.
    pub(crate) fn stripe_marks(&self) -> Vec<StripeMark> {
        let buffer = self.document.buffer();
        let line = |offset: usize| {
            buffer
                .offset_to_position(offset.min(buffer.len_chars()))
                .map_or(0, |p| p.line)
        };
        let mut marks: Vec<StripeMark> = self
            .matches_in(&(0..buffer.len_chars()))
            .iter()
            .map(|found| StripeMark {
                line: line(found.start),
                error: false,
                severity: None,
            })
            .collect();
        marks.dedup();
        marks.extend(self.errors.iter().map(|range| StripeMark {
            line: line(range.start),
            error: true,
            severity: None,
        }));
        // The more serious problems come later and are drawn on top.
        let mut problems: Vec<_> = self
            .problems
            .iter()
            .map(|problem| StripeMark {
                line: line(problem.range.start),
                error: false,
                severity: Some(problem.severity),
            })
            .collect();
        problems.sort_by_key(|mark| std::cmp::Reverse(mark.severity));
        marks.extend(problems);
        marks
    }

    /// Where a mark is drawn on a stripe of `height` pixels.
    pub(crate) fn stripe_y(&self, line: usize, height: f32) -> f32 {
        let rows = self.rows();
        let content = rows.len() as f32 * self.line_height();
        // A short file keeps its marks beside their lines.
        let scale = (height / content.max(1.0)).min(1.0);
        rows.row_of(line, 0) as f32 * self.line_height() * scale
    }

    /// The line of the mark at the height `y` of the stripe.
    pub(super) fn mark_line_at(&self, y: f32, height: f32) -> Option<usize> {
        self.stripe_marks()
            .into_iter()
            .map(|mark| (mark.line, (self.stripe_y(mark.line, height) - y).abs()))
            .filter(|&(_, distance)| distance <= 4.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(line, _)| line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_pair_next_to_the_caret() {
        // `(a[1])`
        let pairs = [(0, 5), (2, 4)];
        assert_eq!(pair_at(&pairs, 0), Some((0, 5)));
        assert_eq!(pair_at(&pairs, 6), Some((0, 5)));
        assert_eq!(pair_at(&pairs, 3), Some((2, 4)));
        assert_eq!(pair_at(&pairs, 5), Some((2, 4)));
        assert_eq!(pair_at(&pairs, 9), None);
    }
}
