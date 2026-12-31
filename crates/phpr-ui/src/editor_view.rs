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
    App, AppContext, Bounds, Context, CursorStyle, Entity, EntityInputHandler, FocusHandle,
    Focusable, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, Role, ScrollEvent,
    StatefulInteractiveElement as _, Styled, UTF16Selection, Window, div, point, px, size,
};
use phpr_editor::{
    CommentLanguage, Document, EditError, FoldRegion, Folds, GridPoint, IndentStyle, LineBlock,
    Movement, Position, Scroll, Selections, visual_column,
};
use phpr_project::CompiledQuery;
use phpr_project::testing::{TestMark, is_test_file, test_marks};
use phpr_project::{FileEncoding, FileStamp, LoadedFile, read_file, write_file};
use phpr_settings::EditorSettings;
use phpr_syntax::{
    StatementMove, SyntaxTheme, SyntaxWorker, TextEdit, phpdoc_tags, statement_move,
};

use crate::clipboard::ClipEntry;
use crate::metrics;
use crate::theme::{Theme, ThemeKind};

mod accessibility;
mod analyzing;
mod annotations;
mod changes;
mod completing;
mod decorations;
mod documenting;
mod element;
mod folds;
pub(crate) mod highlight;
mod hovering;
mod imaging;
mod problems;
mod reformatting;
pub(crate) use reformatting::Reformatted;
mod renaming;
mod searching;
mod usages;
mod wrapping;

use element::EditorElement;
use highlight::LineCache;
pub(crate) use searching::MAX_MATCHES;
use searching::SearchState;

/// The key context of the editor.
pub(crate) const KEY_CONTEXT: &str = "Editor";

/// Blink interval of the caret (PhpStorm: 500 ms).
const CARET_BLINK: Duration = Duration::from_millis(500);

/// The actions the editor performs; the window forwards them from the keymap.
pub(crate) const EDITOR_ACTIONS: [&str; 68] = [
    "Vcs.RollbackChangedLines",
    "VcsShowNextChangeMarker",
    "VcsShowPrevChangeMarker",
    "EditorSelectWord",
    "EditorUnSelectWord",
    "CodeCompletion",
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
    "Synchronize",
    "EditorDeleteLine",
    "EditorDuplicate",
    "MoveLineUp",
    "MoveLineDown",
    "MoveStatementUp",
    "MoveStatementDown",
    "EditorJoinLines",
    "EditorSplitLine",
    "EditorStartNewLine",
    "CommentByLineComment",
    "CommentByBlockComment",
    "EditorToggleCase",
    "EditorUnindentSelection",
    "SelectNextOccurrence",
    "UnselectPreviousOccurrence",
    "SelectAllOccurrences",
    "EditorAddCaretPerSelectedLine",
    "EditorToggleColumnMode",
    "EditorPasteSimple",
    "CollapseRegion",
    "ExpandRegion",
    "CollapseAllRegions",
    "ExpandAllRegions",
];

/// How often the file on disk is checked for changes.
const DISK_CHECK_INTERVAL: Duration = Duration::from_secs(1);

/// What happened to the file on disk behind the editor's back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiskChange {
    /// The file changed while the document has unsaved changes.
    Modified,
    /// The file was deleted or can no longer be read.
    Deleted,
}

/// Whether the action changes the text.
fn is_editing_action(action: &str) -> bool {
    matches!(
        action,
        "EditorBackSpace"
            | "Vcs.RollbackChangedLines"
            | "$Delete"
            | "EditorEnter"
            | "EditorTab"
            | "EditorIndentSelection"
            | "EditorDeleteLine"
            | "EditorDuplicate"
            | "MoveLineUp"
            | "MoveLineDown"
            | "MoveStatementUp"
            | "MoveStatementDown"
            | "EditorJoinLines"
            | "EditorSplitLine"
            | "EditorStartNewLine"
            | "CommentByLineComment"
            | "CommentByBlockComment"
            | "EditorToggleCase"
            | "EditorUnindentSelection"
            | "$Undo"
            | "$Redo"
            | "$Cut"
            | "$Paste"
            | "EditorPasteSimple"
    )
}

/// The largest code that is parsed on the UI thread: the file for `Move Statement` (larger ones
/// move lines), the declaration for a PHPDoc block (larger ones get no tags).
const STATEMENT_PARSE_LIMIT: usize = 512 * 1024;

/// Lines requested before and after the visible ones, so that scrolling finds colors ready.
const HIGHLIGHT_MARGIN: usize = 60;

/// State of syntax highlighting.
enum Highlighting {
    /// Colors come from the syntax worker.
    Active(Box<SyntaxState>),
    /// The file is larger than the limit: no syntax tree, plain text.
    TooLarge,
    /// The file's language has no grammar: plain text.
    PlainText,
    /// The worker could not be started.
    Unavailable,
}

/// The worker and what is known about its results.
struct SyntaxState {
    worker: SyntaxWorker,
    /// The revision the worker has after processing everything sent so far.
    revision: u64,
    cache: LineCache,
    /// A request is on its way.
    in_flight: bool,
    /// The lines whose colors are needed next.
    wanted: Option<Range<usize>>,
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
    highlighting: Highlighting,
    highlight_limit: usize,
    indent: IndentStyle,
    syntax_theme: SyntaxTheme,
    /// The lines shown by the last paint.
    visible_lines: Range<usize>,
    /// The text range (chars) the input method is composing.
    marked: Option<Range<usize>>,
    layout: Option<LayoutInfo>,
    /// What dragging the mouse does, while a button is down.
    selecting: Option<Drag>,
    /// Dragging with the left button selects a rectangle (`Column Selection Mode`).
    column_mode: bool,
    appearance: EditorSettings,
    folds: Folds,
    /// Counts the text changes, for the rows.
    text_revision: u64,
    rows_cache: wrapping::Cache,
    /// The regions that can be folded, by header line.
    foldable: Vec<FoldRegion>,
    /// The differences from the last commit.
    changes: changes::Changes,
    /// Who wrote the lines, while the column is shown.
    annotation: Option<annotations::Annotation>,
    /// Identifies the latest analysis of the text.
    analysis_revision: u64,
    /// The bracket pairs of the syntax tree, as char offsets.
    brackets: Vec<(usize, usize)>,
    /// The char ranges with syntax errors.
    errors: Vec<Range<usize>>,
    /// The places of the symbol that `Highlight Usages in File` marked, as char ranges.
    usage_highlights: Vec<Range<usize>>,
    /// The problems of the language server.
    problems: Vec<problems::Problem>,
    /// The problems by who found them (the server, each quality tool); `problems` is all of them.
    problem_sources: std::collections::BTreeMap<&'static str, Vec<problems::Problem>>,
    problem_hover: problems::ProblemHover,
    doc_hover: documenting::DocHover,
    /// Header lines to fold when the regions are known.
    folds_to_restore: Vec<usize>,
    /// The bracket pair at the caret, as char offsets.
    braces: Option<(usize, usize)>,
    /// The lines with a bookmark.
    bookmarked: Vec<usize>,
    hover: hovering::Hover,
    /// Lines with a breakpoint.
    breakpoints: Vec<usize>,
    /// The run icons of a test file: test classes, methods and Pest tests.
    test_marks: Vec<TestMark>,
    /// The line where the debugged script stands.
    execution_line: Option<usize>,
    /// The search of the `Find` bar.
    search: Option<SearchState>,
    caret_visible: bool,
    last_activity: Instant,
    path: Option<PathBuf>,
    encoding: FileEncoding,
    read_only: bool,
    /// What the tab shows if it is an image (the text is empty then).
    image: Option<imaging::ImageState>,
    /// The file has bytes no text has: it is not shown, only said so.
    binary: bool,
    /// The stamp of the file when it was last read or written.
    stamp: Option<FileStamp>,
    disk_change: Option<DiskChange>,
    /// Bytes of the file could not be decoded; saving would replace them.
    lossy: bool,
    /// A save or reload is running.
    busy: bool,
    /// A reload was asked for while one was running: it runs again afterwards.
    reload_again: bool,
    /// Why the last save failed.
    save_error: Option<String>,
    /// Where the caret has to be revealed after the next paint.
    reveal_caret: bool,
    /// Scroll so that the caret line is in the middle after the next paint.
    center_caret: bool,
    /// Changes of the text that the language server has not been told about yet.
    lsp_changes: Vec<phpr_editor::TextChange>,
    /// The open completion list.
    completion: Option<crate::completion::Completion>,
    /// The selections before each `Extend Selection`, each with the result it led to.
    extensions: Vec<(Selections, Selections)>,
    /// The text is not a file on disk (the result of the merge dialog): the disk is not watched.
    scratch: bool,
    /// Lines with a background of their own.
    tints: Vec<(Range<usize>, Hsla)>,
}

