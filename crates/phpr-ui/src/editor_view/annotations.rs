//! `Annotate with Git Blame`: author and date of every line, in a column of the gutter. The
//! blame was made for one version of the text; edits move the lines, which a comparison with that
//! version follows, so no git process runs while typing.

use std::sync::Arc;

use gpui_kit::gpui::{AppContext as _, Context};
use phpr_editor::diff_rows;
use phpr_vcs::BlameLine;

use super::EditorView;
use crate::history_view::date;

/// Characters of an author name that are shown.
const AUTHOR_WIDTH: usize = 16;

/// What the gutter shows.
pub(super) struct Annotation {
    /// The text the blame was made for.
    blamed: Arc<str>,
    lines: Arc<Vec<BlameLine>>,
    /// For every line of the current text the line of `blamed` it came from, if unchanged.
    origin: Vec<Option<usize>>,
    /// Identifies the latest remapping.
    revision: u64,
}

fn label(line: &BlameLine) -> String {
    if line.is_uncommitted() {
        return String::new();
    }
    let author: String = line.author.chars().take(AUTHOR_WIDTH).collect();
    // The date without the time of day.
    let day: String = date(line.time).chars().take(10).collect();
    format!("{author:<AUTHOR_WIDTH$} {day}")
}

impl EditorView {
    /// Shows who wrote each line of `text` (the text the blame was made for).
    pub(crate) fn set_annotation(
        &mut self,
        text: String,
        lines: Vec<BlameLine>,
        cx: &mut Context<Self>,
    ) {
        let count = self.document.buffer().len_lines();
        self.annotation = Some(Annotation {
            blamed: Arc::from(text),
            lines: Arc::new(lines),
            origin: (0..count).map(Some).collect(),
            revision: 0,
        });
        self.remap_annotation(cx);
        cx.notify();
    }

    /// Hides the column.
    pub(crate) fn clear_annotation(&mut self, cx: &mut Context<Self>) {
        if self.annotation.take().is_some() {
            cx.notify();
        }
    }

    /// Whether the column is shown.
    pub(crate) fn is_annotated(&self) -> bool {
        self.annotation.is_some()
    }

    /// The width of the column in characters; 0 if it is not shown.
    pub(super) fn annotation_columns(&self) -> usize {
        self.annotation.as_ref().map_or(0, |annotation| {
            let widest = annotation.lines.iter().map(|l| label(l).chars().count());
            widest.max().unwrap_or(0).max(AUTHOR_WIDTH + 11) + 1
        })
    }

    /// The text of the column for `line`; empty for lines that are not committed.
    pub(super) fn annotation_label(&self, line: usize) -> Option<String> {
        let annotation = self.annotation.as_ref()?;
        let origin = annotation.origin.get(line).copied().flatten()?;
        annotation.lines.get(origin).map(label)
    }

    /// The blame of a line: the commit and its message.
    pub(crate) fn blame_of(&self, line: usize) -> Option<BlameLine> {
        let annotation = self.annotation.as_ref()?;
        let origin = annotation.origin.get(line).copied().flatten()?;
        annotation.lines.get(origin).cloned()
    }

    /// The left edge of the annotation column in window coordinates, for the tests.
    #[cfg(test)]
    pub(crate) fn annotation_left(&self) -> Option<f32> {
        self.layout
            .map(|layout| f32::from(layout.bounds.left()) + 10.0)
    }

    /// Follows the edits: compares the current text with the blamed one in the background.
    pub(super) fn remap_annotation(&mut self, cx: &mut Context<Self>) {
        let text = self.document.buffer().text();
        let Some(annotation) = &mut self.annotation else {
            return;
        };
        annotation.revision += 1;
        let (revision, blamed) = (annotation.revision, Arc::clone(&annotation.blamed));
        cx.spawn(async move |this, cx| {
            let origin = cx
                .background_spawn(async move {
                    let rows = diff_rows(&blamed, &text);
                    let count = text.split('\n').count();
                    let mut origin = vec![None; count];
                    for row in rows {
                        if let (Some(old), Some(new), None) = (row.left, row.right, row.kind)
                            && let Some(slot) = origin.get_mut(new)
                        {
                            *slot = Some(old);
                        }
                    }
                    origin
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some(annotation) = &mut this.annotation
                    && annotation.revision == revision
                {
                    annotation.origin = origin;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}
