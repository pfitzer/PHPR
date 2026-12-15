//! Which lines of a text differ from an older version of it, and how to take a change back.

use std::ops::Range;
use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

/// How long a comparison may search for the smallest difference.
const DEADLINE: Duration = Duration::from_millis(500);

/// What a hunk did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// Lines that are new.
    Added,
    /// Lines that were replaced.
    Modified,
    /// Lines that are gone.
    Deleted,
}

/// Neighboring lines that differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// The lines of the current text; empty for a deletion, which is before `lines.start`.
    pub lines: Range<usize>,
    /// The lines of the older text they replace.
    pub base: Range<usize>,
}

impl Hunk {
    /// What happened.
    #[must_use]
    pub fn kind(&self) -> ChangeKind {
        if self.lines.is_empty() {
            ChangeKind::Deleted
        } else if self.base.is_empty() {
            ChangeKind::Added
        } else {
            ChangeKind::Modified
        }
    }
}

/// The lines without their line breaks; a text ending in one has an empty last line.
fn lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// The differences of `text` from `base`, from top to bottom. Line endings do not count.
#[must_use]
pub fn line_changes(base: &str, text: &str) -> Vec<Hunk> {
    let (old, new) = (lines(base), lines(text));
    let deadline = Some(Instant::now() + DEADLINE);
    let mut hunks: Vec<Hunk> = Vec::new();
    for op in capture_diff_slices_deadline(Algorithm::Myers, &old, &new, deadline) {
        if matches!(op, DiffOp::Equal { .. }) {
            continue;
        }
        let (base, lines) = (op.old_range(), op.new_range());
        match hunks.last_mut() {
            Some(last) if last.lines.end == lines.start && last.base.end == base.start => {
                last.lines.end = lines.end;
                last.base.end = base.end;
            }
            _ => hunks.push(Hunk { lines, base }),
        }
    }
    hunks
}

/// `base` with only the changes of `text` that are `selected` (one entry per [`line_changes`]
/// hunk, from top to bottom; a missing entry counts as selected). Everything outside the hunks,
/// and the line endings of the hunks that are left out, are those of `base`.
#[must_use]
pub fn partial_text(base: &str, text: &str, selected: &[bool]) -> String {
    let old: Vec<&str> = base.split('\n').collect();
    let new: Vec<&str> = text.split('\n').collect();
    let mut result: Vec<&str> = Vec::with_capacity(old.len().max(new.len()));
    let mut at = 0;
    for (index, hunk) in line_changes(base, text).into_iter().enumerate() {
        result.extend_from_slice(&old[at..hunk.base.start]);
        if selected.get(index).copied().unwrap_or(true) {
            result.extend_from_slice(&new[hunk.lines.clone()]);
        } else {
            result.extend_from_slice(&old[hunk.base.clone()]);
        }
        at = hunk.base.end;
    }
    result.extend_from_slice(&old[at..]);
    result.join("\n")
}

/// The lines of `text`, in order, that differ from `base` in white space only (indentation,
/// trailing blanks). PhpStorm marks them in a color of their own.
#[must_use]
pub fn whitespace_lines(base: &str, text: &str) -> Vec<usize> {
    let squeeze = |text: &str| {
        lines(text)
            .iter()
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    // What still differs without the white space is a change of the content.
    let content = line_changes(&squeeze(base), &squeeze(text));
    line_changes(base, text)
        .into_iter()
        .flat_map(|hunk| hunk.lines)
        .filter(|line| !content.iter().any(|hunk| hunk.lines.contains(line)))
        .collect()
}

/// One row of a side by side comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffRow {
    /// The line of the older text on the left.
    pub left: Option<usize>,
    /// The line of the current text on the right.
    pub right: Option<usize>,
    /// The change this row belongs to; `None` for equal lines.
    pub kind: Option<ChangeKind>,
}

