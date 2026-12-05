//! Change markers: which lines differ from the last commit, the marks in the gutter, the popup of
//! a change and taking it back. The comparison runs in memory, off the UI thread.

use std::sync::Arc;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, ClipboardItem, Context, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, anchored,
    deferred, div, point, px,
};
use phpr_editor::{ChangeKind, Hunk, line_changes, replaced_text, rollback, whitespace_lines};

use super::EditorView;
use crate::metrics;
use crate::window::color;

/// Lines of the old text shown in the popup.
const SHOWN_LINES: usize = 20;

/// What the editor knows about the committed version of its file.
#[derive(Default)]
pub(super) struct Changes {
    /// The commit `base` was read from; `None` if nothing was read yet.
    commit: Option<String>,
    base: Option<Arc<str>>,
    hunks: Vec<Hunk>,
    /// Changed lines whose content is the same but for white space, ascending.
    whitespace: Vec<usize>,
    /// Identifies the latest comparison.
    revision: u64,
    /// The hunk whose popup is open.
    popup: Option<usize>,
}

impl EditorView {
    /// The commit the markers compare with.
    pub(crate) fn base_commit(&self) -> Option<&str> {
        self.changes.commit.as_deref()
    }

    /// Takes the committed text of the file; `None` shows no markers (a new file, no Git).
    pub(crate) fn set_base(
        &mut self,
        commit: Option<String>,
        base: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.changes.commit = commit;
        self.changes.base = base.map(Arc::from);
        self.request_changes(cx);
        cx.notify();
    }

