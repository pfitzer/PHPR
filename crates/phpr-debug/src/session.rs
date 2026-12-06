//! One debugged request: PHPR sends the breakpoints and `run`, Xdebug answers when the script
//! stops. The session lives on its own thread and talks to the UI through channels.

use std::collections::HashMap;
use std::net::{Shutdown, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use crate::connection::Connection;
use crate::error::DebugError;
use crate::listener::Incoming;
use crate::message::{Init, Status};
use crate::path_map::PathMap;

/// Identifies a session while PHPR runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u64);

/// A breakpoint on a line of a project file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LineBreakpoint {
    /// The file in the project.
    pub path: PathBuf,
    /// The line, counted from 1.
    pub line: u32,
}

/// A frame of the call stack with the file as the project knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackFrame {
    /// 0 for the innermost frame.
    pub level: u32,
    /// The function, such as `App\Cart->add`.
    pub function: String,
    /// The file URI of the server.
    pub uri: String,
    /// The project file; `None` when no path mapping covers the file.
    pub path: Option<PathBuf>,
    /// The line, counted from 1.
    pub line: u32,
}

/// What happens in the listener and its sessions.
#[derive(Debug)]
pub enum Event {
    /// Xdebug connected; accept or refuse it.
    Incoming(Box<Incoming>),
    /// The script stopped at a breakpoint.
    Stopped {
        /// The session.
        session: SessionId,
        /// The call stack, innermost frame first.
        frames: Vec<StackFrame>,
    },
    /// The script continues after the UI asked for it.
    Resumed {
        /// The session.
        session: SessionId,
    },
    /// The session is over: the script ended, the UI stopped it or the connection failed.
    Finished {
        /// The session.
        session: SessionId,
        /// Why it failed; `None` for a normal end.
        error: Option<String>,
    },
    /// The listener cannot go on.
    ListenerFailed {
        /// What went wrong.
        message: String,
    },
}

/// What the UI asks of a stopped session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// Run on until the next breakpoint (F9).
    Resume,
    /// End the session; the script is detached and runs on without the debugger.
    Stop,
    /// A breakpoint was set while the session is stopped.
    AddBreakpoint(LineBreakpoint),
    /// A breakpoint was removed while the session is stopped.
    RemoveBreakpoint(LineBreakpoint),
}

