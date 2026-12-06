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

/// Takes the two reports that follow a stop: the locals and the superglobals of frame 0.
fn both_variable_events(events: &Receiver<Event>) {
    for context in [0, 1] {
        assert!(
            matches!(
                next(events),
                Event::Variables { frame: 0, context: c, parent: None, .. } if c == context
            ),
            "variables of context {context}"
        );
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
    both_variable_events(&events);

    assert!(session.send(Control::Resume));
    assert!(matches!(next(&events), Event::Resumed { .. }));
    let Event::Finished { error, .. } = next(&events) else {
        panic!("expected the end");
    };
    assert_eq!(error, None);

    let seen = xdebug.join().unwrap();
    assert!(
        seen.iter().any(|c| c.starts_with("breakpoint_set")
            && c.contains("-t line -f file:///app/src/Cart.php -n 25")),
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
    both_variable_events(&events);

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
    // Only the questions about the request were asked; nothing that runs or steers the script.
    let received = String::from_utf8_lossy(&client.join().unwrap()).into_owned();
    assert!(!received.contains("run -i"), "{received}");
    assert!(!received.contains("breakpoint_set"), "{received}");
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

/// Plays Xdebug for a script that stops at line 25 and, after a step or a run to a cursor,
/// at line 26 of `Cart.php`.
fn stepping_xdebug(addr: SocketAddr) -> std::thread::JoinHandle<Vec<String>> {
    std::thread::spawn(move || {
        let stream = TcpStream::connect(addr).unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        writer.write_all(&packet(INIT)).unwrap();

        let mut seen = Vec::new();
        let mut stops: usize = 0;
        loop {
            let mut bytes = Vec::new();
            // The session may end by closing the socket.
            if !matches!(reader.read_until(0, &mut bytes), Ok(read) if read > 0) {
                return seen;
            }
            bytes.pop();
            let command = String::from_utf8(bytes).unwrap();
            seen.push(command.clone());
            let name = command.split(' ').next().unwrap().to_owned();
            let line = [25, 26, 27][stops.saturating_sub(1).min(2)];
            let reply = match name.as_str() {
                "breakpoint_set" => response(&command, r#"id="1001""#, ""),
                "run" | "step_over" | "step_into" | "step_out" if stops < 3 => {
                    stops += 1;
                    let line = [25, 26, 27][stops - 1];
                    response(
                        &command,
                        r#"status="break" reason="ok""#,
                        &format!(
                            r#"<xdebug:message filename="file:///app/src/Cart.php" lineno="{line}"/>"#
                        ),
                    )
                }
                "run" | "step_over" | "step_into" | "step_out" => {
                    response(&command, r#"status="stopping" reason="ok""#, "")
                }
                "stack_get" => response(
                    &command,
                    "",
                    &format!(
                        r#"<stack where="App\Cart-&gt;add" level="0" type="file" filename="file:///app/src/Cart.php" lineno="{line}"/><stack where="{{main}}" level="1" type="file" filename="file:///app/public/index.php" lineno="33"/>"#
                    ),
                ),
                "context_get" if command.contains("-c 1") => response(
                    &command,
                    r#"context="1""#,
                    r#"<property name="$_SERVER" fullname="$_SERVER" type="array" children="1" numchildren="1" page="0" pagesize="32"/><property name="$_GET" fullname="$_GET" type="array" children="0" numchildren="0" page="0" pagesize="32"/>"#,
                ),
                "property_get"
                    if command.contains("-n $nope")
                        || (command.contains("-n $_SESSION") && command.contains("-c 0")) =>
                {
                    response(
                        &command,
                        r#"status="break" reason="ok""#,
                        r#"<error code="300"><message><![CDATA[can not get property]]></message></error>"#,
                    )
                }
                "property_get" if command.contains("-n $_SESSION") => response(
                    &command,
                    "",
                    r#"<property name="$_SESSION" fullname="$_SESSION" type="array" children="1" numchildren="1" page="0" pagesize="32"><property name="cart" fullname="$_SESSION[&quot;cart&quot;]" type="int"><![CDATA[3]]></property></property>"#,
                ),
                "context_get" if command.contains("-d 1") => response(
                    &command,
                    r#"context="0""#,
                    r#"<property name="$request" fullname="$request" type="string" size="2" encoding="base64"><![CDATA[aGk=]]></property>"#,
                ),
                "context_get" => response(
                    &command,
                    r#"context="0""#,
                    r#"<property name="$sku" fullname="$sku" type="string" size="6" encoding="base64"><![CDATA[S0ItMTAw]]></property><property name="$this" fullname="$this" type="object" classname="App\Cart" children="1" numchildren="2" page="0" pagesize="32"/>"#,
                ),
                "eval" => {
                    use base64::Engine as _;
                    let data = command.split(" -- ").nth(1).unwrap();
                    let code = String::from_utf8(
                        base64::engine::general_purpose::STANDARD
                            .decode(data)
                            .unwrap(),
                    )
                    .unwrap();
                    if code == "boom" {
                        response(
                            &command,
                            r#"status="break" reason="ok""#,
                            r#"<error code="206"><message><![CDATA[error evaluating code: boom]]></message></error>"#,
                        )
                    } else {
                        response(
                            &command,
                            "",
                            &format!(
                                r#"<property type="string" size="{}" encoding="base64"><![CDATA[{}]]></property>"#,
                                code.len(),
                                base64::engine::general_purpose::STANDARD
                                    .encode(format!("got {code}"))
                            ),
                        )
                    }
                }
                "property_get" if command.contains("-n $request") => response(
                    &command,
                    "",
                    r#"<property name="$request" fullname="$request" type="int"><![CDATA[7]]></property>"#,
                ),
                "property_get" => response(
                    &command,
                    "",
                    r#"<property name="$this" fullname="$this" type="object" classname="App\Cart" children="1" numchildren="2" page="0" pagesize="32"><property name="limit" fullname="$this-&gt;limit" type="int"><![CDATA[10]]></property><property name="items" fullname="$this-&gt;items" type="array" children="0" numchildren="0"/></property>"#,
                ),
                "detach" | "stop" => return seen,
                _ => response(&command, "", ""),
            };
            writer.write_all(&reply).unwrap();
        }
    })
}

fn accept(
    listener: &Listener,
    events: &Receiver<Event>,
    sender: std::sync::mpsc::Sender<Event>,
    breakpoints: Vec<LineBreakpoint>,
) -> phpr_debug::Session {
    let _ = listener;
    let incoming = match next(events) {
        Event::Incoming(incoming) => Some(incoming),
        _ => None,
    };
    incoming.unwrap().accept(breakpoints, map(), sender)
}

#[test]
fn steps_and_reports_variables() {
    let (listener, events, sender) = listen();
    let xdebug = stepping_xdebug(listener.local_addr());
    let session = accept(&listener, &events, sender, vec![breakpoint()]);

    let Event::Stopped { frames, .. } = next(&events) else {
        panic!("expected a stop");
    };
    assert_eq!(frames[0].line, 25);
    // The variables of the innermost frame arrive unasked: the locals, then the superglobals.
    let Event::Variables {
        frame,
        context,
        parent,
        properties,
        ..
    } = next(&events)
    else {
        panic!("expected variables");
    };
    assert_eq!((frame, context, parent), (0, 0, None));
    assert_eq!(properties[0].value.as_deref(), Some("KB-100"));
    assert_eq!(properties[1].num_children, 2);
    assert!(properties[1].children.is_empty());
    let Event::Variables {
        context,
        properties,
        ..
    } = next(&events)
    else {
        panic!("expected the superglobals");
    };
    assert_eq!(context, 1);
    // `$_SESSION` is not in Xdebug's list; it is asked for and sorted in.
    assert_eq!(
        properties
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["$_GET", "$_SERVER", "$_SESSION"]
    );
    assert_eq!(properties[2].children[0].value.as_deref(), Some("3"));

    session.send(Control::LoadChildren {
        frame: 0,
        context: 0,
        full_name: "$this".into(),
        page: 0,
    });
    let Event::Variables {
        parent, properties, ..
    } = next(&events)
    else {
        panic!("expected children");
    };
    assert_eq!(parent.as_deref(), Some("$this"));
    assert_eq!(
        properties
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["limit", "items"]
    );
    assert_eq!(properties[0].value.as_deref(), Some("10"));

    session.send(Control::LoadVariables { frame: 1 });
    let Event::Variables {
        frame, properties, ..
    } = next(&events)
    else {
        panic!("expected variables");
    };
    assert_eq!((frame, properties[0].value.as_deref()), (1, Some("hi")));
    assert!(matches!(
        next(&events),
        Event::Variables {
            frame: 1,
            context: 1,
            ..
        }
    ));

    session.send(Control::StepOver);
    assert!(matches!(next(&events), Event::Resumed { .. }));
    let Event::Stopped { frames, .. } = next(&events) else {
        panic!("expected a stop after the step");
    };
    assert_eq!(frames[0].line, 26);
    both_variable_events(&events);

    session.send(Control::StepInto);
    assert!(matches!(next(&events), Event::Resumed { .. }));
    assert!(matches!(next(&events), Event::Stopped { .. }));
    both_variable_events(&events);
    session.send(Control::StepOut);
    assert!(matches!(next(&events), Event::Resumed { .. }));
    let Event::Finished { error, .. } = next(&events) else {
        panic!("expected the end");
    };
    assert_eq!(error, None);

    let seen = xdebug.join().unwrap();
    let names: Vec<_> = seen.iter().map(|c| c.split(' ').next().unwrap()).collect();
    assert!(
        names.contains(&"step_over") && names.contains(&"step_into") && names.contains(&"step_out"),
        "{seen:?}"
    );
    assert!(
        seen.iter()
            .any(|c| c.starts_with("property_get") && c.contains("-n $this -d 0 -c 0 -p 0")),
        "{seen:?}"
    );
    assert!(
        seen.iter()
            .any(|c| c.starts_with("context_get") && c.contains("-d 1 -c 0")),
        "{seen:?}"
    );
}

#[test]
fn run_to_cursor_sets_a_temporary_breakpoint() {
    let (listener, events, sender) = listen();
    let xdebug = stepping_xdebug(listener.local_addr());
    let session = accept(&listener, &events, sender, vec![breakpoint()]);
    assert!(matches!(next(&events), Event::Stopped { .. }));
    both_variable_events(&events);

    session.send(Control::RunToCursor(LineBreakpoint {
        path: PathBuf::from("/work/shop/src/Cart.php"),
        line: 26,
    }));
    assert!(matches!(next(&events), Event::Resumed { .. }));
    let Event::Stopped { frames, .. } = next(&events) else {
        panic!("expected a stop");
    };
    assert_eq!(frames[0].line, 26);
    session.stop();
    drop(session);
    let seen = xdebug.join().unwrap();
    assert!(
        seen.iter()
            .any(|c| c.starts_with("breakpoint_set") && c.contains("-n 26 -r 1")),
        "{seen:?}"
    );
}

#[test]
fn evaluates_expressions_and_reports_errors() {
    let (listener, events, sender) = listen();
    let xdebug = stepping_xdebug(listener.local_addr());
    let session = accept(&listener, &events, sender, vec![breakpoint()]);
    assert!(matches!(next(&events), Event::Stopped { .. }));
    both_variable_events(&events);

    let evaluate = |id: u64, frame: u32, expression: &str| {
        session.send(Control::Evaluate {
            id,
            frame,
            expression: expression.to_owned(),
        });
        match next(&events) {
            Event::Evaluated {
                id: answered,
                result,
                ..
            } => {
                assert_eq!(answered, id);
                result
            }
            _ => panic!("expected an evaluation"),
        }
    };
    // Code is run in the innermost frame.
    let value = evaluate(1, 0, "1+1").unwrap();
    assert_eq!(value.value.as_deref(), Some("got 1+1"));
    // A plain variable of an outer frame is read from that frame.
    let outer = evaluate(2, 1, "$request").unwrap();
    assert_eq!(outer.value.as_deref(), Some("7"));
    // Anything else runs in the innermost frame, whatever frame is chosen.
    assert_eq!(
        evaluate(3, 1, "1+2").unwrap().value.as_deref(),
        Some("got 1+2")
    );
    // Xdebug's complaint comes back as text and the session goes on.
    let error = evaluate(4, 0, "boom").unwrap_err();
    assert!(error.contains("boom"), "{error}");
    assert_eq!(
        evaluate(5, 0, "ok").unwrap().value.as_deref(),
        Some("got ok")
    );

    session.stop();
    drop(session);
    let seen = xdebug.join().unwrap();
    assert!(
        seen.iter()
            .any(|c| c.starts_with("property_get") && c.contains("-n $request -d 1 -c 0 -p 0")),
        "{seen:?}"
    );
}

/// A script that came in over HTTP: Xdebug answers the questions about the request.
#[test]
fn a_connection_tells_where_its_request_went() {
    use base64::Engine as _;

    let (listener, events, _sender) = listen();
    let addr = listener.local_addr();
    let client = std::thread::spawn(move || {
        let stream = TcpStream::connect(addr).unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        writer.write_all(&packet(INIT)).unwrap();
        loop {
            let mut bytes = Vec::new();
            if !matches!(reader.read_until(0, &mut bytes), Ok(read) if read > 0) {
                return;
            }
            bytes.pop();
            let command = String::from_utf8(bytes).unwrap();
            let value = if command.contains("SERVER_NAME") {
                Some("shop.test".to_owned())
            } else if command.contains("SERVER_PORT") {
                Some("8001".to_owned())
            } else if command.contains("REQUEST_URI") {
                Some("/api/cart/items".to_owned())
            } else {
                None
            };
            let body = match value {
                Some(value) => format!(
                    r#"<property type="string" encoding="base64"><![CDATA[{}]]></property>"#,
                    base64::engine::general_purpose::STANDARD.encode(value)
                ),
                None => String::new(),
            };
            writer.write_all(&response(&command, "", &body)).unwrap();
        }
    });
    let Event::Incoming(incoming) = next(&events) else {
        panic!("expected an incoming connection");
    };
    let request = incoming.request();
    assert_eq!(request.server_name.as_deref(), Some("shop.test"));
    assert_eq!(request.server_port, Some(8001));
    assert_eq!(request.request_uri.as_deref(), Some("/api/cart/items"));
    incoming.refuse();
    client.join().unwrap();
}

/// A script on the command line has no request: nothing is guessed.
#[test]
fn a_connection_without_a_request_has_no_request_info() {
    let (listener, events, _sender) = listen();
    let addr = listener.local_addr();
    let client = std::thread::spawn(move || {
        let stream = TcpStream::connect(addr).unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        writer.write_all(&packet(INIT)).unwrap();
        loop {
            let mut bytes = Vec::new();
            if !matches!(reader.read_until(0, &mut bytes), Ok(read) if read > 0) {
                return;
            }
            bytes.pop();
            let command = String::from_utf8(bytes).unwrap();
            let error =
                r#"<error code="300"><message><![CDATA[can not get property]]></message></error>"#;
            writer.write_all(&response(&command, "", error)).unwrap();
        }
    });
    let Event::Incoming(incoming) = next(&events) else {
        panic!("expected an incoming connection");
    };
    assert_eq!(incoming.request(), &phpr_debug::RequestInfo::default());
    incoming.refuse();
    client.join().unwrap();
}

#[test]
fn variable_paths_are_read_not_run_and_keep_their_expression() {
    let (listener, events, sender) = listen();
    let xdebug = stepping_xdebug(listener.local_addr());
    let session = accept(&listener, &events, sender, vec![breakpoint()]);
    assert!(matches!(next(&events), Event::Stopped { .. }));
    both_variable_events(&events);

    let ask = |id: u64, expression: &str| {
        session.send(Control::Evaluate {
            id,
            frame: 0,
            expression: expression.to_owned(),
        });
        match next(&events) {
            Event::Evaluated {
                context, result, ..
            } => (context, result),
            _ => panic!("expected an evaluation"),
        }
    };
    // A variable of the innermost frame is read too: its answer has an expression of its own.
    let (context, result) = ask(1, "$this");
    let this = result.unwrap();
    assert_eq!((context, this.full_name.as_str()), (0, "$this"));
    // A superglobal is looked for in Xdebug's other context.
    let (context, session_value) = ask(2, "$_SESSION");
    assert_eq!(context, 1);
    assert_eq!(session_value.unwrap().name, "$_SESSION");
    // Xdebug cannot tell an undefined variable from a failure; the user is told in words.
    let (_, undefined) = ask(3, "$nope");
    assert_eq!(undefined.unwrap_err(), "The variable is not defined here");

    session.stop();
    drop(session);
    let seen = xdebug.join().unwrap();
    assert!(
        seen.iter()
            .any(|c| c.starts_with("property_get") && c.contains("-n $this -d 0 -c 0 -p 0")),
        "{seen:?}"
    );
    assert!(
        !seen.iter().any(|c| c.starts_with("eval")),
        "reading a variable must not run code: {seen:?}"
    );
}
