//! Listening for Xdebug: PHPR is the server, Xdebug connects when a request starts.

use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::connection::Connection;
use crate::error::DebugError;
use crate::message::{Init, RequestInfo};
use crate::path_map::PathMap;
use crate::session::{Event, LineBreakpoint, Session, SessionId};

/// How long Xdebug has to send its `init` packet.
const INIT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long Xdebug has to answer the questions about the request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(1);
/// How often the accept loop looks at the stop flag.
const POLL: Duration = Duration::from_millis(50);

static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

/// A connection from Xdebug that waits for the user: accept it or refuse it.
#[derive(Debug)]
pub struct Incoming {
    id: SessionId,
    peer: SocketAddr,
    init: Init,
    request: RequestInfo,
    connection: Connection,
}

impl Incoming {
    /// The id the session will have.
    pub fn id(&self) -> SessionId {
        self.id
    }

    /// Where the connection comes from.
    pub fn peer(&self) -> SocketAddr {
        self.peer
    }

    /// What Xdebug said: the entry script, the versions.
    pub fn init(&self) -> &Init {
        &self.init
    }

    /// What the request of the script says: server, port and URI.
    pub fn request(&self) -> &RequestInfo {
        &self.request
    }

    /// Starts the session: the breakpoints are sent, then the script runs.
    pub fn accept(
        self,
        breakpoints: Vec<LineBreakpoint>,
        path_map: PathMap,
        events: Sender<Event>,
    ) -> Session {
        Session::start(self, breakpoints, path_map, events)
    }

    /// Closes the connection; the script runs on without a debugger.
    pub fn refuse(self) {
        drop(self);
    }

    pub(crate) fn into_parts(self) -> (SessionId, Init, Connection) {
        (self.id, self.init, self.connection)
    }
}

/// Listens on one address until it is dropped.
#[derive(Debug)]
pub struct Listener {
    local_addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    /// Starts listening. Every connection that sends its `init` arrives as
    /// [`Event::Incoming`]; connections from outside the local networks are closed.
    pub fn start(addr: SocketAddr, events: Sender<Event>) -> Result<Self, DebugError> {
        let listener =
            TcpListener::bind(addr).map_err(|source| DebugError::Listen { addr, source })?;
        listener
            .set_nonblocking(true)
            .map_err(|source| DebugError::Listen { addr, source })?;
        let local_addr = listener
            .local_addr()
            .map_err(|source| DebugError::Listen { addr, source })?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new()
            .name("phpr-debug-listener".into())
            .spawn({
                let stop = Arc::clone(&stop);
                move || accept_loop(&listener, &stop, &events)
            })
            .map_err(|source| DebugError::Listen { addr, source })?;
        tracing::info!(%local_addr, "listening for debug connections");
        Ok(Self {
            local_addr,
            stop,
            thread: Some(thread),
        })
    }

    /// The address in use; useful when port 0 was asked for.
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        tracing::info!(addr = %self.local_addr, "stopped listening for debug connections");
    }
}

fn accept_loop(listener: &TcpListener, stop: &AtomicBool, events: &Sender<Event>) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, peer)) => {
                if !is_local_network(peer.ip()) {
                    tracing::warn!(%peer, "refused a debug connection from outside the local network");
                    continue;
                }
                let events = events.clone();
                let spawned = std::thread::Builder::new()
                    .name("phpr-debug-init".into())
                    .spawn(move || greet(stream, peer, &events));
                if let Err(error) = spawned {
                    tracing::error!(%error, "cannot start a thread for a debug connection");
                }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => std::thread::sleep(POLL),
            Err(error) => {
                let _ = events.send(Event::ListenerFailed {
                    message: error.to_string(),
                });
                return;
            }
        }
    }
}

/// Reads the `init` packet and hands the connection to the UI.
fn greet(stream: std::net::TcpStream, peer: SocketAddr, events: &Sender<Event>) {
    let prepared = stream
        .set_nonblocking(false)
        .and_then(|()| stream.set_read_timeout(Some(INIT_TIMEOUT)))
        .and_then(|()| Connection::new(stream));
    let mut connection = match prepared {
        Ok(connection) => connection,
        Err(error) => {
            tracing::warn!(%peer, %error, "cannot use a debug connection");
            return;
        }
    };
    let init = match connection.read_init() {
        Ok(init) => init,
        Err(error) => {
            tracing::warn!(%peer, %error, "no init packet from a debug connection");
            return;
        }
    };
    // Where the request goes lets the user tell the connections apart.
    if let Ok(socket) = connection.shutdown_handle() {
        let _ = socket.set_read_timeout(Some(REQUEST_TIMEOUT));
    }
    let request = connection.request_info();
    // The timeout was for the greeting only: a script may run for minutes.
    if let Ok(socket) = connection.shutdown_handle() {
        let _ = socket.set_read_timeout(None);
    }
    let id = SessionId(NEXT_SESSION.fetch_add(1, Ordering::SeqCst));
    tracing::info!(%peer, file = %init.file_uri, "incoming debug connection");
    let _ = events.send(Event::Incoming(Box::new(Incoming {
        id,
        peer,
        init,
        request,
        connection,
    })));
}

/// Whether an address is on this machine or on a private network (a container, WSL, a LAN).
pub fn is_local_network(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(mapped) => is_local_network(IpAddr::V4(mapped)),
            None => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn local_networks_are_allowed() {
        for address in [
            "127.0.0.1",
            "10.0.0.5",
            "172.19.60.33",
            "192.168.1.2",
            "169.254.1.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:192.168.1.2",
        ] {
            assert!(is_local_network(ip(address)), "{address}");
        }
    }

    #[test]
    fn public_addresses_are_refused() {
        for address in ["8.8.8.8", "93.184.216.34", "2001:db8::1", "::ffff:8.8.8.8"] {
            assert!(!is_local_network(ip(address)), "{address}");
        }
    }
}
