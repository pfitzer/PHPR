//! Links in the output of the terminal: URLs and file paths (`src/main.rs:12:5`) that
//! `Ctrl+Click` opens, as in PhpStorm's Terminal tool window.
//!
//! Finding links is pure text work on one logical line (physical lines that the shell wrapped are
//! joined by the caller); whether a path exists is decided later, for the link under the mouse.

use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::run_output::links_in;

/// What a link points to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// An address for the browser.
    Url(String),
    /// A file, absolute or relative to the directory of the shell, with the place in it.
    File {
        path: PathBuf,
        /// 1-based; 1 if the text names none.
        line: usize,
        /// 1-based, if the text names one.
        column: Option<usize>,
    },
}

/// A link in a line of text: the chars that make it and where it points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TextLink {
    pub(crate) range: Range<usize>,
    pub(crate) target: Target,
}

const SCHEMES: [&str; 3] = ["https://", "http://", "file://"];

/// Whether `c` ends a URL.
fn ends_url(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`' | '\0')
}

/// The URLs in `chars`.
fn urls_in(chars: &[char]) -> Vec<TextLink> {
    let mut links = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let rest = &chars[index..];
        let starts = SCHEMES.iter().any(|scheme| {
            rest.len() > scheme.len() && rest.iter().zip(scheme.chars()).all(|(a, b)| *a == b)
        });
        let after_word = index > 0 && chars[index - 1].is_alphanumeric();
        if !starts || after_word {
            index += 1;
            continue;
        }
        let mut end = index;
        while end < chars.len() && !ends_url(chars[end]) {
            end += 1;
        }
        // Punctuation after the address belongs to the sentence; a closing bracket only if
        // the address opened one.
        while end > index {
            let last = chars[end - 1];
            let opened = |open: char| chars[index..end].iter().filter(|c| **c == open).count();
            let closed = |close: char| chars[index..end].iter().filter(|c| **c == close).count();
            let trim = match last {
                '.' | ',' | ';' | ':' | '!' | '?' => true,
                ')' => closed(')') > opened('('),
                ']' => closed(']') > opened('['),
                '}' => closed('}') > opened('{'),
                _ => false,
            };
            if !trim {
                break;
            }
            end -= 1;
        }
        let url: String = chars[index..end].iter().collect();
        let scheme_len = SCHEMES
            .iter()
            .find(|scheme| url.starts_with(**scheme))
            .map_or(0, |scheme| scheme.len());
        if url.len() > scheme_len {
            links.push(TextLink {
                range: index..end,
                target: Target::Url(url),
            });
        }
        index = end.max(index + 1);
    }
    links
}

/// Whether `c` can be part of a relative path.
fn is_path_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '/' | '\\' | '_' | '-' | '@' | '+' | '~' | '$')
}

/// The number at the start of `chars` and how many chars it has.
fn number(chars: &[char]) -> Option<(usize, usize)> {
    let digits = chars.iter().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    let value = chars[..digits].iter().collect::<String>().parse().ok()?;
    Some((value, digits))
}

/// Relative paths with a file name (`src/a.rs`, `./b.php:3`, `Cargo.toml`) and an optional
/// `:line[:column]` behind them.
fn relative_paths_in(chars: &[char]) -> Vec<TextLink> {
    let mut links = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let after_break = index == 0
            || chars[index - 1].is_whitespace()
            || matches!(chars[index - 1], '"' | '\'' | '(' | '[' | '=' | '<' | '`');
        if !after_break || !is_path_char(chars[index]) || chars[index] == '/' {
            index += 1;
            continue;
        }
        let mut end = index;
        while end < chars.len() && is_path_char(chars[end]) {
            end += 1;
        }
        // A trailing dot belongs to the sentence.
        while end > index && chars[end - 1] == '.' {
            end -= 1;
        }
        let path: String = chars[index..end].iter().collect();
        let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
        let named = file.contains('.') && !file.starts_with('.') || path.contains(['/', '\\']);
        if end == index || !file.contains('.') || file.ends_with('.') || !named {
            index = end.max(index + 1);
            continue;
        }
        let rest = &chars[end..];
        let (line, column, consumed) = match (rest.first(), number(rest.get(1..).unwrap_or(&[]))) {
            (Some(':'), Some((line, digits))) => {
                match (
                    rest.get(1 + digits),
                    number(rest.get(2 + digits..).unwrap_or(&[])),
                ) {
                    (Some(':'), Some((column, more))) => {
                        (line, Some(column), 1 + digits + 1 + more)
                    }
                    _ => (line, None, 1 + digits),
                }
            }
            _ => (1, None, 0),
        };
        links.push(TextLink {
            range: index..end + consumed,
            target: Target::File {
                path: PathBuf::from(path),
                line,
                column,
            },
        });
        index = end + consumed;
    }
    links
}

/// The links of one line of text, left to right: URLs, absolute paths and relative paths. Where
/// two overlap, the earlier kind wins.
pub(crate) fn links_of(text: &str) -> Vec<TextLink> {
    let chars: Vec<char> = text.chars().collect();
    let mut links = urls_in(&chars);
    let candidates = links_in(text)
        .into_iter()
        .map(|link| TextLink {
            range: link.range,
            target: Target::File {
                path: link.path,
                line: link.line,
                column: link.column,
            },
        })
        .chain(relative_paths_in(&chars));
    for candidate in candidates {
        let overlaps = links
            .iter()
            .any(|l| l.range.start < candidate.range.end && candidate.range.start < l.range.end);
        if !overlaps {
            links.push(candidate);
        }
    }
    links.sort_by_key(|link| link.range.start);
    links
}

