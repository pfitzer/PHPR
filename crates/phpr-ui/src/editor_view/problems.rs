//! The problems the language server reports for the file: underlines, marks on the error stripe,
//! the message on hover and the jump to the next or previous one (`F2`, `Shift+F2`).

use std::ops::Range;
use std::time::Duration;

use gpui_kit::gpui::{Context, MouseMoveEvent};
use phpr_lsp::{Diagnostic, Severity};

use super::{EditorView, EditorViewEvent};

/// The source of the problems of the language server.
const SERVER: &str = "language server";

/// How long the mouse rests on a problem before its message is shown.
const REST: Duration = Duration::from_millis(350);

/// A problem of the language server, in chars of the current text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Problem {
    /// Where it is; at least one char wide where the text allows.
    pub(crate) range: Range<usize>,
    /// How serious it is.
    pub(crate) severity: Severity,
    /// The message, with the code of the rule in front if there is one.
    pub(crate) message: String,
}

/// The tooltip state of the mouse over a problem.
#[derive(Default)]
pub(super) struct ProblemHover {
    /// The problem the mouse rests on.
    current: Option<Range<usize>>,
    /// Identifies the latest wait.
    seq: u64,
    /// Whether the tooltip was announced to the window.
    shown: bool,
}

impl EditorView {
    /// Replaces the problems of the file with those of the server.
    pub(crate) fn set_problems(&mut self, items: &[Diagnostic], cx: &mut Context<Self>) {
        self.set_problems_of(SERVER, items, cx);
    }

    /// Replaces the problems that `source` (a quality tool) found in the file; those of the server
    /// and of the other tools stay.
    pub(crate) fn set_problems_of(
        &mut self,
        source: &'static str,
        items: &[Diagnostic],
        cx: &mut Context<Self>,
    ) {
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
        let problems: Vec<Problem> = items
            .iter()
            .map(|item| {
                let start = offset(item.line, item.character);
                let end = offset(item.end_line, item.end_character).max(start);
                Problem {
                    range: start..end,
                    severity: item.severity,
                    message: if item.code.is_empty() {
                        item.message.clone()
                    } else {
                        format!("{} ({})", item.message, item.code)
                    },
                }
            })
            .collect();
        if items.is_empty() {
            self.problem_sources.remove(source);
        } else {
            self.problem_sources.insert(source, problems);
        }
        let mut problems: Vec<Problem> = self.problem_sources.values().flatten().cloned().collect();
        problems.sort_by_key(|problem| (problem.range.start, problem.severity));
        if problems != self.problems {
            self.problems = problems;
            self.end_problem_hover(cx);
            cx.notify();
        }
    }

    /// The problems, sorted by position.
    pub(crate) fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// How many errors and warnings the file has.
    pub(crate) fn problem_counts(&self) -> (usize, usize) {
        let count = |severity| {
            self.problems
                .iter()
                .filter(|problem| problem.severity == severity)
                .count()
        };
        (count(Severity::Error), count(Severity::Warning))
    }

    /// Moves the caret to the next (or previous) problem, wrapping around at the end of the
    /// file. Hints are not visited. Returns whether there was one.
    pub(crate) fn goto_problem(&mut self, forward: bool, cx: &mut Context<Self>) -> bool {
        let caret = self.document.selections().primary().head;
        let len = self.document.buffer().len_chars();
        let mut starts: Vec<usize> = self
            .problems
            .iter()
            .filter(|problem| problem.severity != Severity::Hint)
            .map(|problem| problem.range.start.min(len))
            .collect();
        starts.dedup();
        let target = if forward {
            starts
                .iter()
                .copied()
                .find(|&start| start > caret)
                .or_else(|| starts.first().copied())
        } else {
            starts
                .iter()
                .rev()
                .copied()
                .find(|&start| start < caret)
                .or_else(|| starts.last().copied())
        };
        let Some(target) = target else {
            return false;
        };
        let position = self
            .document
            .buffer()
            .offset_to_position(target)
            .unwrap_or_default();
        self.goto(position.line + 1, Some(position.column + 1), cx);
        true
    }

    /// Whether the mouse rests on a problem.
    pub(super) fn is_over_problem(&self) -> bool {
        self.problem_hover.current.is_some()
    }

    fn end_problem_hover(&mut self, cx: &mut Context<Self>) {
        self.problem_hover.seq += 1;
        self.problem_hover.current = None;
        if std::mem::take(&mut self.problem_hover.shown) {
            cx.emit(EditorViewEvent::ProblemHoverEnded);
        }
    }

    /// The mouse left the editor.
    pub(super) fn problem_hover_left(&mut self, cx: &mut Context<Self>) {
        self.end_problem_hover(cx);
    }

    /// Follows the mouse: after it rested on a problem for a moment the window is asked to show
    /// its message there.
    pub(super) fn problem_hover_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.problems.is_empty() {
            return;
        }
        let under = self
            .position_at(event.position)
            .and_then(|position| self.document.buffer().position_to_offset(position).ok())
            .and_then(|offset| {
                // The most serious problem of the place.
                self.problems
                    .iter()
                    .filter(|problem| problem.range.contains(&offset))
                    .min_by_key(|problem| problem.severity)
            })
            .cloned();
        if under.as_ref().map(|problem| &problem.range) == self.problem_hover.current.as_ref() {
            return;
        }
        self.end_problem_hover(cx);
        let Some(problem) = under else {
            return;
        };
        self.problem_hover.current = Some(problem.range.clone());
        let (seq, at) = (self.problem_hover.seq, event.position);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            this.update(cx, |this, cx| {
                if this.problem_hover.seq == seq {
                    this.problem_hover.shown = true;
                    cx.emit(EditorViewEvent::ProblemHover {
                        message: problem.message,
                        at,
                    });
                }
            })
            .ok();
        })
        .detach();
    }
}

impl EditorView {
    /// The problems as the Problems tool window lists them: 1-based line and column.
    pub(crate) fn problem_items(&self) -> Vec<crate::problems_view::ProblemItem> {
        let buffer = self.document.buffer();
        self.problems
            .iter()
            .map(|problem| {
                let at = buffer
                    .offset_to_position(problem.range.start.min(buffer.len_chars()))
                    .unwrap_or_default();
                crate::problems_view::ProblemItem {
                    line: at.line + 1,
                    column: at.column + 1,
                    severity: problem.severity,
                    message: problem.message.clone(),
                }
            })
            .collect()
    }
}
