//! One TCP connection to Xdebug: commands go out, the matching response comes back.

use std::io::{BufReader, Write};
use std::net::TcpStream;

use crate::error::DebugError;
use crate::message::{Init, Message, RequestInfo, Response, parse_message};
use crate::packet::{encode_command, read_packet};

/// A connection that has been accepted. It is used by one thread at a time.
#[derive(Debug)]
pub(crate) struct Connection {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    next_id: u32,
}

impl Connection {
    pub(crate) fn new(stream: TcpStream) -> std::io::Result<Self> {
        let writer = stream.try_clone()?;
        Ok(Self {
            reader: BufReader::new(stream),
            writer,
            next_id: 1,
        })
    }

    /// A second handle to the socket, used to end a running session from another thread.
    pub(crate) fn shutdown_handle(&self) -> std::io::Result<TcpStream> {
        self.writer.try_clone()
    }

    /// Reads the `init` packet Xdebug sends first.
    pub(crate) fn read_init(&mut self) -> Result<Init, DebugError> {
        match parse_message(&read_packet(&mut self.reader)?)? {
            Message::Init(init) => Ok(init),
            _ => Err(DebugError::Message("the first packet is not init".into())),
        }
    }

    /// Reads the request of the connection from `$_SERVER`. Whatever cannot be read stays empty:
    /// the script may run on the command line, and a wrong guess is worse than none. The first
    /// answer that does not come ends the attempt.
    pub(crate) fn request_info(&mut self) -> RequestInfo {
        let mut values: [Option<String>; 3] = [None, None, None];
        for (slot, name) in values
            .iter_mut()
            .zip(["SERVER_NAME", "SERVER_PORT", "REQUEST_URI"])
        {
            let expression = format!("$_SERVER['{name}']");
            match self.command(
                "property_get",
                &[("n", &expression), ("d", "0"), ("c", "1"), ("p", "0")],
                None,
            ) {
                Ok(response) => {
                    *slot = response
                        .properties
                        .into_iter()
                        .next()
                        .and_then(|property| property.value)
                        .filter(|value| !value.is_empty());
                }
                Err(DebugError::Remote { .. }) => {}
                Err(_) => break,
            }
        }
        let [server_name, port, request_uri] = values;
        RequestInfo {
            server_name,
            server_port: port.and_then(|port| port.parse().ok()),
            request_uri,
        }
    }

    /// Sends a command and waits for its response; packets that answer nothing are skipped.
    /// A response that carries an error becomes [`DebugError::Remote`].
    pub(crate) fn command(
        &mut self,
        name: &str,
        args: &[(&str, &str)],
        data: Option<&str>,
    ) -> Result<Response, DebugError> {
        let id = self.next_id;
        self.next_id += 1;
        self.writer
            .write_all(&encode_command(name, id, args, data))?;
        self.writer.flush()?;
        loop {
            let message = parse_message(&read_packet(&mut self.reader)?)?;
            let Message::Response(response) = message else {
                continue;
            };
            if response.transaction_id != id {
                tracing::debug!(
                    expected = id,
                    got = response.transaction_id,
                    "stale response"
                );
                continue;
            }
            return match response.error {
                Some((code, message)) => Err(DebugError::Remote { code, message }),
                None => Ok(response),
            };
        }
    }
}