/// The Windows name of the Linux path `path` when the shell runs in the WSL distribution that
/// `base` belongs to (`\\wsl.localhost\Ubuntu\...`).
fn in_distribution(base: &Path, path: &Path) -> Option<PathBuf> {
    let text = path.to_string_lossy();
    if !text.starts_with('/') {
        return None;
    }
    // Parsed as text: `Path` knows `\\server\share` prefixes on Windows only.
    let base = base.to_string_lossy();
    let rest = base.strip_prefix(r"\\")?;
    let (host, rest) = rest.split_once('\\')?;
    if !(host.eq_ignore_ascii_case("wsl.localhost") || host.eq_ignore_ascii_case("wsl$")) {
        return None;
    }
    let distribution = rest.split('\\').next().filter(|d| !d.is_empty())?;
    Some(PathBuf::from(format!(
        r"\\{host}\{distribution}{}",
        text.replace('/', "\\")
    )))
}

/// The file a path of the terminal names: relative paths start in `directory`, Linux paths of a
/// WSL shell become paths of the distribution. `None` if no such file exists.
pub(crate) fn existing_file(path: &Path, directory: Option<&Path>) -> Option<PathBuf> {
    let candidate = match directory {
        Some(directory) => in_distribution(directory, path).unwrap_or_else(|| directory.join(path)),
        None => path.to_owned(),
    };
    candidate.is_file().then_some(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> TextLink {
        let links = links_of(text);
        assert_eq!(links.len(), 1, "{text}: {links:?}");
        links.into_iter().next().unwrap_or_else(|| unreachable!())
    }

    fn shown(text: &str, link: &TextLink) -> String {
        text.chars()
            .skip(link.range.start)
            .take(link.range.len())
            .collect()
    }

    #[test]
    fn urls_end_before_the_punctuation_of_the_sentence() {
        let text = "see https://example.com/a?b=1&c=2, or (http://x.org/p).";
        let links = links_of(text);
        assert_eq!(links.len(), 2, "{links:?}");
        assert_eq!(shown(text, &links[0]), "https://example.com/a?b=1&c=2");
        assert_eq!(shown(text, &links[1]), "http://x.org/p");
        assert_eq!(links[1].target, Target::Url("http://x.org/p".to_owned()));
    }

    #[test]
    fn a_closing_bracket_stays_when_the_address_opened_it() {
        let text = "https://en.wikipedia.org/wiki/Rust_(language)";
        assert_eq!(shown(text, &one(text)), text);
    }

    #[test]
    fn a_scheme_alone_or_inside_a_word_is_no_link() {
        assert!(links_of("https://").is_empty());
        assert!(links_of("xhttps://example.com").is_empty());
        assert!(links_of("ftp://example.com").is_empty());
    }

    #[test]
    fn relative_paths_carry_line_and_column() {
        let text = "error in src/main.rs:12:5: oops";
        let link = one(text);
        assert_eq!(shown(text, &link), "src/main.rs:12:5");
        assert_eq!(
            link.target,
            Target::File {
                path: PathBuf::from("src/main.rs"),
                line: 12,
                column: Some(5)
            }
        );
        let plain = one("Cargo.toml");
        assert_eq!(
            plain.target,
            Target::File {
                path: PathBuf::from("Cargo.toml"),
                line: 1,
                column: None
            }
        );
        let dotted = one("edit ./a/b.php:3");
        assert!(matches!(dotted.target, Target::File { line: 3, .. }));
    }

    #[test]
    fn absolute_paths_use_the_paths_of_the_run_window() {
        let text = "PHP Fatal error in /app/a.php on line 7";
        let link = one(text);
        assert_eq!(shown(text, &link), "/app/a.php on line 7");
        assert!(matches!(link.target, Target::File { line: 7, .. }));
    }

    #[test]
    fn words_and_numbers_are_no_files() {
        for text in [
            "hello world.",
            "version 1.2.3",
            "done...",
            ".gitignore is hidden",
            "",
        ] {
            let links = links_of(text);
            // `1.2.3` looks like a file name; the existence check weeds it out.
            assert!(
                links.iter().all(|l| shown(text, l) == "1.2.3"),
                "{text}: {links:?}"
            );
        }
    }

    #[test]
    fn a_url_is_not_also_a_path() {
        let links = links_of("http://example.com/x.php:3");
        assert_eq!(links.len(), 1);
        assert!(matches!(links[0].target, Target::Url(_)));
    }

    #[test]
    fn linux_paths_of_a_wsl_shell_become_paths_of_the_distribution() {
        let base = Path::new(r"\\wsl.localhost\Ubuntu\home\me\app");
        assert_eq!(
            in_distribution(base, Path::new("/home/me/app/a.php")),
            Some(PathBuf::from(r"\\wsl.localhost\Ubuntu\home\me\app\a.php"))
        );
        assert_eq!(in_distribution(base, Path::new("a.php")), None);
        assert_eq!(
            in_distribution(Path::new(r"C:\app"), Path::new("/a.php")),
            None
        );
    }

    #[test]
    fn only_existing_files_are_links() {
        let dir = std::env::temp_dir().join(format!("phpr-term-links-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.rs"), "").unwrap();
        assert_eq!(
            existing_file(Path::new("src/a.rs"), Some(&dir)),
            Some(dir.join("src/a.rs"))
        );
        assert_eq!(existing_file(Path::new("src/b.rs"), Some(&dir)), None);
        // A folder is no file.
        assert_eq!(existing_file(Path::new("src"), Some(&dir)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
