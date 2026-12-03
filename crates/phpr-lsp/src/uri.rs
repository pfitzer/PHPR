//! Conversion between file system paths and `file://` URIs.

use std::path::{Path, PathBuf};

fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':')
}

/// The `file://` URI of an absolute path. Backslashes become slashes and every byte that is not
/// unreserved is percent-encoded (so a Windows path becomes `file:///C:/dir/a%20b.php`). A UNC
/// path keeps its host as the authority: `\\host\share\a.php` becomes `file://host/share/a.php`.
#[must_use]
pub fn path_to_uri(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let text = match text.strip_prefix("//?/UNC/") {
        Some(unc) => format!("//{unc}"),
        None => text.strip_prefix("//?/").unwrap_or(&text).to_owned(),
    };
    let mut uri = String::from("file:");
    if text.starts_with("//") {
        // The host of a UNC path is the authority; nothing to add.
    } else if text.starts_with('/') {
        uri.push_str("//");
    } else {
        uri.push_str("///");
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
    let slash = rest.find('/')?;
    // The authority is empty or `localhost` for local files, otherwise the host of a UNC path.
    let host = &rest[..slash];
    let rest = &rest[slash..];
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
    if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
        let share = format!("//{host}{text}");
        return Some(PathBuf::from(if cfg!(windows) {
            share.replace('/', "\\")
        } else {
            share
        }));
    }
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
    fn keeps_the_host_of_unc_paths() {
        assert_eq!(
            path_to_uri(Path::new(r"\\wsl.localhost\Ubuntu-24.04\home\me\a b.php")),
            "file://wsl.localhost/Ubuntu-24.04/home/me/a%20b.php"
        );
        assert_eq!(
            path_to_uri(Path::new(r"\\?\UNC\host\share\x.php")),
            "file://host/share/x.php"
        );
    }

    #[test]
    fn decodes_unc_uris() {
        let path = uri_to_path("file://wsl.localhost/Ubuntu-24.04/home/a%20b.php").unwrap();
        if cfg!(windows) {
            assert_eq!(
                path,
                PathBuf::from(r"\\wsl.localhost\Ubuntu-24.04\home\a b.php")
            );
        } else {
            assert_eq!(
                path,
                PathBuf::from("//wsl.localhost/Ubuntu-24.04/home/a b.php")
            );
        }
        assert_eq!(
            uri_to_path("file://localhost/srv/a.php"),
            Some(PathBuf::from("/srv/a.php"))
        );
    }

    #[test]
    fn round_trips_unc_paths() {
        let path = Path::new(if cfg!(windows) {
            r"\\host\share\ü ö\x.php"
        } else {
            "//host/share/ü ö/x.php"
        });
        assert_eq!(uri_to_path(&path_to_uri(path)).as_deref(), Some(path));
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
