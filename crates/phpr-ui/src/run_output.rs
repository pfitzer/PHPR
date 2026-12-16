//! The output of a run: finding the file paths in it that can be opened (`/app/a.php on line 3`,
//! `C:\app\a.php:7`, `#0 /app/b.php(12): f()`).

use std::ops::Range;
use std::path::PathBuf;

/// A path in a line of output and the place it points to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Link {
    /// The chars of the line that make the link: the path and its line number.
    pub(crate) range: Range<usize>,
    /// The file.
    pub(crate) path: PathBuf,
    /// The 1-based line; 1 if the message names none.
    pub(crate) line: usize,
    /// The 1-based column, if there is one.
    pub(crate) column: Option<usize>,
}

/// Whether a path can start at `index`: an absolute path of Windows (`C:\` or `C:/`, `\\server`)
/// or of Linux (`/`), after something that is not part of a word.
fn starts_path(chars: &[char], index: usize) -> bool {
    let previous = index.checked_sub(1).and_then(|i| chars.get(i)).copied();
    let after_break = previous
        .is_none_or(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '(' | '[' | '=' | '<'));
    if !after_break {
        return false;
    }
    match (chars.get(index), chars.get(index + 1), chars.get(index + 2)) {
        (Some(c), Some(':'), Some('\\' | '/')) => c.is_ascii_alphabetic(),
        (Some('\\'), Some('\\'), Some(c)) => !c.is_whitespace(),
        (Some('/'), Some(c), _) => !c.is_whitespace() && *c != '/',
        _ => false,
    }
}

/// Whether the path ends before `c`: white space, a quote or a closing bracket, or the `:` or `(`
/// of a line number.
fn ends_path(c: char, next: Option<char>) -> bool {
    c.is_whitespace()
        || matches!(c, '"' | '\'' | ')' | ']' | '>' | ',' | ';')
        || (matches!(c, ':' | '(') && next.is_some_and(|n| n.is_ascii_digit()))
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

/// The paths in `text` that name a file (the last part has a dot) with the line they point to:
/// `:12`, `:12:5`, `(12)` or ` on line 12` behind the path; line 1 without one.
pub(crate) fn links_in(text: &str) -> Vec<Link> {
    let chars: Vec<char> = text.chars().collect();
    let mut links = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if !starts_path(&chars, index) {
            index += 1;
            continue;
        }
        // The drive letter and its colon are part of the path.
        let mut end = index + if chars[index + 1] == ':' { 2 } else { 1 };
        while let Some(&c) = chars.get(end) {
            if ends_path(c, chars.get(end + 1).copied()) {
                break;
            }
            end += 1;
        }
        let path: String = chars[index..end].iter().collect();
        let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
        if !file.contains('.') || file.ends_with('.') {
            index = end.max(index + 1);
            continue;
        }
        let rest = &chars[end..];
        let (line, column, consumed) = match rest.first() {
            Some(':') => match number(&rest[1..]) {
                Some((line, digits)) => match (
                    rest.get(1 + digits),
                    number(rest.get(2 + digits..).unwrap_or_default()),
                ) {
                    (Some(':'), Some((column, more))) => {
                        (line, Some(column), 1 + digits + 1 + more)
                    }
                    _ => (line, None, 1 + digits),
                },
                None => (1, None, 0),
            },
            Some('(') => match number(&rest[1..]) {
                Some((line, digits)) if rest.get(1 + digits) == Some(&')') => {
                    (line, None, digits + 2)
                }
                _ => (1, None, 0),
            },
            _ => {
                // `in /a/b.php on line 3`.
                let tail: String = rest.iter().take(20).collect();
                match tail
                    .strip_prefix(" on line ")
                    .and_then(|t| number(&t.chars().collect::<Vec<_>>()))
                {
                    Some((line, digits)) => (line, None, " on line ".len() + digits),
                    None => (1, None, 0),
                }
            }
        };
        links.push(Link {
            range: index..end + consumed,
            path: PathBuf::from(path),
            line,
            column,
        });
        index = end + consumed;
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> Link {
        let links = links_in(text);
        assert_eq!(links.len(), 1, "{text}: {links:?}");
        links.into_iter().next().unwrap_or_else(|| unreachable!())
    }

    fn shown(text: &str, link: &Link) -> String {
        text.chars()
            .skip(link.range.start)
            .take(link.range.len())
            .collect()
    }

    #[test]
    fn php_messages_name_the_file_and_the_line() {
        let text = "PHP Parse error:  syntax error in /app/src/a.php on line 12";
        let link = one(text);
        assert_eq!(link.path, PathBuf::from("/app/src/a.php"));
        assert_eq!(link.line, 12);
        assert_eq!(shown(text, &link), "/app/src/a.php on line 12");
    }

    #[test]
    fn stack_traces_and_compiler_style_places_are_found() {
        let text = "#0 /app/b.php(34): run()";
        let link = one(text);
        assert_eq!(
            (link.path.clone(), link.line),
            (PathBuf::from("/app/b.php"), 34)
        );
        assert_eq!(shown(text, &link), "/app/b.php(34)");
        let colon = one("at /app/c.php:7:5");
        assert_eq!((colon.line, colon.column), (7, Some(5)));
        let quoted = one(r#"include("/app/d.php"): failed"#);
        assert_eq!((quoted.path, quoted.line), (PathBuf::from("/app/d.php"), 1));
    }

    #[test]
    fn windows_paths_are_found_with_a_drive_or_as_a_share() {
        let drive = one(r"Fatal error in C:\app\a.php on line 3");
        assert_eq!(drive.path, PathBuf::from(r"C:\app\a.php"));
        assert_eq!(drive.line, 3);
        let slash = one("see C:/app/a.php:9");
        assert_eq!((slash.path, slash.line), (PathBuf::from("C:/app/a.php"), 9));
        let share = one(r"in \\wsl.localhost\Ubuntu\home\me\a.php on line 9");
        assert_eq!(
            share.path,
            PathBuf::from(r"\\wsl.localhost\Ubuntu\home\me\a.php")
        );
        assert_eq!(share.line, 9);
    }

    #[test]
    fn several_paths_in_a_line_and_what_is_no_file() {
        let links = links_in("/a/x.php:1 and /b/y.php(2)");
        assert_eq!(links.len(), 2);
        assert_eq!(links[1].line, 2);
        for text in [
            "plain text without paths",
            "a/b.php is relative",
            "http://example.com/x.php",
            "10 / 2 = 5",
            "/usr/bin/",
            "/just/a/folder",
            "",
        ] {
            assert!(links_in(text).is_empty(), "{text}: {:?}", links_in(text));
        }
    }
}
