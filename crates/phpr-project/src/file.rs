//! Reading and writing text files: encoding detection, byte order marks, atomic saves.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};

/// Bytes of a file that the encoding detector looks at.
const DETECTION_LIMIT: usize = 4 * 1024 * 1024;

/// Failure to read or write a file.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    /// A file system operation failed.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The file is read-only.
    #[error("{0}: the file is read-only")]
    ReadOnly(PathBuf),
    /// The text contains characters that the file's encoding cannot represent; nothing was
    /// written.
    #[error("{path}: the text cannot be represented in {encoding}")]
    Unrepresentable {
        /// The file.
        path: PathBuf,
        /// The encoding of the file.
        encoding: String,
    },
}

/// The encoding of a file and whether it starts with a byte order mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileEncoding {
    encoding: &'static Encoding,
    /// Whether the file has a byte order mark (kept when saving).
    pub bom: bool,
}

impl FileEncoding {
    /// UTF-8 without a byte order mark: the default.
    pub const UTF8: FileEncoding = FileEncoding {
        encoding: UTF_8,
        bom: false,
    };

    /// The encoding with the given label (`utf-8`, `windows-1252`, ...), if it is known.
    pub fn from_label(label: &str, bom: bool) -> Option<FileEncoding> {
        Encoding::for_label(label.as_bytes()).map(|encoding| FileEncoding { encoding, bom })
    }

    /// The name of the encoding as the status bar shows it (`UTF-8`, `windows-1252`).
    pub fn name(&self) -> &'static str {
        self.encoding.name()
    }

    /// The name with a hint for the byte order mark (`UTF-8 BOM`).
    pub fn display_name(&self) -> String {
        if self.bom {
            format!("{} BOM", self.name())
        } else {
            self.name().to_owned()
        }
    }
}

/// Size and modification time of a file; two different stamps mean the file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl FileStamp {
    /// The stamp of a file, or `None` if it does not exist or cannot be read.
    pub fn of(path: &Path) -> Option<FileStamp> {
        let metadata = std::fs::metadata(path).ok()?;
        Some(FileStamp {
            modified: metadata.modified().ok(),
            len: metadata.len(),
        })
    }
}

/// A text file read from disk.
#[derive(Debug, Clone)]
pub struct LoadedFile {
    /// The decoded text; line breaks are exactly as in the file.
    pub text: String,
    /// The detected encoding.
    pub encoding: FileEncoding,
    /// Whether the file is read-only.
    pub read_only: bool,
    /// The stamp of the file when it was read.
    pub stamp: Option<FileStamp>,
    /// Whether bytes that are not valid in the encoding were replaced (saving would change them).
    pub lossy: bool,
}

fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> FileError + '_ {
    move |source| FileError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Reads a text file. The encoding comes from the byte order mark, else UTF-8 if the bytes are
/// valid UTF-8, else the best guess of a detector (usually a legacy single-byte encoding).
///
/// # Errors
/// Returns an error if the file cannot be read.
pub fn read_file(path: &Path) -> Result<LoadedFile, FileError> {
    let bytes = std::fs::read(path).map_err(io_error(path))?;
    let metadata = std::fs::metadata(path).map_err(io_error(path))?;
    let stamp = FileStamp::of(path);
    let read_only = metadata.permissions().readonly();
    let (text, encoding, lossy) = decode(&bytes);
    Ok(LoadedFile {
        text,
        encoding,
        read_only,
        stamp,
        lossy,
    })
}

/// Decodes bytes, detecting the encoding. Returns the text, the encoding and whether invalid bytes
/// were replaced.
pub fn decode(bytes: &[u8]) -> (String, FileEncoding, bool) {
    if let Some((encoding, bom_length)) = Encoding::for_bom(bytes) {
        let (text, had_errors) = encoding.decode_without_bom_handling(&bytes[bom_length..]);
        return (
            text.into_owned(),
            FileEncoding {
                encoding,
                bom: true,
            },
            had_errors,
        );
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return (text.to_owned(), FileEncoding::UTF8, false);
    }
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    let sample = &bytes[..bytes.len().min(DETECTION_LIMIT)];
    detector.feed(sample, sample.len() == bytes.len());
    // UTF-8 is excluded: the bytes are not valid UTF-8.
    let encoding = detector.guess(None, chardetng::Utf8Detection::Deny);
    let (text, had_errors) = encoding.decode_without_bom_handling(bytes);
    (
        text.into_owned(),
        FileEncoding {
            encoding,
            bom: false,
        },
        had_errors,
    )
}

