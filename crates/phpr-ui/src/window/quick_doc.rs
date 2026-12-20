//! `View | Quick Documentation` (`Ctrl+Q`, also on hover) and `View | Parameter Info` (`Ctrl+P`,
//! and while typing the arguments of a call): the language server's `hover` and `signatureHelp`
//! in popups at the mouse or the caret.

use std::time::Duration;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement, Pixels,
    Point, SharedString, Styled, div, px,
};
use phpr_lsp::SignatureHelp;

use super::MainWindow;
use crate::editor_view::EditorView;
use crate::markdown::{self, Block, Span};
use crate::theme::ThemeKind;
use crate::window::color;

/// How long a request waits for the worker, which gives up on its own after
/// `phpr_lsp::handle::REQUEST_TIMEOUT`.
const TIMEOUT: Duration = Duration::from_secs(130);

/// The font of code in the popups.
const CODE_FONT: &str = "JetBrains Mono";

/// The documentation of a symbol and where to show it.
pub(super) struct DocPopup {
    blocks: Vec<Block>,
    at: Point<Pixels>,
    /// Opened by the mouse resting on a name; it goes when the mouse moves on.
    from_mouse: bool,
}

/// The parameters of the call at the caret and where to show them.
pub(super) struct ParamHint {
    help: SignatureHelp,
    /// The top left of the caret.
    at: Point<Pixels>,
}

/// The characters that open the parameter hint while typing.
const HINT_TRIGGERS: [char; 2] = ['(', ','];

impl MainWindow {
    /// Closes the popups of the documentation and the parameters.
    pub(super) fn hide_doc_popups(&mut self, cx: &mut Context<Self>) {
        self.doc_seq += 1;
        let had = self.quick_doc.take().is_some() | self.param_hint.take().is_some();
        if had {
            self.sync_doc_popup_flag(cx);
            cx.notify();
        }
    }

    /// Tells the editors whether `Escape` has a popup to close.
    fn sync_doc_popup_flag(&self, cx: &mut Context<Self>) {
        let open = self.quick_doc.is_some() || self.param_hint.is_some();
        for editor in self.tabs.all() {
            editor.update(cx, |editor, _| editor.set_doc_popup_open(open));
        }
    }

    /// `Quick Documentation` (`Ctrl+Q`): the documentation of the symbol at the caret.
    pub(super) fn show_quick_documentation(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let at = editor.read(cx).caret_bounds().map(|b| b.bottom_left());
        let Some(at) = at else {
            return;
        };
        let (line, character) = editor.read(cx).caret_lsp_position();
        self.request_documentation(&editor, line, character, at, false, cx);
    }

    /// The mouse rested on a name.
    pub(super) fn show_documentation_on_hover(
        &mut self,
        editor: &Entity<EditorView>,
        line: u32,
        character: u32,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        // A popup opened with `Ctrl+Q` stays; so does the hint of a call.
        if !self.is_active_editor(editor)
            || self.param_hint.is_some()
            || self.quick_doc.as_ref().is_some_and(|d| !d.from_mouse)
        {
            return;
        }
        self.request_documentation(editor, line, character, at, true, cx);
    }

    /// The mouse left the name of a documentation popup.
    pub(super) fn end_documentation_hover(&mut self, cx: &mut Context<Self>) {
        // The request of the mouse may still be on its way.
        if self.doc_request_from_mouse {
            self.doc_seq += 1;
        }
        if self.quick_doc.as_ref().is_some_and(|d| d.from_mouse) {
            self.quick_doc = None;
            self.sync_doc_popup_flag(cx);
            cx.notify();
        }
    }

