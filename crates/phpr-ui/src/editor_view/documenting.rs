//! Quick documentation and parameter info: when the mouse rests on a name, where the caret is on
//! the screen, and the dismissal of the popups with `Escape`.

use std::time::Duration;

use gpui_kit::gpui::{Bounds, Context, MouseMoveEvent, Pixels};

use super::{EditorView, EditorViewEvent};

/// How long the mouse rests on a name before its documentation is shown (PhpStorm: 500 ms).
const REST: Duration = Duration::from_millis(500);

/// The name the mouse rests on.
#[derive(Default)]
pub(super) struct DocHover {
    /// The line and the UTF-16 columns of the name.
    current: Option<(usize, std::ops::Range<u32>)>,
    /// Identifies the latest wait.
    seq: u64,
    /// Whether the documentation was asked for.
    shown: bool,
    /// Whether the window shows a popup that `Escape` closes.
    pub(super) popup_open: bool,
}

impl EditorView {
    fn end_doc_hover(&mut self, cx: &mut Context<Self>) {
        self.doc_hover.seq += 1;
        self.doc_hover.current = None;
        if std::mem::take(&mut self.doc_hover.shown) {
            cx.emit(EditorViewEvent::DocHoverEnded);
        }
    }

    /// The mouse left the editor.
    pub(super) fn doc_hover_left(&mut self, cx: &mut Context<Self>) {
        self.end_doc_hover(cx);
    }

    /// Follows the mouse: after it rested on a name for a moment the window is asked to show the
    /// documentation of the symbol.
    pub(super) fn doc_hover_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        // A problem under the mouse has its own tooltip.
        let under = self
            .position_at(event.position)
            .filter(|_| !self.is_over_problem())
            .and_then(|position| {
                let columns = self.word_at(position)?;
                Some((position.line, columns))
            });
        if under == self.doc_hover.current {
            return;
        }
        self.end_doc_hover(cx);
        let Some((line, columns)) = under else {
            return;
        };
        self.doc_hover.current = Some((line, columns.clone()));
        let (seq, at) = (self.doc_hover.seq, event.position);
        let line = u32::try_from(line).unwrap_or(u32::MAX);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            this.update(cx, |this, cx| {
                if this.doc_hover.seq == seq {
                    this.doc_hover.shown = true;
                    cx.emit(EditorViewEvent::DocHover {
                        line,
                        character: columns.start,
                        at,
                    });
                }
            })
            .ok();
        })
        .detach();
    }

    /// The caret as the language server wants it: zero-based line and UTF-16 column.
    pub(crate) fn caret_lsp_position(&self) -> (u32, u32) {
        self.lsp_position(self.caret_position())
    }

    /// The whole text, for what is read off the UI thread.
    pub(crate) fn document_text(&self) -> String {
        self.document.buffer().text()
    }

    /// The char before the caret, if it is on the same line.
    pub(crate) fn char_before_caret(&self) -> Option<char> {
        let caret = self.caret_position();
        let line = self.line_text(caret.line);
        line.chars().nth(caret.column.checked_sub(1)?)
    }

    /// The window rectangle of the caret, once painted.
    pub(crate) fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        self.bounds_of_offset(self.document.selections().primary().head)
    }

    /// Tells the view whether the window shows a popup that `Escape` closes.
    pub(crate) fn set_doc_popup_open(&mut self, open: bool) {
        self.doc_hover.popup_open = open;
    }
}
