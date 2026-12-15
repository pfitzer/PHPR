//! Code completion in the editor view: the open list, its keys, inserting the choice and the
//! popup under the caret.

use gpui_kit::gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Styled, Window, anchored, deferred, div, point, px,
};
use phpr_editor::{LineEnding, Position, Selections};
use phpr_lsp::CompletionItem;

use super::{EditorView, EditorViewEvent};
use crate::completion::{Completion, is_prefix_text, is_word_char, kind_letter, word_start};
use crate::metrics;
use crate::window::color;

/// Width of the completion popup.
const WIDTH: f32 = 520.0;

impl EditorView {
    /// The text of `line` between two char columns.
    fn text_between(&self, line: usize, from: usize, to: usize) -> String {
        self.line_text(line)
            .chars()
            .skip(from)
            .take(to.saturating_sub(from))
            .collect()
    }

    /// The char offset of a protocol position (zero-based line, UTF-16 column).
    fn offset_of_lsp(&self, (line, character): (u32, u32)) -> Option<usize> {
        let line = usize::try_from(line).ok()?;
        let column = crate::navigation::utf16_to_char_column(
            &self.line_text(line),
            usize::try_from(character).ok()?,
        );
        self.document
            .buffer()
            .position_to_offset(Position { line, column })
            .ok()
    }

    /// The suggestions for HTML and CSS files, from static data (ADR 0006): `None` for other
    /// files, `Some` (maybe empty) where the editor completes by itself.
    pub(crate) fn web_completion(&self) -> Option<Vec<CompletionItem>> {
        let language = phpr_syntax::Language::from_path(self.path.as_deref()?)?;
        if !matches!(
            language,
            phpr_syntax::Language::Html | phpr_syntax::Language::Css
        ) {
            return None;
        }
        let buffer = self.document.buffer();
        let head = self.document.selections().primary().head;
        let offset = buffer.char_to_byte(head);
        let found = phpr_syntax::complete_web(language, &buffer.text(), offset);
        let Some(found) = found else {
            return Some(Vec::new());
        };
        let start = buffer
            .offset_to_position(buffer.byte_to_char(found.start))
            .ok()
            .map(|position| self.lsp_position(position));
        Some(
            found
                .items
                .into_iter()
                .map(|item| CompletionItem {
                    filter_text: item.label.clone(),
                    label: item.label,
                    type_text: String::new(),
                    origin: String::new(),
                    kind: match item.kind {
                        phpr_syntax::WebKind::Tag | phpr_syntax::WebKind::AtRule => 14,
                        phpr_syntax::WebKind::Attribute
                        | phpr_syntax::WebKind::Property
                        | phpr_syntax::WebKind::Pseudo => 10,
                        phpr_syntax::WebKind::Value => 12,
                    },
                    start,
                    insert: item.insert,
                    caret: item.caret,
                    additional: Vec::new(),
                })
                .collect(),
        )
    }

