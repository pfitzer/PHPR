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