/// A selection being made with the mouse.
#[derive(Debug, Clone)]
enum Drag {
    /// Extending the primary selection.
    Stream(MouseButton),
    /// A rectangle from `anchor`, in addition to `keep`.
    Column {
        button: MouseButton,
        anchor: GridPoint,
        keep: Option<Selections>,
    },
}

impl Drag {
    fn button(&self) -> MouseButton {
        match self {
            Drag::Stream(button) | Drag::Column { button, .. } => *button,
        }
    }
}

/// What the editor asks the window to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EditorViewEvent {
    /// Ctrl+click on a position: navigate to the declaration of the symbol there.
    GotoDeclarationAt(Position),
    /// Suggestions are wanted at the caret; `explicit` if the user asked for them (Ctrl+Space),
    /// not if an open, cut off list needs more.
    CompletionRequested { explicit: bool },
    /// Regions were folded or unfolded.
    FoldsChanged,
    /// A click on an annotation of `Annotate with Git Blame`: the commit that wrote the line.
    CommitClicked(String),
    /// A click on the breakpoint area of the gutter: toggle the breakpoint on this line.
    ToggleBreakpoint(usize),
    /// A click on the run icon of a test: the menu with `Run` and `Debug` opens there.
    TestMarkClicked {
        /// The line of the icon.
        line: usize,
        /// Where the mouse is, in window coordinates.
        at: Point<Pixels>,
    },
    /// The mouse rests on a variable while a script is stopped: show its value there.
    ValueHover {
        /// The expression, such as `$this->items`.
        expression: String,
        /// Where the mouse is, in window coordinates.
        at: Point<Pixels>,
    },
    /// The mouse left the variable.
    ValueHoverEnded,
    /// The mouse rests on a problem: show its message there.
    ProblemHover {
        /// The message of the problem.
        message: String,
        /// Where the mouse is, in window coordinates.
        at: Point<Pixels>,
    },
    /// The mouse left the problem.
    ProblemHoverEnded,
    /// The mouse rests on a name: show the documentation of the symbol there.
    DocHover {
        /// Zero-based line.
        line: u32,
        /// Zero-based UTF-16 column of the start of the name.
        character: u32,
        /// Where the mouse is, in window coordinates.
        at: Point<Pixels>,
    },
    /// The mouse left the name.
    DocHoverEnded,
    /// The file was written.
    Saved,
    /// The text was edited.
    TextEdited,
    /// The caret moved or the text changed.
    CaretMoved,
    /// `Escape` while the window shows a popup of the documentation or the parameters.
    DocDismissed,
}

impl gpui_kit::gpui::EventEmitter<EditorViewEvent> for EditorView {}

impl EditorView {
    /// Creates a view of a file that was read from `path`.
    pub(crate) fn new(
        theme: Theme,
        kind: ThemeKind,
        file: LoadedFile,
        path: PathBuf,
        highlight_limit: usize,
        cx: &mut Context<Self>,
    ) -> EditorView {
        let syntax_theme = kind.syntax_theme();
        let mut document = Document::from_text(&file.text);
        document.track_changes();
        let mut view = EditorView {
            document,
            goal_column: None,
            scroll_top: 0.0,
            scroll_left: 0.0,
            focus: cx.focus_handle(),
            theme,
            highlighting: Highlighting::TooLarge,
            highlight_limit,
            indent: IndentStyle::default(),
            syntax_theme,
            visible_lines: 0..0,
            marked: None,
            layout: None,
            selecting: None,
            column_mode: false,
            search: None,
            appearance: EditorSettings::default(),
            folds: Folds::default(),
            text_revision: 0,
            rows_cache: wrapping::Cache::default(),
            foldable: Vec::new(),
            changes: changes::Changes::default(),
            annotation: None,
            analysis_revision: 0,
            brackets: Vec::new(),
            errors: Vec::new(),
            usage_highlights: Vec::new(),
            problems: Vec::new(),
            problem_sources: std::collections::BTreeMap::new(),
            problem_hover: problems::ProblemHover::default(),
            doc_hover: documenting::DocHover::default(),
            folds_to_restore: Vec::new(),
            braces: None,
            bookmarked: Vec::new(),
            hover: hovering::Hover::default(),
            breakpoints: Vec::new(),
            test_marks: Vec::new(),
            execution_line: None,
            caret_visible: true,
            last_activity: Instant::now(),
            path: Some(path),
            encoding: file.encoding,
            read_only: file.read_only,
            image: None,
            binary: false,
            stamp: file.stamp,
            disk_change: None,
            lossy: file.lossy,
            busy: false,
            reload_again: false,
            save_error: None,
            reveal_caret: false,
            center_caret: false,
            lsp_changes: Vec::new(),
            completion: None,
            extensions: Vec::new(),
            scratch: false,
            tints: Vec::new(),
        };
        // An image is drawn from the disk: nothing to highlight or analyze.
        let image = view
            .path
            .as_deref()
            .filter(|path| crate::media::is_image(path))
            .map(|path| imaging::ImageState::new(crate::media::ImageInfo::read(path)));
        if image.is_some() {
            view.image = image;
        } else if view.path.as_deref().is_some_and(crate::media::is_binary) {
            view.binary = true;
        } else {
            view.start_highlighting();
            view.request_analysis(cx);
        }
        view.start_blinking(cx);
        view.start_watching_disk(cx);
        view.refresh_test_marks();
        view
    }

    /// Creates a view of a text that is not saved to the file: the result of the merge dialog.
    /// `path` only tells the language.
    pub(crate) fn scratch(
        theme: Theme,
        kind: ThemeKind,
        text: &str,
        path: PathBuf,
        highlight_limit: usize,
        cx: &mut Context<Self>,
    ) -> EditorView {
        let file = LoadedFile {
            text: text.to_owned(),
            encoding: FileEncoding::UTF8,
            read_only: false,
            stamp: None,
            lossy: false,
        };
        let mut view = EditorView::new(theme, kind, file, path, highlight_limit, cx);
        view.scratch = true;
        view
    }

    /// Replaces the bytes `range` of the text by `text` as one step of the undo history.
    pub(crate) fn replace_bytes(
        &mut self,
        range: Range<usize>,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let buffer = self.document.buffer();
        let range = buffer.byte_to_char(range.start)..buffer.byte_to_char(range.end);
        let result = self.document.replace_ranges(vec![(range, text.to_owned())]);
        self.edited(result, cx);
    }

    /// Gives these lines a background of their own.
    pub(crate) fn set_tints(&mut self, tints: Vec<(Range<usize>, Hsla)>, cx: &mut Context<Self>) {
        if self.tints != tints {
            self.tints = tints;
            cx.notify();
        }
    }

    /// The background of a line set by [`EditorView::set_tints`].
    pub(crate) fn tint_of(&self, line: usize) -> Option<Hsla> {
        self.tints
            .iter()
            .find(|(lines, _)| lines.contains(&line))
            .map(|(_, tint)| *tint)
    }

    /// How far the editor is scrolled, in pixels.
    pub(crate) fn scroll_top(&self) -> f32 {
        self.scroll_top
    }

