//! JSON-RPC over a byte stream: request/response correlation, notifications and the answers to
//! requests that the server sends to the client.

use std::collections::HashMap;
use std::fmt;
use std::io::{BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::error::LspError;
use crate::framing::{read_message, write_message};

/// JSON-RPC error code: the method is not supported.
const METHOD_NOT_FOUND: i64 = -32601;

/// How often a long wait looks whether it should go on.
const WAIT_SLICE: Duration = Duration::from_millis(100);

/// The error object of a failed response.
#[derive(Debug, Clone, PartialEq)]
pub struct ResponseError {
    /// The JSON-RPC error code.
    pub code: i64,
    /// A short description.
    pub message: String,
    /// Optional additional data.
    pub data: Option<Value>,
}

impl fmt::Display for ResponseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (code {})", self.message, self.code)
    }
}

/// A notification from the server.
#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    /// The method name, e.g. `textDocument/publishDiagnostics`.
    pub method: String,
    /// The parameters (`Value::Null` if absent).
    pub params: Value,
}

type Response = Result<Value, ResponseError>;
type Pending = Arc<Mutex<HashMap<i64, Sender<Response>>>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One connection to a server. Cheap to share: all methods take `&self`.
pub struct Connection {
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    pending: Pending,
    next_id: AtomicI64,
    closed: Arc<AtomicBool>,
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection")
            .field("closed", &self.is_closed())
            .finish_non_exhaustive()
    }
}

impl Connection {
    /// Starts a connection on a pair of streams. A thread reads the messages until the stream
    /// ends. Returns the connection and the receiver of the server's notifications.
    ///
    /// # Errors
    /// Returns an error if the reader thread cannot be started.
    pub fn new<R, W>(
        reader: R,
        writer: W,
    ) -> Result<(Arc<Connection>, Receiver<Notification>), LspError>
    where
        R: Read + Send + 'static,
        W: Write + Send + 'static,
    {
        let writer: Arc<Mutex<Box<dyn Write + Send>>> = Arc::new(Mutex::new(Box::new(writer)));
        let pending: Pending = Arc::default();
        let closed = Arc::new(AtomicBool::new(false));
        let (notify_tx, notify_rx) = mpsc::channel();
        let connection = Arc::new(Connection {
            writer: Arc::clone(&writer),
            pending: Arc::clone(&pending),
            next_id: AtomicI64::new(1),
            closed: Arc::clone(&closed),
        });
        std::thread::Builder::new()
            .name("phpr-lsp-reader".into())
            .spawn(move || {
                read_loop(BufReader::new(reader), &writer, &pending, &notify_tx);
                closed.store(true, Ordering::SeqCst);
                // Dropping the senders wakes up everyone who waits for an answer.
                lock(&pending).clear();
            })?;
        Ok((connection, notify_rx))
    }

