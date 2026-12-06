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
use crate::message::{Init, Property, Status};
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
    /// Variables of a frame, or the children of one variable (a page of them).
    Variables {
        /// The session.
        session: SessionId,
        /// The frame, 0 for the innermost.
        frame: u32,
        /// Xdebug's context: 0 for the local variables, 1 for the superglobals.
        context: u32,
        /// The variable whose children these are (its expression); `None` for the frame's
        /// own variables.
        parent: Option<String>,
        /// The page of children, from 0; Xdebug sends them in pages of 32.
        page: u32,
        /// The variables.
        properties: Vec<Property>,
    },
    /// The answer to [`Control::Evaluate`].
    Evaluated {
        /// The session.
        session: SessionId,
        /// The id the request carried.
        id: u64,
        /// Xdebug's context the value was read from: 1 for a superglobal, else 0. Children of
        /// the value are asked for in this context.
        context: u32,
        /// The value, or what Xdebug said about the expression (a syntax error, an exception).
        result: Result<Property, String>,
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
    /// Run the current line, not entering functions (F8).
    StepOver,
    /// Run the current line, entering the function it calls (F7).
    StepInto,
    /// Run until the current function returns (Shift+F8).
    StepOut,
    /// Run until this line or the next breakpoint (Alt+F9).
    RunToCursor(LineBreakpoint),
    /// Evaluate an expression. This runs code in the debugged script.
    ///
    /// A plain variable path such as `$this->items['a']` is read from the given frame with
    /// `property_get`; the value has an expression of its own, so its children can be asked for.
    /// Anything else is evaluated with `eval`, which Xdebug runs in the innermost frame only.
    Evaluate {
        /// Comes back in [`Event::Evaluated`].
        id: u64,
        /// The frame whose variables the expression means, 0 for the innermost.
        frame: u32,
        /// The PHP expression.
        expression: String,
    },
    /// Ask for the variables of a frame: its locals and the superglobals.
    LoadVariables {
        /// The frame, 0 for the innermost.
        frame: u32,
    },
    /// Ask for the children of a variable of a frame.
    LoadChildren {
        /// The frame, 0 for the innermost.
        frame: u32,
        /// Xdebug's context of the variable: 0 for locals, 1 for superglobals.
        context: u32,
        /// The expression of the variable, as in [`Property::full_name`].
        full_name: String,
        /// The page of children, from 0.
        page: u32,
    },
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
            self.set_breakpoint(breakpoint, false)?;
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
                    self.send_frame_variables(0)?;
                    let Some(command) = self.wait_for_command()? else {
                        return Ok(());
                    };
                    let _ = self.events.send(Event::Resumed { session: self.id });
                    response = self.connection.command(command, &[], None)?;
                }
                // The script ended; Xdebug waits for the IDE to let go.
                _ => {
                    let _ = self.connection.command("stop", &[], None);
                    return Ok(());
                }
            }
        }
    }

    /// Handles controls while the script is stopped, until one lets it run: the DBGp command that
    /// does it; `None` when the session is to end.
    fn wait_for_command(&mut self) -> Result<Option<&'static str>, DebugError> {
        loop {
            match self.controls.recv() {
                Ok(Control::Resume) => return Ok(Some("run")),
                Ok(Control::StepOver) => return Ok(Some("step_over")),
                Ok(Control::StepInto) => return Ok(Some("step_into")),
                Ok(Control::StepOut) => return Ok(Some("step_out")),
                Ok(Control::RunToCursor(target)) => {
                    // A temporary breakpoint: Xdebug removes it when it is hit.
                    self.set_breakpoint(target, true)?;
                    return Ok(Some("run"));
                }
                Ok(Control::Evaluate {
                    id,
                    frame,
                    expression,
                }) => {
                    self.evaluate(id, frame, &expression)?;
                }
                Ok(Control::LoadVariables { frame }) => self.send_frame_variables(frame)?,
                Ok(Control::LoadChildren {
                    frame,
                    context,
                    full_name,
                    page,
                }) => {
                    self.send_variables(frame, context, Some(full_name), page)?;
                }
                Ok(Control::AddBreakpoint(breakpoint)) => self.set_breakpoint(breakpoint, false)?,
                Ok(Control::RemoveBreakpoint(breakpoint)) => {
                    if let Some(id) = self.breakpoint_ids.remove(&breakpoint) {
                        self.connection
                            .command("breakpoint_remove", &[("d", &id)], None)?;
                    }
                }
                Ok(Control::Stop) | Err(_) => {
                    // Detach: Xdebug lets the script run on once the connection is gone.
                    let _ = self.connection.command("detach", &[], None);
                    return Ok(None);
                }
            }
        }
    }

    /// Evaluates an expression and reports the result or Xdebug's complaint.
    ///
    /// A plain variable path is read, not run: `property_get` gives the value a name and an
    /// expression of its own, so the UI can ask for its children later. Anything else goes through
    /// `eval`, which runs code in the innermost frame.
    fn evaluate(&mut self, id: u64, frame: u32, expression: &str) -> Result<(), DebugError> {
        let (result, context) = if is_variable_path(expression) {
            self.read_variable(frame, expression)?
        } else {
            let result = match self.connection.command("eval", &[], Some(expression)) {
                Ok(response) => response
                    .properties
                    .into_iter()
                    .next()
                    .ok_or_else(|| "The expression has no value".to_owned()),
                Err(DebugError::Remote { message, .. }) => Err(message),
                Err(error) => return Err(error),
            };
            (result, 0)
        };
        let _ = self.events.send(Event::Evaluated {
            session: self.id,
            id,
            context,
            result,
        });
        Ok(())
    }

    /// Reads a variable path from a frame, from the locals or, for a superglobal, from Xdebug's
    /// other context; says in which one it was found.
    fn read_variable(
        &mut self,
        frame: u32,
        expression: &str,
    ) -> Result<(Result<Property, String>, u32), DebugError> {
        let depth = frame.to_string();
        let contexts: &[&str] = if expression.trim_start().starts_with("$_") {
            &["0", "1"]
        } else {
            &["0"]
        };
        let mut failure = "The variable is not defined here".to_owned();
        for (index, context) in contexts.iter().enumerate() {
            match self.connection.command(
                "property_get",
                &[
                    ("n", expression.trim()),
                    ("d", &depth),
                    ("c", context),
                    ("p", "0"),
                ],
                None,
            ) {
                Ok(response) => {
                    if let Some(property) = response.properties.into_iter().next() {
                        return Ok((Ok(property), u32::try_from(index).unwrap_or(0)));
                    }
                }
                // Xdebug cannot tell an undefined variable from a failure.
                Err(DebugError::Remote { code, message }) => {
                    if code != 300 {
                        failure = message;
                    }
                }
                Err(error) => return Err(error),
            }
        }
        Ok((Err(failure), 0))
    }

    /// The locals and the superglobals of a frame.
    fn send_frame_variables(&mut self, frame: u32) -> Result<(), DebugError> {
        self.send_variables(frame, 0, None, 0)?;
        self.send_variables(frame, 1, None, 0)
    }

    /// Reads the variables of a context of a frame, or the children of one of them, and reports
    /// them. A variable Xdebug cannot show is reported as having no children.
    fn send_variables(
        &mut self,
        frame: u32,
        context: u32,
        parent: Option<String>,
        page: u32,
    ) -> Result<(), DebugError> {
        let depth = frame.to_string();
        let context_id = context.to_string();
        let result = match &parent {
            None => self.context_variables(&depth, &context_id),
            Some(name) => {
                let page = page.to_string();
                self.connection
                    .command(
                        "property_get",
                        &[("n", name), ("d", &depth), ("c", &context_id), ("p", &page)],
                        None,
                    )
                    // The answer is the variable itself; its children are what is wanted.
                    .map(|response| {
                        response
                            .properties
                            .into_iter()
                            .next()
                            .map_or_else(Vec::new, |p| p.children)
                    })
            }
        };
        let properties = match result {
            Ok(properties) => properties,
            Err(DebugError::Remote { code, message }) => {
                tracing::warn!(code, %message, "Xdebug could not read variables");
                Vec::new()
            }
            Err(error) => return Err(error),
        };
        let _ = self.events.send(Event::Variables {
            session: self.id,
            frame,
            context,
            parent,
            page,
            properties,
        });
        Ok(())
    }

    /// The variables of a context. Xdebug's superglobals leave out `$_SESSION`, so it is asked for
    /// by name, and the list is sorted like PhpStorm shows it.
    fn context_variables(
        &mut self,
        depth: &str,
        context: &str,
    ) -> Result<Vec<Property>, DebugError> {
        let mut properties = self
            .connection
            .command("context_get", &[("d", depth), ("c", context)], None)?
            .properties;
        if context == "1" && !properties.iter().any(|p| p.name == "$_SESSION") {
            let session = self.connection.command(
                "property_get",
                &[("n", "$_SESSION"), ("d", depth), ("c", context), ("p", "0")],
                None,
            );
            if let Ok(response) = session
                && let Some(property) = response
                    .properties
                    .into_iter()
                    .find(|p| p.kind != "null" && p.kind != "uninitialized")
            {
                properties.push(property);
            }
            properties.sort_by(|a, b| a.name.cmp(&b.name));
        }
        Ok(properties)
    }

    fn set_breakpoint(
        &mut self,
        breakpoint: LineBreakpoint,
        temporary: bool,
    ) -> Result<(), DebugError> {
        let Some(uri) = self.map.to_server_uri(&breakpoint.path) else {
            tracing::warn!(path = %breakpoint.path.display(), "no path mapping covers the breakpoint");
            return Ok(());
        };
        let line = breakpoint.line.to_string();
        let mut args = vec![("t", "line"), ("f", uri.as_str()), ("n", line.as_str())];
        if temporary {
            args.push(("r", "1"));
        }
        match self.connection.command("breakpoint_set", &args, None) {
            Ok(response) => {
                if let (Some(id), false) = (response.breakpoint_id, temporary) {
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

/// Whether `text` is a plain variable path: `$name`, then any number of `->name` and `[...]`.
/// Such an expression can be read from any frame without running code.
pub(crate) fn is_variable_path(text: &str) -> bool {
    fn identifier(text: &str) -> Option<&str> {
        let end = text
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(text.len());
        let (name, rest) = text.split_at(end);
        (!name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit())).then_some(rest)
    }
    let Some(mut rest) = text.trim().strip_prefix('$').and_then(identifier) else {
        return false;
    };
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("->") {
            match identifier(after) {
                Some(next) => rest = next,
                None => return false,
            }
        } else if let Some(after) = rest.strip_prefix('[') {
            match after.split_once(']') {
                Some((index, next)) if !index.is_empty() && !index.contains(['[', '(', '$']) => {
                    rest = next;
                }
                _ => return false,
            }
        } else {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::is_variable_path;

    #[test]
    fn plain_variable_paths_are_recognised() {
        for yes in [
            "$a",
            "$this->items",
            "$a->b->c",
            "$a['x']",
            "$this->items['a'][0]",
            " $a ",
        ] {
            assert!(is_variable_path(yes), "{yes}");
        }
        for no in [
            "",
            "a",
            "$",
            "$1a",
            "$a->",
            "$a->b()",
            "count($a)",
            "$a + 1",
            "$a[",
            "$a[$b]",
            "$a['x'] . 'y'",
        ] {
            assert!(!is_variable_path(no), "{no}");
        }
    }
}
