//! Line separators: detection, normalization and conversion.

use std::borrow::Cow;

/// A line separator style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LineEnding {
    /// `\n` (Unix; the default).
    #[default]
    Lf,
    /// `\r\n` (Windows).
    CrLf,
    /// `\r` (classic Mac OS).
    Cr,
}

impl LineEnding {
    /// The separator as a string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }

    /// Number of chars of the separator.
    #[must_use]
    pub const fn len_chars(self) -> usize {
        match self {
            Self::CrLf => 2,
            Self::Lf | Self::Cr => 1,
        }
    }

    /// Detects the dominant line separator of the given text chunks.
    ///
    /// Chunks are treated as one continuous text, so a `\r\n` split across two chunks is counted
    /// as one `CrLf`. Returns `None` when there is no line break. On ties, `Lf` wins over `CrLf`
    /// over `Cr`.
    #[must_use]
    pub fn detect<'a>(chunks: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let mut counter = Counter::default();
        for chunk in chunks {
            counter.feed(chunk);
        }
        counter.finish()
    }
}

#[derive(Default)]
struct Counter {
    lf: usize,
    crlf: usize,
    cr: usize,
    pending_cr: bool,
}

impl Counter {
    fn feed(&mut self, chunk: &str) {
        for byte in chunk.bytes() {
            if self.pending_cr {
                self.pending_cr = false;
                if byte == b'\n' {
                    self.crlf += 1;
                    continue;
                }
                self.cr += 1;
            }
            match byte {
                b'\n' => self.lf += 1,
                b'\r' => self.pending_cr = true,
                _ => {}
            }
        }
    }

    fn finish(mut self) -> Option<LineEnding> {
        if self.pending_cr {
            self.cr += 1;
        }
        let max = self.lf.max(self.crlf).max(self.cr);
        if max == 0 {
            None
        } else if self.lf == max {
            Some(LineEnding::Lf)
        } else if self.crlf == max {
            Some(LineEnding::CrLf)
        } else {
            Some(LineEnding::Cr)
        }
    }
}

/// Rewrites every line break of `text` (`\n`, `\r\n`, `\r`) to `ending`.
///
/// Returns the input unchanged (borrowed) when it already uses only `ending`.
#[must_use]
pub fn normalize_line_endings(text: &str, ending: LineEnding) -> Cow<'_, str> {
    if !text.contains(['\n', '\r']) {
        return Cow::Borrowed(text);
    }
    let target = ending.as_str();
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str(target);
            }
            '\n' => out.push_str(target),
            other => out.push(other),
        }
    }
    if out == text {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_dominant_ending() {
        assert_eq!(LineEnding::detect(["a\nb\nc\r\n"]), Some(LineEnding::Lf));
        assert_eq!(
            LineEnding::detect(["a\r\nb\r\nc\n"]),
            Some(LineEnding::CrLf)
        );
        assert_eq!(LineEnding::detect(["a\rb\rc\n"]), Some(LineEnding::Cr));
        assert_eq!(LineEnding::detect(["no breaks"]), None);
        assert_eq!(
            LineEnding::detect(["a\nb\r\n"]),
            Some(LineEnding::Lf),
            "tie prefers Lf"
        );
    }

    #[test]
    fn crlf_split_across_chunks_counts_once() {
        assert_eq!(
            LineEnding::detect(["a\r", "\nb\r", "\n"]),
            Some(LineEnding::CrLf)
        );
        assert_eq!(LineEnding::detect(["a\r"]), Some(LineEnding::Cr));
    }

    #[test]
    fn normalizes_all_variants() {
        assert_eq!(
            normalize_line_endings("a\r\nb\rc\nd", LineEnding::Lf),
            "a\nb\nc\nd"
        );
        assert_eq!(normalize_line_endings("a\nb", LineEnding::CrLf), "a\r\nb");
        assert_eq!(normalize_line_endings("a\r\nb", LineEnding::Cr), "a\rb");
    }

    #[test]
    fn normalize_borrows_when_unchanged() {
        assert!(matches!(
            normalize_line_endings("a\nb", LineEnding::Lf),
            Cow::Borrowed(_)
        ));
        assert!(matches!(
            normalize_line_endings("plain", LineEnding::CrLf),
            Cow::Borrowed(_)
        ));
    }
}
