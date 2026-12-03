//! Conversion between file system paths and `file://` URIs.

use std::path::{Path, PathBuf};

fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':')
}

/// The `file://` URI of an absolute path. Backslashes become slashes and every byte that is not
/// unreserved is percent-encoded (so a Windows path becomes `file:///C:/dir/a%20b.php`).
#[must_use]
pub fn path_to_uri(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let text = text.strip_prefix("//?/").unwrap_or(&text);
    let mut uri = String::from("file://");
    if !text.starts_with('/') {
        uri.push('/');
    }
    for byte in text.bytes() {
        if is_unreserved(byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// The path of a `file://` URI, or `None` for other schemes and malformed escapes.
#[must_use]
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // Skip an authority (normally empty).
    let rest = &rest[rest.find('/')?..];
    let mut bytes = Vec::with_capacity(rest.len());
    let mut input = rest.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let high = input.next()?;
            let low = input.next()?;
            let value = u8::from_str_radix(std::str::from_utf8(&[high, low]).ok()?, 16).ok()?;
            bytes.push(value);
        } else {
            bytes.push(byte);
        }
    }
    let text = String::from_utf8(bytes).ok()?;
    // `/C:/dir` is a Windows path.
    let windows = text.as_bytes().get(2) == Some(&b':') && text.as_bytes()[1].is_ascii_alphabetic();
    if windows && cfg!(windows) {
        Some(PathBuf::from(&text[1..].replace('/', "\\")))
    } else if windows {
        Some(PathBuf::from(&text[1..]))
    } else {
        Some(PathBuf::from(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_paths() {
        assert_eq!(
            path_to_uri(Path::new(r"C:\My Project\ä.php")),
            "file:///C:/My%20Project/%C3%A4.php"
        );
        assert_eq!(
            path_to_uri(Path::new("/srv/a#b.php")),
            "file:///srv/a%23b.php"
        );
        assert_eq!(path_to_uri(Path::new(r"\\?\C:\x.php")), "file:///C:/x.php");
    }

    #[test]
    fn decodes_uris() {
        assert_eq!(
            uri_to_path("file:///srv/a%23b.php"),
            Some(PathBuf::from("/srv/a#b.php"))
        );
        let windows = uri_to_path("file:///C:/My%20Project/%C3%A4.php").unwrap();
        if cfg!(windows) {
            assert_eq!(windows, PathBuf::from(r"C:\My Project\ä.php"));
        } else {
            assert_eq!(windows, PathBuf::from("C:/My Project/ä.php"));
        }
        assert_eq!(uri_to_path("http://x/y"), None);
        assert_eq!(uri_to_path("file:///a%2"), None);
        assert_eq!(uri_to_path("file:///a%zz"), None);
    }

    #[test]
    fn round_trips_unix_paths() {
        let path = Path::new("/home/me/ü ö/x y.php");
        assert_eq!(uri_to_path(&path_to_uri(path)).as_deref(), Some(path));
    }
}
