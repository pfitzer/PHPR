//! The content of the Terminal tool window: draws a `phpr-terminal` session and sends it input.

use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::gpui::{
    self, App, AppContext as _, Bounds, ClipboardItem, Context, DispatchPhase, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, Font, FontStyle, FontWeight,
    Hsla, InteractiveElement, IntoElement, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, ScrollEvent, SharedString,
    Styled, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, canvas, div, fill, outline,
    point, px, size,
};
use phpr_terminal::{
    Cell, CellColor, Key, Launch, Screen, ScrollPosition, Session, Shell, default_shell,
    encode_key, start_shell,
};

use crate::terminal_links::{Target, existing_file, links_of};
use crate::theme::{Color, Theme};

/// The key context of the terminal.
pub(crate) const KEY_CONTEXT: &str = "Terminal";

/// How often new output is looked for.
const FRAME: Duration = Duration::from_millis(16);

const FONT_SIZE: f32 = 13.0;
const LINE_HEIGHT: f32 = 17.0;
const PADDING: f32 = 6.0;
/// Width of the scrollbar at the right edge, which the text leaves free.
const SCROLLBAR_WIDTH: f32 = 10.0;
/// The thumb never gets smaller than this, so that it can be grabbed.
const MIN_THUMB: f32 = 20.0;
/// How often a selection dragged beyond the edge scrolls on.
const AUTOSCROLL: Duration = Duration::from_millis(50);
/// Lines per step of that, at most.
const AUTOSCROLL_MAX_LINES: i32 = 5;

/// Adds a wheel or touchpad movement (pixels, positive: up) to what was left over before and
/// returns the whole lines to scroll now. Small movements add up instead of getting lost.
fn take_lines(remainder: &mut f32, delta: f32) -> i32 {
    if *remainder != 0.0 && remainder.is_sign_negative() != delta.is_sign_negative() {
        *remainder = 0.0;
    }
    *remainder += delta;
    let lines = (*remainder / LINE_HEIGHT).trunc();
    *remainder -= lines * LINE_HEIGHT;
    lines as i32
}

/// Top and height of the scrollbar thumb in a track of this height, if there is a scrollback.
fn thumb(track: f32, position: ScrollPosition) -> Option<(f32, f32)> {
    if position.history == 0 || track <= 0.0 {
        return None;
    }
    let total = (position.history + position.lines) as f32;
    let height = (track * position.lines as f32 / total).clamp(MIN_THUMB.min(track), track);
    let offset = position.offset.min(position.history);
    // The end of the output (offset 0) is at the bottom.
    let top = (track - height) * (position.history - offset) as f32 / position.history as f32;
    Some((top, height))
}

/// How far up the view is scrolled when the thumb has its top at `top`.
fn offset_for(track: f32, position: ScrollPosition, top: f32) -> usize {
    let Some((_, height)) = thumb(track, position) else {
        return 0;
    };
    let free = track - height;
    if free <= 0.0 {
        return 0;
    }
    let fraction = (top / free).clamp(0.0, 1.0);
    position.history - (fraction * position.history as f32).round() as usize
}

/// What the terminal tells the window.
pub(crate) enum TerminalEvent {
    /// The shell has ended on its own (`exit`).
    Exited,
    /// A right click: the window shows the context menu at this position.
    ContextMenu(Point<Pixels>),
    /// `Ctrl+Click` on a link: the window opens it.
    OpenLink(Target),
}

/// The color of a link under the mouse.
fn link_color(theme: &Theme) -> Color {
    Color::rgb(if theme.dark { 0x0053_94EC } else { 0x0024_70B3 })
}

/// A link under the mouse while the modifier is held.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Hover {
    /// Cell columns of the link, per screen line; more than one where the shell wrapped it.
    spans: Vec<(usize, Range<usize>)>,
    /// What it opens; a file is the one found on disk.
    target: Target,
}

/// Whether a line of cells reaches the right edge, so that the text goes on in the next line.
fn is_full(cells: &[Cell]) -> bool {
    cells.last().is_some_and(|cell| cell.c != ' ')
}

