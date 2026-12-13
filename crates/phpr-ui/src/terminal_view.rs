//! The content of the Terminal tool window: draws a `phpr-terminal` session and sends it input.

use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::gpui::{
    self, App, AppContext as _, Bounds, ClipboardItem, Context, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, Font, FontStyle, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, Pixels, Point, Render, ScrollEvent, SharedString, Styled,
    TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, canvas, div, fill, outline, point,
    px, size,
};
use phpr_terminal::{
    Cell, CellColor, Key, Launch, Screen, Session, Shell, default_shell, encode_key, shell_for,
};

use crate::theme::{Color, Theme};

/// The key context of the terminal.
pub(crate) const KEY_CONTEXT: &str = "Terminal";

/// How often new output is looked for.
const FRAME: Duration = Duration::from_millis(16);

const FONT_SIZE: f32 = 13.0;
const LINE_HEIGHT: f32 = 17.0;
const PADDING: f32 = 6.0;
/// Lines scrolled per notch of the mouse wheel.
const WHEEL_LINES: f32 = 3.0;

/// What the terminal tells the window.
pub(crate) enum TerminalEvent {
    /// The shell has ended on its own (`exit`).
    Exited,
    /// A right click: the window shows the context menu at this position.
    ContextMenu(Point<Pixels>),
}

/// Where the cells were drawn last, to find the cell under the mouse.
#[derive(Debug, Clone, Copy)]
struct Grid {
    origin: Point<Pixels>,
    cell_width: f32,
    columns: usize,
    lines: usize,
}

impl Grid {
    fn cell_at(&self, position: Point<Pixels>) -> (usize, usize) {
        let x = f32::from(position.x - self.origin.x).max(0.0);
        let y = f32::from(position.y - self.origin.y).max(0.0);
        (
            ((y / LINE_HEIGHT) as usize).min(self.lines.saturating_sub(1)),
            ((x / self.cell_width) as usize).min(self.columns.saturating_sub(1)),
        )
    }
}

/// Keys that stay IDE shortcuts while the terminal has the focus; everything else is the shell's.
pub(crate) fn keeps_ide_shortcut(key: &Keystroke) -> bool {
    let m = key.modifiers;
    let only = |control: bool, alt: bool, shift: bool| {
        m.control == control && m.alt == alt && m.shift == shift && !m.platform
    };
    match key.key.as_str() {
        "f12" => only(false, true, false) || only(true, false, true),
        "escape" => only(false, false, true),
        digit if digit.len() == 1 && digit.chars().all(|c| c.is_ascii_digit()) => {
            only(false, true, false)
        }
        _ => false,
    }
}

/// The state of the Terminal tool window.
pub(crate) struct TerminalView {
    theme: Theme,
    focus: FocusHandle,
    session: Option<Session>,
    /// Why there is no session.
    error: Option<String>,
    /// A shell is being started.
    starting: bool,
    /// Grows when the session is replaced or closed, so that late answers are dropped.
    generation: u64,
    directory: Option<PathBuf>,
    grid: Option<Grid>,
    selecting: bool,
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TerminalView {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Self>) -> TerminalView {
        TerminalView {
            theme,
            focus: cx.focus_handle(),
            session: None,
            error: None,
            starting: false,
            generation: 0,
            directory: None,
            grid: None,
            selecting: false,
        }
    }