/// Encodes text for writing. Fails if the encoding cannot represent a character.
fn encode(text: &str, encoding: FileEncoding) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() + 3);
    let utf16 = |little_endian: bool, bytes: &mut Vec<u8>| {
        if encoding.bom {
            bytes.extend_from_slice(if little_endian {
                &[0xFF, 0xFE]
            } else {
                &[0xFE, 0xFF]
            });
        }
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&if little_endian {
                unit.to_le_bytes()
            } else {
                unit.to_be_bytes()
            });
        }
    };
    if encoding.encoding == UTF_16LE {
        utf16(true, &mut bytes);
    } else if encoding.encoding == UTF_16BE {
        utf16(false, &mut bytes);
    } else if encoding.encoding == UTF_8 {
        if encoding.bom {
            bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        }
        bytes.extend_from_slice(text.as_bytes());
    } else {
        let (encoded, _, had_errors) = encoding.encoding.encode(text);
        if had_errors {
            return None;
        }
        bytes.extend_from_slice(&encoded);
    }
    Some(bytes)
}

/// Writes `text` to `path` in the given encoding, replacing the file atomically: the data goes to
/// a temporary file next to it (with the permissions of the old file), which is then renamed over
/// the target. A symbolic link is followed, so the link stays a link. Returns the stamp of the new
/// file.
///
/// # Errors
/// Returns an error if the file is read-only, the text cannot be represented in the encoding, or
/// writing fails; the old file is then unchanged.
pub fn write_file(
    path: &Path,
    text: &str,
    encoding: FileEncoding,
) -> Result<Option<FileStamp>, FileError> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let existing = std::fs::metadata(&target).ok();
    if existing
        .as_ref()
        .is_some_and(|metadata| metadata.permissions().readonly())
    {
        return Err(FileError::ReadOnly(path.to_owned()));
    }
    let bytes = encode(text, encoding).ok_or_else(|| FileError::Unrepresentable {
        path: path.to_owned(),
        encoding: encoding.name().to_owned(),
    })?;
    let mut temporary = target.as_os_str().to_owned();
    temporary.push(".phpr-tmp");
    let temporary = PathBuf::from(temporary);
    let result = (|| {
        let mut file = std::fs::File::create(&temporary).map_err(io_error(path))?;
        file.write_all(&bytes).map_err(io_error(path))?;
        file.sync_all().map_err(io_error(path))?;
        drop(file);
        if let Some(metadata) = &existing {
            std::fs::set_permissions(&temporary, metadata.permissions()).map_err(io_error(path))?;
        }
        std::fs::rename(&temporary, &target).map_err(io_error(path))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result?;
    Ok(FileStamp::of(&target))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> TempDir {
            let dir = std::env::temp_dir().join(format!("phpr-file-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create temp dir");
            TempDir(dir)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn utf8_round_trips_with_mixed_line_endings() {
        let dir = TempDir::new("utf8");
        let path = dir.path("a.php");
        let text = "<?php\r\n// \u{e9}\u{20ac}\n$a = 1;\r";
        write_file(&path, text, FileEncoding::UTF8).expect("write");
        let loaded = read_file(&path).expect("read");
        assert_eq!(loaded.text, text);
        assert_eq!(loaded.encoding, FileEncoding::UTF8);
        assert!(!loaded.lossy && !loaded.read_only);
        assert_eq!(std::fs::read(&path).expect("bytes"), text.as_bytes());
    }

    #[test]
    fn byte_order_marks_are_detected_and_kept() {
        let dir = TempDir::new("bom");
        for (label, bom_bytes) in [
            ("utf-8", &[0xEF, 0xBB, 0xBF][..]),
            ("utf-16le", &[0xFF, 0xFE][..]),
            ("utf-16be", &[0xFE, 0xFF][..]),
        ] {
            let path = dir.path(label);
            let encoding = FileEncoding::from_label(label, true).expect("known");
            let text = "a\u{e9}\u{1f600}\n";
            write_file(&path, text, encoding).expect("write");
            let bytes = std::fs::read(&path).expect("bytes");
            assert!(bytes.starts_with(bom_bytes), "{label}");
            let loaded = read_file(&path).expect("read");
            assert_eq!(loaded.text, text, "{label}");
            assert!(loaded.encoding.bom, "{label}");
            assert_eq!(loaded.encoding.name(), encoding.name());
            // Saving again gives the same bytes.
            write_file(&path, &loaded.text, loaded.encoding).expect("rewrite");
            assert_eq!(std::fs::read(&path).expect("bytes"), bytes, "{label}");
        }
    }

    #[test]
    fn legacy_encodings_are_detected_and_written_back_unchanged() {
        let dir = TempDir::new("legacy");
        let path = dir.path("latin.txt");
        let text = "Gr\u{fc}\u{df}e aus K\u{f6}ln: die sch\u{f6}ne Stra\u{df}e geh\u{f6}rt allen, \
                    und M\u{e4}dchen und J\u{fc}ngen spielen dort gern.\n";
        let encoding = FileEncoding::from_label("windows-1252", false).expect("known");
        write_file(&path, text, encoding).expect("write");
        let bytes = std::fs::read(&path).expect("bytes");
        assert!(std::str::from_utf8(&bytes).is_err());
        let loaded = read_file(&path).expect("read");
        assert_eq!(loaded.encoding.name(), "windows-1252");
        assert_eq!(loaded.text, text);
        write_file(&path, &loaded.text, loaded.encoding).expect("rewrite");
        assert_eq!(std::fs::read(&path).expect("bytes"), bytes);
    }

    #[test]
    fn invalid_bytes_are_reported_as_lossy() {
        let (text, _encoding, _) = decode(&[0x61, 0xFF, 0xFE, 0x62, 0xC3]);
        assert!(!text.is_empty());
        // UTF-16 with a stray byte after the mark.
        let (_, encoding, lossy) = decode(&[0xFF, 0xFE, 0x61, 0x00, 0x62]);
        assert!(encoding.bom);
        assert!(lossy);
    }

    #[test]
    fn text_that_the_encoding_cannot_hold_is_not_written() {
        let dir = TempDir::new("unrepresentable");
        let path = dir.path("a.txt");
        std::fs::write(&path, "old").expect("seed");
        let encoding = FileEncoding::from_label("windows-1252", false).expect("known");
        let result = write_file(&path, "\u{65e5}\u{672c}", encoding);
        assert!(matches!(result, Err(FileError::Unrepresentable { .. })));
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "old");
        assert!(!dir.path("a.txt.phpr-tmp").exists());
    }

    // The file lives in a temporary directory; clearing the flag lets the cleanup delete it.
    #[allow(clippy::permissions_set_readonly_false)]
    #[test]
    fn read_only_files_are_not_overwritten() {
        let dir = TempDir::new("readonly");
        let path = dir.path("a.txt");
        std::fs::write(&path, "old").expect("seed");
        let mut permissions = std::fs::metadata(&path).expect("meta").permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions.clone()).expect("chmod");
        assert!(read_file(&path).expect("read").read_only);
        assert!(matches!(
            write_file(&path, "new", FileEncoding::UTF8),
            Err(FileError::ReadOnly(_))
        ));
        permissions.set_readonly(false);
        std::fs::set_permissions(&path, permissions).expect("chmod back");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "old");
    }

    #[cfg(unix)]
    #[test]
    fn permissions_survive_a_save() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("mode");
        let path = dir.path("run.sh");
        std::fs::write(&path, "#!/bin/sh\n").expect("seed");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o750)).expect("chmod");
        write_file(&path, "#!/bin/sh\necho\n", FileEncoding::UTF8).expect("write");
        let mode = std::fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o750);
    }

    #[test]
    fn stamps_change_when_the_file_changes() {
        let dir = TempDir::new("stamp");
        let path = dir.path("a.txt");
        assert_eq!(FileStamp::of(&path), None);
        let first = write_file(&path, "one", FileEncoding::UTF8).expect("write");
        assert_eq!(first, FileStamp::of(&path));
        let second = write_file(&path, "longer text", FileEncoding::UTF8).expect("write");
        assert_ne!(first, second);
    }

    #[test]
    fn unknown_labels_are_rejected() {
        assert!(FileEncoding::from_label("no-such-charset", false).is_none());
        assert_eq!(FileEncoding::UTF8.display_name(), "UTF-8");
        assert_eq!(
            FileEncoding::from_label("utf-8", true).map(|e| e.display_name()),
            Some("UTF-8 BOM".to_owned())
        );
    }
}
