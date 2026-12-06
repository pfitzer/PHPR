//! PHP debugging in the window (ADR 0007): breakpoints in the gutter, listening for Xdebug, the
//! line where the script stopped, Resume and Stop.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use gpui_kit::gpui::{Context, Entity, Window};
use phpr_debug::{
    Control, Event, Incoming, LineBreakpoint, Listener, PathMap, Session as DebugSession,
};
use phpr_editor::TextChange;
use phpr_project::WslPath;

use super::MainWindow;
use crate::editor_view::EditorView;
use crate::places::{shift_breakpoints, toggle_breakpoint};

/// The port Xdebug connects to unless it is configured otherwise.
const DEFAULT_PORT: u16 = 9003;
/// How often the window looks for events of the listener and the session.
const POLL: Duration = Duration::from_millis(50);
/// The environment variable that overrides the address to listen on (`host:port`).
const ADDRESS_ENV: &str = "PHPR_DEBUG_ADDR";

/// What the window knows about debugging.
pub(super) struct Debugging {
    pub(super) listener: Option<Listener>,
    events: Sender<Event>,
    receiver: Receiver<Event>,
    pub(super) session: Option<DebugSession>,
    /// The file and line (from 0) where the script stands.
    pub(super) stopped: Option<(PathBuf, usize)>,
    polling: bool,
    /// The address to listen on instead of the usual one (`PHPR_DEBUG_ADDR`).
    pub(super) address: Option<SocketAddr>,
}

impl Default for Debugging {
    fn default() -> Self {
        let (events, receiver) = channel();
        Debugging {
            listener: None,
            events,
            receiver,
            session: None,
            stopped: None,
            polling: false,
            address: std::env::var(ADDRESS_ENV)
                .ok()
                .and_then(|text| text.parse().ok()),
        }
    }
}

impl Debugging {
    /// What the status bar says, if debugging is going on.
    pub(super) fn status(&self) -> Option<String> {
        if let Some((path, line)) = &self.stopped {
            let name = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            return Some(format!("Debugging: {name}:{}", line + 1));
        }
        if self.session.is_some() {
            return Some("Debugging: running".to_owned());
        }
        self.listener.as_ref().map(|listener| {
            format!(
                "Listening for PHP debug connections on port {}",
                listener.local_addr().port()
            )
        })
    }
}

impl MainWindow {
    /// Whether PHPR waits for Xdebug.
    pub(super) fn is_listening(&self) -> bool {
        self.debugging.listener.is_some()
    }

    /// `Start Listening for PHP Debug Connections` / `Stop Listening ...`.
    pub(super) fn toggle_listening(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.debugging.listener.take().is_some() {
            self.show_message("Stopped listening for PHP debug connections".to_owned(), cx);
        } else {
            let address = self.listen_address(cx);
            match Listener::start(address, self.debugging.events.clone()) {
                Ok(listener) => {
                    let port = listener.local_addr().port();
                    self.debugging.listener = Some(listener);
                    self.show_message(
                        format!("Listening for PHP debug connections on port {port}"),
                        cx,
                    );
                    self.start_polling(window, cx);
                }
                Err(err) => {
                    tracing::error!(%err, "cannot listen for debug connections");
                    self.show_message(err.to_string(), cx);
                }
            }
        }
        self.sync_debug_actions();
        cx.notify();
    }

    /// Loopback, except for a project in WSL, which cannot reach the loopback address of Windows.
    fn listen_address(&self, cx: &Context<Self>) -> SocketAddr {
        if let Some(address) = self.debugging.address {
            return address;
        }
        let in_wsl = self
            .project_view
            .read(cx)
            .project_root()
            .is_some_and(|root| WslPath::parse(&root).is_some());
        let ip = if in_wsl { [0, 0, 0, 0] } else { [127, 0, 0, 1] };
        SocketAddr::from((ip, DEFAULT_PORT))
    }

    /// Keeps the text of the menu item in line with the state.
    fn sync_debug_actions(&mut self) {
        let text = if self.is_listening() {
            "Stop Listening for PHP Debug Connections"
        } else {
            "Start Listening for PHP Debug Connections"
        };
        if let Err(err) = self
            .shortcuts
            .registry_mut()
            .set_text(&phpr_keymap::ActionId::new("PhpListenDebugAction"), text)
        {
            tracing::warn!(%err, "cannot update the listening menu item");
        }
    }