/// The link at `cell` (line, column) of `screen`. Lines the shell wrapped count as one. `exists`
/// turns the file of a link into the one on disk; links without one are skipped.
fn link_in(
    screen: &Screen,
    cell: (usize, usize),
    exists: impl Fn(&std::path::Path) -> Option<PathBuf>,
) -> Option<Hover> {
    let (line, column) = cell;
    let lines = &screen.lines;
    // Wrapped lines are bounded, so that a screen full of dashes stays cheap.
    const MAX_WRAPPED: usize = 8;
    let mut first = line;
    while first > 0 && line - first < MAX_WRAPPED && is_full(lines.get(first - 1)?) {
        first -= 1;
    }
    let mut last = line;
    while last + 1 < lines.len() && last - line < MAX_WRAPPED && is_full(lines.get(last)?) {
        last += 1;
    }
    let mut text = String::new();
    // The cell of every char; a wide char is followed by a filler cell without one.
    let mut cells = Vec::new();
    for (number, row) in lines.iter().enumerate().take(last + 1).skip(first) {
        for (index, cell) in row.iter().enumerate() {
            if cell.c != '\0' {
                text.push(cell.c);
                cells.push((number, index));
            }
        }
    }
    let under = cells
        .iter()
        .rposition(|&(number, index)| number == line && index <= column)?;
    // Not past the end of the text of its line.
    if text.chars().nth(under).is_none_or(char::is_whitespace) {
        return None;
    }
    for link in links_of(&text) {
        if !link.range.contains(&under) {
            continue;
        }
        let target = match link.target {
            Target::File { path, line, column } => Target::File {
                path: exists(&path)?,
                line,
                column,
            },
            url => url,
        };
        let mut spans: Vec<(usize, Range<usize>)> = Vec::new();
        for &(number, index) in &cells[link.range] {
            match spans.last_mut() {
                Some((n, columns)) if *n == number => columns.end = index + 1,
                _ => spans.push((number, index..index + 1)),
            }
        }
        return Some(Hover { spans, target });
    }
    None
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
    /// The area of the last drawing, which the scrollbar's track is the height of.
    track: Option<Bounds<Pixels>>,
    /// Pixels of wheel movement not yet turned into a line.
    wheel_pixels: f32,
    /// The grab point inside the thumb while it is dragged.
    thumb_grab: Option<f32>,
    /// Where the mouse was last seen while selecting.
    pointer: Option<Point<Pixels>>,
    /// Lines per step while a selection is dragged beyond the top (positive) or bottom edge.
    autoscroll: i32,
    /// A task scrolls on while `autoscroll` is not 0.
    autoscrolling: bool,
    /// The link under the mouse while `Ctrl` is held.
    hover: Option<Hover>,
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
            track: None,
            wheel_pixels: 0.0,
            thumb_grab: None,
            pointer: None,
            autoscroll: 0,
            autoscrolling: false,
            hover: None,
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
                        Some(launch) => start_shell(launch, &directory)?,
                        None => default_shell(configured.as_deref(), &directory, |name| {
                            std::env::var(name).ok()
                        }),
                    };
                    Session::start(&shell, columns, lines).map_err(|err| err.to_string())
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

    /// Whether the shell has been started.
    #[cfg(test)]
    pub(crate) fn has_session(&self) -> bool {
        self.session.is_some()
    }

    /// The area of the last drawing, with the scrollbar's track at its right edge.
    #[cfg(test)]
    pub(crate) fn track(&self) -> Option<Bounds<Pixels>> {
        self.track
    }

    /// The first cell of the drawn grid.
    #[cfg(test)]
    pub(crate) fn grid_origin(&self) -> Option<Point<Pixels>> {
        self.grid.map(|grid| grid.origin)
    }

    /// The text of the selection.
    #[cfg(test)]
    pub(crate) fn selected(&self) -> Option<String> {
        self.session
            .as_ref()
            .and_then(|session| session.selected_text())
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

    /// The link at `position`, if there is one and a file of it exists.
    fn link_at(&self, position: Point<Pixels>) -> Option<Hover> {
        let (session, grid) = (self.session.as_ref()?, self.grid?);
        let directory = self.directory.as_deref();
        link_in(&session.screen(), grid.cell_at(position), |path| {
            existing_file(path, directory)
        })
    }

    /// Follows the mouse: with the modifier held the link under it is underlined.
    fn update_hover(&mut self, position: Point<Pixels>, modifier: bool, cx: &mut Context<Self>) {
        let inside = self.track.is_some_and(|track| track.contains(&position));
        let hover = if modifier && inside && !self.selecting {
            self.link_at(position)
        } else {
            None
        };
        if hover != self.hover {
            self.hover = hover;
            cx.notify();
        }
    }

    /// A click with the modifier on a link opens it instead of selecting. Returns whether it did.
    fn open_link_at(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(hover) = self.link_at(position) else {
            return false;
        };
        cx.emit(TerminalEvent::OpenLink(hover.target));
        true
    }

    pub(crate) fn mouse_down(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let (Some(session), Some(grid)) = (&self.session, self.grid) {
            let (line, column) = grid.cell_at(position);
            session.start_selection(line, column);
            self.selecting = true;
            self.autoscroll = 0;
            cx.notify();
        }
    }

    /// The mouse moved anywhere in the window: drags the thumb or the selection, which go on
    /// outside of the terminal.
    fn pointer_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let modifier = event.modifiers.secondary(cx);
        self.update_hover(event.position, modifier, cx);
        if event.pressed_button != Some(MouseButton::Left) {
            self.pointer_released();
            return;
        }
        if self.thumb_grab.is_some() {
            self.drag_thumb(event.position, cx);
        } else if self.selecting {
            self.drag_selection(event.position, cx);
        }
    }

    pub(crate) fn pointer_released(&mut self) {
        self.selecting = false;
        self.thumb_grab = None;
        self.autoscroll = 0;
    }

    pub(crate) fn drag_selection(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some(session), Some(grid)) = (&self.session, self.grid) else {
            return;
        };
        self.pointer = Some(position);
        let height = grid.lines as f32 * LINE_HEIGHT;
        let y = f32::from(position.y - grid.origin.y);
        // Beyond an edge the selection grows by scrolling, faster the further away.
        let beyond = if y < 0.0 {
            -y
        } else if y > height {
            height - y
        } else {
            0.0
        };
        let steps = ((beyond.abs() / LINE_HEIGHT) as i32 + 1).min(AUTOSCROLL_MAX_LINES);
        self.autoscroll = if beyond == 0.0 {
            0
        } else {
            steps * beyond.signum() as i32
        };
        if self.autoscroll == 0 {
            let (line, column) = grid.cell_at(position);
            session.extend_selection(line, column);
            cx.notify();
        } else {
            self.start_autoscroll(cx);
        }
    }

    fn start_autoscroll(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.autoscrolling, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(AUTOSCROLL).await;
                let go_on = this
                    .update(cx, |this, cx| {
                        if !this.selecting || this.autoscroll == 0 {
                            this.autoscrolling = false;
                            return false;
                        }
                        this.autoscroll_step(cx);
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

    /// One step of the selection dragged beyond the edge: scrolls and extends it to that edge.
    fn autoscroll_step(&mut self, cx: &mut Context<Self>) {
        let (Some(session), Some(grid)) = (&self.session, self.grid) else {
            return;
        };
        session.scroll(self.autoscroll);
        let line = if self.autoscroll > 0 {
            0
        } else {
            grid.lines.saturating_sub(1)
        };
        let column = self.pointer.map_or(0, |pointer| grid.cell_at(pointer).1);
        session.extend_selection(line, column);
        cx.notify();
    }

    /// Top and height of the scrollbar thumb, if there is a scrollback.
    pub(crate) fn thumb_geometry(&self) -> Option<(f32, f32)> {
        let track = f32::from(self.track?.size.height);
        thumb(track, self.session.as_ref()?.scroll_position())
    }

    /// A click on the scrollbar: grabs the thumb, or scrolls a page towards the click.
    pub(crate) fn scrollbar_down(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some(track), Some((top, height))) = (self.track, self.thumb_geometry()) else {
            return;
        };
        let y = f32::from(position.y - track.top());
        if (top..=top + height).contains(&y) {
            self.thumb_grab = Some(y - top);
        } else {
            self.scroll_page(y < top, cx);
        }
    }

    pub(crate) fn drag_thumb(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some(track), Some(grab), Some(session)) = (self.track, self.thumb_grab, &self.session)
        else {
            return;
        };
        let top = f32::from(position.y - track.top()) - grab;
        let offset = offset_for(f32::from(track.size.height), session.scroll_position(), top);
        session.scroll_to(offset);
        cx.notify();
    }

    pub(crate) fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        // A notch is the system's number of lines (3 by default); a touchpad sends pixels.
        let delta = f32::from(event.delta.pixel_delta(px(LINE_HEIGHT)).y);
        let lines = take_lines(&mut self.wheel_pixels, delta);
        if let Some(session) = &self.session
            && lines != 0
        {
            session.scroll_wheel(lines);
            cx.notify();
        }
    }

    /// Takes over the size of the drawing area and returns what to draw.
    fn layout(&mut self, bounds: Bounds<Pixels>, cell_width: f32) -> Option<Screen> {
        self.track = Some(bounds);
        let width = (f32::from(bounds.size.width) - 2.0 * PADDING - SCROLLBAR_WIDTH).max(0.0);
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
    // The link under the mouse is underlined in the color of links.
    if let Some(hover) = &this.hover {
        let color = hsla(link_color(&this.theme));
        for (line, columns) in &hover.spans {
            let top = grid.origin.y + px(*line as f32 * LINE_HEIGHT + LINE_HEIGHT - 2.0);
            let left = grid.origin.x + px(columns.start as f32 * grid.cell_width);
            let width = px(columns.len() as f32 * grid.cell_width);
            backgrounds.push(fill(
                Bounds::new(point(left, top), size(width, px(1.0))),
                color,
            ));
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
            .relative()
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
                    if event.modifiers.secondary(cx) && this.open_link_at(event.position, cx) {
                        return;
                    }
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
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                this.wheel(event, cx);
            }));
        if self.hover.is_some() {
            root = root.cursor_pointer();
        }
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
                    // Dragging goes on outside of the terminal.
                    let moved = view.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
                        if phase == DispatchPhase::Bubble {
                            moved.update(cx, |this, cx| this.pointer_moved(event, cx));
                        }
                    });
                    let released = view.clone();
                    window.on_mouse_event(move |_event: &MouseUpEvent, phase, _window, cx| {
                        if phase == DispatchPhase::Bubble {
                            released.update(cx, |this, _cx| this.pointer_released());
                        }
                    });
                    let grid = view.read(cx).grid;
                    if let (Some(screen), Some(grid)) = (screen, grid) {
                        let focused = focus.is_focused(window);
                        paint_screen(&view, &screen, grid, &font, focused, window, cx);
                    }
                },
            )
            .size_full(),
        );
        let thumb_color = Hsla {
            a: 0.35,
            ..hsla(editor.foreground)
        };
        root.children(self.thumb_geometry().map(|(top, height)| {
            div()
                .id("terminal-scrollbar")
                .absolute()
                .top_0()
                .right_0()
                .h_full()
                .w(px(SCROLLBAR_WIDTH))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        this.scrollbar_down(event.position, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(top))
                        .left(px(2.0))
                        .w(px(SCROLLBAR_WIDTH - 4.0))
                        .h(px(height))
                        .rounded(px(3.0))
                        .bg(thumb_color),
                )
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(lines: &[&str], width: usize) -> Screen {
        Screen {
            lines: lines
                .iter()
                .map(|line| {
                    let mut row = cells(line);
                    row.resize(width, cells(" ")[0]);
                    row
                })
                .collect(),
            cursor: None,
            scrolled: 0,
        }
    }

    fn found(_: &std::path::Path) -> Option<PathBuf> {
        Some(PathBuf::from("found.rs"))
    }

    #[test]
    fn a_link_is_found_under_any_of_its_cells_and_nowhere_else() {
        let screen = screen(&["see https://x.org/a ok"], 30);
        let hover = link_in(&screen, (0, 10), found).unwrap();
        assert_eq!(hover.spans, [(0, 4..19)]);
        assert_eq!(hover.target, Target::Url("https://x.org/a".to_owned()));
        assert!(link_in(&screen, (0, 1), found).is_none());
        assert!(link_in(&screen, (0, 25), found).is_none());
    }

    #[test]
    fn a_url_wrapped_by_the_shell_is_one_link_over_two_lines() {
        let screen = screen(&["go https://exa", "mple.org/p now"], 14);
        let hover = link_in(&screen, (1, 2), found).unwrap();
        assert_eq!(
            hover.target,
            Target::Url("https://example.org/p".to_owned())
        );
        assert_eq!(hover.spans, [(0, 3..14), (1, 0..10)]);
        // The same link from its first line.
        assert_eq!(link_in(&screen, (0, 5), found), Some(hover));
    }

    #[test]
    fn a_path_is_only_a_link_when_the_file_exists() {
        let screen = screen(&["at src/main.rs:12:5"], 30);
        let hover = link_in(&screen, (0, 5), found).unwrap();
        assert_eq!(
            hover.target,
            Target::File {
                path: PathBuf::from("found.rs"),
                line: 12,
                column: Some(5)
            }
        );
        assert!(link_in(&screen, (0, 5), |_| None).is_none());
    }

    #[test]
    fn a_wide_character_does_not_shift_the_columns() {
        let mut row = cells("\u{4e2d}");
        row.push(Cell { c: '\0', ..row[0] });
        row.extend(cells(" https://x.org"));
        let screen = Screen {
            lines: vec![row],
            cursor: None,
            scrolled: 0,
        };
        let hover = link_in(&screen, (0, 5), found).unwrap();
        assert_eq!(hover.spans, [(0, 3..16)]);
    }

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

    fn position(history: usize, offset: usize) -> ScrollPosition {
        ScrollPosition {
            history,
            offset,
            lines: 25,
        }
    }

    #[test]
    fn small_wheel_movements_add_up_to_lines() {
        let mut rest = 0.0;
        // A touchpad: 5 pixels at a time, a line is 17 pixels.
        let lines: Vec<i32> = (0..7).map(|_| take_lines(&mut rest, 5.0)).collect();
        assert_eq!(lines, [0, 0, 0, 1, 0, 0, 1]);
        // A notch of the system's three lines.
        assert_eq!(take_lines(&mut 0.0, 3.0 * LINE_HEIGHT), 3);
        // The other way round, the remainder of the first direction is dropped.
        let mut rest = 10.0;
        assert_eq!(take_lines(&mut rest, -20.0), -1);
    }

    #[test]
    fn the_thumb_follows_the_position_in_the_scrollback() {
        assert_eq!(thumb(500.0, position(0, 0)), None);
        // At the end of the output the thumb is at the bottom, at the oldest line at the top.
        let (top, height) = thumb(500.0, position(10_000, 0)).unwrap();
        assert_eq!(height, MIN_THUMB);
        assert_eq!(top, 500.0 - MIN_THUMB);
        assert_eq!(thumb(500.0, position(10_000, 10_000)).unwrap().0, 0.0);
        // A short scrollback: the thumb is as large as the share of the screen.
        let (_, height) = thumb(500.0, position(75, 0)).unwrap();
        assert_eq!(height, 125.0);
    }

    #[test]
    fn dragging_the_thumb_gives_back_the_offset() {
        for offset in [0, 1, 40, 5_000, 10_000] {
            let at = position(10_000, offset);
            let top = thumb(500.0, at).unwrap().0;
            let found = offset_for(500.0, at, top);
            // One pixel of the track is about 20 lines.
            assert!(found.abs_diff(offset) <= 25, "{offset}: {found}");
        }
        let at = position(10_000, 0);
        assert_eq!(offset_for(500.0, at, -50.0), 10_000);
        assert_eq!(offset_for(500.0, at, 9_999.0), 0);
        assert_eq!(offset_for(500.0, position(0, 0), 10.0), 0);
    }

    #[test]
    fn text_behind_a_wide_character_is_drawn() {
        let line = cells("a 漢\0 ok");
        let runs = runs(&line, |_| ());
        let expected = [(0, "a "), (2, "漢"), (4, " ok")];
        assert_eq!(runs, expected.map(|(at, text)| (at, text.to_owned())));
    }
}