    /// Starts the shell in `directory` unless one runs already.
    pub(crate) fn open(
        &mut self,
        directory: PathBuf,
        launch: Option<Launch>,
        configured: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.session.is_some() || self.starting || self.error.is_some() {
            return;
        }
        self.starting = true;
        self.directory = Some(directory.clone());
        let generation = self.generation;
        let (columns, lines) = self.grid.map_or((80, 24), |g| (g.columns, g.lines));
        cx.spawn(async move |this, cx| {
            let started = cx
                .background_spawn(async move {
                    let shell: Shell = match &launch {
                        Some(launch) => shell_for(launch, &directory),
                        None => default_shell(configured.as_deref(), &directory, |name| {
                            std::env::var(name).ok()
                        }),
                    };
                    Session::start(&shell, columns, lines)
                })
                .await;
            let running = this
                .update(cx, |this, cx| {
                    if this.generation != generation {
                        return false;
                    }
                    this.starting = false;
                    match started {
                        Ok(session) => this.session = Some(session),
                        Err(err) => {
                            tracing::error!(%err, "failed to start the terminal");
                            this.error = Some(err.to_string());
                        }
                    }
                    cx.notify();
                    this.session.is_some()
                })
                .unwrap_or(false);
            if !running {
                return;
            }
            let mut seen = 0;
            loop {
                cx.background_executor().timer(FRAME).await;
                let go_on = this
                    .update(cx, |this, cx| {
                        let Some(session) = &this.session else {
                            return false;
                        };
                        if this.generation != generation {
                            return false;
                        }
                        if session.has_exited() {
                            this.close(cx);
                            cx.emit(TerminalEvent::Exited);
                            return false;
                        }
                        let revision = session.revision();
                        if revision != seen {
                            seen = revision;
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !go_on {
                    break;
                }
            }
        })
        .detach();
    }

    /// Ends the shell and forgets the screen.
    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.session = None;
        self.error = None;
        self.starting = false;
        self.directory = None;
        cx.notify();
    }

    /// The directory the shell was started in.
    #[cfg(test)]
    pub(crate) fn directory(&self) -> Option<&std::path::Path> {
        self.directory.as_deref()
    }

    /// How many lines the view is scrolled up into the history.
    #[cfg(test)]
    pub(crate) fn scrolled(&self) -> usize {
        self.session
            .as_ref()
            .map_or(0, |session| session.screen().scrolled)
    }

    /// The visible lines.
    #[cfg(test)]
    pub(crate) fn text(&self) -> Vec<String> {
        self.session
            .as_ref()
            .map(|session| session.screen().text())
            .unwrap_or_default()
    }

    /// Handles a key press; `false` leaves it to the text input or the IDE.
    fn key_down(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        if keeps_ide_shortcut(key) {
            return false;
        }
        let Some(session) = &self.session else {
            return false;
        };
        let m = key.modifiers;
        let selected = session.selected_text();
        match key.key.as_str() {
            // Ctrl+C copies a selection, without one it interrupts the program.
            "c" if m.control && !m.alt && (selected.is_some() || m.shift) => {
                self.copy_selection(cx);
                return true;
            }
            // `Terminal.CopySelectedText` has `Ctrl+Insert` as its second shortcut.
            "insert" if m.control && !m.shift && !m.alt => {
                self.copy_selection(cx);
                return true;
            }
            "v" if m.control && !m.alt => {
                self.paste_clipboard(cx);
                return true;
            }
            "insert" if m.shift && !m.control => {
                self.paste_clipboard(cx);
                return true;
            }
            "pageup" | "pagedown" if m.shift => {
                self.scroll_page(key.key == "pageup", cx);
                return true;
            }
            // `Terminal.LineUp` and `Terminal.LineDown`.
            "up" | "down" if m.control && !m.shift && !m.alt => {
                self.scroll_line(key.key == "up", cx);
                return true;
            }
            _ => {}
        }
        // Characters come through the text input, which knows the keyboard layout, AltGr and
        // dead keys. Windows reports AltGr as Control and Alt.
        let printable = key.key == "space" || key.key.chars().count() == 1;
        let alt_gr = m.control && m.alt && key.key_char.is_some();
        if printable && (alt_gr || (!m.control && !m.alt && !m.platform)) {
            return false;
        }
        if m.platform {
            return false;
        }
        let name_is_text = (key.key.chars().count() == 1).then_some(key.key.as_str());
        let encoded = encode_key(
            &Key {
                name: &key.key,
                text: name_is_text,
                control: m.control,
                alt: m.alt,
                shift: m.shift,
            },
            session.application_cursor(),
        );
        match encoded {
            Some(bytes) => {
                session.send(&bytes);
                cx.notify();
                true
            }
            None => false,
        }
    }

    /// Whether text is selected, which `Copy` needs.
    pub(crate) fn has_selection(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.selected_text().is_some())
    }

    /// `Terminal.CopySelectedText`: puts the selection on the clipboard and drops it.
    pub(crate) fn copy_selection(&self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session
            && let Some(text) = session.selected_text()
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            session.clear_selection();
            cx.notify();
        }
    }

