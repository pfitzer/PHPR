//! DBGp spike: listen, accept one Xdebug connection, set a line breakpoint, run, and print the
//! stop, the stack and the local variables. Usage: `xdebug-dbgp-spike <bind addr> <file uri> <line>`.
//! Dependency-free on purpose: it measures what a DBGp client has to do by hand.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Instant;

/// Reads one DBGp packet: `<length> NUL <xml> NUL`.
fn read_packet(reader: &mut BufReader<TcpStream>) -> std::io::Result<String> {
    let mut len = Vec::new();
    reader.read_until(0, &mut len)?;
    len.pop();
    let len: usize = String::from_utf8_lossy(&len).parse().unwrap_or(0);
    let mut body = vec![0u8; len + 1];
    reader.read_exact(&mut body)?;
    body.pop();
    Ok(String::from_utf8_lossy(&body).into_owned())
}

fn send(stream: &mut TcpStream, command: &str) -> std::io::Result<()> {
    println!("-> {command}");
    stream.write_all(command.as_bytes())?;
    stream.write_all(&[0])
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let bind = args.next().unwrap_or_else(|| "127.0.0.1:9003".into());
    let uri = args.next().unwrap_or_default();
    let line = args.next().unwrap_or_else(|| "1".into());

    let listener = TcpListener::bind(&bind)?;
    println!("listening on {bind}");
    let started = Instant::now();
    let (stream, peer) = listener.accept()?;
    println!("connection from {peer} after {:?}", started.elapsed());
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);

    println!("<- {}", read_packet(&mut reader)?);
    let mut id = 0;
    for command in [
        format!("breakpoint_set -i {{}} -t line -f {uri} -n {line}"),
        "run -i {}".to_string(),
        "stack_get -i {}".to_string(),
        "context_get -i {} -c 0".to_string(),
        "run -i {}".to_string(),
    ] {
        id += 1;
        send(&mut writer, &command.replace("{}", &id.to_string()))?;
        println!("<- {}", read_packet(&mut reader)?);
    }
    Ok(())
}
