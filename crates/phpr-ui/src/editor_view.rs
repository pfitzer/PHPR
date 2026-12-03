//! The editor view: renders a [`Document`] with a line number gutter, caret, selections and
//! syntax colors, and handles keyboard, mouse, scrolling and platform text input (IME).
//!
//! The view paints the visible lines itself (see [`element`]) instead of building one element per
//! line, so the cost per frame depends on the window size, not on the file size. Lines are clipped
//! to the visible columns, which keeps a one-megabyte single line scrollable. Text sits on a
//! monospace grid (see `phpr_editor::layout`).

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, CursorStyle, Entity, EntityInputHandler,
    FocusHandle, Focusable, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, ScrollEvent, Styled,
    UTF16Selection, Window, div, point, px, size,
};
use phpr_editor::{
    DEFAULT_TAB_WIDTH, Document, EditError, Movement, Position, Scroll, char_at_visual_column,
    visual_column,
};
use phpr_syntax::{PhpSyntax, SyntaxTheme};

use crate::metrics;
use crate::theme::{Theme, ThemeKind};

mod element;

use element::EditorElement;

/// The key context of the editor.
pub(crate) const KEY_CONTEXT: &str = "Editor";

/// Documents larger than this are shown without syntax colors until highlighting runs off the UI
/// thread (ticket #28).
const HIGHLIGHT_LIMIT_BYTES: usize = 256 * 1024;

/// Blink interval of the caret (PhpStorm: 500 ms).
const CARET_BLINK: Duration = Duration::from_millis(500);

/// Sample file shown until a project and file opening exist.
pub(crate) const SAMPLE_PHP: &str = "<?php\n\nnamespace App;\n\n/** Greets a user. */\nfunction greet(string $name): string\n{\n    // Build the message\n    $count = 3;\n    return \"Hello, {$name}! \" . $count;\n}\n";

/// The actions the editor performs; the window forwards them from the keymap.
pub(crate) const EDITOR_ACTIONS: [&str; 39] = [
    "EditorLeft",
    "EditorRight",
    "EditorUp",
    "EditorDown",
    "EditorLeftWithSelection",
    "EditorRightWithSelection",
    "EditorUpWithSelection",
    "EditorDownWithSelection",
    "EditorLineStart",
    "EditorLineEnd",
    "EditorLineStartWithSelection",
    "EditorLineEndWithSelection",
    "EditorTextStart",
    "EditorTextEnd",
    "EditorTextStartWithSelection",
    "EditorTextEndWithSelection",
    "EditorPreviousWord",
    "EditorNextWord",
    "EditorPreviousWordWithSelection",
    "EditorNextWordWithSelection",
    "EditorPageUp",
    "EditorPageDown",
    "EditorPageUpWithSelection",
    "EditorPageDownWithSelection",
    "EditorBackSpace",
    "EditorEnter",
    "EditorTab",
    "EditorIndentSelection",
    "EditorScrollUp",
    "EditorScrollDown",
    "$Delete",
    "$Undo",
    "$Redo",
    "$SelectAll",
    "$Copy",
    "$Cut",
    "$Paste",
    "SaveAll",
    "EditorDeleteLine",
];

/// Failure to open or save a file.
#[derive(Debug, thiserror::Error)]
pub(crate) enum EditorFileError {
    /// The file could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The file is not valid UTF-8 (other encodings are ticket #36).
    #[error("{path}: the file is not valid UTF-8")]
    NotUtf8 {
        /// The file.
        path: PathBuf,
    },
}

/// Reads a UTF-8 text file.
///
/// # Errors
/// Returns an error if the file cannot be read or is not valid UTF-8.
pub(crate) fn read_text_file(path: &Path) -> Result<String, EditorFileError> {
    let bytes = std::fs::read(path).map_err(|source| EditorFileError::Io {
        path: path.to_owned(),
        source,
    })?;
    String::from_utf8(bytes).map_err(|_| EditorFileError::NotUtf8 {
        path: path.to_owned(),
    })
}