/// Pairs the lines of both texts; the shorter side of a change gets empty places. A final line
/// break does not make a row of its own.
#[must_use]
pub fn diff_rows(base: &str, text: &str) -> Vec<DiffRow> {
    let count = |text: &str| {
        let lines = lines(text);
        lines.len() - usize::from(lines.last().is_some_and(|line| line.is_empty()))
    };
    let (old, new) = (count(base), count(text));
    let mut rows = Vec::new();
    let (mut left, mut right) = (0, 0);
    let equal = |rows: &mut Vec<DiffRow>, left: &mut usize, right: &mut usize, until: usize| {
        while *right < until.min(new) && *left < old {
            rows.push(DiffRow {
                left: Some(*left),
                right: Some(*right),
                kind: None,
            });
            *left += 1;
            *right += 1;
        }
    };
    for hunk in line_changes(base, text) {
        equal(&mut rows, &mut left, &mut right, hunk.lines.start);
        let kind = Some(hunk.kind());
        let olds = hunk.base.start.min(old)..hunk.base.end.min(old);
        let news = hunk.lines.start.min(new)..hunk.lines.end.min(new);
        for index in 0..olds.len().max(news.len()) {
            rows.push(DiffRow {
                left: olds.clone().nth(index),
                right: news.clone().nth(index),
                kind,
            });
        }
        (left, right) = (olds.end, news.end);
    }
    equal(&mut rows, &mut left, &mut right, new);
    rows
}

/// The same comparison in one column: the lines of the older text of a change come first.
#[must_use]
pub fn unified_rows(rows: &[DiffRow]) -> Vec<DiffRow> {
    let mut result = Vec::new();
    let mut added = Vec::new();
    for row in rows {
        match row.kind {
            None => {
                result.append(&mut added);
                result.push(*row);
            }
            Some(_) => {
                if row.left.is_some() {
                    result.push(DiffRow {
                        right: None,
                        ..*row
                    });
                }
                if row.right.is_some() {
                    added.push(DiffRow { left: None, ..*row });
                }
            }
        }
    }
    result.append(&mut added);
    result
}

/// The text the hunk replaced, without a final line break.
#[must_use]
pub fn replaced_text(base: &str, hunk: &Hunk) -> String {
    let old = lines(base);
    old.get(hunk.base.clone()).unwrap_or_default().join("\n")
}