    fn start_polling(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.debugging.polling {
            return;
        }
        self.debugging.polling = true;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let more = this
                    .update_in(cx, |this, window, cx| this.poll_debugging(window, cx))
                    .unwrap_or(false);
                if !more {
                    break;
                }
            }
        })
        .detach();
    }

    /// Handles what the listener and the session reported; `false` when there is nothing to wait for.
    fn poll_debugging(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        while let Ok(event) = self.debugging.receiver.try_recv() {
            self.handle_debug_event(event, window, cx);
        }
        let active = self.debugging.listener.is_some() || self.debugging.session.is_some();
        self.debugging.polling = active;
        active
    }

    fn handle_debug_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Incoming(incoming) => self.accept_connection(*incoming, cx),
            Event::Stopped { frames, .. } => {
                let Some(top) = frames.first() else {
                    return;
                };
                match &top.path {
                    Some(path) => {
                        let line = top.line.saturating_sub(1) as usize;
                        self.debugging.stopped = Some((path.clone(), line));
                        self.pending_goto = Some((path.clone(), line + 1, Some(1)));
                        self.open_file(path, window, cx);
                        self.refresh_debug_marks(cx);
                    }
                    None => {
                        let text = format!(
                            "Stopped at {}:{}, which the project does not contain",
                            top.uri, top.line
                        );
                        self.show_message(text, cx);
                    }
                }
            }
            Event::Resumed { .. } => {
                self.debugging.stopped = None;
                self.refresh_debug_marks(cx);
            }
            Event::Finished { error, .. } => {
                self.debugging.session = None;
                self.debugging.stopped = None;
                self.refresh_debug_marks(cx);
                self.show_message(
                    error.map_or_else(
                        || "Debug session ended".to_owned(),
                        |e| format!("Debug session failed: {e}"),
                    ),
                    cx,
                );
            }
            Event::ListenerFailed { message } => {
                self.debugging.listener = None;
                self.show_message(format!("Listening stopped: {message}"), cx);
                self.sync_debug_actions();
            }
        }
        cx.notify();
    }

    /// Starts a session for a connection from Xdebug, if the project can be matched to it.
    fn accept_connection(&mut self, incoming: Incoming, cx: &mut Context<Self>) {
        if self.debugging.session.is_some() {
            self.show_message(
                "Another debug session is running; a connection was closed".to_owned(),
                cx,
            );
            incoming.refuse();
            return;
        }
        let file = incoming.init().file_uri.clone();
        let mapping = self
            .project_view
            .read(cx)
            .project_root()
            .and_then(|root| PathMap::suggest(&file, &root));
        let Some(mapping) = mapping else {
            self.show_message(
                format!(
                    "A debug connection for {file} was refused: no file of the project matches it"
                ),
                cx,
            );
            incoming.refuse();
            return;
        };
        tracing::info!(%file, peer = %incoming.peer(), server = %mapping.server, "accepting a debug connection");
        let breakpoints = self
            .session
            .breakpoints()
            .iter()
            .map(|b| LineBreakpoint {
                path: PathBuf::from(&b.path),
                line: u32::try_from(b.line + 1).unwrap_or(u32::MAX),
            })
            .collect();
        let session = incoming.accept(
            breakpoints,
            PathMap::new(vec![mapping]),
            self.debugging.events.clone(),
        );
        self.show_message(format!("Debugging {file}"), cx);
        self.debugging.session = Some(session);
    }

    /// `Resume Program` (`F9`).
    pub(super) fn resume_debugging(&mut self, cx: &mut Context<Self>) {
        if self.debugging.stopped.is_some()
            && let Some(session) = &self.debugging.session
        {
            session.send(Control::Resume);
            cx.notify();
        }
    }

    /// `Stop` (`Ctrl+F2`) ends the debug session; listening goes on.
    pub(super) fn stop_debugging(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.debugging.session {
            session.stop();
            cx.notify();
        }
    }

    /// `Toggle Line Breakpoint` (`Ctrl+F8`) on the caret line.
    pub(super) fn toggle_breakpoint_here(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.active_editor().cloned() {
            let line = editor.read(cx).caret_position().line;
            self.toggle_breakpoint_on(&editor, line, cx);
        }
    }

    /// Toggles the breakpoint on a line (from 0) of an editor, from the gutter or the keyboard.
    pub(super) fn toggle_breakpoint_on(
        &mut self,
        editor: &Entity<EditorView>,
        line: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = editor.read(cx).path().map(std::path::Path::to_path_buf) else {
            return;
        };
        let name = path.to_string_lossy().into_owned();
        let mut breakpoints = self.session.breakpoints().to_vec();
        let had = breakpoints.iter().any(|b| b.path == name && b.line == line);
        toggle_breakpoint(&mut breakpoints, &name, line);
        self.session.set_breakpoints(breakpoints);
        self.session.save();
        if let Some(session) = &self.debugging.session {
            let breakpoint = LineBreakpoint {
                path,
                line: u32::try_from(line + 1).unwrap_or(u32::MAX),
            };
            session.send(if had {
                Control::RemoveBreakpoint(breakpoint)
            } else {
                Control::AddBreakpoint(breakpoint)
            });
        }
        self.show_breakpoints_in(editor, cx);
    }

    /// Hands an editor its breakpoint lines and the execution line for the gutter.
    pub(super) fn show_breakpoints_in(&self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        let Some(path) = editor.read(cx).path().map(std::path::Path::to_path_buf) else {
            return;
        };
        let name = path.to_string_lossy();
        let lines: Vec<usize> = self
            .session
            .breakpoints()
            .iter()
            .filter(|b| b.path == name)
            .map(|b| b.line)
            .collect();
        let execution = self
            .debugging
            .stopped
            .as_ref()
            .filter(|(stopped, _)| *stopped == path)
            .map(|(_, line)| *line);
        editor.update(cx, |editor, cx| {
            editor.set_breakpoint_lines(lines, cx);
            editor.set_execution_line(execution, cx);
        });
    }

    fn refresh_debug_marks(&self, cx: &mut Context<Self>) {
        let editors: Vec<_> = self.tabs.iter().cloned().collect();
        for editor in editors {
            self.show_breakpoints_in(&editor, cx);
        }
    }

    /// Moves the breakpoints of a file along with its text.
    pub(super) fn shift_breakpoints_of(&mut self, path: &str, changes: &[TextChange]) {
        let mut breakpoints = self.session.breakpoints().to_vec();
        for change in changes {
            shift_breakpoints(&mut breakpoints, path, change);
        }
        if breakpoints != self.session.breakpoints() {
            self.session.set_breakpoints(breakpoints);
        }
    }
}