    /// `Terminal.SelectAll`: the scrollback and the screen.
    pub(crate) fn select_all(&self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            session.select_all();
            cx.notify();
        }
    }

    /// `Terminal.ClearBuffer`: empties the scrollback and the screen, the prompt is drawn again.
    pub(crate) fn clear_buffer(&self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            session.clear_buffer();
            cx.notify();
        }
    }

    /// `Terminal.PageUp` and `Terminal.PageDown`.
    pub(crate) fn scroll_page(&self, up: bool, cx: &mut Context<Self>) {
        let page = self.grid.map_or(24, |g| g.lines) as i32;
        self.scroll_by(if up { page } else { -page }, cx);
    }

    /// `Terminal.LineUp` and `Terminal.LineDown`.
    pub(crate) fn scroll_line(&self, up: bool, cx: &mut Context<Self>) {
        self.scroll_by(if up { 1 } else { -1 }, cx);
    }

    fn scroll_by(&self, lines: i32, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            session.scroll(lines);
            cx.notify();
        }
    }

    /// `Terminal.Paste`.
    pub(crate) fn paste_clipboard(&self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        if let (Some(session), Some(text)) = (&self.session, text) {
            session.paste(&text);
            cx.notify();
        }
    }

    fn mouse_down(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let (Some(session), Some(grid)) = (&self.session, self.grid) {
            let (line, column) = grid.cell_at(position);
            session.start_selection(line, column);
            self.selecting = true;
            cx.notify();
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
        }
        if self.selecting
            && let (Some(session), Some(grid)) = (&self.session, self.grid)
        {
            let (line, column) = grid.cell_at(event.position);
            session.extend_selection(line, column);
            cx.notify();
        }
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            let delta = f32::from(event.delta.pixel_delta(px(LINE_HEIGHT)).y);
            let notches = delta / LINE_HEIGHT;
            let lines = (notches * WHEEL_LINES / 3.0).round() as i32;
            session.scroll(lines);
            cx.notify();
        }
    }

    /// Takes over the size of the drawing area and returns what to draw.
    fn layout(&mut self, bounds: Bounds<Pixels>, cell_width: f32) -> Option<Screen> {
        let width = (f32::from(bounds.size.width) - 2.0 * PADDING).max(0.0);
        let height = (f32::from(bounds.size.height) - PADDING).max(0.0);
        let grid = Grid {
            origin: point(bounds.left() + px(PADDING), bounds.top() + px(PADDING)),
            cell_width,
            columns: ((width / cell_width) as usize).max(2),
            lines: ((height / LINE_HEIGHT) as usize).max(1),
        };
        self.grid = Some(grid);
        let session = self.session.as_ref()?;
        session.resize(grid.columns, grid.lines);
        Some(session.screen())
    }

    fn palette(&self, color: CellColor, default: Color) -> Color {
        match color {
            CellColor::Default => default,
            CellColor::Rgb(r, g, b) => Color { r, g, b, a: 255 },
            CellColor::Indexed(index) => match index {
                0..=15 => self.theme.terminal.ansi[usize::from(index)],
                // The 6x6x6 color cube and the gray ramp of the 256 color palette.
                16..=231 => {
                    let step = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                    let n = index - 16;
                    Color {
                        r: step(n / 36),
                        g: step(n / 6 % 6),
                        b: step(n % 6),
                        a: 255,
                    }
                }
                _ => {
                    let gray = 8 + (index - 232) * 10;
                    Color {
                        r: gray,
                        g: gray,
                        b: gray,
                        a: 255,
                    }
                }
            },
        }
    }

    /// Text and background color of a cell; the background only if it differs from the panel's.
    fn colors(&self, cell: &Cell) -> (Color, Option<Color>) {
        let editor = &self.theme.editor;
        let mut foreground = self.palette(cell.foreground, editor.foreground);
        let mut background = (cell.background != CellColor::Default)
            .then(|| self.palette(cell.background, editor.background));
        if cell.inverse {
            let behind = background.unwrap_or(editor.background);
            background = Some(foreground);
            foreground = behind;
        }
        if cell.selected {
            background = Some(editor.selection_background);
        }
        (foreground, background)
    }
}

/// Splits a line into the pieces to shape, each with the column it starts at: neighboring ASCII
/// cells of one style together, every other character on its own. The placeholder behind a wide
/// character is not part of any.
fn runs<S: PartialEq>(cells: &[Cell], style: impl Fn(&Cell) -> S) -> Vec<(usize, String)> {
    let mut runs = Vec::new();
    let mut column = 0;
    while column < cells.len() {
        let first = cells[column];
        let start = column;
        let mut text = String::from(first.c);
        column += 1;
        // The placeholder counts as ASCII but must not collect the text behind it.
        if first.c.is_ascii() && first.c != '\0' {
            while let Some(cell) = cells.get(column)
                && cell.c.is_ascii()
                && cell.c != '\0'
                && style(cell) == style(&first)
            {
                text.push(cell.c);
                column += 1;
            }
        }
        if first.c != '\0' {
            runs.push((start, text));
        }
    }
    runs
}

