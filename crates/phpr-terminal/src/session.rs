//! One running shell: the process, the threads that feed its screen and the input to it.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::{ClearMode, Color, Handler, NamedColor, Processor};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::shell::Shell;

/// Lines kept above the screen.
const SCROLLBACK: usize = 10_000;

/// Why a terminal could not be started.
#[derive(Debug, thiserror::Error)]
pub enum TerminalError {
    /// The directory to start in is missing.
    #[error("{0} is not a directory")]
    Directory(std::path::PathBuf),
    /// The pseudo terminal or the program could not be started.
    #[error("cannot start {program}: {message}")]
    Start {
        /// The program.
        program: String,
        /// Why.
        message: String,
    },
}

/// A color of a cell; the UI knows what the default and the indexed ones look like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CellColor {
    /// The terminal's text or background color.
    #[default]
    Default,
    /// One of the 256 palette colors.
    Indexed(u8),
    /// A color given by the program.
    Rgb(u8, u8, u8),
}

/// One cell of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    /// The character; a wide one is followed by a cell with `'\0'`.
    pub c: char,
    /// Text color.
    pub foreground: CellColor,
    /// Background color.
    pub background: CellColor,
    /// Bold text.
    pub bold: bool,
    /// Italic text.
    pub italic: bool,
    /// Underlined text.
    pub underline: bool,
    /// Foreground and background swapped.
    pub inverse: bool,
    /// Part of the selection.
    pub selected: bool,
}

/// What the terminal shows now.
#[derive(Debug, Clone)]
pub struct Screen {
    /// The visible lines, each with one cell per column.
    pub lines: Vec<Vec<Cell>>,
    /// Line and column of the cursor, if it is visible.
    pub cursor: Option<(usize, usize)>,
    /// How many lines the view is scrolled up into the history.
    pub scrolled: usize,
}

impl Screen {
    /// The characters, one string per line, without trailing blanks.
    #[must_use]
    pub fn text(&self) -> Vec<String> {
        self.lines
            .iter()
            .map(|line| {
                let text: String = line.iter().map(|c| c.c).filter(|&c| c != '\0').collect();
                text.trim_end().to_owned()
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
struct Size {
    columns: usize,
    lines: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.columns
    }
}

type Writer = Arc<Mutex<Box<dyn Write + Send>>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes the answers to questions of the program (such as the cursor position) back to it.
#[derive(Clone)]
struct Replies(Writer);

impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(text) = event {
            write(&self.0, text.as_bytes());
        }
    }
}

fn write(writer: &Writer, bytes: &[u8]) {
    let mut writer = lock(writer);
    if let Err(err) = writer.write_all(bytes).and_then(|()| writer.flush()) {
        // The program has ended.
        tracing::debug!(%err, "cannot write to the terminal");
    }
}

/// A shell in a terminal. Dropping it ends the shell.
pub struct Session {
    term: Arc<Mutex<Term<Replies>>>,
    writer: Writer,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    revision: Arc<AtomicU64>,
    exited: Arc<AtomicBool>,
}

fn pty_size(columns: usize, lines: usize) -> PtySize {
    let clamp = |value: usize| u16::try_from(value).unwrap_or(u16::MAX).max(1);
    PtySize {
        rows: clamp(lines),
        cols: clamp(columns),
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl Session {
    /// Starts the shell in a terminal of this size.
    ///
    /// # Errors
    /// If the directory is missing or the program cannot be started.
    pub fn start(shell: &Shell, columns: usize, lines: usize) -> Result<Session, TerminalError> {
        // A shell would silently start somewhere else.
        if !shell.directory.is_dir() {
            return Err(TerminalError::Directory(shell.directory.clone()));
        }
        let failed = |err: &dyn std::fmt::Display| TerminalError::Start {
            program: shell.program.clone(),
            message: err.to_string(),
        };
        let pair = native_pty_system()
            .openpty(pty_size(columns, lines))
            .map_err(|err| failed(&err))?;
        let mut command = CommandBuilder::new(&shell.program);
        command.args(&shell.args);
        command.cwd(&shell.directory);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        let mut child = pair
            .slave
            .spawn_command(command)
            .map_err(|err| failed(&err))?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|err| failed(&err))?;
        let writer: Writer = Arc::new(Mutex::new(
            pair.master.take_writer().map_err(|err| failed(&err))?,
        ));
        let size = Size {
            columns: columns.max(2),
            lines: lines.max(1),
        };
        let config = Config {
            scrolling_history: SCROLLBACK,
            ..Config::default()
        };
        let term = Arc::new(Mutex::new(Term::new(
            config,
            &size,
            Replies(Arc::clone(&writer)),
        )));
        let revision = Arc::new(AtomicU64::new(1));
        let exited = Arc::new(AtomicBool::new(false));
        let killer = child.clone_killer();

        let (screen, changed) = (Arc::clone(&term), Arc::clone(&revision));
        std::thread::Builder::new()
            .name("phpr-terminal-read".to_owned())
            .spawn(move || {
                let mut processor: Processor = Processor::new();
                let mut buffer = vec![0; 64 * 1024];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(length) => {
                            processor.advance(&mut *lock(&screen), &buffer[..length]);
                            changed.fetch_add(1, Ordering::Release);
                        }
                    }
                }
            })
            .map_err(|err| failed(&err))?;
        let (ended, changed) = (Arc::clone(&exited), Arc::clone(&revision));
        std::thread::Builder::new()
            .name("phpr-terminal-wait".to_owned())
            .spawn(move || {
                if let Err(err) = child.wait() {
                    tracing::debug!(%err, "cannot wait for the shell");
                }
                ended.store(true, Ordering::Release);
                changed.fetch_add(1, Ordering::Release);
            })
            .map_err(|err| failed(&err))?;

        Ok(Session {
            term,
            writer,
            master: pair.master,
            killer,
            revision,
            exited,
        })
    }