    /// Puts the caret and the scroll position as they were saved. The caret is not brought into
    /// view: the scroll position says what was in view.
    pub(crate) fn restore_view(
        &mut self,
        line: usize,
        column: usize,
        scroll_top: f32,
        cx: &mut Context<Self>,
    ) {
        let last = self.document.buffer().len_lines().saturating_sub(1);
        let result = self
            .document
            .set_caret_at(Position::new(line.min(last), column));
        self.report(result);
        self.goal_column = None;
        self.scroll_top = scroll_top.max(0.0);
        cx.notify();
    }

    /// Scrolls so that this pixel offset is at the top.
    pub(crate) fn set_scroll_top(&mut self, top: f32, cx: &mut Context<Self>) {
        let total = self.rows().len();
        let top = top.clamp(0.0, Scroll::max_top(total, self.line_height()));
        if (top - self.scroll_top).abs() > f32::EPSILON {
            self.scroll_top = top;
            cx.notify();
        }
    }

    /// The height of the text area as painted last, 0 before the first paint.
    pub(crate) fn viewport_height(&self) -> f32 {
        self.view_height()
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

    /// Applies the code style settings.
    pub(crate) fn set_code_style(&mut self, tab_width: usize, indent: IndentStyle) {
        self.document.set_tab_width(tab_width);
        self.indent = indent;
    }

    /// The file the view edits.
    pub(crate) fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The file was renamed or moved: the view goes on editing it under its new path. The grammar
    /// follows the new extension.
    pub(crate) fn set_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.path = Some(path);
        self.refresh_test_marks();
        self.start_highlighting();
        self.text_revision += 1;
        cx.notify();
    }

