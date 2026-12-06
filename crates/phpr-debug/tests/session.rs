//! A fake Xdebug against the real listener and session: connect, break, inspect, resume, end.
#![allow(clippy::unwrap_used, reason = "test code")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use phpr_debug::{Control, Event, LineBreakpoint, Listener, Mapping, PathMap};

const WAIT: Duration = Duration::from_secs(10);

fn packet(xml: &str) -> Vec<u8> {
    let mut bytes = format!("{}\0{xml}", xml.len()).into_bytes();
    bytes.push(0);
    bytes
}

fn transaction(command: &str) -> &str {
    let mut parts = command.split(' ');
    parts.by_ref().find(|part| *part == "-i");
    parts.next().unwrap()
}

fn response(command: &str, attributes: &str, body: &str) -> Vec<u8> {
    let name = command.split(' ').next().unwrap();
    packet(&format!(
        r#"<response xmlns="urn:debugger_protocol_v1" xmlns:xdebug="https://xdebug.org/dbgp/xdebug" command="{name}" transaction_id="{}" {attributes}>{body}</response>"#,
        transaction(command)
    ))
}

const INIT: &str = r#"<init xmlns="urn:debugger_protocol_v1" xmlns:xdebug="https://xdebug.org/dbgp/xdebug" fileuri="file:///app/public/index.php" language="PHP" xdebug:language_version="8.5.13" protocol_version="1.0" appid="42"><engine version="3.5.3"><![CDATA[Xdebug]]></engine></init>"#;

/// Plays Xdebug for a script that stops once on line 25 of `Cart.php`; returns the commands it saw.
fn fake_xdebug(addr: SocketAddr) -> std::thread::JoinHandle<Vec<String>> {
    std::thread::spawn(move || {
        let stream = TcpStream::connect(addr).unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        writer.write_all(&packet(INIT)).unwrap();

        let mut seen = Vec::new();
        let mut runs = 0;
        loop {
            let mut command = String::new();
            let mut bytes = Vec::new();
            if reader.read_until(0, &mut bytes).unwrap() == 0 {
                return seen;
            }
            bytes.pop();
            command.push_str(&String::from_utf8(bytes).unwrap());
            seen.push(command.clone());
            let name = command.split(' ').next().unwrap().to_owned();
            let reply = match name.as_str() {
                "breakpoint_set" => response(&command, r#"id="1001""#, ""),
                "run" if runs == 0 => {
                    runs += 1;
                    response(
                        &command,
                        r#"status="break" reason="ok""#,
                        r#"<xdebug:message filename="file:///app/src/Cart.php" lineno="25"/>"#,
                    )
                }
                "run" => response(&command, r#"status="stopping" reason="ok""#, ""),
                "stack_get" => response(
                    &command,
                    "",
                    r#"<stack where="App\Cart-&gt;add" level="0" type="file" filename="file:///app/src/Cart.php" lineno="25"/><stack where="{main}" level="1" type="file" filename="file:///app/public/index.php" lineno="33"/>"#,
                ),
                "detach" | "stop" => {
                    return seen;
                }
                _ => response(&command, "", ""),
            };
            writer.write_all(&reply).unwrap();
        }
    })
}

fn map() -> PathMap {
    PathMap::new(vec![Mapping {
        server: "/app".into(),
        local: PathBuf::from("/work/shop"),
    }])
}

fn breakpoint() -> LineBreakpoint {
    LineBreakpoint {
        path: PathBuf::from("/work/shop/src/Cart.php"),
        line: 25,
    }
}

fn next(events: &Receiver<Event>) -> Event {
    events.recv_timeout(WAIT).unwrap()
}

fn listen() -> (Listener, Receiver<Event>, std::sync::mpsc::Sender<Event>) {
    let (sender, events) = channel();
    let listener = Listener::start("127.0.0.1:0".parse().unwrap(), sender.clone()).unwrap();
    (listener, events, sender)
}

#[test]
fn stops_at_a_breakpoint_and_runs_to_the_end() {
    let (listener, events, sender) = listen();
    let xdebug = fake_xdebug(listener.local_addr());

    let Event::Incoming(incoming) = next(&events) else {
        panic!("expected an incoming connection");
    };
    assert_eq!(incoming.init().file_uri, "file:///app/public/index.php");
    assert_eq!(incoming.init().engine_version, "3.5.3");
    assert!(incoming.peer().ip().is_loopback());
    let session = incoming.accept(vec![breakpoint()], map(), sender);

    let Event::Stopped { frames, .. } = next(&events) else {
        panic!("expected a stop");
    };
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].function, "App\\Cart->add");
    assert_eq!(frames[0].line, 25);
    assert_eq!(
        frames[0].path,
        Some(PathBuf::from("/work/shop/src/Cart.php"))
    );
    assert_eq!(
        frames[1].path,
        Some(PathBuf::from("/work/shop/public/index.php"))
    );

    assert!(session.send(Control::Resume));
    assert!(matches!(next(&events), Event::Resumed { .. }));
    let Event::Finished { error, .. } = next(&events) else {
        panic!("expected the end");
    };
    assert_eq!(error, None);

    let seen = xdebug.join().unwrap();
    assert!(
        seen[0].starts_with("breakpoint_set -i 1 -t line -f file:///app/src/Cart.php -n 25"),
        "{seen:?}"
    );
    assert!(seen.iter().any(|c| c.starts_with("run")));
    assert!(seen.last().unwrap().starts_with("stop"));
}

#[test]
fn stopping_a_paused_session_detaches() {
    let (listener, events, sender) = listen();
    let xdebug = fake_xdebug(listener.local_addr());
    let Event::Incoming(incoming) = next(&events) else {
        panic!("expected an incoming connection");
    };
    let session = incoming.accept(vec![breakpoint()], map(), sender);
    assert!(matches!(next(&events), Event::Stopped { .. }));

    session.stop();
    let Event::Finished { error, .. } = next(&events) else {
        panic!("expected the end");
    };
    assert_eq!(error, None, "stopping is not an error");
    drop(session);
    xdebug.join().unwrap();
}

#[test]
fn a_refused_connection_is_closed() {
    let (listener, events, _sender) = listen();
    let addr = listener.local_addr();
    let client = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(&packet(INIT)).unwrap();
        let mut rest = Vec::new();
        stream.read_to_end(&mut rest).unwrap();
        rest
    });
    let Event::Incoming(incoming) = next(&events) else {
        panic!("expected an incoming connection");
    };
    incoming.refuse();
    assert!(client.join().unwrap().is_empty());
}

#[test]
fn a_connection_that_sends_no_init_is_ignored() {
    let (listener, events, _sender) = listen();
    let _silent = TcpStream::connect(listener.local_addr()).unwrap();
    let mut garbage = TcpStream::connect(listener.local_addr()).unwrap();
    garbage.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    assert!(events.recv_timeout(Duration::from_millis(500)).is_err());
}

#[test]
fn the_port_can_be_taken_only_once() {
    let (first, _events, sender) = listen();
    let error = Listener::start(first.local_addr(), sender).unwrap_err();
    assert!(error.to_string().contains("cannot listen on"), "{error}");
}