    /// Grows with every change of the screen; the UI redraws when it differs.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Whether the shell has ended.
    #[must_use]
    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::Acquire)
    }

    /// Sends input to the program and shows the end of the output again.
    pub fn send(&self, bytes: &[u8]) {
        {
            let mut term = lock(&self.term);
            term.selection = None;
            term.scroll_display(Scroll::Bottom);
        }
        self.revision.fetch_add(1, Ordering::Release);
        write(&self.writer, bytes);
    }

    /// Sends pasted text, marked as such if the program asked for that.
    pub fn paste(&self, text: &str) {
        let bracketed = lock(&self.term).mode().contains(TermMode::BRACKETED_PASTE);
        // A line break is what the Enter key sends.
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        if bracketed {
            // The text must not end the paste itself.
            let text = text.replace('\x1b', "");
            self.send(format!("\x1b[200~{text}\x1b[201~").as_bytes());
        } else {
            self.send(text.as_bytes());
        }
    }

    /// Whether cursor keys are sent in application mode.
    #[must_use]
    pub fn application_cursor(&self) -> bool {
        lock(&self.term).mode().contains(TermMode::APP_CURSOR)
    }

    /// Changes the size of the terminal.
    pub fn resize(&self, columns: usize, lines: usize) {
        let size = Size {
            columns: columns.max(2),
            lines: lines.max(1),
        };
        {
            let mut term = lock(&self.term);
            if term.columns() == size.columns && term.screen_lines() == size.lines {
                return;
            }
            term.resize(size);
        }
        if let Err(err) = self.master.resize(pty_size(size.columns, size.lines)) {
            tracing::debug!(%err, "cannot resize the pseudo terminal");
        }
        self.revision.fetch_add(1, Ordering::Release);
    }

    /// Scrolls into the history (positive: towards older lines).
    pub fn scroll(&self, lines: i32) {
        lock(&self.term).scroll_display(Scroll::Delta(lines));
        self.revision.fetch_add(1, Ordering::Release);
    }

    fn point(term: &Term<Replies>, line: usize, column: usize) -> Point {
        let line = line.min(term.screen_lines().saturating_sub(1));
        let column = column.min(term.columns().saturating_sub(1));
        viewport_to_point(
            term.grid().display_offset(),
            Point::new(line, Column(column)),
        )
    }

    /// Starts a selection at a cell of the screen.
    pub fn start_selection(&self, line: usize, column: usize) {
        let mut term = lock(&self.term);
        let point = Self::point(&term, line, column);
        term.selection = Some(Selection::new(SelectionType::Simple, point, Side::Left));
        drop(term);
        self.revision.fetch_add(1, Ordering::Release);
    }

    /// Extends the selection to a cell, including it.
    pub fn extend_selection(&self, line: usize, column: usize) {
        let mut term = lock(&self.term);
        let point = Self::point(&term, line, column);
        if let Some(selection) = &mut term.selection {
            selection.update(point, Side::Right);
        }
        drop(term);
        self.revision.fetch_add(1, Ordering::Release);
    }

    /// Selects everything: the scrollback and the screen.
    pub fn select_all(&self) {
        let mut term = lock(&self.term);
        let start = Point::new(term.topmost_line(), Column(0));
        let end = Point::new(term.bottommost_line(), term.last_column());
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);
        term.selection = Some(selection);
        drop(term);
        self.revision.fetch_add(1, Ordering::Release);
    }

    /// Empties the scrollback and the screen, then asks the program to draw its prompt again
    /// (`Ctrl+L`, which shells understand).
    pub fn clear_buffer(&self) {
        {
            let mut term = lock(&self.term);
            term.clear_screen(ClearMode::All);
            term.clear_screen(ClearMode::Saved);
            term.goto(0, 0);
        }
        // Form feed, which is Ctrl+L.
        self.send(&[0x0c]);
    }

    /// Removes the selection.
    pub fn clear_selection(&self) {
        lock(&self.term).selection = None;
        self.revision.fetch_add(1, Ordering::Release);
    }

    /// The selected text.
    #[must_use]
    pub fn selected_text(&self) -> Option<String> {
        lock(&self.term)
            .selection_to_string()
            .filter(|text| !text.is_empty())
    }

    /// A snapshot of what is visible.
    #[must_use]
    pub fn screen(&self) -> Screen {
        let term = lock(&self.term);
        let grid = term.grid();
        let offset = grid.display_offset();
        let selection = term
            .selection
            .as_ref()
            .and_then(|selection| selection.to_range(&term));
        let lines = (0..term.screen_lines())
            .map(|line| {
                let at =
                    Line(i32::try_from(line).unwrap_or(0) - i32::try_from(offset).unwrap_or(0));
                let row = &grid[at];
                (0..term.columns())
                    .map(|column| {
                        let cell = &row[Column(column)];
                        let flags = cell.flags;
                        Cell {
                            c: if flags.contains(Flags::WIDE_CHAR_SPACER) {
                                '\0'
                            } else {
                                cell.c
                            },
                            foreground: color(cell.fg),
                            background: color(cell.bg),
                            bold: flags.contains(Flags::BOLD),
                            italic: flags.contains(Flags::ITALIC),
                            underline: flags.intersects(Flags::ALL_UNDERLINES),
                            inverse: flags.contains(Flags::INVERSE),
                            selected: selection.is_some_and(|range| {
                                range.contains(Point::new(at, Column(column)))
                            }),
                        }
                    })
                    .collect()
            })
            .collect();
        let cursor = grid.cursor.point;
        let visible = term.mode().contains(TermMode::SHOW_CURSOR) && offset == 0;
        Screen {
            lines,
            cursor: visible
                .then(|| usize::try_from(cursor.line.0).ok())
                .flatten()
                .map(|line| (line, cursor.column.0)),
            scrolled: offset,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.has_exited()
            && let Err(err) = self.killer.kill()
        {
            tracing::debug!(%err, "cannot end the shell");
        }
    }
}