    /// Whether the stream ended (the server exited or the pipe broke).
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Sends a request. The answer is collected with [`PendingRequest::wait`].
    ///
    /// # Errors
    /// Returns an error if the connection is closed or writing fails.
    pub fn request(
        self: &Arc<Self>,
        method: &str,
        params: Value,
    ) -> Result<PendingRequest, LspError> {
        if self.is_closed() {
            return Err(LspError::Closed);
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        lock(&self.pending).insert(id, tx);
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        if let Err(err) = self.write(&message) {
            lock(&self.pending).remove(&id);
            return Err(err);
        }
        Ok(PendingRequest {
            id,
            rx,
            connection: Arc::clone(self),
        })
    }

    /// Sends a notification.
    ///
    /// # Errors
    /// Returns an error if the connection is closed or writing fails.
    pub fn notify(&self, method: &str, params: Value) -> Result<(), LspError> {
        if self.is_closed() {
            return Err(LspError::Closed);
        }
        self.write(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
    }

    fn write(&self, message: &Value) -> Result<(), LspError> {
        write_message(&mut **lock(&self.writer), message).inspect_err(|_| {
            self.closed.store(true, Ordering::SeqCst);
        })
    }

    fn forget(&self, id: i64) {
        lock(&self.pending).remove(&id);
    }
}

/// A request that was sent and is not answered yet.
#[derive(Debug)]
pub struct PendingRequest {
    id: i64,
    rx: Receiver<Response>,
    connection: Arc<Connection>,
}

impl PendingRequest {
    /// The JSON-RPC id of the request.
    #[must_use]
    pub fn id(&self) -> i64 {
        self.id
    }

    /// Waits for the answer. After the timeout the request is cancelled (`$/cancelRequest`) and
    /// a late answer is dropped.
    ///
    /// # Errors
    /// [`LspError::Timeout`], [`LspError::Closed`] if the connection ended, or
    /// [`LspError::Server`] if the server answered with an error.
    pub fn wait(self, timeout: Duration) -> Result<Value, LspError> {
        self.wait_while(timeout, || true)
    }

    /// Like [`wait`](Self::wait), but looks every [`WAIT_SLICE`] whether `keep_waiting` still holds.
    /// If it does not, the request is cancelled too.
    ///
    /// # Errors
    /// As [`wait`](Self::wait), and [`LspError::Cancelled`] if `keep_waiting` turned false.
    pub fn wait_while(
        self,
        timeout: Duration,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Value, LspError> {
        let deadline = Instant::now() + timeout;
        loop {
            if !keep_waiting() {
                self.cancel();
                return Err(LspError::Cancelled);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left.min(WAIT_SLICE)) {
                Ok(response) => return response.map_err(LspError::Server),
                Err(mpsc::RecvTimeoutError::Timeout) if left > WAIT_SLICE => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    self.cancel();
                    return Err(LspError::Timeout);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(LspError::Closed),
            }
        }
    }

    /// The answer if it has arrived, without waiting.
    ///
    /// # Errors
    /// [`LspError::Closed`] if the connection ended, [`LspError::Server`] for an error answer.
    pub fn try_take(&self) -> Result<Option<Value>, LspError> {
        match self.rx.try_recv() {
            Ok(response) => response.map(Some).map_err(LspError::Server),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err(LspError::Closed),
        }
    }

    /// Tells the server that the answer is no longer needed and forgets the request.
    pub fn cancel(&self) {
        self.connection.forget(self.id);
        // A failed cancel notification only means the connection is gone.
        let _ = self
            .connection
            .notify("$/cancelRequest", json!({"id": self.id}));
    }
}

fn read_loop<R: Read>(
    mut reader: BufReader<R>,
    writer: &Mutex<Box<dyn Write + Send>>,
    pending: &Pending,
    notifications: &Sender<Notification>,
) {
    loop {
        let message = match read_message(&mut reader) {
            Ok(Some(message)) => message,
            Ok(None) => return,
            Err(err) => {
                tracing::warn!(%err, "language server connection broke");
                return;
            }
        };
        let method = message.get("method").and_then(Value::as_str);
        match (method, message.get("id")) {
            (Some(method), Some(id)) => {
                let reply = match answer_server_request(method, message.get("params")) {
                    Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                    Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": {
                        "code": error.code, "message": error.message}}),
                };
                if write_message(&mut **lock(writer), &reply).is_err() {
                    return;
                }
            }
            (Some(method), None) => {
                let _ = notifications.send(Notification {
                    method: method.to_owned(),
                    params: message.get("params").cloned().unwrap_or(Value::Null),
                });
            }
            (None, Some(id)) => {
                let Some(id) = id.as_i64() else {
                    tracing::debug!(%id, "response with an id that was not sent by the client");
                    continue;
                };
                let response = match message.get("error") {
                    Some(error) => Err(ResponseError {
                        code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
                        message: error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        data: error.get("data").cloned(),
                    }),
                    None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                };
                if let Some(waiter) = lock(pending).remove(&id) {
                    let _ = waiter.send(response);
                }
            }
            (None, None) => tracing::debug!("ignoring a message without method and id"),
        }
    }
}