/// The edit that takes the hunk back: the range of chars of `text` and what belongs there.
/// `text` has `\n` line breaks, as a buffer does.
#[must_use]
pub fn rollback(base: &str, text: &str, hunk: &Hunk) -> Option<(Range<usize>, String)> {
    let old = lines(base);
    let mut new: Vec<&str> = text.split('\n').collect();
    let replacement = old.get(hunk.base.clone())?;
    if hunk.lines.start > hunk.lines.end || hunk.lines.end > new.len() {
        return None;
    }
    new.splice(hunk.lines.clone(), replacement.iter().copied());
    let result = new.join("\n");

    // Only what differs is replaced, so that carets elsewhere stay where they are.
    let before: Vec<char> = text.chars().collect();
    let after: Vec<char> = result.chars().collect();
    let prefix = before
        .iter()
        .zip(&after)
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = before[prefix..]
        .iter()
        .rev()
        .zip(after[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let inserted = after[prefix..after.len() - suffix].iter().collect();
    Some((prefix..before.len() - suffix, inserted))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_partial_text_takes_the_chosen_changes_only() {
        let base = "a\nb\nc\nd\ne\n";
        let text = "a\nB\nc\nd\nE\nf\n";
        assert_eq!(line_changes(base, text).len(), 2);
        assert_eq!(partial_text(base, text, &[true, true]), text);
        assert_eq!(partial_text(base, text, &[false, false]), base);
        assert_eq!(partial_text(base, text, &[true, false]), "a\nB\nc\nd\ne\n");
        assert_eq!(
            partial_text(base, text, &[false, true]),
            "a\nb\nc\nd\nE\nf\n"
        );
        // A missing entry is selected.
        assert_eq!(partial_text(base, text, &[false]), "a\nb\nc\nd\nE\nf\n");
    }

    #[test]
    fn a_partial_text_keeps_the_line_endings_of_the_base() {
        let base = "a\r\nb\r\nc\r\n";
        let text = "a\r\nB\r\nc\r\nd\r\n";
        assert_eq!(
            partial_text(base, text, &[false, true]),
            "a\r\nb\r\nc\r\nd\r\n"
        );
    }

    #[test]
    fn a_partial_text_handles_the_first_commit_and_deleted_files() {
        assert_eq!(partial_text("", "x\n", &[true]), "x\n");
        assert_eq!(partial_text("", "x\n", &[false]), "");
        assert_eq!(partial_text("x\ny\n", "", &[true]), "");
        assert_eq!(partial_text("x\ny\n", "", &[false]), "x\ny\n");
    }

    use super::*;

    fn kinds(base: &str, text: &str) -> Vec<(ChangeKind, Range<usize>)> {
        line_changes(base, text)
            .iter()
            .map(|hunk| (hunk.kind(), hunk.lines.clone()))
            .collect()
    }

    #[test]
    fn finds_added_modified_and_deleted_lines() {
        use ChangeKind::{Added, Deleted, Modified};
        let base = "a\nb\nc\nd\n";
        assert_eq!(kinds(base, base), []);
        assert_eq!(kinds(base, "a\nB\nc\nd\n"), [(Modified, 1..2)]);
        assert_eq!(kinds(base, "a\nb\nx\ny\nc\nd\n"), [(Added, 2..4)]);
        assert_eq!(kinds(base, "a\nd\n"), [(Deleted, 1..1)]);
        // Windows line endings of the older text are not a change.
        assert_eq!(kinds("a\r\nb\r\n", "a\nb\n"), []);
    }

    #[test]
    fn tells_changes_of_white_space_apart() {
        let base = "a();\nb();\nc();\n";
        let text = "try {\n    a();\n    b();\n}\nc2();\n";
        assert_eq!(whitespace_lines(base, text), [1, 2]);
        assert_eq!(whitespace_lines("a\n", "a  \n"), [0]);
        assert_eq!(whitespace_lines("a\n", "b\n"), Vec::<usize>::new());
    }

    #[test]
    fn rows_pair_the_lines_of_both_sides() {
        use ChangeKind::{Added, Deleted, Modified};
        let rows = diff_rows(
            "a
b
c
d
",
            "a
B
B2
c
",
        );
        let pairs: Vec<_> = rows.iter().map(|r| (r.left, r.right, r.kind)).collect();
        assert_eq!(
            pairs,
            [
                (Some(0), Some(0), None),
                (Some(1), Some(1), Some(Modified)),
                (None, Some(2), Some(Modified)),
                (Some(2), Some(3), None),
                (Some(3), None, Some(Deleted)),
            ]
        );
        let unified: Vec<_> = unified_rows(&rows)
            .iter()
            .map(|r| (r.left, r.right))
            .collect();
        assert_eq!(
            unified,
            [
                (Some(0), Some(0)),
                (Some(1), None),
                (None, Some(1)),
                (None, Some(2)),
                (Some(2), Some(3)),
                (Some(3), None),
            ]
        );
        // A new file has only the right side.
        let new = diff_rows(
            "", "x
y
",
        );
        assert_eq!(new.len(), 2);
        assert!(
            new.iter()
                .all(|r| r.left.is_none() && r.kind == Some(Added))
        );
    }

    #[test]
    fn every_hunk_can_be_taken_back() {
        let cases = [
            ("a\nb\nc\n", "a\nB\nc\n"),
            ("a\nb\nc\n", "a\nc\n"),
            ("a\nc\n", "a\nb\nc\n"),
            ("a\nb", "a\nb\nc"),
            ("a\nb\nc", "a"),
            ("a\n", "x\na\n"),
            ("x\na\n", "a\n"),
            ("", "ä\nö\n"),
            ("ä\nö\n", ""),
            ("a\nb\n", "a\nb"),
        ];
        for (base, text) in cases {
            let mut current = text.to_owned();
            // One after the other, from the bottom, restores the older text.
            for hunk in line_changes(base, text).iter().rev() {
                let (range, insert) = rollback(base, &current, hunk).unwrap_or_default();
                let chars: Vec<char> = current.chars().collect();
                current = chars[..range.start]
                    .iter()
                    .copied()
                    .chain(insert.chars())
                    .chain(chars[range.end..].iter().copied())
                    .collect();
            }
            assert_eq!(current, base, "from {text:?}");
        }
    }
}