/// Draws the screen. Cells of one style are shaped together; a character outside ASCII is placed
/// on its own, so that it cannot shift the columns after it.
fn paint_screen(
    view: &Entity<TerminalView>,
    screen: &Screen,
    grid: Grid,
    font: &Font,
    focused: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let this = view.read(cx);
    let mut backgrounds = Vec::new();
    let mut texts = Vec::new();
    for (line, cells) in screen.lines.iter().enumerate() {
        let y = grid.origin.y + px(line as f32 * LINE_HEIGHT);
        let x = |column: usize| grid.origin.x + px(column as f32 * grid.cell_width);
        for (column, cell) in cells.iter().enumerate() {
            if let (_, Some(background)) = this.colors(cell) {
                backgrounds.push(fill(
                    Bounds::new(
                        point(x(column), y),
                        size(px(grid.cell_width), px(LINE_HEIGHT)),
                    ),
                    hsla(background),
                ));
            }
        }
        let style = |cell: &Cell| (this.colors(cell).0, cell.bold, cell.italic, cell.underline);
        for (start, text) in runs(cells, style) {
            let first = cells[start];
            if text.trim().is_empty() && !first.underline {
                continue;
            }
            let mut font = font.clone();
            if first.bold {
                font.weight = FontWeight::BOLD;
            }
            if first.italic {
                font.style = FontStyle::Italic;
            }
            let color = hsla(this.colors(&first).0);
            let run = TextRun {
                len: text.len(),
                font,
                color,
                background_color: None,
                underline: first.underline.then(|| UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(color),
                    wavy: false,
                }),
                strikethrough: None,
            };
            texts.push((point(x(start), y), SharedString::from(text), run));
        }
    }
    let cursor = screen.cursor.map(|(line, column)| {
        let bounds = Bounds::new(
            point(
                grid.origin.x + px(column as f32 * grid.cell_width),
                grid.origin.y + px(line as f32 * LINE_HEIGHT),
            ),
            size(px(grid.cell_width), px(LINE_HEIGHT)),
        );
        let mut color = hsla(this.theme.editor.caret);
        if focused {
            color.a *= 0.6;
            fill(bounds, color)
        } else {
            outline(bounds, color, gpui::BorderStyle::Solid)
        }
    });
    for quad in backgrounds {
        window.paint_quad(quad);
    }
    for (origin, text, run) in texts {
        let shaped = window
            .text_system()
            .shape_line(text, px(FONT_SIZE), &[run], None);
        if let Err(err) = shaped.paint(origin, px(LINE_HEIGHT), TextAlign::Left, None, window, cx) {
            tracing::debug!(%err, "cannot draw terminal text");
        }
    }
    if let Some(cursor) = cursor {
        window.paint_quad(cursor);
    }
}

fn hsla(color: Color) -> gpui::Hsla {
    gpui::rgba(color.to_rgba_u32()).into()
}

/// Typed text goes to the shell. There is no composition display yet (#11).
impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _range: Range<usize>,
        _adjusted: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Enter, Tab and other control characters were sent as keys.
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if let Some(session) = &self.session
            && !text.is_empty()
        {
            session.send(text.as_bytes());
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        _new_text: &str,
        _new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
    }

    fn bounds_for_range(
        &mut self,
        _range: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(element_bounds)
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = &self.theme.editor;
        let view = cx.entity();
        let focus = self.focus.clone();
        let mut root = div()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .bg(hsla(editor.background))
            .text_color(hsla(editor.foreground))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if this.key_down(&event.keystroke, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.mouse_down(event.position, cx);
                }),
            )
            // The selection stays, so that `Copy` in the menu copies it.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    cx.emit(TerminalEvent::ContextMenu(event.position));
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                this.mouse_move(event, cx);
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                this.wheel(event, cx);
            }));
        if let Some(error) = &self.error {
            return root.p(px(PADDING)).child(SharedString::from(error.clone()));
        }
        root = root.child(
            canvas(
                {
                    let view = view.clone();
                    move |bounds, window, cx| {
                        let font = gpui::font("JetBrains Mono");
                        let id = window.text_system().resolve_font(&font);
                        let cell_width = window
                            .text_system()
                            .ch_advance(id, px(FONT_SIZE))
                            .map_or(FONT_SIZE * 0.6, f32::from);
                        let screen = view.update(cx, |view, _cx| view.layout(bounds, cell_width));
                        (screen, font)
                    }
                },
                move |bounds, (screen, font), window, cx| {
                    window.handle_input(&focus, ElementInputHandler::new(bounds, view.clone()), cx);
                    let grid = view.read(cx).grid;
                    if let (Some(screen), Some(grid)) = (screen, grid) {
                        let focused = focus.is_focused(window);
                        paint_screen(&view, &screen, grid, &font, focused, window, cx);
                    }
                },
            )
            .size_full(),
        );
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(text: &str) -> Vec<Cell> {
        text.chars()
            .map(|c| Cell {
                c,
                foreground: CellColor::Default,
                background: CellColor::Default,
                bold: false,
                italic: false,
                underline: false,
                inverse: false,
                selected: false,
            })
            .collect()
    }

    #[test]
    fn text_behind_a_wide_character_is_drawn() {
        let line = cells("a 漢\0 ok");
        let runs = runs(&line, |_| ());
        let expected = [(0, "a "), (2, "漢"), (4, " ok")];
        assert_eq!(runs, expected.map(|(at, text)| (at, text.to_owned())));
    }
}