/// The client's answers to requests of the server. The client has no settings and accepts every
/// registration, so the answers are trivial.
fn answer_server_request(method: &str, params: Option<&Value>) -> Result<Value, ResponseError> {
    match method {
        "workspace/configuration" => {
            let count = params
                .and_then(|p| p.get("items"))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Ok(Value::Array(vec![Value::Null; count]))
        }
        "client/registerCapability"
        | "client/unregisterCapability"
        | "window/workDoneProgress/create" => Ok(Value::Null),
        _ => Err(ResponseError {
            code: METHOD_NOT_FOUND,
            message: format!("the client does not handle `{method}`"),
            data: None,
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, pipe};

    use super::*;

    /// A fake server on the other end of two pipes.
    fn fake_server<F>(behavior: F) -> (Arc<Connection>, Receiver<Notification>)
    where
        F: FnOnce(&mut BufReader<std::io::PipeReader>, &mut std::io::PipeWriter) + Send + 'static,
    {
        let (client_in, mut server_out) = pipe().unwrap();
        let (server_in, client_out) = pipe().unwrap();
        std::thread::spawn(move || {
            let mut server_in = BufReader::new(server_in);
            behavior(&mut server_in, &mut server_out);
        });
        Connection::new(client_in, client_out).unwrap()
    }

    #[test]
    fn matches_responses_to_requests() {
        let (connection, _notifications) = fake_server(|input, output| {
            for _ in 0..2 {
                let request = read_message(input).unwrap().unwrap();
                let reply = json!({"jsonrpc": "2.0", "id": request["id"],
                    "result": request["params"]["n"]});
                write_message(output, &reply).unwrap();
            }
        });
        let first = connection.request("echo", json!({"n": 1})).unwrap();
        let second = connection.request("echo", json!({"n": 2})).unwrap();
        assert_eq!(second.wait(Duration::from_secs(5)).unwrap(), json!(2));
        assert_eq!(first.wait(Duration::from_secs(5)).unwrap(), json!(1));
    }

    #[test]
    fn reports_error_responses() {
        let (connection, _n) = fake_server(|input, output| {
            let request = read_message(input).unwrap().unwrap();
            let reply = json!({"jsonrpc": "2.0", "id": request["id"],
                "error": {"code": -32800, "message": "cancelled"}});
            write_message(output, &reply).unwrap();
        });
        let err = connection
            .request("x", Value::Null)
            .unwrap()
            .wait(Duration::from_secs(5))
            .unwrap_err();
        assert!(matches!(err, LspError::Server(e) if e.code == -32800));
    }

    #[test]
    fn delivers_notifications_and_answers_server_requests() {
        let (connection, notifications) = fake_server(|input, output| {
            write_message(
                output,
                &json!({"jsonrpc": "2.0", "method": "window/logMessage",
                "params": {"message": "hi"}}),
            )
            .unwrap();
            write_message(
                output,
                &json!({"jsonrpc": "2.0", "id": "a", "method":
                "workspace/configuration", "params": {"items": [{}, {}]}}),
            )
            .unwrap();
            write_message(
                output,
                &json!({"jsonrpc": "2.0", "id": 7, "method": "unknown"}),
            )
            .unwrap();
            let configuration = read_message(input).unwrap().unwrap();
            assert_eq!(configuration["id"], "a");
            assert_eq!(configuration["result"], json!([null, null]));
            let unknown = read_message(input).unwrap().unwrap();
            assert_eq!(unknown["error"]["code"], METHOD_NOT_FOUND);
        });
        let note = notifications.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(note.method, "window/logMessage");
        assert_eq!(note.params["message"], "hi");
        drop(connection);
    }

    #[test]
    fn timeout_cancels_the_request() {
        let (connection, _n) = fake_server(|input, _output| {
            let request = read_message(input).unwrap().unwrap();
            let cancel = read_message(input).unwrap().unwrap();
            assert_eq!(cancel["method"], "$/cancelRequest");
            assert_eq!(cancel["params"]["id"], request["id"]);
        });
        let err = connection
            .request("slow", Value::Null)
            .unwrap()
            .wait(Duration::from_millis(100))
            .unwrap_err();
        assert!(matches!(err, LspError::Timeout));
    }

    #[test]
    fn a_wait_can_be_called_off() {
        let (connection, _n) = fake_server(|input, _output| {
            let request = read_message(input).unwrap().unwrap();
            let cancel = read_message(input).unwrap().unwrap();
            assert_eq!(cancel["method"], "$/cancelRequest");
            assert_eq!(cancel["params"]["id"], request["id"]);
        });
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            flag.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let err = connection
            .request("slow", Value::Null)
            .unwrap()
            .wait_while(Duration::from_secs(30), || !stop.load(Ordering::SeqCst))
            .unwrap_err();
        assert!(matches!(err, LspError::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_closed_stream_fails_waiting_requests() {
        let (connection, _n) = fake_server(|input, _output| {
            let _ = read_message(input);
            // Dropping the output closes the stream.
        });
        let err = connection
            .request("x", Value::Null)
            .unwrap()
            .wait(Duration::from_secs(5))
            .unwrap_err();
        assert!(matches!(err, LspError::Closed));
        assert!(matches!(
            connection.notify("x", Value::Null),
            Err(LspError::Closed)
        ));
    }
}