    /// Compares the current text on a background thread.
    pub(super) fn request_changes(&mut self, cx: &mut Context<Self>) {
        self.changes.revision += 1;
        // The line numbers of an open popup may no longer fit.
        self.changes.popup = None;
        let buffer = self.document.buffer();
        let base = self.changes.base.clone();
        let Some(base) = base.filter(|_| buffer.len_bytes() <= self.highlight_limit) else {
            self.changes.hunks.clear();
            self.changes.whitespace.clear();
            return;
        };
        let text = buffer.text();
        let revision = self.changes.revision;
        cx.spawn(async move |this, cx| {
            let (hunks, whitespace) = cx
                .background_spawn(async move {
                    (line_changes(&base, &text), whitespace_lines(&base, &text))
                })
                .await;
            this.update(cx, |this, cx| {
                let changes = &mut this.changes;
                if changes.revision == revision
                    && (changes.hunks != hunks || changes.whitespace != whitespace)
                {
                    changes.hunks = hunks;
                    changes.whitespace = whitespace;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The differences from the committed version.
    pub(crate) fn hunks(&self) -> &[Hunk] {
        &self.changes.hunks
    }

    /// Whether only the white space of a changed line differs.
    pub(super) fn only_whitespace_changed(&self, line: usize) -> bool {
        self.changes.whitespace.binary_search(&line).is_ok()
    }

    /// The change to mark beside `line`: a deletion is marked at the line behind it.
    pub(super) fn hunk_at(&self, line: usize) -> Option<usize> {
        let last = self.document.buffer().len_lines().saturating_sub(1);
        self.changes.hunks.iter().position(|hunk| {
            if hunk.lines.is_empty() {
                hunk.lines.start.min(last) == line
            } else {
                hunk.lines.contains(&line)
            }
        })
    }

    pub(super) fn toggle_change_popup(&mut self, hunk: usize, cx: &mut Context<Self>) {
        self.changes.popup = (self.changes.popup != Some(hunk)).then_some(hunk);
        cx.notify();
    }

    /// Closes the popup; returns whether one was open.
    pub(super) fn close_change_popup(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.changes.popup.take().is_some();
        if open {
            cx.notify();
        }
        open
    }

    /// Takes a change back, as one undo step.
    fn rollback_hunk(&mut self, index: usize, cx: &mut Context<Self>) {
        self.changes.popup = None;
        if self.read_only {
            return;
        }
        let (Some(base), Some(hunk)) = (&self.changes.base, self.changes.hunks.get(index)) else {
            return;
        };
        let text = self.document.buffer().text();
        // The markers may lag behind the text for a moment; never roll back by old numbers.
        if !line_changes(base, &text).contains(hunk) {
            return;
        }
        if let Some(edit) = rollback(base, &text, hunk) {
            let result = self.document.replace_ranges(vec![edit]);
            self.edited(result, cx);
        }
    }

    /// `Rollback` for the change at the caret.
    pub(super) fn rollback_at_caret(&mut self, cx: &mut Context<Self>) {
        let head = self.document.selections().primary().head;
        let line = self.document.buffer().offset_to_position(head);
        if let Some(hunk) = line.ok().and_then(|p| self.hunk_at(p.line)) {
            self.rollback_hunk(hunk, cx);
        }
    }

    /// Moves to the next or previous change and shows its popup.
    pub(super) fn show_neighbor_change(&mut self, forward: bool, cx: &mut Context<Self>) {
        let head = self.document.selections().primary().head;
        let Ok(position) = self.document.buffer().offset_to_position(head) else {
            return;
        };
        let line = position.line;
        let hunks = &self.changes.hunks;
        let target = if forward {
            hunks.iter().position(|hunk| hunk.lines.start > line)
        } else {
            hunks.iter().rposition(|hunk| hunk.lines.start < line)
        };
        if let Some(index) = target {
            self.show_change(index, cx);
        }
    }

    fn show_change(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(hunk) = self.changes.hunks.get(index) {
            let line = hunk.lines.start;
            self.goto(line + 1, None, cx);
            self.changes.popup = Some(index);
            cx.notify();
        }
    }

    /// The popup below the first line of its change.
    pub(super) fn change_popup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let index = self.changes.popup?;
        let (hunk, base) = (self.changes.hunks.get(index)?, self.changes.base.as_ref()?);
        let layout = self.layout?;
        let ui = &self.theme().ui;
        let line = hunk
            .lines
            .start
            .min(self.document.buffer().len_lines().saturating_sub(1));
        let row = self.rows().row_of(line, 0) as f32;
        let (scroll_top, _) = self.scroll_offsets();
        let position = point(
            layout.bounds.left() + px(layout.text_left),
            layout.bounds.top()
                + px(
                    metrics::EDITOR_TEXT_TOP_PADDING + (row + 1.0) * layout.line_height
                        - scroll_top,
                ),
        );
        let hover = color(ui.hover_background);
        let button = move |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px(px(8.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .hover(move |style| style.bg(hover))
                .child(label)
        };
        let count = self.changes.hunks.len();
        let toolbar = div()
            .flex()
            .flex_row()
            .gap(px(4.0))
            .child(button("previous-change", "\u{2191}").on_click(cx.listener(
                move |this, _event: &ClickEvent, _window, cx| {
                    this.show_change((index + count - 1) % count, cx);
                },
            )))
            .child(button("next-change", "\u{2193}").on_click(cx.listener(
                move |this, _event: &ClickEvent, _window, cx| {
                    this.show_change((index + 1) % count, cx);
                },
            )))
            .child(button("rollback-change", "Rollback").on_click(cx.listener(
                move |this, _event: &ClickEvent, _window, cx| {
                    this.rollback_hunk(index, cx);
                },
            )));
        let old = replaced_text(base, hunk);
        let toolbar = if hunk.kind() == ChangeKind::Added {
            toolbar
        } else {
            let copied = old.clone();
            toolbar.child(button("copy-change", "Copy").on_click(cx.listener(
                move |_this, _event: &ClickEvent, _window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                },
            )))
        };
        let mut popup = div()
            .id("change-popup")
            .occlude()
            .max_w(px(640.0))
            .p(px(4.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .on_mouse_down_out(cx.listener(|this, _event, _window, cx| {
                this.close_change_popup(cx);
            }))
            .child(toolbar);
        if hunk.kind() != ChangeKind::Added {
            let mut lines: Vec<&str> = old.split('\n').collect();
            let more = lines.len().saturating_sub(SHOWN_LINES);
            lines.truncate(SHOWN_LINES);
            popup = popup.child(
                div()
                    .mt(px(4.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .font_family("JetBrains Mono")
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .bg(color(self.theme().editor.background))
                    .children(
                        lines
                            .into_iter()
                            // An empty line still takes its height.
                            .map(|line| {
                                div()
                                    .min_h(px(layout.line_height))
                                    .child(SharedString::from(line.to_owned()))
                            }),
                    )
                    .children(
                        (more > 0).then(|| SharedString::from(format!("… {more} more lines"))),
                    ),
            );
        }
        Some(
            deferred(anchored().position(position).snap_to_window().child(popup))
                .with_priority(1)
                .into_any_element(),
        )
    }
}
