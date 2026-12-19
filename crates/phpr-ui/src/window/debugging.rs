//! PHP debugging in the window (ADR 0007): breakpoints in the gutter, listening for Xdebug, the
//! line where the script stopped, Resume and Stop.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement, Pixels, Point,
    Styled, Window, div, px,
};
use phpr_debug::{
    Control, Event, Incoming, LineBreakpoint, Listener, Mapping, PathMap, Session as DebugSession,
    StackFrame, file_uri_to_path,
};
use phpr_editor::TextChange;
use phpr_project::{DockerKind, DockerTarget, WslPath};
use phpr_settings::PathMapping;

use super::MainWindow;
use crate::debug_view::{DebugViewEvent, FrameRow, Node, Span, ValueColors, spans_element};
use crate::editor_view::EditorView;
use crate::evaluate_dialog::{EvaluateDialog, EvaluateDialogEvent, EvaluateMode};
use crate::incoming_dialog::{Candidate, Details, IncomingDialog, IncomingDialogEvent};
use crate::mappings_dialog::{MappingsDialog, MappingsDialogEvent};
use crate::places::{shift_breakpoints, toggle_breakpoint};

/// The port Xdebug connects to unless it is configured otherwise.
const DEFAULT_PORT: u16 = 9003;
/// How often the window looks for events of the listener and the session.
const POLL: Duration = Duration::from_millis(50);
/// The environment variable that overrides the address to listen on (`host:port`).
const ADDRESS_ENV: &str = "PHPR_DEBUG_ADDR";
/// How long a script in a container may take to connect before PHPR says what to check. Xdebug
/// connects when the script starts, so a connection that is not there by now is not coming.
pub(super) const NO_CONNECTION_AFTER: Duration = Duration::from_secs(5);
/// How long the check for Xdebug in the container may take.
pub(super) const XDEBUG_CHECK_LIMIT: Duration = Duration::from_secs(30);

/// What the container is called in messages: `the compose service web`.
fn container_name(target: &DockerTarget) -> String {
    let kind = match target.kind {
        DockerKind::Service => "compose service",
        DockerKind::Container => "container",
        DockerKind::Image => "image",
    };
    format!("the {kind} {}", target.name)
}

/// The message for a debug start where the container has no Xdebug (PhpStorm: `Xdebug extension
/// is not installed`).
pub(super) fn missing_xdebug_message(target: &DockerTarget) -> String {
    format!(
        concat!(
            "Xdebug extension is not installed in {}: the script was not started. ",
            "Install it there (for example `pecl install xdebug` and ",
            "`docker-php-ext-enable xdebug` in the image) and debug again.",
        ),
        container_name(target)
    )
}

/// What to check when a script in a container does not connect to the listener at `listen`.
/// `linux` adds the firewall rule that a host with `ufw` needs.
pub(super) fn no_connection_hint(listen: SocketAddr, linux: bool) -> String {
    let port = listen.port();
    let mut text = format!(
        concat!(
            "No debug connection arrived from the container within {seconds} seconds. ",
            "Check that:\n",
            "- Xdebug is loaded there: PHPR starts the script with xdebug.mode=debug and ",
            "xdebug.client_host={host}, but a php.ini that does not load the extension ",
            "cannot be overruled;\n",
            "- the container reaches this machine under that name (on Linux add ",
            "`extra_hosts: [\"host.docker.internal:host-gateway\"]` to the service);\n",
            "- port {port} is open for the container: PHPR listens on {listen}.",
        ),
        seconds = NO_CONNECTION_AFTER.as_secs(),
        host = super::running::DOCKER_HOST,
        port = port,
        listen = listen,
    );
    if linux {
        text.push_str(&format!(
            concat!(
                "\n  With a firewall such as ufw, allow the Docker network: ",
                "sudo ufw allow from 172.16.0.0/12 to any port {} proto tcp",
            ),
            port
        ));
    }
    text
}

/// The interface to listen on: all of them where the debugged PHP is not on the loopback of the
/// host, else only the loopback. The listener closes connections from public addresses anyway.
fn listen_ip(in_wsl: bool, in_docker: bool) -> [u8; 4] {
    if in_wsl || in_docker {
        [0, 0, 0, 0]
    } else {
        [127, 0, 0, 1]
    }
}

