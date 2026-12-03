//! The base protocol: `Content-Length` framed JSON messages.

use std::io::{BufRead, Read, Write};

use serde_json::Value;

use crate::error::LspError;

/// Messages larger than this are rejected instead of allocated.
pub(crate) const MAX_MESSAGE_BYTES: usize = 256 * 1024 * 1024;

/// Writes one framed message and flushes.
pub(crate) fn write_message<W: Write + ?Sized>(
    writer: &mut W,
    message: &Value,
) -> Result<(), LspError> {
    let body = serde_json::to_vec(message)?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()?;
    Ok(())
}

/// Reads one framed message. `Ok(None)` means the stream ended cleanly between messages.
pub(crate) fn read_message<R: BufRead>(reader: &mut R) -> Result<Option<Value>, LspError> {
    let mut length: Option<usize> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return if length.is_none() {
                Ok(None)
            } else {
                Err(LspError::Protocol("stream ended inside a header".into()))
            };
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            if length.is_some() {
                break;
            }
            return Err(LspError::Protocol("header without Content-Length".into()));
        }
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            length = Some(
                value
                    .trim()
                    .parse()
                    .map_err(|_| LspError::Protocol(format!("bad Content-Length `{value}`")))?,
            );
        }
    }
    let length = length.unwrap_or(0);
    if length > MAX_MESSAGE_BYTES {
        return Err(LspError::Protocol(format!(
            "message of {length} bytes exceeds the limit"
        )));
    }
    let mut body = Vec::new();
    reader.take(length as u64).read_to_end(&mut body)?;
    if body.len() != length {
        return Err(LspError::Protocol("stream ended inside a message".into()));
    }
    Ok(Some(serde_json::from_slice(&body)?))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use serde_json::json;

    use super::*;

    #[test]
    fn round_trips_messages() {
        let mut bytes = Vec::new();
        write_message(&mut bytes, &json!({"a": 1, "text": "ä€😀"})).unwrap();
        write_message(&mut bytes, &json!([2])).unwrap();
        let mut reader = Cursor::new(bytes);
        assert_eq!(
            read_message(&mut reader).unwrap(),
            Some(json!({"a": 1, "text": "ä€😀"}))
        );
        assert_eq!(read_message(&mut reader).unwrap(), Some(json!([2])));
        assert_eq!(read_message(&mut reader).unwrap(), None);
    }

    #[test]
    fn ignores_other_headers_and_case() {
        let raw = b"content-type: x\r\nCONTENT-LENGTH: 2\r\n\r\n{}";
        assert_eq!(
            read_message(&mut Cursor::new(&raw[..])).unwrap(),
            Some(json!({}))
        );
    }

    #[test]
    fn rejects_malformed_input() {
        for raw in [
            &b"X: 1\r\n\r\n"[..],
            b"Content-Length: abc\r\n\r\n",
            b"Content-Length: 10\r\n\r\n{}",
            b"Content-Length: 5",
            b"Content-Length: 999999999999\r\n\r\n",
            b"Content-Length: 3\r\n\r\nabc",
        ] {
            assert!(read_message(&mut Cursor::new(raw)).is_err(), "{raw:?}");
        }
    }
}