/// Writes `text` next to `path` and renames it over the file, so a crash cannot leave half a file.
///
/// # Errors
/// Returns an error if writing or renaming fails.
pub(crate) fn write_text_file(path: &Path, text: &str) -> Result<(), EditorFileError> {
    let io = |source| EditorFileError::Io {
        path: path.to_owned(),
        source,
    };
    let mut temp = path.as_os_str().to_owned();
    temp.push(".phpr-tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, text).map_err(io)?;
    std::fs::rename(&temp, path).map_err(|source| {
        // Do not leave the temporary file behind.
        let _ = std::fs::remove_file(&temp);
        EditorFileError::Io {
            path: path.to_owned(),
            source,
        }
    })
}

/// Syntax colors for small documents: the parsed text and the byte offset of every line.
struct Highlighter {
    syntax: PhpSyntax,
    line_starts: Vec<usize>,
    theme: SyntaxTheme,
}

impl Highlighter {
    fn new(theme: SyntaxTheme, text: &str) -> Option<Highlighter> {
        let mut syntax = match PhpSyntax::new() {
            Ok(syntax) => syntax,
            Err(err) => {
                tracing::warn!(%err, "syntax highlighting unavailable");
                return None;
            }
        };
        syntax.set_text(text).ok()?;
        Some(Highlighter {
            syntax,
            line_starts: line_starts(text),
            theme,
        })
    }

    fn update(&mut self, text: &str) -> bool {
        if self.syntax.set_text(text).is_err() {
            return false;
        }
        self.line_starts = line_starts(text);
        true
    }
}

/// The byte offset of the start of every line; `\n`, `\r\n` and `\r` end a line (as in the buffer).
fn line_starts(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut starts = vec![0];
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => starts.push(i + 1),
            b'\r' => {
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                starts.push(i + 1);
            }
            _ => {}
        }
        i += 1;
    }
    starts
}

/// What the last paint measured; mouse input and the IME need it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LayoutInfo {
    /// The element bounds in window coordinates.
    pub bounds: Bounds<Pixels>,
    /// The width of one cell of the text grid.
    pub char_width: f32,
    /// The distance between two text lines.
    pub line_height: f32,
    /// Where the text starts, measured from the left edge of the element.
    pub text_left: f32,
}

/// The editor view entity.
pub(crate) struct EditorView {
    document: Document,
    /// The column vertical movement tries to keep.
    goal_column: Option<usize>,
    scroll_top: f32,
    scroll_left: f32,
    focus: FocusHandle,
    theme: Theme,
    highlighter: Option<Highlighter>,
    syntax_theme: SyntaxTheme,
    /// The text range (chars) the input method is composing.
    marked: Option<Range<usize>>,
    layout: Option<LayoutInfo>,
    selecting: bool,
    caret_visible: bool,
    last_activity: Instant,
    path: Option<PathBuf>,
    modified: bool,
    /// Where the caret has to be revealed after the next paint.
    reveal_caret: bool,
}