/// Who asked for an evaluation and gets the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum EvalTarget {
    /// A watch of the Debug window.
    Watch(String),
    /// The Evaluate dialog.
    Dialog(String),
    /// The evaluate bar of the Debug window.
    Result,
    /// The mouse rests on a variable in the editor; the value goes into a popup at the point.
    Hover {
        expression: String,
        at: Point<Pixels>,
    },
}

#[cfg(test)]
impl ValuePopup {
    pub(super) fn text(&self) -> Vec<String> {
        self.lines
            .iter()
            .map(|(_, spans)| spans.iter().map(|span| span.text.as_str()).collect())
            .collect()
    }
}

/// The value shown next to a variable the mouse rests on.
pub(super) struct ValuePopup {
    at: Point<Pixels>,
    lines: Vec<(usize, Vec<Span>)>,
}

/// What the window knows about debugging.
pub(super) struct Debugging {
    pub(super) listener: Option<Listener>,
    events: Sender<Event>,
    receiver: Receiver<Event>,
    pub(super) session: Option<DebugSession>,
    /// The file and line (from 0) where the script stands.
    pub(super) stopped: Option<(PathBuf, usize)>,
    /// The call stack of the stop and the frame that is shown.
    frames: Vec<StackFrame>,
    selected_frame: usize,
    /// The script is stopped, whether or not its file is in the project.
    pub(super) paused: bool,
    /// Evaluations that were asked for and have not come back, by id.
    evals: HashMap<u64, EvalTarget>,
    next_eval: u64,
    /// The value on hover, while the mouse rests on a variable.
    pub(super) value_popup: Option<ValuePopup>,
    /// The expression the mouse rests on; an answer for another one is stale.
    pub(super) hovering: Option<String>,
    /// A connection that waits for the answer of `Incoming Connection From Xdebug`.
    pub(super) pending: Option<Box<Incoming>>,
    polling: bool,
    /// The address to listen on instead of the usual one (`PHPR_DEBUG_ADDR`).
    pub(super) address: Option<SocketAddr>,
    /// The mappings of a script that PHPR started with the debugger itself: the connection that
    /// comes from it is accepted without asking.
    pub(super) launch: Vec<Mapping>,
    /// The last run was started with the debugger (`Rerun` does the same again).
    pub(super) debug_run: bool,
    /// Counts the runs of a script in a container with the debugger, so that the hint for a
    /// missing connection is only given for the run it was set up for.
    pub(super) attempt: u64,
    /// A connection from Xdebug has arrived since the last such run started.
    pub(super) connected: bool,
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
            frames: Vec::new(),
            selected_frame: 0,
            paused: false,
            evals: HashMap::new(),
            next_eval: 1,
            value_popup: None,
            hovering: None,
            pending: None,
            polling: false,
            address: std::env::var(ADDRESS_ENV)
                .ok()
                .and_then(|text| text.parse().ok()),
            launch: Vec::new(),
            debug_run: false,
            attempt: 0,
            connected: false,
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