/// The handle of a running session.
#[derive(Debug)]
pub struct Session {
    id: SessionId,
    init: Init,
    controls: Sender<Control>,
    socket: Option<TcpStream>,
    user_stopped: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Session {
    /// Starts the thread of an accepted connection.
    pub(crate) fn start(
        incoming: Incoming,
        breakpoints: Vec<LineBreakpoint>,
        path_map: PathMap,
        events: Sender<Event>,
    ) -> Self {
        let (id, init, connection) = incoming.into_parts();
        let (controls, receiver) = channel();
        let user_stopped = Arc::new(AtomicBool::new(false));
        let socket = connection.shutdown_handle().ok();
        let driver = Driver {
            id,
            connection,
            map: path_map,
            events,
            controls: receiver,
            user_stopped: Arc::clone(&user_stopped),
            breakpoint_ids: HashMap::new(),
        };
        let thread = std::thread::Builder::new()
            .name(format!("phpr-debug-session-{}", id.0))
            .spawn(move || driver.run(breakpoints))
            .map_err(|error| tracing::error!(%error, "cannot start the session thread"))
            .ok();
        Self {
            id,
            init,
            controls,
            socket,
            user_stopped,
            thread,
        }
    }

    /// The session's id.
    pub fn id(&self) -> SessionId {
        self.id
    }

    /// What Xdebug said when it connected.
    pub fn init(&self) -> &Init {
        &self.init
    }

    /// Sends a control. Returns `false` when the session is over.
    pub fn send(&self, control: Control) -> bool {
        self.controls.send(control).is_ok()
    }

    /// Ends the session at once, also while the script runs.
    pub fn stop(&self) {
        self.user_stopped.store(true, Ordering::SeqCst);
        // A stopped session waits for controls, a running one for the socket.
        let _ = self.controls.send(Control::Stop);
        if let Some(socket) = &self.socket {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The thread's state.
struct Driver {
    id: SessionId,
    connection: Connection,
    map: PathMap,
    events: Sender<Event>,
    controls: Receiver<Control>,
    user_stopped: Arc<AtomicBool>,
    breakpoint_ids: HashMap<LineBreakpoint, String>,
}

impl Driver {
    fn run(mut self, breakpoints: Vec<LineBreakpoint>) {
        let result = self.drive(breakpoints);
        let error = match result {
            Err(_) if self.user_stopped.load(Ordering::SeqCst) => None,
            Err(DebugError::Closed) => None,
            Err(error) => Some(error.to_string()),
            Ok(()) => None,
        };
        let _ = self.events.send(Event::Finished {
            session: self.id,
            error,
        });
    }

    fn drive(&mut self, breakpoints: Vec<LineBreakpoint>) -> Result<(), DebugError> {
        for breakpoint in breakpoints {
            self.set_breakpoint(breakpoint)?;
        }
        let mut response = self.connection.command("run", &[], None)?;
        loop {
            match response.status {
                Some(Status::Break) => {
                    let frames = self.stack()?;
                    if self
                        .events
                        .send(Event::Stopped {
                            session: self.id,
                            frames,
                        })
                        .is_err()
                    {
                        return Ok(());
                    }
                    if !self.wait_for_resume()? {
                        return Ok(());
                    }
                    let _ = self.events.send(Event::Resumed { session: self.id });
                    response = self.connection.command("run", &[], None)?;
                }
                // The script ended; Xdebug waits for the IDE to let go.
                _ => {
                    let _ = self.connection.command("stop", &[], None);
                    return Ok(());
                }
            }
        }
    }

    /// Handles controls until the UI resumes; `false` when the session is to end.
    fn wait_for_resume(&mut self) -> Result<bool, DebugError> {
        loop {
            match self.controls.recv() {
                Ok(Control::Resume) => return Ok(true),
                Ok(Control::AddBreakpoint(breakpoint)) => self.set_breakpoint(breakpoint)?,
                Ok(Control::RemoveBreakpoint(breakpoint)) => {
                    if let Some(id) = self.breakpoint_ids.remove(&breakpoint) {
                        self.connection
                            .command("breakpoint_remove", &[("d", &id)], None)?;
                    }
                }
                Ok(Control::Stop) | Err(_) => {
                    // Detach: Xdebug lets the script run on once the connection is gone.
                    let _ = self.connection.command("detach", &[], None);
                    return Ok(false);
                }
            }
        }
    }

    fn set_breakpoint(&mut self, breakpoint: LineBreakpoint) -> Result<(), DebugError> {
        let Some(uri) = self.map.to_server_uri(&breakpoint.path) else {
            tracing::warn!(path = %breakpoint.path.display(), "no path mapping covers the breakpoint");
            return Ok(());
        };
        let line = breakpoint.line.to_string();
        match self.connection.command(
            "breakpoint_set",
            &[("t", "line"), ("f", &uri), ("n", &line)],
            None,
        ) {
            Ok(response) => {
                if let Some(id) = response.breakpoint_id {
                    self.breakpoint_ids.insert(breakpoint, id);
                }
                Ok(())
            }
            // One breakpoint Xdebug refuses must not end the session.
            Err(DebugError::Remote { code, message }) => {
                tracing::warn!(code, %message, "Xdebug refused a breakpoint");
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn stack(&mut self) -> Result<Vec<StackFrame>, DebugError> {
        let response = self.connection.command("stack_get", &[], None)?;
        Ok(response
            .frames
            .into_iter()
            .map(|frame| StackFrame {
                level: frame.level,
                function: frame.function,
                path: self.map.to_local(&frame.location.file_uri),
                uri: frame.location.file_uri,
                line: frame.location.line,
            })
            .collect())
    }
}