fn color(color: Color) -> CellColor {
    match color {
        Color::Spec(rgb) => CellColor::Rgb(rgb.r, rgb.g, rgb.b),
        Color::Indexed(index) => CellColor::Indexed(index),
        Color::Named(name) => match name {
            NamedColor::Black => CellColor::Indexed(0),
            NamedColor::Red => CellColor::Indexed(1),
            NamedColor::Green => CellColor::Indexed(2),
            NamedColor::Yellow => CellColor::Indexed(3),
            NamedColor::Blue => CellColor::Indexed(4),
            NamedColor::Magenta => CellColor::Indexed(5),
            NamedColor::Cyan => CellColor::Indexed(6),
            NamedColor::White => CellColor::Indexed(7),
            NamedColor::BrightBlack => CellColor::Indexed(8),
            NamedColor::BrightRed => CellColor::Indexed(9),
            NamedColor::BrightGreen => CellColor::Indexed(10),
            NamedColor::BrightYellow => CellColor::Indexed(11),
            NamedColor::BrightBlue => CellColor::Indexed(12),
            NamedColor::BrightMagenta => CellColor::Indexed(13),
            NamedColor::BrightCyan => CellColor::Indexed(14),
            NamedColor::BrightWhite => CellColor::Indexed(15),
            _ => CellColor::Default,
        },
    }
}