    /// The labels of the open completion list (for tests).
    #[cfg(test)]
    pub(crate) fn completion_labels(&self) -> Vec<String> {
        self.completion
            .as_ref()
            .map(|completion| {
                completion
                    .rows()
                    .map(|(_, item, _)| item.label.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Opens the list with the answer to a request made at `asked`. Returns whether there is
    /// anything to show or insert. A single suggestion is inserted right away if
    /// `insert_single`.
    pub(crate) fn show_completion(
        &mut self,
        items: Vec<CompletionItem>,
        incomplete: bool,
        asked: Position,
        insert_single: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        // Completing at several carets at once is not supported.
        if self.document.selections().len() > 1 {
            return true;
        }
        let caret = self.caret_position();
        if caret.line != asked.line || caret.column < asked.column {
            // The caret moved away: the answer is stale.
            return true;
        }
        let line = self.line_text(caret.line);
        // The server may say where the replaced text starts; otherwise it is the word.
        let start = items
            .first()
            .and_then(|item| item.start)
            .filter(|&(line, _)| usize::try_from(line) == Ok(caret.line))
            .map_or_else(
                || word_start(&line, caret.column),
                |(_, character)| {
                    crate::navigation::utf16_to_char_column(
                        &line,
                        usize::try_from(character).unwrap_or(usize::MAX),
                    )
                },
            )
            .min(caret.column);
        let typed = self.text_between(caret.line, start, caret.column);
        let mut completion = Completion::new(items, incomplete, caret.line, start, &typed);
        // After `->` and `?->` the list holds the members of an object.
        let before: String = line.chars().take(start).collect();
        if before.ends_with("->") {
            completion = completion.for_members(&typed);
        }
        if completion.len() == 0 {
            self.close_completion(cx);
            return false;
        }
        let single = completion.len() == 1 && insert_single;
        self.completion = Some(completion);
        if single {
            self.accept_completion(false, cx);
        }
        cx.notify();
        true
    }

    /// Closes the list.
    pub(crate) fn close_completion(&mut self, cx: &mut Context<Self>) {
        if self.completion.take().is_some() {
            cx.notify();
        }
    }

    /// Narrows the open list after an edit, or closes it when the caret left the word.
    pub(super) fn refresh_completion(&mut self, cx: &mut Context<Self>) {
        let caret = self.caret_position();
        let Some((line, start, incomplete)) = self
            .completion
            .as_ref()
            .map(|c| (c.line, c.start, c.incomplete))
        else {
            return;
        };
        let typed = self.text_between(line, start, caret.column);
        if caret.line != line || caret.column < start || !is_prefix_text(&typed) {
            self.close_completion(cx);
            return;
        }
        if let Some(completion) = &mut self.completion {
            completion.filter(&typed);
            if completion.len() == 0 && !incomplete {
                self.completion = None;
            }
        }
        if incomplete {
            cx.emit(EditorViewEvent::CompletionRequested { explicit: false });
        }
        cx.notify();
    }

    /// Handles an action while the list is open. Returns whether it was used.
    pub(super) fn completion_action(&mut self, action: &str, cx: &mut Context<Self>) -> bool {
        let Some(completion) = &mut self.completion else {
            return false;
        };
        if completion.len() == 0 {
            return false;
        }
        match action {
            "EditorUp" => completion.step(false),
            "EditorDown" => completion.step(true),
            "EditorPageUp" => completion.page(false),
            "EditorPageDown" => completion.page(true),
            "EditorEnter" => self.accept_completion(false, cx),
            // Tab resolves to either of these in the PhpStorm keymap.
            "EditorTab" | "EditorIndentSelection" => self.accept_completion(true, cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Inserts the selected item. `replace_word` (Tab) also replaces the rest of the word behind
    /// the caret.
    fn accept_completion(&mut self, replace_word: bool, cx: &mut Context<Self>) {
        let Some(completion) = self.completion.take() else {
            return;
        };
        let Some(item) = completion.selected_item() else {
            return;
        };
        let mut item = item.clone();
        // The server leaves some imports out; add what the class still needs.
        let text = self.document.buffer().text();
        if let Some(fix) = crate::auto_import::missing_import(&text, completion.line, &item) {
            item.insert = fix.insert;
            item.caret = fix.caret;
            item.additional.extend(fix.edit);
        }
        let buffer = self.document.buffer();
        let head = self.document.selections().primary().head;
        let Ok(start) = buffer.position_to_offset(Position {
            line: completion.line,
            column: completion.start,
        }) else {
            return;
        };
        let mut end = head.max(start);
        if replace_word {
            while buffer.char_at(end).is_some_and(is_word_char) {
                end += 1;
            }
        }
        let newline = match buffer.line_ending() {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
            LineEnding::Cr => "\r",
        };
        let mut edits = Vec::new();
        let mut caret = start + item.caret;
        for edit in &item.additional {
            let (Some(from), Some(to)) =
                (self.offset_of_lsp(edit.start), self.offset_of_lsp(edit.end))
            else {
                continue;
            };
            // An edit that touches the completed word cannot be combined with it.
            if to > start && from < end {
                continue;
            }
            let text = edit.text.replace("\r\n", "\n").replace('\n', newline);
            if to <= start {
                caret = (caret + text.chars().count()).saturating_sub(to - from);
            }
            edits.push((from..to, text));
        }
        // The main edit goes last: it is the primary one.
        edits.push((start..end, item.insert.clone()));
        let result = self.document.replace_ranges(edits);
        if result.is_ok() {
            self.document.set_selections(Selections::caret(caret));
        }
        self.edited(result, cx);
    }

    /// The popup under the word that is completed, while the editor has the focus.
    pub(super) fn completion_popup(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let completion = self.completion.as_ref()?;
        if completion.len() == 0 || !self.focus.is_focused(window) {
            return None;
        }
        let start = self
            .document
            .buffer()
            .position_to_offset(Position {
                line: completion.line,
                column: completion.start,
            })
            .ok()?;
        let bounds = self.bounds_of_offset(start)?;
        let ui = &self.theme.ui;
        let mut list = div()
            .id("completion")
            .flex()
            .flex_col()
            .w(px(WIDTH))
            .rounded(px(metrics::MENU_POPUP_RADIUS))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .overflow_hidden();
        for (row, item, selected) in completion.rows() {
            let muted = if selected {
                ui.selection_foreground
            } else {
                ui.menu_disabled_foreground
            };
            let mut line = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .h(px(metrics::TREE_ROW_HEIGHT))
                .px(px(8.0))
                .whitespace_nowrap()
                .overflow_hidden()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                        if let Some(completion) = &mut this.completion {
                            completion.select(row);
                        }
                        this.accept_completion(false, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .w(px(12.0))
                        .text_color(color(muted))
                        .child(kind_letter(item.kind)),
                )
                .child(item.label.clone())
                .child(div().text_color(color(muted)).child(item.origin.clone()))
                .child(div().flex_1())
                .child(div().text_color(color(muted)).child(item.type_text.clone()));
            if selected {
                line = line
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            list = list.child(line);
        }
        let below = point(bounds.origin.x, bounds.origin.y + bounds.size.height);
        Some(
            deferred(anchored().position(below).snap_to_window().child(list))
                .with_priority(1)
                .into_any_element(),
        )
    }
}
