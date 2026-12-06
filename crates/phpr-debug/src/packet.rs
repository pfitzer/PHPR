//! DBGp framing: Xdebug sends `<length> NUL <xml> NUL`, the IDE sends a line ending in NUL.

use std::io::{BufRead, Read};

use crate::error::DebugError;

/// Larger packets are refused; a variable dump of this size is not what a person looks at.
const MAX_PACKET: usize = 64 * 1024 * 1024;
/// A length has at most this many digits.
const MAX_LENGTH_DIGITS: u64 = 12;

/// Reads one packet and returns its XML.
pub(crate) fn read_packet<R: BufRead>(reader: &mut R) -> Result<String, DebugError> {
    let mut length = Vec::new();
    let read = reader
        .by_ref()
        .take(MAX_LENGTH_DIGITS + 1)
        .read_until(0, &mut length)?;
    if read == 0 {
        return Err(DebugError::Closed);
    }
    if length.pop() != Some(0) {
        return Err(DebugError::Packet("the length is not terminated".into()));
    }
    let length: usize = std::str::from_utf8(&length)
        .ok()
        .and_then(|digits| digits.parse().ok())
        .ok_or_else(|| DebugError::Packet("the length is not a number".into()))?;
    if length > MAX_PACKET {
        return Err(DebugError::Packet(format!("{length} bytes are too many")));
    }
    let mut body = vec![0; length + 1];
    reader.read_exact(&mut body)?;
    if body.pop() != Some(0) {
        return Err(DebugError::Packet("the packet is not terminated".into()));
    }
    // The XML declares ISO-8859-1 but Xdebug sends the bytes of the source: UTF-8.
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Builds the bytes of a command: `name -i <id> -flag value ... [-- <base64 data>]`.
pub(crate) fn encode_command(
    name: &str,
    transaction_id: u32,
    args: &[(&str, &str)],
    data: Option<&str>,
) -> Vec<u8> {
    use base64::Engine as _;

    let mut line = format!("{name} -i {transaction_id}");
    for (flag, value) in args {
        line.push_str(" -");
        line.push_str(flag);
        line.push(' ');
        line.push_str(&quote(value));
    }
    if let Some(data) = data {
        line.push_str(" -- ");
        line.push_str(&base64::engine::general_purpose::STANDARD.encode(data));
    }
    let mut bytes = line.into_bytes();
    bytes.push(0);
    bytes
}

/// Quotes a value that holds whitespace or quotes.
fn quote(value: &str) -> String {
    if value.is_empty() || value.contains(|c: char| c.is_whitespace() || c == '"' || c == '\\') {
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn framed(xml: &str) -> Vec<u8> {
        let mut bytes = format!("{}\0{xml}", xml.len()).into_bytes();
        bytes.push(0);
        bytes
    }

    #[test]
    fn reads_packets_one_after_another() {
        let mut bytes = framed("<a/>");
        bytes.extend(framed("<b>ä</b>"));
        let mut reader = Cursor::new(bytes);
        assert_eq!(read_packet(&mut reader).unwrap_or_default(), "<a/>");
        assert_eq!(read_packet(&mut reader).unwrap_or_default(), "<b>ä</b>");
        assert!(matches!(read_packet(&mut reader), Err(DebugError::Closed)));
    }

    #[test]
    fn rejects_a_broken_length() {
        let mut reader = Cursor::new(b"12ab\0<a/>\0".to_vec());
        assert!(matches!(
            read_packet(&mut reader),
            Err(DebugError::Packet(_))
        ));
        let mut reader = Cursor::new(b"99999999999999999999".to_vec());
        assert!(matches!(
            read_packet(&mut reader),
            Err(DebugError::Packet(_))
        ));
    }

    #[test]
    fn rejects_a_packet_without_terminator() {
        let mut reader = Cursor::new(b"4\0<a/>X".to_vec());
        assert!(matches!(
            read_packet(&mut reader),
            Err(DebugError::Packet(_))
        ));
    }

    #[test]
    fn a_truncated_packet_is_an_io_error() {
        let mut reader = Cursor::new(b"10\0<a/>".to_vec());
        assert!(matches!(read_packet(&mut reader), Err(DebugError::Io(_))));
    }

    #[test]
    fn encodes_commands() {
        let bytes = encode_command("breakpoint_set", 3, &[("t", "line"), ("n", "25")], None);
        assert_eq!(bytes, b"breakpoint_set -i 3 -t line -n 25\0");
    }

    #[test]
    fn quotes_values_with_spaces_and_quotes() {
        let bytes = encode_command(
            "breakpoint_set",
            1,
            &[("f", r#"file:///a b/"c".php"#)],
            None,
        );
        assert_eq!(
            bytes,
            b"breakpoint_set -i 1 -f \"file:///a b/\\\"c\\\".php\"\0"
        );
    }

    #[test]
    fn encodes_data_as_base64() {
        let bytes = encode_command("eval", 2, &[], Some("1+1"));
        assert_eq!(bytes, b"eval -i 2 -- MSsx\0");
    }
}