impl EditorView {
    /// Creates a view of `text`; `path` is where Save writes to.
    pub(crate) fn new(
        theme: Theme,
        kind: ThemeKind,
        text: &str,
        path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> EditorView {
        let syntax_theme = kind.syntax_theme();
        let mut view = EditorView {
            document: Document::from_text(text),
            goal_column: None,
            scroll_top: 0.0,
            scroll_left: 0.0,
            focus: cx.focus_handle(),
            theme,
            highlighter: None,
            syntax_theme,
            marked: None,
            layout: None,
            selecting: false,
            caret_visible: true,
            last_activity: Instant::now(),
            path,
            modified: false,
            reveal_caret: false,
        };
        view.rehighlight(text);
        view.start_blinking(cx);
        view
    }

    fn start_blinking(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(CARET_BLINK).await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.last_activity.elapsed() >= CARET_BLINK {
                            this.caret_visible = !this.caret_visible;
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    /// The document.
    pub(crate) fn document(&self) -> &Document {
        &self.document
    }

    /// The text of the tab: the file name, or `Untitled`; unsaved changes are marked with a dot.
    pub(crate) fn title(&self) -> String {
        let name = self
            .path
            .as_ref()
            .and_then(|path| path.file_name())
            .map_or_else(
                || "Untitled".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
        if self.modified {
            format!("\u{25cf} {name}")
        } else {
            name
        }
    }

    /// The caret position (zero-based line, column) for the status bar.
    pub(crate) fn caret_position(&self) -> Position {
        let head = self.document.selections().primary().head;
        self.document
            .buffer()
            .offset_to_position(head)
            .unwrap_or_default()
    }

    /// The visual column of the caret, with tabs expanded.
    fn caret_visual_column(&self) -> usize {
        let position = self.caret_position();
        let line = self
            .document
            .buffer()
            .line_text(position.line)
            .unwrap_or_default();
        visual_column(&line, position.column, DEFAULT_TAB_WIDTH)
    }

    /// The status bar text of the line ending.
    pub(crate) fn line_ending_label(&self) -> &'static str {
        match self.document.buffer().line_ending() {
            phpr_editor::LineEnding::Lf => "LF",
            phpr_editor::LineEnding::CrLf => "CRLF",
            phpr_editor::LineEnding::Cr => "CR",
        }
    }

    fn rehighlight(&mut self, text: &str) {
        if self.document.buffer().len_bytes() > HIGHLIGHT_LIMIT_BYTES {
            self.highlighter = None;
            return;
        }
        match &mut self.highlighter {
            Some(highlighter) => {
                if !highlighter.update(text) {
                    self.highlighter = None;
                }
            }
            None => self.highlighter = Highlighter::new(self.syntax_theme.clone(), text),
        }
    }

    /// Called after every change of the text.
    fn text_changed(&mut self, cx: &mut Context<Self>) {
        self.goal_column = None;
        self.modified = true;
        if self.document.buffer().len_bytes() <= HIGHLIGHT_LIMIT_BYTES {
            let text = self.document.buffer().text();
            self.rehighlight(&text);
        } else {
            self.highlighter = None;
        }
        self.activity(cx);
    }

    /// Called after every input: keeps the caret visible and restarts its blinking.
    fn activity(&mut self, cx: &mut Context<Self>) {
        self.caret_visible = true;
        self.last_activity = Instant::now();
        self.reveal_caret = true;
        cx.notify();
    }

    fn report(&self, result: Result<(), EditError>) {
        if let Err(err) = result {
            tracing::error!(%err, "editor operation failed");
        }
    }

    fn line_height(&self) -> f32 {
        self.layout
            .map_or(metrics::EDITOR_LINE_HEIGHT, |l| l.line_height)
    }

    fn view_height(&self) -> f32 {
        self.layout
            .map_or(0.0, |layout| f32::from(layout.bounds.size.height))
    }

    fn scroll_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        let total = self.document.buffer().len_lines();
        let scroll = Scroll {
            top: self.scroll_top,
        }
        .scrolled(dy, total, self.line_height());
        self.scroll_top = scroll.top;
        let char_width = self.layout.map_or(8.0, |l| l.char_width);
        let longest = self.longest_visible_line();
        let max_left = (longest as f32 * char_width).max(0.0);
        self.scroll_left = (self.scroll_left + dx).clamp(0.0, max_left);
        cx.notify();
    }

    /// The length in chars of the longest line in view.
    fn longest_visible_line(&self) -> usize {
        let total = self.document.buffer().len_lines();
        let visible = Scroll {
            top: self.scroll_top,
        }
        .visible_lines(total, self.line_height(), self.view_height());
        visible
            .filter_map(|line| self.document.buffer().line_len(line).ok())
            .max()
            .unwrap_or(0)
    }

    /// Scrolls so that the primary caret is in view.
    pub(crate) fn reveal_caret_now(&mut self) {
        let Some(layout) = self.layout else {
            return;
        };
        let position = self.caret_position();
        let view_height = f32::from(layout.bounds.size.height);
        let scroll = Scroll {
            top: self.scroll_top,
        }
        .revealing(position.line, layout.line_height, view_height);
        self.scroll_top = scroll.top;
        let text_width = f32::from(layout.bounds.size.width) - layout.text_left;
        let caret_x = self.caret_visual_column() as f32 * layout.char_width;
        let margin = layout.char_width * 2.0;
        if caret_x < self.scroll_left {
            self.scroll_left = (caret_x - margin).max(0.0);
        } else if caret_x + layout.char_width > self.scroll_left + text_width - margin {
            self.scroll_left = caret_x + layout.char_width + margin - text_width;
        }
        self.reveal_caret = false;
    }

    /// Takes the pending "reveal the caret" request.
    pub(crate) fn take_reveal_request(&mut self) -> bool {
        std::mem::take(&mut self.reveal_caret)
    }

    pub(crate) fn scroll_offsets(&self) -> (f32, f32) {
        (self.scroll_top, self.scroll_left)
    }

    pub(crate) fn set_layout(&mut self, layout: LayoutInfo) {
        self.layout = Some(layout);
        let total = self.document.buffer().len_lines();
        self.scroll_top = self
            .scroll_top
            .clamp(0.0, Scroll::max_top(total, layout.line_height));
    }

    /// The document position under a window coordinate.
    fn position_at(&self, point: Point<Pixels>) -> Option<Position> {
        let layout = self.layout?;
        let buffer = self.document.buffer();
        let y = f32::from(point.y - layout.bounds.top()) - metrics::EDITOR_TEXT_TOP_PADDING
            + self.scroll_top;
        let line = ((y / layout.line_height).floor().max(0.0) as usize)
            .min(buffer.len_lines().saturating_sub(1));
        let x = f32::from(point.x - layout.bounds.left()) - layout.text_left + self.scroll_left;
        let text = buffer.line_text(line).ok()?;
        let column = char_at_visual_column(&text, x / layout.char_width, DEFAULT_TAB_WIDTH);
        Some(Position::new(line, column))
    }

    // --- mouse ---

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some(position) = self.position_at(event.position) else {
            return;
        };
        let result = if event.modifiers.shift {
            self.document.extend_primary_to(position)
        } else {
            match event.click_count {
                2 => self
                    .document
                    .buffer()
                    .position_to_offset(position)
                    .and_then(|offset| self.document.select_word_at(offset)),
                n if n >= 3 => self.document.select_line(position.line),
                _ => self.document.set_caret_at(position),
            }
        };
        self.report(result);
        self.selecting = true;
        self.goal_column = None;
        self.marked = None;
        self.activity(cx);
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
            return;
        }
        if let Some(position) = self.position_at(event.position) {
            let result = self.document.extend_primary_to(position);
            self.report(result);
            self.activity(cx);
        }
    }

