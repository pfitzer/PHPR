//! Go to Declaration: the pure parts (words, UTF-16 columns, which targets count, how the chooser
//! lists them). The window does the asking and the opening.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use phpr_lsp::Location;
use phpr_project::{FileMatches, LineMatch};

/// Longest line text kept for a usage, as in the results of Find in Files.
const USAGE_LINE_LIMIT: usize = 300;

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

/// The usages as the Find window lists them: grouped by file, one entry per line with the name
/// at each usage marked. `read` gives the text of a file (`None` skips its usages) and `display`
/// the name shown for it.
pub(crate) fn usages_by_file(
    usages: &[Location],
    read: impl Fn(&Path) -> Option<String>,
    display: impl Fn(&Path) -> String,
) -> Vec<FileMatches> {
    let mut by_file: BTreeMap<&Path, Vec<&Location>> = BTreeMap::new();
    for usage in usages {
        by_file.entry(usage.path.as_path()).or_default().push(usage);
    }
    let mut files = Vec::new();
    for (path, mut usages) in by_file {
        let Some(text) = read(path) else { continue };
        let lines: Vec<&str> = text.lines().collect();
        usages.sort_by_key(|usage| (usage.line, usage.character));
        let mut found: Vec<LineMatch> = Vec::new();
        for usage in usages {
            let Some(line) = usize::try_from(usage.line)
                .ok()
                .and_then(|index| lines.get(index))
            else {
                continue;
            };
            let column = utf16_to_char_column(line, usize::try_from(usage.character).unwrap_or(0));
            // The name that is used: the identifier at the start, with a leading `$`.
            let start = column;
            let chars: Vec<char> = line.chars().collect();
            let mut end = start;
            if chars.get(end) == Some(&'$') {
                end += 1;
            }
            while chars
                .get(end)
                .is_some_and(|c| c.is_alphanumeric() || *c == '_' || !c.is_ascii())
            {
                end += 1;
            }
            if end == start {
                end = (start + 1).min(chars.len());
            }
            let number = usize::try_from(usage.line).unwrap_or(0) + 1;
            if let Some(last) = found.last_mut().filter(|last| last.line == number) {
                last.ranges.push(start..end);
                continue;
            }
            found.push(LineMatch {
                line: number,
                column: start + 1,
                text: line.chars().take(USAGE_LINE_LIMIT).collect(),
                #[allow(clippy::single_range_in_vec_init, reason = "one range per usage")]
                ranges: vec![start..end],
            });
        }
        if !found.is_empty() {
            files.push(FileMatches {
                path: PathBuf::from(path),
                display: display(path),
                lines: found,
            });
        }
    }
    files
}

/// One line with usages as the `Show Usages` popup lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UsageRow {
    /// The file.
    pub(crate) path: PathBuf,
    /// The file as shown.
    pub(crate) display: String,
    /// The 0-based line.
    pub(crate) line: usize,
    /// The 0-based column (in chars) of the first usage in the line.
    pub(crate) column: usize,
    /// The line without its leading whitespace.
    pub(crate) text: String,
    /// The chars of `text` that belong to a usage.
    pub(crate) highlights: Vec<usize>,
}

/// The lines of the usages in the order of the Find window: by file, then by line.
pub(crate) fn usage_rows(files: &[FileMatches]) -> Vec<UsageRow> {
    files
        .iter()
        .flat_map(|file| {
            file.lines.iter().map(|found| {
                let skipped = found.text.chars().count() - found.text.trim_start().chars().count();
                UsageRow {
                    path: file.path.clone(),
                    display: file.display.clone(),
                    line: found.line.saturating_sub(1),
                    column: found.column.saturating_sub(1),
                    text: found.text.trim().to_owned(),
                    highlights: found
                        .ranges
                        .iter()
                        .flat_map(|range| range.clone())
                        .filter(|&at| at >= skipped)
                        .map(|at| at - skipped)
                        .collect(),
                }
            })
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn usage_rows_are_trimmed_and_keep_the_marks_on_the_name() {
        let files = [FileMatches {
            path: PathBuf::from("/p/a.php"),
            display: "a.php".to_owned(),
            lines: vec![LineMatch {
                line: 2,
                column: 9,
                text: "    new Foo(); Foo::x();".to_owned(),
                ranges: vec![8..11, 15..18],
            }],
        }];
        let rows = usage_rows(&files);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text, "new Foo(); Foo::x();");
        assert_eq!((rows[0].line, rows[0].column), (1, 8));
        assert_eq!(rows[0].highlights, [4, 5, 6, 11, 12, 13]);
        assert_eq!(rows[0].display, "a.php");
    }

    #[allow(clippy::single_range_in_vec_init, reason = "one range per case")]
    #[test]
    fn usages_are_grouped_by_file_and_marked_in_their_line() {
        let usages = [
            target("/p/b.php", 2, 17),
            target("/p/a.php", 1, 8),
            target("/p/a.php", 1, 15),
            target("/p/gone.php", 0, 0),
            target("/p/a.php", 9, 0),
        ];
        let read = |path: &Path| match path.to_str() {
            Some("/p/a.php") => Some("<?php\n    new Foo(); Foo::x();\n".to_owned()),
            Some("/p/b.php") => Some("<?php\n\nfunction make(): Foo { }\n".to_owned()),
            _ => None,
        };
        let files = usages_by_file(&usages, read, |path| {
            path.file_name().unwrap().to_string_lossy().into_owned()
        });
        assert_eq!(files.len(), 2, "a file that cannot be read is skipped");
        let a = &files[0];
        assert_eq!(a.display, "a.php");
        // The line past the end of the file is skipped; two usages share one line.
        assert_eq!(a.lines.len(), 1);
        assert_eq!(a.lines[0].line, 2);
        assert_eq!(a.lines[0].column, 9);
        assert_eq!(a.lines[0].ranges, vec![8..11, 15..18]);
        assert_eq!(a.count(), 2);
        let b = &files[1];
        assert_eq!(b.lines[0].line, 3);
        assert_eq!(b.lines[0].ranges, [17..20]);
    }

    #[allow(clippy::single_range_in_vec_init, reason = "one range per case")]
    #[test]
    fn a_variable_usage_includes_its_dollar_sign() {
        let usage = [target("/p/a.php", 0, 0)];
        let files = usages_by_file(&usage, |_| Some("$name = 1;".to_owned()), |_| String::new());
        assert_eq!(files[0].lines[0].ranges, [0..5]);
    }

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
}
