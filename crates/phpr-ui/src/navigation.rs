//! Go to Declaration: the pure parts (words, UTF-16 columns, which targets count, how the chooser
//! lists them). The window does the asking and the opening.

use std::ops::Range;
use std::path::Path;

use phpr_lsp::Location;

/// The identifier at a char column of a line, as a char range. A caret right behind an identifier
/// counts as on it. `$` and namespace separators are not part of the word.
pub(crate) fn identifier_range(line: &str, column: usize) -> Option<Range<usize>> {
    let chars: Vec<char> = line.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || !c.is_ascii();
    let at = |index: usize| chars.get(index).copied().is_some_and(is_word);
    let anchor = if at(column) {
        column
    } else if column > 0 && at(column - 1) {
        column - 1
    } else {
        return None;
    };
    let mut start = anchor;
    while start > 0 && at(start - 1) {
        start -= 1;
    }
    let mut end = anchor + 1;
    while at(end) {
        end += 1;
    }
    Some(start..end)
}

/// The UTF-16 column of a char column.
pub(crate) fn char_to_utf16_column(line: &str, column: usize) -> usize {
    line.chars().take(column).map(char::len_utf16).sum()
}

/// The char column of a UTF-16 column; a column inside a surrogate pair maps to its char, a
/// column behind the end to the line length.
pub(crate) fn utf16_to_char_column(line: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (index, c) in line.chars().enumerate() {
        if units + c.len_utf16() > utf16 {
            return index;
        }
        units += c.len_utf16();
    }
    line.chars().count()
}

/// Removes the targets that point at the symbol under the caret itself: the server answers with
/// the declaration even when the caret is on it. `word` is the UTF-16 column range of the word.
pub(crate) fn without_self(
    targets: Vec<Location>,
    source: &Path,
    line: u32,
    word: Range<u32>,
) -> Vec<Location> {
    targets
        .into_iter()
        .filter(|target| {
            !(target.path == source
                && target.line == line
                && target.character >= word.start
                && target.character <= word.end)
        })
        .collect()
}

/// The two texts of a target in the chooser: `File.php:12` and the directory relative to the
/// project root (or the full directory outside the project).
pub(crate) fn chooser_texts(target: &Location, root: Option<&Path>) -> (String, String) {
    let name = target
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let directory = target.path.parent().map_or_else(String::new, |dir| {
        let shown = root
            .and_then(|root| dir.strip_prefix(root).ok())
            .unwrap_or(dir);
        shown.to_string_lossy().replace('\\', "/")
    });
    (format!("{name}:{}", target.line + 1), directory)
}

/// Whether a file is PHP source that the language server handles.
pub(crate) fn is_php_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            [
                "php", "phtml", "inc", "php3", "php4", "php5", "php7", "phps",
            ]
            .iter()
            .any(|php| ext.eq_ignore_ascii_case(php))
        })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn target(path: &str, line: u32, character: u32) -> Location {
        Location {
            path: PathBuf::from(path),
            line,
            character,
        }
    }

    #[test]
    fn finds_the_identifier_around_a_column() {
        let line = r"new Foo\Bar($x)";
        assert_eq!(identifier_range(line, 5), Some(4..7));
        assert_eq!(
            identifier_range(line, 7),
            Some(4..7),
            "caret right behind the word"
        );
        assert_eq!(identifier_range(line, 8), Some(8..11));
        assert_eq!(identifier_range(line, 3), Some(0..3));
        assert_eq!(identifier_range("a  b", 2), None);
        assert_eq!(identifier_range("", 0), None);
        assert_eq!(identifier_range("größe()", 2), Some(0..5));
    }

    #[test]
    fn converts_between_char_and_utf16_columns() {
        let line = "a😀b";
        assert_eq!(char_to_utf16_column(line, 0), 0);
        assert_eq!(char_to_utf16_column(line, 2), 3);
        assert_eq!(char_to_utf16_column(line, 99), 4);
        assert_eq!(utf16_to_char_column(line, 3), 2);
        assert_eq!(
            utf16_to_char_column(line, 2),
            1,
            "inside the surrogate pair"
        );
        assert_eq!(utf16_to_char_column(line, 99), 3);
    }

    #[test]
    fn drops_targets_on_the_word_itself() {
        let source = Path::new("/p/a.php");
        let targets = vec![
            target("/p/a.php", 4, 7),
            target("/p/a.php", 4, 30),
            target("/p/a.php", 5, 7),
            target("/p/b.php", 4, 7),
        ];
        let kept = without_self(targets, source, 4, 6..9);
        assert_eq!(kept.len(), 3);
        assert!(!kept.contains(&target("/p/a.php", 4, 7)));
    }

    #[test]
    fn describes_chooser_entries() {
        let location = target("/p/src/Foo.php", 11, 0);
        assert_eq!(
            chooser_texts(&location, Some(Path::new("/p"))),
            ("Foo.php:12".to_owned(), "src".to_owned())
        );
        assert_eq!(
            chooser_texts(&location, Some(Path::new("/other"))),
            ("Foo.php:12".to_owned(), "/p/src".to_owned())
        );
    }

    #[test]
    fn recognizes_php_files() {
        for name in ["a.php", "a.PHP", "a.phtml", "a.inc"] {
            assert!(is_php_file(Path::new(name)), "{name}");
        }
        assert!(!is_php_file(Path::new("a.php8")));
        assert!(!is_php_file(Path::new("a.txt")));
        assert!(!is_php_file(Path::new("php")));
    }
}