    fn request_documentation(
        &mut self,
        editor: &Entity<EditorView>,
        line: u32,
        character: u32,
        at: Point<Pixels>,
        from_mouse: bool,
        cx: &mut Context<Self>,
    ) {
        self.sync_changes(editor, cx);
        let Some(path) = editor.read(cx).path().map(ToOwned::to_owned) else {
            return;
        };
        let Some(reply) = self.intelligence.hover(path, line, character) else {
            if !from_mouse {
                self.show_message("No documentation is available for this file".to_owned(), cx);
            }
            return;
        };
        self.doc_seq += 1;
        self.doc_request_from_mouse = from_mouse;
        let seq = self.doc_seq;
        let editor = editor.clone();
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(TIMEOUT) })
                .await;
            this.update(cx, |this, cx| {
                if this.doc_seq != seq {
                    return;
                }
                match answer {
                    Ok(Ok(Some(hover))) => {
                        let blocks = markdown::parse(&hover.markdown);
                        if blocks.is_empty() {
                            this.show_declaration(
                                &editor, line, character, at, from_mouse, seq, cx,
                            );
                            return;
                        }
                        this.param_hint = None;
                        this.quick_doc = Some(DocPopup {
                            blocks,
                            at,
                            from_mouse,
                        });
                        this.sync_doc_popup_flag(cx);
                        cx.notify();
                    }
                    Ok(Ok(None)) => {
                        this.show_declaration(&editor, line, character, at, from_mouse, seq, cx);
                    }
                    Ok(Err(err)) => tracing::debug!(%err, "no documentation"),
                    Err(_) => {
                        if !from_mouse {
                            this.show_message("The language server did not answer".to_owned(), cx);
                        }
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// The server has nothing for the name under the position (it answers for uses, not for the
    /// name of a declaration): shows the declaration read from the text, or says there is none.
    #[allow(clippy::too_many_arguments)]
    fn show_declaration(
        &mut self,
        editor: &Entity<EditorView>,
        line: u32,
        character: u32,
        at: Point<Pixels>,
        from_mouse: bool,
        seq: u64,
        cx: &mut Context<Self>,
    ) {
        let path = editor.read(cx).path().map(ToOwned::to_owned);
        let is_php = path.as_ref().is_some_and(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    ["php", "phtml", "inc"]
                        .iter()
                        .any(|php| extension.eq_ignore_ascii_case(php))
                })
        });
        if !is_php {
            if !from_mouse {
                self.show_message("No documentation found".to_owned(), cx);
            }
            return;
        }
        let text = editor.read(cx).document_text();
        let file = path
            .as_deref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    phpr_syntax::declaration_at(&text, line as usize, character as usize)
                })
                .await;
            this.update(cx, |this, cx| {
                if this.doc_seq != seq {
                    return;
                }
                let Some(declaration) = found else {
                    if !from_mouse {
                        this.show_message("No documentation found".to_owned(), cx);
                    }
                    return;
                };
                let markdown = format!(
                    "```php
{}
```

`{file}:{}`",
                    declaration.code,
                    declaration.line + 1
                );
                this.param_hint = None;
                this.quick_doc = Some(DocPopup {
                    blocks: markdown::parse(&markdown),
                    at,
                    from_mouse,
                });
                this.sync_doc_popup_flag(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// `Parameter Info` (`Ctrl+P`): the parameters of the call at the caret.
    pub(super) fn show_parameter_info(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        self.request_parameter_info(&editor, true, cx);
    }

    /// The caret moved or the text changed: opens the hint after `(` and `,` that were typed and
    /// follows the caret while it is open.
    pub(super) fn follow_parameter_info(
        &mut self,
        editor: &Entity<EditorView>,
        typed: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.is_active_editor(editor) {
            return;
        }
        // The popup of a documentation goes away as soon as the user goes on.
        if self.quick_doc.as_ref().is_some_and(|d| !d.from_mouse) {
            self.hide_doc_popups(cx);
        }
        let opens = typed
            && editor
                .read(cx)
                .char_before_caret()
                .is_some_and(|c| HINT_TRIGGERS.contains(&c));
        if opens || self.param_hint.is_some() {
            self.request_parameter_info(editor, false, cx);
        }
    }

    fn request_parameter_info(
        &mut self,
        editor: &Entity<EditorView>,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        self.sync_changes(editor, cx);
        let (path, at, (line, character)) = {
            let editor = editor.read(cx);
            (
                editor.path().map(ToOwned::to_owned),
                editor.caret_bounds().map(|bounds| bounds.origin),
                editor.caret_lsp_position(),
            )
        };
        let (Some(path), Some(at)) = (path, at) else {
            return;
        };
        let Some(reply) = self.intelligence.signature_help(path, line, character) else {
            return;
        };
        self.doc_seq += 1;
        let seq = self.doc_seq;
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move { reply.recv_timeout(TIMEOUT) })
                .await;
            this.update(cx, |this, cx| {
                if this.doc_seq != seq {
                    return;
                }
                match answer {
                    Ok(Ok(Some(help))) => {
                        this.quick_doc = None;
                        this.param_hint = Some(ParamHint { help, at });
                    }
                    Ok(Ok(None)) => {
                        this.param_hint = None;
                        if explicit {
                            this.show_message("No parameter info available".to_owned(), cx);
                        }
                    }
                    Ok(Err(err)) => {
                        this.param_hint = None;
                        tracing::debug!(%err, "no parameter info");
                    }
                    Err(_) => this.param_hint = None,
                }
                this.sync_doc_popup_flag(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Shows the documentation as the popup of `Quick Documentation` would, without a server.
    #[cfg(test)]
    pub(super) fn show_documentation_for_test(
        &mut self,
        markdown: &str,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.quick_doc = Some(DocPopup {
            blocks: markdown::parse(markdown),
            at,
            from_mouse: false,
        });
        self.sync_doc_popup_flag(cx);
        cx.notify();
    }

    /// The text of the popup, for the tests.
    #[cfg(test)]
    pub(super) fn quick_doc_text(&self) -> String {
        self.quick_doc
            .as_ref()
            .map(|popup| {
                popup
                    .blocks
                    .iter()
                    .map(|block| match block {
                        Block::Paragraph(spans) => spans
                            .iter()
                            .map(|span| span.text.as_str())
                            .collect::<String>(),
                        Block::Code(code) => code.clone(),
                        Block::Rule => String::new(),
                    })
                    .collect::<Vec<_>>()
                    .join(
                        "
",
                    )
            })
            .unwrap_or_default()
    }

    /// What `Quick Documentation` does when the server has nothing for the position.
    #[cfg(test)]
    pub(super) fn show_declaration_for_test(
        &mut self,
        line: u32,
        character: u32,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let seq = self.doc_seq;
        self.show_declaration(&editor, line, character, at, false, seq, cx);
    }

    /// Shows the parameter hint of `help` as `Parameter Info` would, without a server.
    #[cfg(test)]
    pub(super) fn show_hint_for_test(
        &mut self,
        help: SignatureHelp,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.param_hint = Some(ParamHint { help, at });
        self.sync_doc_popup_flag(cx);
        cx.notify();
    }

    /// The popup with the documentation, if one is to be shown.
    pub(super) fn quick_doc_overlay(&self) -> Option<AnyElement> {
        let popup = self.quick_doc.as_ref()?;
        let ui = &self.theme.ui;
        let link = match self.kind {
            ThemeKind::Darcula => gpui_kit::gpui::rgb(0x0058_9DF6),
            _ => gpui_kit::gpui::rgb(0x0024_70B3),
        };
        let code_background = color(ui.popup_border);
        Some(
            div()
                .absolute()
                .left(popup.at.x)
                .top(popup.at.y + px(4.0))
                .max_w(px(640.0))
                .max_h(px(420.0))
                .overflow_hidden()
                .px(px(10.0))
                .py(px(8.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .bg(color(ui.popup_background))
                .text_color(color(ui.foreground))
                .children(
                    popup
                        .blocks
                        .iter()
                        .map(|block| block_element(block, link, code_background)),
                )
                .into_any_element(),
        )
    }

    /// The hint with the parameters of the call, if one is to be shown.
    pub(super) fn param_hint_overlay(&self) -> Option<AnyElement> {
        let hint = self.param_hint.as_ref()?;
        let ui = &self.theme.ui;
        let signature = hint.help.active();
        let chars: Vec<char> = signature.label.chars().collect();
        let active = hint
            .help
            .active_parameter
            .and_then(|index| signature.parameters.get(index))
            .map(|parameter| parameter.label.clone());
        let part = |range: std::ops::Range<usize>| -> String {
            chars[range.start.min(chars.len())..range.end.min(chars.len())]
                .iter()
                .collect()
        };
        let mut row = div()
            .flex()
            .flex_row()
            .whitespace_nowrap()
            .font_family(CODE_FONT);
        let piece = |text: String, bold: bool| {
            let element = div().flex_none().child(SharedString::from(text));
            if bold {
                element.font_weight(FontWeight::BOLD)
            } else {
                element
            }
        };
        match active {
            Some(range) => {
                row = row
                    .child(piece(part(0..range.start), false))
                    .child(piece(part(range.clone()), true))
                    .child(piece(part(range.end..chars.len()), false));
            }
            None => row = row.child(piece(signature.label.clone(), false)),
        }
        Some(
            div()
                .absolute()
                .left(hint.at.x)
                .top(hint.at.y - px(30.0))
                .max_w(px(900.0))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .bg(color(ui.popup_background))
                .text_color(color(ui.foreground))
                .child(row)
                .into_any_element(),
        )
    }
}

/// One block of the documentation.
fn block_element(
    block: &Block,
    link: gpui_kit::gpui::Rgba,
    code_background: gpui_kit::gpui::Rgba,
) -> AnyElement {
    match block {
        Block::Paragraph(spans) => div()
            .flex()
            .flex_row()
            .flex_wrap()
            .children(spans.iter().flat_map(|span| span_words(span, link)))
            .into_any_element(),
        Block::Code(code) => div()
            .font_family(CODE_FONT)
            .whitespace_nowrap()
            .flex()
            .flex_col()
            .children(
                code.lines()
                    .map(|line| div().child(SharedString::from(line.replace(' ', "\u{a0}")))),
            )
            .into_any_element(),
        Block::Rule => div()
            .h(px(1.0))
            .w_full()
            .bg(code_background)
            .into_any_element(),
    }
}

/// The words of a span, each with the space behind it, so that the line can wrap between them.
fn span_words(span: &Span, link: gpui_kit::gpui::Rgba) -> Vec<AnyElement> {
    span.text
        .split_inclusive(' ')
        .map(|word| {
            let mut element = div()
                .flex_none()
                .child(SharedString::from(word.replace(' ', "\u{a0}")));
            if span.style.bold {
                element = element.font_weight(FontWeight::BOLD);
            }
            if span.style.italic {
                element = element.italic();
            }
            if span.style.code {
                element = element.font_family(CODE_FONT);
            }
            if span.style.link {
                element = element.text_color(link);
            }
            element.into_any_element()
        })
        .collect()
}