    fn mouse_up(&mut self) {
        self.selecting = false;
    }

    fn scroll_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(self.line_height()));
        // Positive deltas move the content down, i.e. the view up.
        let (mut dx, dy) = (-f32::from(delta.x), -f32::from(delta.y));
        let mut dy = dy;
        if event.modifiers.shift && dx == 0.0 {
            dx = dy;
            dy = 0.0;
        }
        self.scroll_by(dx, dy, cx);
    }

    // --- actions ---

    /// Performs an editor action. Returns whether the action is one of the editor's.
    pub(crate) fn perform(&mut self, action: &str, cx: &mut Context<Self>) -> bool {
        use Movement::{
            DocumentEnd, DocumentStart, Down, Left, LineEnd, LineStart, PageDown, PageUp, Right,
            Up, WordLeft, WordRight,
        };
        let page = self.page_lines();
        let movement = match action {
            "EditorLeft" => Some((Left, false)),
            "EditorRight" => Some((Right, false)),
            "EditorUp" => Some((Up, false)),
            "EditorDown" => Some((Down, false)),
            "EditorLeftWithSelection" => Some((Left, true)),
            "EditorRightWithSelection" => Some((Right, true)),
            "EditorUpWithSelection" => Some((Up, true)),
            "EditorDownWithSelection" => Some((Down, true)),
            "EditorLineStart" => Some((LineStart, false)),
            "EditorLineEnd" => Some((LineEnd, false)),
            "EditorLineStartWithSelection" => Some((LineStart, true)),
            "EditorLineEndWithSelection" => Some((LineEnd, true)),
            "EditorTextStart" => Some((DocumentStart, false)),
            "EditorTextEnd" => Some((DocumentEnd, false)),
            "EditorTextStartWithSelection" => Some((DocumentStart, true)),
            "EditorTextEndWithSelection" => Some((DocumentEnd, true)),
            "EditorPreviousWord" => Some((WordLeft, false)),
            "EditorNextWord" => Some((WordRight, false)),
            "EditorPreviousWordWithSelection" => Some((WordLeft, true)),
            "EditorNextWordWithSelection" => Some((WordRight, true)),
            "EditorPageUp" => Some((PageUp(page), false)),
            "EditorPageDown" => Some((PageDown(page), false)),
            "EditorPageUpWithSelection" => Some((PageUp(page), true)),
            "EditorPageDownWithSelection" => Some((PageDown(page), true)),
            _ => None,
        };
        if let Some((movement, extend)) = movement {
            let result = self
                .document
                .move_selections(movement, extend, &mut self.goal_column);
            self.report(result);
            self.marked = None;
            self.activity(cx);
            return true;
        }
        match action {
            "EditorBackSpace" => {
                let result = self.document.delete_backward();
                self.edited(result, cx);
            }
            "$Delete" => {
                let result = self.document.delete_forward();
                self.edited(result, cx);
            }
            "EditorEnter" => {
                let result = self.document.insert_newline();
                self.edited(result, cx);
            }
            "EditorTab" | "EditorIndentSelection" => {
                let indent = self.indent_text();
                let result = self.document.insert_text(&indent);
                self.edited(result, cx);
            }
            "EditorDeleteLine" => self.delete_line(cx),
            "$Undo" => {
                let result = self.document.undo().map(|_| ());
                self.edited(result, cx);
            }
            "$Redo" => {
                let result = self.document.redo().map(|_| ());
                self.edited(result, cx);
            }
            "$SelectAll" => {
                self.document.select_all();
                self.activity(cx);
            }
            "$Copy" => self.copy(cx, false),
            "$Cut" => self.copy(cx, true),
            "$Paste" => self.paste(cx),
            "SaveAll" => self.save(cx),
            "EditorScrollUp" => {
                let lh = self.line_height();
                self.scroll_by(0.0, -lh, cx);
            }
            "EditorScrollDown" => {
                let lh = self.line_height();
                self.scroll_by(0.0, lh, cx);
            }
            _ => return false,
        }
        true
    }

    fn edited(&mut self, result: Result<impl Sized, EditError>, cx: &mut Context<Self>) {
        if let Err(err) = result {
            tracing::error!(%err, "editor operation failed");
            return;
        }
        self.marked = None;
        self.text_changed(cx);
    }

    /// The text a Tab key press inserts: spaces up to the next tab stop.
    fn indent_text(&self) -> String {
        let column = self.caret_visual_column();
        " ".repeat(DEFAULT_TAB_WIDTH - column % DEFAULT_TAB_WIDTH)
    }

    fn page_lines(&self) -> usize {
        let lines = (self.view_height() / self.line_height()).floor() as usize;
        lines.saturating_sub(1).max(1)
    }

    fn delete_line(&mut self, cx: &mut Context<Self>) {
        let buffer = self.document.buffer();
        let line = self.caret_position().line;
        let Ok(start) = buffer.line_start(line) else {
            return;
        };
        let end = if line + 1 < buffer.len_lines() {
            buffer.line_start(line + 1).unwrap_or(start)
        } else {
            buffer.len_chars()
        };
        let result = self
            .document
            .replace_ranges(vec![(start..end, String::new())]);
        self.edited(result, cx);
    }

    /// The text to copy: the selections joined by line breaks; without a selection the whole line.
    fn copy_text(&self) -> String {
        let buffer = self.document.buffer();
        if !self.document.selections().has_selection() {
            let line = self.caret_position().line;
            return match (buffer.line_text(line), buffer.line_ending().as_str()) {
                (Ok(text), ending) => format!("{text}{ending}"),
                (Err(_), _) => String::new(),
            };
        }
        self.document
            .selections()
            .iter()
            .filter(|s| !s.is_empty())
            .filter_map(|s| buffer.slice(s.range()).ok())
            .collect::<Vec<_>>()
            .join(buffer.line_ending().as_str())
    }

    fn copy(&mut self, cx: &mut Context<Self>, cut: bool) {
        let text = self.copy_text();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        if cut {
            if self.document.selections().has_selection() {
                let result = self.document.delete_backward();
                self.edited(result, cx);
            } else {
                self.delete_line(cx);
            }
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let result = self.document.insert_text(&text);
        self.edited(result, cx);
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            tracing::info!("Save As is not implemented yet; the document has no file");
            return;
        };
        let text = self.document.buffer().text();
        self.modified = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let target = path.clone();
            let result = cx
                .background_spawn(async move { write_text_file(&target, &text) })
                .await;
            match result {
                Ok(()) => tracing::info!(path = %path.display(), "saved"),
                Err(err) => {
                    tracing::error!(%err, "saving failed");
                    this.update(cx, |this, cx| {
                        this.modified = true;
                        cx.notify();
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    // --- IME helpers ---

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let buffer = self.document.buffer();
        buffer.utf16_to_char(range.start)..buffer.utf16_to_char(range.end)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let buffer = self.document.buffer();
        buffer.char_to_utf16(range.start)..buffer.char_to_utf16(range.end)
    }

    /// The window rectangle of the char at `offset`.
    fn bounds_of_offset(&self, offset: usize) -> Option<Bounds<Pixels>> {
        let layout = self.layout?;
        let buffer = self.document.buffer();
        let position = buffer
            .offset_to_position(offset.min(buffer.len_chars()))
            .ok()?;
        let line = buffer.line_text(position.line).ok()?;
        let column = visual_column(&line, position.column, DEFAULT_TAB_WIDTH);
        let x = layout.text_left + column as f32 * layout.char_width - self.scroll_left;
        let y = metrics::EDITOR_TEXT_TOP_PADDING + position.line as f32 * layout.line_height
            - self.scroll_top;
        Some(Bounds::new(
            layout.bounds.origin + point(px(x), px(y)),
            size(px(layout.char_width), px(layout.line_height)),
        ))
    }

    pub(crate) fn marked_range(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    pub(crate) fn theme(&self) -> &Theme {
        &self.theme
    }

    pub(crate) fn caret_is_visible(&self) -> bool {
        self.caret_visible
    }

    /// The syntax color groups of a line as byte ranges relative to the line start.
    pub(crate) fn line_highlights(
        &self,
        line: usize,
        line_bytes: usize,
    ) -> Vec<(Range<usize>, phpr_syntax::TextStyle)> {
        let Some(highlighter) = &self.highlighter else {
            return Vec::new();
        };
        let Some(&start) = highlighter.line_starts.get(line) else {
            return Vec::new();
        };
        let spans = highlighter
            .syntax
            .highlights(start..start + line_bytes)
            .unwrap_or_default();
        spans
            .into_iter()
            .map(|span| {
                (
                    span.range.start.saturating_sub(start)..span.range.end.saturating_sub(start),
                    highlighter.theme.style(span.group),
                )
            })
            .collect()
    }
}

impl Focusable for EditorView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let chars = self.range_from_utf16(&range);
        adjusted_range.replace(self.range_to_utf16(&chars));
        self.document.buffer().slice(chars).ok()
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let selection = self.document.selections().primary();
        Some(UTF16Selection {
            range: self.range_to_utf16(&selection.range()),
            reversed: selection.is_reversed(),
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = range
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked.clone());
        let result = match target {
            Some(chars) => self.document.replace_ranges(vec![(chars, text.to_owned())]),
            None => self.document.insert_text(text),
        };
        self.edited(result, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = range
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.document.selections().primary().range());
        let start = target.start;
        let result = self
            .document
            .replace_ranges(vec![(target, new_text.to_owned())]);
        if let Err(err) = result {
            tracing::error!(%err, "input method edit failed");
            return;
        }
        let inserted = new_text.chars().count();
        self.marked = (inserted > 0).then_some(start..start + inserted);
        if let Some(selected) = new_selected_range {
            let buffer = self.document.buffer();
            let base = buffer.char_to_utf16(start);
            let from = buffer.utf16_to_char(base + selected.start);
            let to = buffer.utf16_to_char(base + selected.end);
            self.document
                .set_selections(phpr_editor::Selections::single(
                    phpr_editor::Selection::new(from, to),
                ));
        }
        self.text_changed(cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let chars = self.range_from_utf16(&range);
        self.bounds_of_offset(chars.start)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let position = self.position_at(point)?;
        let offset = self.document.buffer().position_to_offset(position).ok()?;
        Some(self.document.buffer().char_to_utf16(offset))
    }
}

impl Render for EditorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this: Entity<EditorView> = cx.entity();
        div()
            .id("editor")
            .size_full()
            .flex_1()
            .min_w(px(0.0))
            .track_focus(&self.focus)
            .key_context(KEY_CONTEXT)
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.mouse_down(event, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                this.mouse_move(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _window, _cx| this.mouse_up()),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _window, _cx| this.mouse_up()),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                this.scroll_wheel(event, cx);
            }))
            .child(EditorElement::new(this))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_starts_follow_the_buffer_line_breaks() {
        assert_eq!(line_starts("a\nb\r\nc\rd"), vec![0, 2, 5, 7]);
        assert_eq!(line_starts(""), vec![0]);
        assert_eq!(line_starts("a\n"), vec![0, 2]);
    }

    #[test]
    fn every_editor_action_is_in_the_catalog() {
        let registry = phpr_keymap::ActionRegistry::builtin().expect("catalog");
        for id in EDITOR_ACTIONS {
            assert!(
                registry.get(&phpr_keymap::ActionId::new(id)).is_some(),
                "{id}"
            );
        }
    }

    #[test]
    fn file_round_trip_is_atomic_and_utf8_only() {
        let dir = std::env::temp_dir().join(format!("phpr-editor-view-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("a.php");
        write_text_file(&path, "<?php\n// \u{e9}\u{20ac}\n").expect("write");
        assert_eq!(
            read_text_file(&path).expect("read"),
            "<?php\n// \u{e9}\u{20ac}\n"
        );
        assert!(!dir.join("a.php.phpr-tmp").exists());
        std::fs::write(&path, [0xff, 0xfe, 0x41]).expect("write bytes");
        assert!(matches!(
            read_text_file(&path),
            Err(EditorFileError::NotUtf8 { .. })
        ));
        assert!(matches!(
            read_text_file(&dir.join("missing.php")),
            Err(EditorFileError::Io { .. })
        ));
        std::fs::remove_dir_all(dir).expect("cleanup");
    }
}