    /// Loopback, except for a project in WSL or one that runs PHP in a container: neither can
    /// reach the loopback address of the host (a container only the address of its bridge).
    fn listen_address(&self, cx: &Context<Self>) -> SocketAddr {
        if let Some(address) = self.debugging.address {
            return address;
        }
        let root = self.project_view.read(cx).project_root();
        let in_wsl = root
            .as_ref()
            .is_some_and(|root| WslPath::parse(root).is_some());
        let in_docker = root.as_ref().is_some_and(|root| {
            self.session
                .docker_target(&phpr_project::project_key(root))
                .is_some()
        });
        SocketAddr::from((listen_ip(in_wsl, in_docker), DEFAULT_PORT))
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
            Event::Incoming(incoming) => {
                self.debugging.connected = true;
                self.accept_connection(*incoming, window, cx);
            }
            Event::Stopped { frames, .. } => {
                if frames.is_empty() {
                    return;
                }
                self.debugging.paused = true;
                let rows = frames.iter().map(frame_row).collect();
                self.debugging.frames = frames;
                self.debug_view
                    .update(cx, |view, cx| view.stopped(rows, cx));
                self.tool_windows.show("Debug");
                self.show_frame(0, false, window, cx);
                self.refresh_watches(cx);
            }
            Event::Variables {
                frame,
                context,
                parent,
                page,
                properties,
                ..
            } => {
                self.debug_view.update(cx, |view, cx| {
                    view.set_variables(frame, context, parent.as_deref(), page, &properties, cx);
                });
            }
            Event::Evaluated {
                id,
                context,
                result,
                ..
            } => {
                let Some(target) = self.debugging.evals.remove(&id) else {
                    return;
                };
                let value = result.as_ref().map_err(Clone::clone);
                match target {
                    EvalTarget::Watch(expression) => {
                        self.debug_view.update(cx, |view, cx| {
                            view.set_watch_value(&expression, value, context, cx);
                        });
                    }
                    EvalTarget::Result => {
                        self.debug_view
                            .update(cx, |view, cx| view.set_result(value, context, cx));
                    }
                    EvalTarget::Dialog(expression) => {
                        if let Some(dialog) = &self.evaluate_dialog {
                            dialog.update(cx, |dialog, cx| {
                                dialog.set_result(&expression, value, context, cx);
                            });
                        }
                    }
                    EvalTarget::Hover { expression, at } => {
                        if self.debugging.hovering.as_deref() != Some(expression.as_str()) {
                            return;
                        }
                        self.debugging.value_popup = Some(match value {
                            Ok(property) => ValuePopup {
                                at,
                                lines: Node::from_result(&expression, property, context).lines(30),
                            },
                            Err(message) => ValuePopup {
                                at,
                                lines: vec![(0, vec![Span::new_error(message)])],
                            },
                        });
                        cx.notify();
                    }
                }
            }
            Event::Resumed { .. } => {
                self.debugging.paused = false;
                self.debugging.stopped = None;
                self.debugging.evals.clear();
                self.debugging.value_popup = None;
                self.debug_view.update(cx, |view, cx| view.running(cx));
                self.refresh_debug_marks(cx);
            }
            Event::Finished { error, .. } => {
                self.debugging.session = None;
                self.debugging.launch.clear();
                self.debugging.paused = false;
                self.debugging.stopped = None;
                self.debugging.frames.clear();
                self.debugging.evals.clear();
                self.debug_view.update(cx, |view, cx| view.ended(cx));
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

    /// A connection from Xdebug: a mapping that covers its file starts the session at once;
    /// otherwise the user is asked, as PhpStorm does.
    fn accept_connection(
        &mut self,
        incoming: Incoming,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.debugging.session.is_some() || self.incoming_dialog.is_some() {
            self.show_message(
                "Another debug session is running; a connection was closed".to_owned(),
                cx,
            );
            incoming.refuse();
            return;
        }
        let Some(key) = self.watch_key(cx) else {
            self.show_message(
                "A debug connection was closed: no project is open".to_owned(),
                cx,
            );
            incoming.refuse();
            return;
        };
        let map = self.stored_path_map(&key);
        let uri = incoming.init().file_uri.clone();
        if map.to_local(&uri).is_some() {
            self.start_session(incoming, map, cx);
        } else if PathMap::new(self.debugging.launch.clone())
            .to_local(&uri)
            .is_some()
        {
            // The script that PHPR started itself: its folders are known.
            let mut mappings = self.debugging.launch.clone();
            mappings.extend(map.mappings().iter().cloned());
            self.start_session(incoming, PathMap::new(mappings), cx);
        } else {
            self.debugging.pending = Some(Box::new(incoming));
            self.pending_connection_dialog(window, cx);
        }
    }

    /// The mappings of a project as the debugger uses them.
    fn stored_path_map(&self, key: &str) -> PathMap {
        PathMap::new(
            self.session
                .path_mappings(key)
                .into_iter()
                .map(|m| Mapping {
                    server: m.server,
                    local: PathBuf::from(m.local),
                })
                .collect(),
        )
    }

    fn start_session(&mut self, incoming: Incoming, map: PathMap, cx: &mut Context<Self>) {
        let file = incoming.init().file_uri.clone();
        tracing::info!(%file, peer = %incoming.peer(), "accepting a debug connection");
        let breakpoints = self
            .session
            .breakpoints()
            .iter()
            .map(|b| LineBreakpoint {
                path: PathBuf::from(&b.path),
                line: u32::try_from(b.line + 1).unwrap_or(u32::MAX),
            })
            .collect();
        let session = incoming.accept(breakpoints, map, self.debugging.events.clone());
        self.show_message(format!("Debugging {file}"), cx);
        self.debugging.session = Some(session);
    }

    /// The files of the project that could be the file Xdebug reports: those with its name, the
    /// ones that share most of its path first.
    fn connection_candidates(&self, file_uri: &str) -> Vec<Candidate> {
        let (Some(index), Some(name)) = (
            self.file_index.as_ref(),
            file_uri_to_path(file_uri).and_then(|p| p.rsplit('/').next().map(str::to_owned)),
        ) else {
            return Vec::new();
        };
        let mut found: Vec<(usize, PathBuf)> = index
            .files()
            .into_iter()
            .filter(|file| file.name == name)
            .map(|file| {
                let shared = Mapping::from_file(file_uri, &file.path).map_or(0, |mapping| {
                    // The more of the server's path is covered by the file, the better.
                    file_uri_to_path(file_uri).map_or(0, |full| {
                        full.matches('/')
                            .count()
                            .saturating_sub(mapping.server.matches('/').count())
                    })
                });
                (shared, file.path)
            })
            .collect();
        found.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.as_os_str().len().cmp(&b.1.as_os_str().len()))
        });
        found
            .into_iter()
            .take(100)
            .map(|(_, path)| Candidate { path })
            .collect()
    }

    /// Opens `Incoming Connection From Xdebug` for the connection that waits.
    fn pending_connection_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(incoming) = self.debugging.pending.as_ref() else {
            return;
        };
        let request = incoming.request().clone();
        let file_uri = incoming.init().file_uri.clone();
        let details = Details {
            server_name: request.server_name.unwrap_or_default(),
            server_port: request
                .server_port
                .map(|p| p.to_string())
                .unwrap_or_default(),
            request_uri: request.request_uri.unwrap_or_default(),
            server_file: file_uri_to_path(&file_uri).unwrap_or_else(|| file_uri.clone()),
        };
        let candidates = self.connection_candidates(&file_uri);
        let project = self
            .project_view
            .read(cx)
            .project_name()
            .unwrap_or("Project")
            .to_owned();
        let theme = self.theme.clone();
        let dialog = cx.new(|cx| IncomingDialog::new(theme, project, details, candidates, cx));
        self.pending_dialog_subscription(&dialog, window, cx);
        self.incoming_dialog = Some(dialog);
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn pending_dialog_subscription(
        &mut self,
        dialog: &Entity<IncomingDialog>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(dialog, window, |this, _dialog, event, window, cx| {
            let incoming = this.debugging.pending.take();
            this.incoming_dialog = None;
            match event {
                IncomingDialogEvent::Accept(local) => {
                    if let (Some(incoming), Some(key)) = (incoming, this.watch_key(cx)) {
                        this.remember_mapping(&key, &incoming.init().file_uri, local);
                        let map = this.stored_path_map(&key);
                        this.start_session(*incoming, map, cx);
                    }
                }
                IncomingDialogEvent::Ignore => {
                    if let Some(incoming) = incoming {
                        incoming.refuse();
                    }
                }
                IncomingDialogEvent::DisableListening => {
                    if let Some(incoming) = incoming {
                        incoming.refuse();
                    }
                    this.debugging.listener = None;
                    this.sync_debug_actions();
                    this.show_message("Stopped listening for PHP debug connections".to_owned(), cx);
                }
            }
            this.sync_focus(window, cx);
            cx.notify();
        })
        .detach();
    }

    /// Saves the mapping that makes `local` the file of the server; a mapping of the same server
    /// path is replaced.
    fn remember_mapping(&mut self, key: &str, file_uri: &str, local: &std::path::Path) {
        let Some(mapping) = Mapping::from_file(file_uri, local) else {
            return;
        };
        let mut mappings = self.session.path_mappings(key);
        mappings.retain(|m| m.server != mapping.server);
        mappings.push(PathMapping {
            server: mapping.server,
            local: mapping.local.to_string_lossy().into_owned(),
        });
        self.session.set_path_mappings(key.to_owned(), mappings);
        self.session.save();
    }

    /// `Debug Path Mappings...`: the mappings of the project, to be removed.
    pub(super) fn open_mappings_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mappings_dialog.is_some() || self.popup.is_some() || self.find_dialog.is_some() {
            return;
        }
        let Some(key) = self.watch_key(cx) else {
            return;
        };
        let shown = self.shown_mappings(&key);
        let theme = self.theme.clone();
        let dialog = cx.new(|cx| MappingsDialog::new(theme, shown, cx));
        cx.subscribe_in(
            &dialog,
            window,
            |this, dialog, event, window, cx| match event {
                MappingsDialogEvent::Removed(index) => {
                    if let Some(key) = this.watch_key(cx) {
                        let mut mappings = this.session.path_mappings(&key);
                        if *index < mappings.len() {
                            mappings.remove(*index);
                            this.session.set_path_mappings(key.clone(), mappings);
                            this.session.save();
                        }
                        let shown = this.shown_mappings(&key);
                        dialog.update(cx, |dialog, cx| dialog.set_mappings(shown, cx));
                    }
                }
                MappingsDialogEvent::Closed => this.close_mappings_dialog(window, cx),
            },
        )
        .detach();
        self.mappings_dialog = Some(dialog);
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn shown_mappings(&self, key: &str) -> Vec<(String, String)> {
        self.session
            .path_mappings(key)
            .into_iter()
            .map(|m| (m.server, m.local))
            .collect()
    }

    pub(super) fn close_mappings_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mappings_dialog = None;
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// Lets the stopped script run on: `Resume Program` (`F9`), the steps and `Run to Cursor`.
    pub(super) fn continue_debugging(&mut self, control: Control, cx: &mut Context<Self>) {
        if self.debugging.paused
            && let Some(session) = &self.debugging.session
        {
            session.send(control);
            cx.notify();
        }
    }

    /// `Resume Program` (`F9`).
    pub(super) fn resume_debugging(&mut self, cx: &mut Context<Self>) {
        self.continue_debugging(Control::Resume, cx);
    }

    /// `Run to Cursor` (`Alt+F9`): on to the caret line of the active editor.
    pub(super) fn run_to_cursor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let editor = editor.read(cx);
        let Some(path) = editor.path().map(std::path::Path::to_path_buf) else {
            return;
        };
        let line = u32::try_from(editor.caret_position().line + 1).unwrap_or(u32::MAX);
        self.continue_debugging(Control::RunToCursor(LineBreakpoint { path, line }), cx);
    }

    /// Shows a frame of the call stack: its line in the editor and its variables.
    pub(super) fn show_frame(
        &mut self,
        index: usize,
        reload: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(frame) = self.debugging.frames.get(index).cloned() else {
            return;
        };
        self.debugging.selected_frame = index;
        if reload {
            self.debug_view
                .update(cx, |view, cx| view.select_frame(index, cx));
        }
        match &frame.path {
            Some(path) => {
                let line = frame.line.saturating_sub(1) as usize;
                self.debugging.stopped = Some((path.clone(), line));
                self.pending_goto = Some((path.clone(), line + 1, Some(1)));
                self.open_file(path, window, cx);
                self.refresh_debug_marks(cx);
            }
            None => {
                self.debugging.stopped = None;
                self.refresh_debug_marks(cx);
                let text = format!("{}:{} is not in the project", frame.uri, frame.line);
                self.show_message(text, cx);
            }
        }
        // The variables of the innermost frame came with the stop; the others are asked for.
        if reload && let Some(session) = &self.debugging.session {
            session.send(Control::LoadVariables { frame: frame.level });
            self.refresh_watches(cx);
        }
        cx.notify();
    }

    /// `Show Execution Point` (`Alt+F10`).
    pub(super) fn show_execution_point(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.debugging.selected_frame;
        if self.debugging.paused {
            self.tool_windows.show("Debug");
            self.show_frame(index, false, window, cx);
        }
    }

    /// What the buttons and clicks of the Debug window ask for.
    pub(super) fn on_debug_view(
        &mut self,
        event: DebugViewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DebugViewEvent::Action(id) => match id {
                "Resume" => self.resume_debugging(cx),
                "Stop" => self.stop_debugging(cx),
                "StepOver" => self.continue_debugging(Control::StepOver, cx),
                "StepInto" => self.continue_debugging(Control::StepInto, cx),
                "StepOut" => self.continue_debugging(Control::StepOut, cx),
                "RunToCursor" => self.run_to_cursor(cx),
                "ShowExecutionPoint" => self.show_execution_point(window, cx),
                other => tracing::warn!(action = other, "unknown Debug window button"),
            },
            DebugViewEvent::SelectFrame(index) => self.show_frame(index, true, window, cx),
            DebugViewEvent::Evaluate(expression) => self.evaluate(EvalTarget::Result, expression),
            DebugViewEvent::AddWatchExpression(expression) => self.add_watch(expression, cx),
            DebugViewEvent::EditWatch { index, expression } => {
                self.edit_watch(index, expression, cx);
            }
            DebugViewEvent::Focused => {
                self.change_tool_windows(window, cx, |tool_windows| tool_windows.activate("Debug"));
            }
            DebugViewEvent::AddWatch => {
                self.open_evaluate_dialog(EvaluateMode::AddWatch, window, cx)
            }
            DebugViewEvent::RemoveWatch(index) => self.remove_watch(index, cx),
            DebugViewEvent::LoadChildren {
                frame,
                context,
                full_name,
                page,
            } => {
                if self.debugging.paused
                    && let Some(session) = &self.debugging.session
                {
                    session.send(Control::LoadChildren {
                        frame,
                        context,
                        full_name,
                        page,
                    });
                }
            }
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
        let paused = self.debugging.paused;
        editor.update(cx, |editor, cx| {
            editor.set_breakpoint_lines(lines, cx);
            editor.set_execution_line(execution, cx);
            editor.set_value_hover(paused, cx);
        });
    }

    fn refresh_debug_marks(&self, cx: &mut Context<Self>) {
        let editors: Vec<_> = self.tabs.all().cloned().collect();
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

impl MainWindow {
    /// The folder the watches belong to.
    fn watch_key(&self, cx: &Context<Self>) -> Option<String> {
        self.project_view
            .read(cx)
            .project_root()
            .map(|root| root.to_string_lossy().into_owned())
    }

    /// Asks the stopped script for the value of an expression in the shown frame.
    fn evaluate(&mut self, target: EvalTarget, expression: String) {
        if !self.debugging.paused {
            return;
        }
        let Some(session) = &self.debugging.session else {
            return;
        };
        let frame = self
            .debugging
            .frames
            .get(self.debugging.selected_frame)
            .map_or(0, |frame| frame.level);
        let id = self.debugging.next_eval;
        self.debugging.next_eval += 1;
        self.debugging.evals.insert(id, target);
        session.send(Control::Evaluate {
            id,
            frame,
            expression,
        });
    }

    /// Shows the watches of the project and asks for their values.
    pub(super) fn refresh_watches(&mut self, cx: &mut Context<Self>) {
        let watches = self
            .watch_key(cx)
            .map(|key| self.session.watches(&key))
            .unwrap_or_default();
        self.debug_view
            .update(cx, |view, cx| view.set_watches(watches.clone(), cx));
        for expression in watches {
            self.evaluate(EvalTarget::Watch(expression.clone()), expression);
        }
    }

    /// Watches an expression; it is saved with the project.
    fn add_watch(&mut self, expression: String, cx: &mut Context<Self>) {
        let Some(key) = self.watch_key(cx) else {
            return;
        };
        let mut watches = self.session.watches(&key);
        if !watches.contains(&expression) {
            watches.push(expression);
            self.session.set_watches(key, watches);
            self.session.save();
        }
        self.refresh_watches(cx);
    }

    /// Replaces a watch by another expression, keeping its place.
    fn edit_watch(&mut self, index: usize, expression: String, cx: &mut Context<Self>) {
        let Some(key) = self.watch_key(cx) else {
            return;
        };
        let mut watches = self.session.watches(&key);
        if index < watches.len() && !watches.contains(&expression) {
            watches[index] = expression;
            self.session.set_watches(key, watches);
            self.session.save();
        }
        self.refresh_watches(cx);
    }

    pub(super) fn remove_watch(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(key) = self.watch_key(cx) else {
            return;
        };
        let mut watches = self.session.watches(&key);
        if index < watches.len() {
            watches.remove(index);
            self.session.set_watches(key, watches);
            self.session.save();
        }
        self.refresh_watches(cx);
    }

    /// `Evaluate Expression...` (`Alt+F8`), or the dialog that asks for a new watch.
    pub(super) fn open_evaluate_dialog(
        &mut self,
        mode: EvaluateMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.evaluate_dialog.is_some() || self.popup.is_some() || self.find_dialog.is_some() {
            return;
        }
        if mode == EvaluateMode::Evaluate && !self.debugging.paused {
            self.show_message("The program is not stopped".to_owned(), cx);
            return;
        }
        let selected = self
            .active_editor()
            .and_then(|editor| editor.read(cx).selected_text())
            .filter(|text| !text.contains('\n'));
        let theme = self.theme.clone();
        let colors = ValueColors::new(&self.theme, self.kind);
        let dialog = cx.new(|cx| {
            EvaluateDialog::new(theme, colors, mode, selected.as_deref().unwrap_or(""), cx)
        });
        cx.subscribe_in(
            &dialog,
            window,
            move |this, _dialog, event, window, cx| match event {
                EvaluateDialogEvent::Submit(expression) => {
                    this.evaluate(EvalTarget::Dialog(expression.clone()), expression.clone());
                }
                EvaluateDialogEvent::AddToWatches(expression) => {
                    this.add_watch(expression.clone(), cx);
                    if mode == EvaluateMode::AddWatch {
                        this.close_evaluate_dialog(window, cx);
                    }
                }
                EvaluateDialogEvent::Dismissed => this.close_evaluate_dialog(window, cx),
            },
        )
        .detach();
        self.evaluate_dialog = Some(dialog);
        self.sync_focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_evaluate_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.evaluate_dialog = None;
        self.sync_focus(window, cx);
        cx.notify();
    }
}

impl MainWindow {
    /// The mouse rests on a variable of the editor.
    pub(super) fn show_value_of(&mut self, expression: String, at: Point<Pixels>) {
        self.debugging.hovering = Some(expression.clone());
        self.evaluate(
            EvalTarget::Hover {
                expression: expression.clone(),
                at,
            },
            expression,
        );
    }

    /// The popup with the value on hover, if one is to be shown.
    pub(super) fn value_popup_overlay(&self) -> Option<AnyElement> {
        let popup = self.debugging.value_popup.as_ref()?;
        let ui = &self.theme.ui;
        let editor = &self.theme.editor;
        let colors = ValueColors::new(&self.theme, self.kind);
        let _ = editor;
        Some(
            div()
                .absolute()
                .left(popup.at.x)
                .top(popup.at.y + px(20.0))
                .max_w(px(640.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(crate::window::color(ui.popup_border))
                .bg(crate::window::color(ui.popup_background))
                .font_family("JetBrains Mono")
                .children(popup.lines.iter().map(|(depth, spans)| {
                    div()
                        .pl(px(14.0 * *depth as f32))
                        .child(spans_element(spans, &colors))
                }))
                .into_any_element(),
        )
    }
}

/// A frame as the Debug window lists it: `Cart.php:25`.
fn frame_row(frame: &StackFrame) -> FrameRow {
    let file = frame
        .path
        .as_deref()
        .and_then(std::path::Path::file_name)
        .map_or_else(
            || {
                frame
                    .uri
                    .rsplit('/')
                    .next()
                    .unwrap_or(&frame.uri)
                    .to_owned()
            },
            |name| name.to_string_lossy().into_owned(),
        );
    FrameRow {
        level: frame.level,
        function: frame.function.clone(),
        place: format!("{file}:{}", frame.line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_in_wsl_or_a_container_needs_more_than_the_loopback() {
        assert_eq!(listen_ip(false, false), [127, 0, 0, 1]);
        assert_eq!(listen_ip(true, false), [0, 0, 0, 0]);
        assert_eq!(listen_ip(false, true), [0, 0, 0, 0]);
    }

    #[test]
    fn a_container_without_xdebug_is_named() {
        let target = DockerTarget {
            kind: DockerKind::Service,
            name: "web".to_owned(),
            workdir: "/app".to_owned(),
            ..Default::default()
        };
        let message = missing_xdebug_message(&target);
        assert!(
            message.starts_with("Xdebug extension is not installed in the compose service web"),
            "{message}"
        );
    }

    #[test]
    fn the_hint_for_a_missing_connection_names_the_settings_the_address_and_the_firewall() {
        let listen: SocketAddr = "0.0.0.0:9003".parse().unwrap();
        let hint = no_connection_hint(listen, true);
        assert!(hint.contains("xdebug.mode=debug"), "{hint}");
        assert!(
            hint.contains("xdebug.client_host=host.docker.internal"),
            "{hint}"
        );
        assert!(hint.contains("listens on 0.0.0.0:9003"), "{hint}");
        assert!(
            hint.contains("sudo ufw allow from 172.16.0.0/12 to any port 9003 proto tcp"),
            "{hint}"
        );
        // The rule for `ufw` is for Linux only.
        assert!(!no_connection_hint(listen, false).contains("ufw"));
    }
}