    /// The file name, or `Untitled`.
    pub(crate) fn file_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|path| path.file_name())
            .map_or_else(
                || "Untitled".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            )
    }

    /// Whether there are unsaved changes.
    pub(crate) fn is_modified(&self) -> bool {
        self.document.is_modified()
    }

    /// The text of the tab: the file name; unsaved changes are marked with a dot.
    pub(crate) fn title(&self) -> String {
        let name = self.file_name();
        if self.document.is_modified() {
            format!("\u{25cf} {name}")
        } else {
            name
        }
    }

    /// The changes of the text since the last call, for the language server.
    pub(crate) fn take_lsp_changes(&mut self) -> Vec<phpr_editor::TextChange> {
        std::mem::take(&mut self.lsp_changes)
    }

    /// The text of a line without its line break.
    fn line_text(&self, line: usize) -> String {
        let buffer = self.document.buffer();
        buffer
            .line_range(line)
            .and_then(|range| buffer.slice(range))
            .unwrap_or_default()
    }

    /// A position as the language server wants it: zero-based line and UTF-16 column.
    pub(crate) fn lsp_position(&self, position: Position) -> (u32, u32) {
        let column = crate::navigation::char_to_utf16_column(
            &self.line_text(position.line),
            position.column,
        );
        (
            u32::try_from(position.line).unwrap_or(u32::MAX),
            u32::try_from(column).unwrap_or(u32::MAX),
        )
    }

    /// The UTF-16 column range of the identifier at `position`, if there is one.
    pub(crate) fn word_at(&self, position: Position) -> Option<std::ops::Range<u32>> {
        let line = self.line_text(position.line);
        let range = crate::navigation::identifier_range(&line, position.column)?;
        let convert = |column| {
            u32::try_from(crate::navigation::char_to_utf16_column(&line, column))
                .unwrap_or(u32::MAX)
        };
        Some(convert(range.start)..convert(range.end))
    }

    /// The identifier at `position`.
    pub(crate) fn word_text_at(&self, position: Position) -> Option<String> {
        let line = self.line_text(position.line);
        let range = crate::navigation::identifier_range(&line, position.column)?;
        Some(line.chars().skip(range.start).take(range.len()).collect())
    }

    /// Moves the caret to a language server position (zero-based line, UTF-16 column).
    pub(crate) fn goto_lsp(&mut self, line: u32, character: u32, cx: &mut Context<Self>) {
        let line = usize::try_from(line).unwrap_or(usize::MAX);
        let last = self.document.buffer().len_lines().saturating_sub(1);
        let line = line.min(last);
        let column = crate::navigation::utf16_to_char_column(
            &self.line_text(line),
            usize::try_from(character).unwrap_or(usize::MAX),
        );
        self.goto(line + 1, Some(column + 1), cx);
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
        visual_column(&line, position.column, self.document.tab_width())
    }

    /// The status bar text of the line ending.
    pub(crate) fn line_ending_label(&self) -> &'static str {
        match self.document.buffer().line_ending() {
            phpr_editor::LineEnding::Lf => "LF",
            phpr_editor::LineEnding::CrLf => "CRLF",
            phpr_editor::LineEnding::Cr => "CR",
        }
    }

    /// The grammar for the file; a text without a file is taken for PHP.
    fn highlight_language(&self) -> Option<phpr_syntax::Language> {
        match &self.path {
            Some(path) => phpr_syntax::Language::from_path(path),
            None => Some(phpr_syntax::Language::Php),
        }
    }

    /// Starts the syntax worker for the current text, or notes why there is none. The text is
    /// shown as plain text until the first answer arrives.
    fn start_highlighting(&mut self) {
        if self.document.buffer().len_bytes() > self.highlight_limit {
            self.highlighting = Highlighting::TooLarge;
            return;
        }
        let Some(language) = self.highlight_language() else {
            self.highlighting = Highlighting::PlainText;
            return;
        };
        self.highlighting = match SyntaxWorker::spawn(language) {
            Ok(worker) => match worker.set_text(self.document.buffer().text()) {
                Ok(()) => Highlighting::Active(Box::new(SyntaxState {
                    worker,
                    revision: 1,
                    cache: LineCache::default(),
                    in_flight: false,
                    wanted: None,
                })),
                Err(err) => {
                    tracing::warn!(%err, "syntax worker stopped");
                    Highlighting::Unavailable
                }
            },
            Err(err) => {
                tracing::warn!(%err, "syntax highlighting unavailable");
                Highlighting::Unavailable
            }
        };
    }

    /// Feeds the changes since the last call to the syntax worker.
    fn sync_syntax(&mut self) {
        let changes = self.document.take_changes();
        if !changes.is_empty() {
            self.text_revision += 1;
        }
        for change in &changes {
            self.folds.apply_change(change);
        }
        self.lsp_changes.extend(changes.iter().cloned());
        let too_large = self.document.buffer().len_bytes() > self.highlight_limit;
        match &mut self.highlighting {
            Highlighting::Active(state) if !too_large => {
                for change in &changes {
                    state.cache.apply_change(change);
                    let sent = match change {
                        phpr_editor::TextChange::Replace {
                            start, end, text, ..
                        } => state.worker.edit(TextEdit {
                            start: *start,
                            end: *end,
                            new_text: text.clone(),
                        }),
                        phpr_editor::TextChange::Reset => {
                            // A reset is a new text; the revision continues from the worker's.
                            state.worker.set_text(self.document.buffer().text())
                        }
                    };
                    if sent.is_err() {
                        self.highlighting = Highlighting::Unavailable;
                        return;
                    }
                    state.revision += 1;
                }
                state.wanted = Some(self.visible_lines.clone());
            }
            Highlighting::Active(_) => self.highlighting = Highlighting::TooLarge,
            Highlighting::TooLarge if !too_large => self.start_highlighting(),
            _ => {}
        }
    }

    /// Asks the worker for the colors of the visible lines if they are not known yet.
    pub(crate) fn note_visible_lines(&mut self, lines: Range<usize>, cx: &mut Context<Self>) {
        self.visible_lines = lines.clone();
        if let Highlighting::Active(state) = &mut self.highlighting {
            if state.wanted.is_none() && !state.cache.contains_all(lines.clone()) {
                state.wanted = Some(lines);
            }
            if state.wanted.is_some() && !state.in_flight {
                self.request_highlights(cx);
            }
        }
    }

    /// Sends the pending request. The answer is applied when it arrives, if the text did not
    /// change in between.
    fn request_highlights(&mut self, cx: &mut Context<Self>) {
        let total = self.document.buffer().len_lines();
        let Highlighting::Active(state) = &mut self.highlighting else {
            return;
        };
        let Some(wanted) = state.wanted.take() else {
            return;
        };
        let first = wanted.start.saturating_sub(HIGHLIGHT_MARGIN).min(total);
        let last = (wanted.end + HIGHLIGHT_MARGIN).min(total);
        if first >= last {
            return;
        }
        let buffer = self.document.buffer();
        let start = buffer
            .line_start(first)
            .map_or(0, |offset| buffer.char_to_byte(offset));
        let end = if last < total {
            buffer
                .line_start(last)
                .map_or(0, |offset| buffer.char_to_byte(offset))
        } else {
            buffer.len_bytes()
        };
        let receiver = match state.worker.request_highlights(start..end) {
            Ok(receiver) => receiver,
            Err(err) => {
                tracing::warn!(%err, "syntax worker stopped");
                self.highlighting = Highlighting::Unavailable;
                return;
            }
        };
        let sent_revision = state.revision;
        state.in_flight = true;
        cx.spawn(async move |this, cx| {
            let answer = cx.background_spawn(async move { receiver.recv() }).await;
            this.update(cx, |this, cx| {
                this.apply_highlights(answer.ok(), sent_revision, first..last, cx);
            })
            .ok();
        })
        .detach();
    }

    fn apply_highlights(
        &mut self,
        answer: Option<Result<phpr_syntax::HighlightResponse, phpr_syntax::SyntaxError>>,
        sent_revision: u64,
        lines: Range<usize>,
        cx: &mut Context<Self>,
    ) {
        let buffer = self.document.buffer();
        let Highlighting::Active(state) = &mut self.highlighting else {
            return;
        };
        state.in_flight = false;
        match answer {
            Some(Ok(response)) if response.revision == sent_revision => {
                if state.revision == sent_revision {
                    let line_bytes = |line: usize| {
                        let start = buffer
                            .line_start(line)
                            .map_or(0, |offset| buffer.char_to_byte(offset));
                        let end = buffer
                            .line_range(line)
                            .map_or(start, |range| buffer.char_to_byte(range.end));
                        start..end
                    };
                    state.cache.fill(lines, line_bytes, &response.spans);
                    cx.notify();
                } else {
                    // The text changed meanwhile: ask again for what is on screen.
                    state.wanted = Some(self.visible_lines.clone());
                }
            }
            Some(Ok(response)) => {
                // The worker's text is not the one we think it is (it rejected an edit): start
                // over with a fresh worker.
                tracing::warn!(
                    expected = sent_revision,
                    got = response.revision,
                    "syntax worker out of sync; restarting it"
                );
                self.start_highlighting();
            }
            Some(Err(err)) => tracing::warn!(%err, "highlighting failed"),
            None => self.highlighting = Highlighting::Unavailable,
        }
        self.note_visible_lines(self.visible_lines.clone(), cx);
    }

    /// The text of the status bar's encoding widget.
    pub(crate) fn encoding_label(&self) -> String {
        self.encoding.display_name()
    }

    /// A note for the status bar: the most important thing the user should know about this file.
    pub(crate) fn status_notice(&self) -> Option<String> {
        if let Some(error) = &self.save_error {
            return Some(format!("Save failed: {error}"));
        }
        match self.disk_change {
            Some(DiskChange::Modified) => {
                return Some("File changed on disk: Ctrl+Alt+Y reloads it".to_owned());
            }
            Some(DiskChange::Deleted) => return Some("File deleted on disk".to_owned()),
            None => {}
        }
        if self.read_only {
            return Some("Read-only file".to_owned());
        }
        if self.lossy {
            return Some("Some bytes could not be decoded".to_owned());
        }
        match self.highlighting {
            Highlighting::Active(_) | Highlighting::PlainText => None,
            Highlighting::TooLarge => Some("Syntax highlighting off: file too large".to_owned()),
            Highlighting::Unavailable => Some("Syntax highlighting unavailable".to_owned()),
        }
    }

    /// Called after every change of the text.
    fn text_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_search();
        self.usage_highlights.clear();
        self.goal_column = None;
        self.extensions.clear();
        self.refresh_test_marks();
        self.sync_syntax();
        self.request_analysis(cx);
        self.request_changes(cx);
        self.remap_annotation(cx);
        self.note_visible_lines(self.visible_lines.clone(), cx);
        self.activity(cx);
        self.refresh_completion(cx);
        cx.emit(EditorViewEvent::TextEdited);
    }

    /// Called after every input: keeps the caret visible and restarts its blinking.
    fn activity(&mut self, cx: &mut Context<Self>) {
        self.caret_visible = true;
        self.last_activity = Instant::now();
        self.reveal_caret = true;
        self.reveal_folded_carets();
        self.update_braces();
        cx.emit(EditorViewEvent::CaretMoved);
        cx.notify();
    }

    fn report(&self, result: Result<(), EditError>) {
        if let Err(err) = result {
            tracing::error!(%err, "editor operation failed");
        }
    }

    fn line_height(&self) -> f32 {
        self.layout
            .map_or_else(|| self.text_line_height(), |l| l.line_height)
    }

    fn view_height(&self) -> f32 {
        self.layout
            .map_or(0.0, |layout| f32::from(layout.bounds.size.height))
    }

    fn scroll_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        let total = self.rows().len();
        let scroll = Scroll {
            top: self.scroll_top,
        }
        .scrolled(dy, total, self.line_height());
        self.scroll_top = scroll.top;
        let char_width = self.layout.map_or(8.0, |l| l.char_width);
        let longest = self.longest_visible_line();
        let max_left = (longest as f32 * char_width).max(0.0);
        let max_left = if self.rows().is_wrapped() {
            0.0
        } else {
            max_left
        };
        self.scroll_left = (self.scroll_left + dx).clamp(0.0, max_left);
        cx.notify();
    }

    /// The length in chars of the longest line in view.
    fn longest_visible_line(&self) -> usize {
        let total = self.rows().len();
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
        let scroll = if std::mem::take(&mut self.center_caret) {
            let middle = self.rows().row_of(position.line, position.column) as f32
                * layout.line_height
                - view_height / 2.0
                + layout.line_height / 2.0;
            Scroll {
                top: middle.max(0.0),
            }
            .scrolled(0.0, self.rows().len(), layout.line_height)
        } else {
            Scroll {
                top: self.scroll_top,
            }
            .revealing(
                self.rows().row_of(position.line, position.column),
                layout.line_height,
                view_height,
            )
        };
        self.scroll_top = scroll.top;
        let text_width = f32::from(layout.bounds.size.width) - layout.text_left;
        // Wrapped text never scrolls sideways.
        let caret_x = if self.rows().is_wrapped() {
            0.0
        } else {
            self.caret_visual_column() as f32 * layout.char_width
        };
        let margin = layout.char_width * 2.0;
        if caret_x < self.scroll_left {
            self.scroll_left = (caret_x - margin).max(0.0);
        } else if caret_x + layout.char_width > self.scroll_left + text_width - margin {
            self.scroll_left = caret_x + layout.char_width + margin - text_width;
        }
        self.reveal_caret = false;
    }

    /// Moves the caret to a 1-based line and column (as typed in `Go to File`: `Foo.php:12:5`) and
    /// shows it in the middle of the view. A line beyond the end goes to the last line.
    pub(crate) fn goto(&mut self, line: usize, column: Option<usize>, cx: &mut Context<Self>) {
        let last = self.document.buffer().len_lines().saturating_sub(1);
        let position = Position::new(
            line.saturating_sub(1).min(last),
            column.unwrap_or(1).saturating_sub(1),
        );
        let result = self.document.set_caret_at(position);
        self.report(result);
        self.goal_column = None;
        self.center_caret = true;
        self.activity(cx);
    }

    /// Applies the editor settings.
    pub(crate) fn set_appearance(&mut self, appearance: EditorSettings, cx: &mut Context<Self>) {
        self.appearance = appearance;
        // The measured line height is stale.
        self.layout = None;
        cx.notify();
    }

    pub(crate) fn appearance(&self) -> EditorSettings {
        self.appearance
    }

    /// The distance between two text lines.
    pub(crate) fn text_line_height(&self) -> f32 {
        let size = f32::from(self.appearance.font_size) / metrics::EDITOR_FONT_SIZE;
        let spacing = f32::from(self.appearance.line_spacing_percent) / 100.0;
        (metrics::EDITOR_LINE_HEIGHT * size * spacing).round()
    }

    pub(crate) fn indent_size(&self) -> usize {
        self.indent.indent_size
    }

    pub(crate) fn matched_braces(&self) -> Option<(usize, usize)> {
        self.braces
    }

    /// Sets the lines marked in the gutter.
    pub(crate) fn set_bookmarked_lines(&mut self, lines: Vec<usize>, cx: &mut Context<Self>) {
        if self.bookmarked != lines {
            self.bookmarked = lines;
            cx.notify();
        }
    }

    /// Sets the lines with a breakpoint.
    pub(crate) fn set_breakpoint_lines(&mut self, lines: Vec<usize>, cx: &mut Context<Self>) {
        if self.breakpoints != lines {
            self.breakpoints = lines;
            cx.notify();
        }
    }

    pub(crate) fn has_breakpoint(&self, line: usize) -> bool {
        self.breakpoints.contains(&line)
    }

    /// Finds the run icons of a test file again; any other file has none.
    fn refresh_test_marks(&mut self) {
        // A very large file is not scanned on every keystroke.
        const LIMIT: usize = 2_000_000;
        let marks = match self.path.as_deref() {
            Some(path) if is_test_file(path) && self.document.buffer().len_chars() <= LIMIT => {
                let text = self.document.buffer().text();
                let lines: Vec<&str> = text.lines().collect();
                test_marks(&lines)
            }
            _ => Vec::new(),
        };
        self.test_marks = marks;
    }

    /// The run icon on a line, if the line declares a test.
    pub(crate) fn test_mark_at(&self, line: usize) -> Option<&TestMark> {
        self.test_marks.iter().find(|mark| mark.line == line)
    }

    /// The run icons of the file.
    #[cfg(test)]
    pub(crate) fn test_marks(&self) -> &[TestMark] {
        &self.test_marks
    }

    /// Sets the line where the debugged script stands.
    pub(crate) fn set_execution_line(&mut self, line: Option<usize>, cx: &mut Context<Self>) {
        if self.execution_line != line {
            self.execution_line = line;
            cx.notify();
        }
    }

    pub(crate) fn execution_line(&self) -> Option<usize> {
        self.execution_line
    }

    pub(crate) fn is_bookmarked(&self, line: usize) -> bool {
        self.bookmarked.contains(&line)
    }

    /// The middle of the cell of a char offset in window coordinates, once painted.
    #[cfg(test)]
    pub(crate) fn point_of(&self, offset: usize) -> Option<Point<Pixels>> {
        let bounds = self.bounds_of_offset(offset)?;
        Some(point(bounds.origin.x + px(1.0), bounds.center().y))
    }

    /// The breakpoint area of the gutter at the line of a char offset, once painted.
    #[cfg(test)]
    pub(crate) fn gutter_point_of(&self, offset: usize) -> Option<Point<Pixels>> {
        let at = self.point_of(offset)?;
        Some(point(self.layout?.bounds.left() + px(6.0), at.y))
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
        let rows = self.rows();
        if rows.is_wrapped() {
            self.scroll_left = 0.0;
        }
        let total = rows.len();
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
        let row = (y / layout.line_height).floor().max(0.0) as usize;
        let span = self.rows().span(buffer, row);
        let x = f32::from(point.x - layout.bounds.left()) - layout.text_left + self.scroll_left;
        Some(self.position_in_row(span, x / layout.char_width))
    }

    // --- mouse ---

    /// The place in the text grid under the mouse; the column may be behind the line end.
    fn grid_point_at(&self, point: Point<Pixels>) -> Option<GridPoint> {
        let position = self.position_at(point)?;
        let layout = self.layout?;
        let x = f32::from(point.x - layout.bounds.left()) - layout.text_left + self.scroll_left;
        // In a wrapped row the grid column counts from the start of the line.
        let row = self.rows().row_of(position.line, position.column);
        let span = self.rows().span(self.document.buffer(), row);
        let skipped = visual_column(
            &self.line_text(position.line),
            span.start,
            self.document.tab_width(),
        );
        Some(GridPoint {
            line: position.line,
            column: skipped + (x / layout.char_width).round().max(0.0) as usize,
        })
    }

    /// Selects a rectangle and remembers it for dragging.
    fn start_column(
        &mut self,
        button: MouseButton,
        anchor: GridPoint,
        head: GridPoint,
        keep: Option<Selections>,
    ) {
        let result = self.document.select_column(anchor, head, keep.as_ref());
        self.report(result);
        self.selecting = Some(Drag::Column {
            button,
            anchor,
            keep,
        });
    }

    /// The mouse shortcuts of PhpStorm's default keymap, see `docs/parity/multiple-carets.md`.
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.close_completion(cx);
        let (Some(position), Some(point)) = (
            self.position_at(event.position),
            self.grid_point_at(event.position),
        ) else {
            return;
        };
        // A click on a mark of the error stripe goes there.
        if let Some(layout) = self.layout
            && event.button == MouseButton::Left
            && f32::from(layout.bounds.right() - event.position.x) <= element::STRIPE_WIDTH
        {
            let y = f32::from(event.position.y - layout.bounds.top());
            if let Some(line) = self.mark_line_at(y, f32::from(layout.bounds.size.height)) {
                self.goto(line + 1, None, cx);
                return;
            }
        }
        // A click on an annotation selects its commit in the log.
        if let Some(layout) = self.layout
            && event.button == MouseButton::Left
        {
            let x = f32::from(event.position.x - layout.bounds.left());
            let width = self.annotation_columns() as f32 * layout.char_width;
            if width > 0.0
                && x < width
                && let Some(blame) = self.blame_of(position.line).filter(|b| !b.is_uncommitted())
            {
                cx.emit(EditorViewEvent::CommitClicked(blame.commit));
                return;
            }
        }
        // A click in the breakpoint area at the left edge of the gutter.
        if let Some(layout) = self.layout
            && event.button == MouseButton::Left
            && event.click_count == 1
            && !event.modifiers.shift
            && f32::from(event.position.x - layout.bounds.left()) < element::BREAKPOINT_ZONE
        {
            // The run icon of a test opens its menu; with a breakpoint on the line the dot wins.
            if self.test_mark_at(position.line).is_some() && !self.has_breakpoint(position.line) {
                cx.emit(EditorViewEvent::TestMarkClicked {
                    line: position.line,
                    at: event.position,
                });
            } else {
                cx.emit(EditorViewEvent::ToggleBreakpoint(position.line));
            }
            return;
        }
        // A click on a change marker opens its popup.
        if let Some(layout) = self.layout
            && event.button == MouseButton::Left
        {
            let x = f32::from(event.position.x - layout.bounds.left());
            let gutter = layout.text_left - element::TEXT_LEFT_PADDING;
            if element::change_marker_zone(gutter).contains(&x)
                && let Some(hunk) = self.hunk_at(position.line)
            {
                self.toggle_change_popup(hunk, cx);
                return;
            }
        }
        // The fold marks are at the right edge of the gutter.
        if let Some(layout) = self.layout {
            let x = f32::from(event.position.x - layout.bounds.left());
            let mark = layout.text_left - element::FOLD_MARK_OFFSET;
            if (mark..layout.text_left).contains(&x)
                && (self.folds.is_folded(position.line) || self.region_at(position.line).is_some())
            {
                self.toggle_fold(position.line, cx);
                return;
            }
        }
        let button = event.button;
        let modifiers = event.modifiers;
        let middle = button == MouseButton::Middle;
        // Ctrl+click (Cmd+click on macOS) navigates without moving the caret.
        if !middle
            && modifiers.secondary(cx)
            && !modifiers.shift
            && !modifiers.alt
            && event.click_count == 1
        {
            cx.emit(EditorViewEvent::GotoDeclarationAt(position));
            return;
        }
        if modifiers.alt && modifiers.shift && !modifiers.control {
            if middle {
                // A rectangle from the caret to here.
                let caret = self.caret_position();
                let anchor = GridPoint {
                    line: caret.line,
                    column: self.caret_visual_column(),
                };
                self.start_column(button, anchor, point, None);
            } else if let Ok(offset) = self.document.buffer().position_to_offset(position) {
                self.document.toggle_caret_at(offset);
                self.selecting = None;
            }
        } else if modifiers.alt && modifiers.control && modifiers.shift {
            let keep = self.document.selections().clone();
            self.start_column(button, point, point, Some(keep));
        } else if middle || modifiers.alt || (self.column_mode && !modifiers.shift) {
            self.start_column(button, point, point, None);
        } else {
            let result = if modifiers.shift {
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
            self.selecting = Some(Drag::Stream(button));
        }
        self.goal_column = None;
        self.marked = None;
        self.activity(cx);
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.selecting.clone() else {
            return;
        };
        if event.pressed_button != Some(drag.button()) {
            self.selecting = None;
            return;
        }
        let result = match drag {
            Drag::Stream(_) => match self.position_at(event.position) {
                Some(position) => self.document.extend_primary_to(position),
                None => return,
            },
            Drag::Column { anchor, keep, .. } => match self.grid_point_at(event.position) {
                Some(head) => self.document.select_column(anchor, head, keep.as_ref()),
                None => return,
            },
        };
        self.report(result);
        self.activity(cx);
    }

    fn mouse_up(&mut self) {
        self.selecting = None;
    }

    pub(crate) fn scroll_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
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
        if self.image.is_some() {
            return self.perform_image(action, cx);
        }
        if self.binary {
            return false;
        }
        if self.completion_action(action, cx) {
            return true;
        }
        match action {
            "Vcs.RollbackChangedLines" => {
                self.rollback_at_caret(cx);
                return true;
            }
            "VcsShowNextChangeMarker" | "VcsShowPrevChangeMarker" => {
                self.show_neighbor_change(action == "VcsShowNextChangeMarker", cx);
                return true;
            }
            _ => {}
        }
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
            self.close_completion(cx);
            if !self.move_by_rows(movement, extend) {
                let result = self
                    .document
                    .move_selections(movement, extend, &mut self.goal_column);
                self.report(result);
                let forward = matches!(
                    movement,
                    Down | PageDown(_) | Right | WordRight | DocumentEnd
                );
                self.skip_folds(forward, extend);
            }
            self.marked = None;
            self.activity(cx);
            return true;
        }
        if self.read_only && is_editing_action(action) {
            self.save_error = None;
            self.activity(cx);
            return true;
        }
        match action {
            "CollapseRegion" => self.collapse_region(cx),
            "ExpandRegion" => self.expand_region(cx),
            "CollapseAllRegions" => self.collapse_all(cx),
            "ExpandAllRegions" => self.expand_all(cx),
            "EditorSelectWord" => self.extend_selection(cx),
            "EditorUnSelectWord" => self.shrink_selection(cx),
            "CodeCompletion" => {
                cx.emit(EditorViewEvent::CompletionRequested { explicit: true });
            }
            "EditorBackSpace" => {
                let result = match self.language() {
                    Some(language) => self.document.smart_backspace(language, self.indent),
                    None => self.document.delete_backward(),
                };
                self.edited(result, cx);
            }
            "$Delete" => {
                let result = self.document.delete_forward();
                self.edited(result, cx);
            }
            "EditorEnter" => {
                // Unknown file types keep the indentation, like the rules of `#` languages.
                let language = self.language().unwrap_or(CommentLanguage::Hash);
                let tags = |code: &str| {
                    // Parsed right here, so only up to a size that takes no noticeable time.
                    (language == CommentLanguage::Php && code.len() <= STATEMENT_PARSE_LIMIT)
                        .then(|| phpdoc_tags(code))
                        .flatten()
                };
                let result = self
                    .document
                    .smart_enter_with_tags(language, self.indent, tags);
                self.edited(result, cx);
            }
            "EditorTab" | "EditorIndentSelection" => {
                let result = self.document.tab(self.indent);
                self.edited(result, cx);
            }
            "EditorUnindentSelection" => {
                let result = self.document.unindent_lines(self.indent);
                self.edited(result, cx);
            }
            "EditorDeleteLine" => self.delete_line(cx),
            "EditorDuplicate" => {
                let result = self.document.duplicate();
                self.edited(result, cx);
            }
            "MoveLineUp" | "MoveLineDown" => {
                let result = self.document.move_lines(action == "MoveLineDown");
                self.edited(result, cx);
            }
            "MoveStatementUp" | "MoveStatementDown" => {
                let result = self.move_statement(action == "MoveStatementDown");
                self.edited(result, cx);
            }
            "EditorJoinLines" => {
                let result = self.document.join_lines();
                self.edited(result, cx);
            }
            "EditorSplitLine" => {
                let result = self.document.split_line();
                self.edited(result, cx);
            }
            "EditorStartNewLine" => {
                let result = self.document.start_new_line(&self.indent.unit());
                self.edited(result, cx);
            }
            "CommentByLineComment" | "CommentByBlockComment" => {
                if let Some(language) = self.language() {
                    let result = if action == "CommentByLineComment" {
                        self.document.toggle_line_comment(language)
                    } else {
                        self.document.toggle_block_comment(language)
                    };
                    self.edited(result, cx);
                }
            }
            "EditorToggleCase" => {
                let result = self.document.toggle_case();
                self.edited(result, cx);
            }
            "$Undo" => {
                let result = self.document.undo().map(|_| ());
                self.edited(result, cx);
            }
            "$Redo" => {
                let result = self.document.redo().map(|_| ());
                self.edited(result, cx);
            }
            "SelectNextOccurrence" => {
                let result = self.document.select_next_occurrence();
                self.report(result);
                self.activity(cx);
            }
            "UnselectPreviousOccurrence" => {
                self.document.unselect_occurrence();
                self.activity(cx);
            }
            "SelectAllOccurrences" => {
                let result = self.document.select_all_occurrences();
                self.report(result);
                self.activity(cx);
            }
            "EditorAddCaretPerSelectedLine" => {
                let result = self.document.add_carets_to_line_ends();
                self.report(result);
                self.activity(cx);
            }
            "EditorToggleColumnMode" => {
                self.column_mode = !self.column_mode;
                self.activity(cx);
            }
            "$SelectAll" => {
                self.document.select_all();
                self.activity(cx);
            }
            "$Copy" => self.copy(cx, false),
            "$Cut" => self.copy(cx, true),
            // PHPR pastes plain text only, so both are the same.
            "$Paste" | "EditorPasteSimple" => self.paste(cx),
            "SaveAll" => self.save(cx),
            "Synchronize" => self.reload(cx),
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

    /// `Extend Selection` (Ctrl+W), without the syntax tree.
    fn extend_selection(&mut self, cx: &mut Context<Self>) {
        let before = self.document.selections().clone();
        let items = before
            .iter()
            .map(|&selection| match self.document.extended(selection) {
                Ok(Some(larger)) => larger,
                _ => selection,
            })
            .collect();
        let after = Selections::new(items, before.primary_index());
        if after != before {
            self.document.set_selections(after.clone());
            self.extensions.push((before, after));
        }
        self.activity(cx);
    }

    /// `Shrink Selection` (Ctrl+Shift+W): back through the extensions, as long as nothing else
    /// changed the selection in between.
    fn shrink_selection(&mut self, cx: &mut Context<Self>) {
        match self.extensions.pop() {
            Some((before, after)) if after == *self.document.selections() => {
                self.document.set_selections(before);
            }
            _ => self.extensions.clear(),
        }
        self.activity(cx);
    }

    fn edited(&mut self, result: Result<impl Sized, EditError>, cx: &mut Context<Self>) {
        if let Err(err) = result {
            tracing::error!(%err, "editor operation failed");
            return;
        }
        self.marked = None;
        self.text_changed(cx);
    }

    fn page_lines(&self) -> usize {
        let lines = (self.view_height() / self.line_height()).floor() as usize;
        lines.saturating_sub(1).max(1)
    }

    fn delete_line(&mut self, cx: &mut Context<Self>) {
        let result = self.document.delete_lines();
        self.edited(result, cx);
    }

    /// The language for typing and comments; a text without a file is taken for PHP.
    fn language(&self) -> Option<CommentLanguage> {
        match &self.path {
            Some(path) => CommentLanguage::from_extension(path.extension()?.to_str()?),
            None => Some(CommentLanguage::Php),
        }
    }

    /// `Move Statement`: past the neighbor statement in PHP, else like `Move Line`.
    fn move_statement(&mut self, down: bool) -> Result<(), EditError> {
        let buffer = self.document.buffer();
        // The file is parsed right here, so only up to a size that takes no noticeable time.
        if self.language() == Some(CommentLanguage::Php)
            && buffer.len_bytes() <= STATEMENT_PARSE_LIMIT
        {
            let lines = self.document.primary_lines()?;
            match statement_move(&buffer.text(), lines.first, lines.last, down) {
                StatementMove::Swap { upper, lower } => {
                    let block = |(first, last)| LineBlock { first, last };
                    return self.document.swap_line_blocks(block(upper), block(lower));
                }
                StatementMove::Blocked => return Ok(()),
                StatementMove::NotAStatement => {}
            }
        }
        self.document.move_lines(down)
    }

    /// The text to copy: the selections joined by line breaks; without a selection the whole line.
    fn copy_text(&self) -> String {
        let buffer = self.document.buffer();
        if !self.document.selections().has_selection() {
            // The lines of all carets, each once.
            let mut lines: Vec<usize> = self
                .document
                .selections()
                .iter()
                .filter_map(|s| buffer.offset_to_position(s.head).ok())
                .map(|p| p.line)
                .collect();
            lines.dedup();
            return lines
                .into_iter()
                .filter_map(|line| buffer.line_text(line).ok())
                .map(|text| format!("{text}{}", buffer.line_ending().as_str()))
                .collect();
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
        let entry = ClipEntry {
            text: self.copy_text(),
            lines: !self.document.selections().has_selection(),
        };
        crate::clipboard::write(entry, cx);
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
        if let Some(entry) = crate::clipboard::read(cx) {
            self.paste_entry(&entry, cx);
        }
    }

    /// Pastes a copied text; whole lines go above the caret line.
    pub(crate) fn paste_entry(&mut self, entry: &ClipEntry, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let result = if entry.lines {
            self.document.paste_lines(&entry.text)
        } else {
            self.document.paste(&entry.text)
        };
        self.edited(result, cx);
    }

    /// The text selected in the editor (the first selection), for prefilling dialogs. Only a
    /// single-line selection counts.
    pub(crate) fn selected_text(&self) -> Option<String> {
        let selection = self.document.selections().primary();
        let text = self.document.buffer().slice(selection.range()).ok()?;
        (!text.is_empty() && !text.contains(['\n', '\r']) && text.chars().count() < 200)
            .then_some(text)
    }

    /// Replaces every match of `query` as one undo step. Returns how many were replaced.
    pub(crate) fn replace_matches(
        &mut self,
        query: &CompiledQuery,
        replacement: &str,
        cx: &mut Context<Self>,
    ) -> usize {
        if self.read_only {
            return 0;
        }
        let text = self.document.buffer().text();
        let found = query.replacements(&text, replacement);
        if found.is_empty() {
            return 0;
        }
        let buffer = self.document.buffer();
        let edits: Vec<(Range<usize>, String)> = found
            .into_iter()
            .map(|(range, text)| {
                (
                    buffer.byte_to_char(range.start)..buffer.byte_to_char(range.end),
                    text,
                )
            })
            .collect();
        let count = edits.len();
        let result = self.document.replace_ranges(edits);
        self.edited(result, cx);
        count
    }

    /// Whether the file changed on disk while the document has unsaved changes.
    pub(crate) fn has_conflict(&self) -> bool {
        self.disk_change == Some(DiskChange::Modified) && self.document.is_modified()
    }

    /// Saves unless that would overwrite changes made on disk: automatic saves (focus loss, closing
    /// a tab) never replace a newer file silently, only an explicit save does.
    pub(crate) fn autosave(&mut self, cx: &mut Context<Self>) {
        if self.has_conflict() {
            tracing::warn!("not saving automatically: the file changed on disk");
            return;
        }
        self.save(cx);
    }

    /// Saves the file in its encoding. Writing runs on a background thread.
    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        if self.busy || (!self.document.is_modified() && self.disk_change.is_none()) {
            return;
        }
        if self.read_only {
            self.save_error = Some("the file is read-only".to_owned());
            cx.notify();
            return;
        }
        let text = self.document.buffer().text();
        let save_point = self.document.save_point();
        let encoding = self.encoding;
        self.busy = true;
        self.save_error = None;
        cx.spawn(async move |this, cx| {
            let target = path.clone();
            let result = cx
                .background_spawn(async move { write_file(&target, &text, encoding) })
                .await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(stamp) => {
                        tracing::info!(path = %path.display(), "saved");
                        this.stamp = stamp;
                        this.disk_change = None;
                        this.lossy = false;
                        // Only what was written is saved: edits made meanwhile stay modified.
                        this.document.mark_saved_at(save_point);
                        cx.emit(EditorViewEvent::Saved);
                    }
                    Err(err) => {
                        tracing::error!(%err, "saving failed");
                        this.save_error = Some(err.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Saves on the calling thread (used when the application exits, where a background task would
    /// not finish).
    pub(crate) fn save_now(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        if self.read_only || !self.document.is_modified() {
            return;
        }
        if self.has_conflict() {
            tracing::warn!(path = %path.display(), "unsaved changes are lost: the file changed on disk");
            return;
        }
        let text = self.document.buffer().text();
        match write_file(path, &text, self.encoding) {
            Ok(stamp) => {
                self.stamp = stamp;
                self.document.mark_saved();
            }
            Err(err) => tracing::error!(%err, "saving on exit failed"),
        }
    }

    /// Applies changes made to the same file in another view: the text is the same afterwards,
    /// the carets stay where they were in the text, and the view counts as saved (the view that
    /// was edited writes the file). Returns whether the text has the length `expected` (bytes)
    /// now; if not, the views differ and [`Self::replace_all_text`] is needed.
    pub(crate) fn apply_remote_changes(
        &mut self,
        changes: &[phpr_editor::TextChange],
        expected: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        for change in changes {
            let phpr_editor::TextChange::Replace {
                start, end, text, ..
            } = change
            else {
                return false;
            };
            let buffer = self.document.buffer();
            if start > end || *end > buffer.len_bytes() {
                return false;
            }
            let (from, to) = (buffer.byte_to_char(*start), buffer.byte_to_char(*end));
            let inserted = text.chars().count();
            // Offsets after the change keep their place in the text.
            let moved = |offset: usize| {
                if offset <= from {
                    offset
                } else if offset >= to {
                    offset + inserted - (to - from)
                } else {
                    from + inserted
                }
            };
            let selections = self.document.selections().clone();
            let mapped: Vec<_> = selections
                .iter()
                .map(|selection| {
                    phpr_editor::Selection::new(moved(selection.anchor), moved(selection.head))
                })
                .collect();
            let primary = selections.primary_index();
            let result = self.document.replace_ranges(vec![(from..to, text.clone())]);
            self.document
                .set_selections(phpr_editor::Selections::new(mapped, primary));
            self.edited(result, cx);
        }
        self.finish_remote_change();
        self.document.buffer().len_bytes() == expected
    }

    /// Takes over the text of another view of the file, as a whole.
    pub(crate) fn replace_all_text(&mut self, text: String, cx: &mut Context<Self>) {
        let selections = self.document.selections().clone();
        let length = self.document.buffer().len_chars();
        let result = self.document.replace_ranges(vec![(0..length, text)]);
        self.document.set_selections(selections);
        self.edited(result, cx);
        self.finish_remote_change();
    }

    /// What every change made in another view has in common: the language server is told by the
    /// view that was edited, the view does not jump to its caret, and it counts as saved.
    fn finish_remote_change(&mut self) {
        self.lsp_changes.clear();
        self.reveal_caret = false;
        self.document.mark_saved();
    }

    /// Replaces the text with the file's current content. The replacement is an undo step, so a
    /// reload over unsaved changes can be undone.
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        if self.image.is_some() {
            self.refresh_image(cx);
            return;
        }
        if self.binary {
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        if self.busy {
            self.reload_again = true;
            return;
        }
        self.busy = true;
        cx.spawn(async move |this, cx| {
            let target = path.clone();
            let result = cx.background_spawn(async move { read_file(&target) }).await;
            this.update(cx, |this, cx| {
                this.busy = false;
                // What was read may be older than the change that asked again.
                let again = std::mem::take(&mut this.reload_again);
                match result {
                    Ok(file) => this.apply_loaded(file, cx),
                    Err(err) => {
                        tracing::error!(%err, "reloading failed");
                        this.disk_change = Some(DiskChange::Deleted);
                        cx.notify();
                    }
                }
                if again {
                    this.reload(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn apply_loaded(&mut self, file: LoadedFile, cx: &mut Context<Self>) {
        self.encoding = file.encoding;
        self.read_only = file.read_only;
        self.stamp = file.stamp;
        self.lossy = file.lossy;
        self.disk_change = None;
        self.save_error = None;
        if self.document.buffer().text() != file.text {
            let selections = self.document.selections().clone();
            let length = self.document.buffer().len_chars();
            let result = self.document.replace_ranges(vec![(0..length, file.text)]);
            self.document.set_selections(selections);
            self.edited(result, cx);
        }
        self.document.mark_saved();
        cx.notify();
    }

    /// Checks once a second whether the file changed on disk. An unmodified document follows the
    /// file; one with unsaved changes only shows a notice.
    fn start_watching_disk(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(DISK_CHECK_INTERVAL).await;
                let alive = this.update(cx, |this, cx| this.check_disk(cx)).is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    fn check_disk(&mut self, cx: &mut Context<Self>) {
        let Some(path) = &self.path else {
            return;
        };
        if self.scratch || self.busy || self.disk_change.is_some() {
            return;
        }
        let now = FileStamp::of(path);
        if now == self.stamp {
            return;
        }
        // The viewer shows the new file, or says that it is gone.
        if self.image.is_some() {
            self.stamp = now;
            self.refresh_image(cx);
            return;
        }
        // Its bytes are never read into the text.
        if self.binary {
            self.stamp = now;
            return;
        }
        match now {
            None => {
                self.disk_change = Some(DiskChange::Deleted);
                cx.notify();
            }
            Some(_) if self.document.is_modified() => {
                self.disk_change = Some(DiskChange::Modified);
                cx.notify();
            }
            Some(_) => self.reload(cx),
        }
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
        let (row, column) = self.row_and_column(position);
        let x = layout.text_left + column as f32 * layout.char_width - self.scroll_left;
        let y =
            metrics::EDITOR_TEXT_TOP_PADDING + row as f32 * layout.line_height - self.scroll_top;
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

    /// The syntax colors of a line as byte ranges relative to the line start (empty while the
    /// worker has not answered for this line).
    pub(crate) fn line_highlights(
        &self,
        line: usize,
    ) -> Vec<(Range<usize>, phpr_syntax::TextStyle)> {
        let Highlighting::Active(state) = &self.highlighting else {
            return Vec::new();
        };
        state
            .cache
            .get(line)
            .map(|spans| {
                spans
                    .iter()
                    .map(|(range, group)| (range.clone(), self.syntax_theme.style(*group)))
                    .collect()
            })
            .unwrap_or_default()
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
        if self.read_only {
            return;
        }
        let target = range
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked.clone());
        // One character at the caret is typing; everything else replaces text as it is.
        let selection = self.document.selections().primary().range();
        let mut chars = text.chars();
        let typed = match (chars.next(), chars.next()) {
            (Some(c), None) if self.marked.is_none() => Some(c),
            _ => None,
        }
        .filter(|_| target.as_ref().is_none_or(|range| *range == selection));
        let result = match (typed, self.language(), target) {
            (Some(c), Some(language), _) => self.document.type_char(c, language),
            (_, _, Some(range)) => self.document.replace_ranges(vec![(range, text.to_owned())]),
            (_, _, None) => self.document.insert_text(text),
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
        if self.read_only {
            return;
        }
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.image.is_some() {
            return self.image_view(window, cx);
        }
        if self.binary {
            return self.binary_view();
        }
        let change_popup = self.change_popup(cx);
        let this: Entity<EditorView> = cx.entity();
        let popup = self.completion_popup(window, cx);
        let accessible = self.accessibility_snapshot();
        let name = self.file_name();
        div()
            .id("editor")
            .size_full()
            .flex_1()
            .min_w(px(0.0))
            .track_focus(&self.focus)
            .key_context(KEY_CONTEXT)
            .role(Role::MultilineTextInput)
            .aria_label(format!("Editor for {name}"))
            .a11y_synthetic_children(move |builder| accessible.publish(builder))
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.mouse_down(event, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.mouse_down(event, window, cx);
                }),
            )
            .on_hover(cx.listener(|this, hovered: &bool, _window, cx| {
                if !*hovered {
                    this.hover_left(cx);
                    this.problem_hover_left(cx);
                    this.doc_hover_left(cx);
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                this.hover_move(event, cx);
                if event.pressed_button.is_none() {
                    this.problem_hover_move(event, cx);
                    this.doc_hover_move(event, cx);
                }
                this.mouse_move(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _event: &MouseUpEvent, _window, _cx| this.mouse_up()),
            )
            .on_mouse_up_out(
                MouseButton::Middle,
                cx.listener(|this, _event: &MouseUpEvent, _window, _cx| this.mouse_up()),
            )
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
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if event.keystroke.key != "escape" || event.keystroke.modifiers.modified() {
                    return;
                }
                if this.completion.is_some() {
                    this.close_completion(cx);
                    cx.stop_propagation();
                } else if this.doc_hover.popup_open {
                    cx.emit(EditorViewEvent::DocDismissed);
                    cx.stop_propagation();
                } else if this.close_change_popup(cx) || this.clear_usage_highlights(cx) {
                    cx.stop_propagation();
                } else if this.document.escape() {
                    this.activity(cx);
                    cx.stop_propagation();
                }
            }))
            .child(EditorElement::new(this))
            .children(popup)
            .children(change_popup)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn editing_actions_are_the_ones_that_change_text() {
        assert!(is_editing_action("$Paste"));
        assert!(is_editing_action("EditorEnter"));
        assert!(!is_editing_action("EditorLeft"));
        assert!(!is_editing_action("$Copy"));
        assert!(!is_editing_action("SaveAll"));
    }
}
