//! Conflicting files: taking one side, and reading the conflict markers git leaves in a file.

use similar::{DiffOp, TextDiff};

use crate::branches::Operation;
use crate::git::{GitError, Repository};

/// Which version of a conflicting file to take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The changes of the checked out branch; during a rebase the commit that is being replayed.
    Yours,
    /// The changes that come in; during a rebase the branch that is rebased onto.
    Theirs,
}

/// A part of a file with conflict markers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    /// Text both sides agree on.
    Text(String),
    /// A conflict: the text above and below the `=======` line, as git wrote it.
    Conflict {
        /// The section after `<<<<<<<` (git calls it "ours").
        first: String,
        /// The section before `>>>>>>>` (git calls it "theirs").
        second: String,
    },
}

/// Splits a file into text and conflicts. A `|||||||` base section (`merge.conflictStyle=diff3`)
/// is dropped. A marker that never closes stays plain text.
#[must_use]
pub fn parse_conflicts(text: &str) -> Vec<Segment> {
    #[derive(PartialEq)]
    enum State {
        Text,
        First,
        Base,
        Second,
    }
    let marker = |line: &str, mark: &str| {
        let line = line.trim_end_matches(['\n', '\r']);
        line == mark || line.starts_with(&format!("{mark} "))
    };
    let mut segments = Vec::new();
    let (mut plain, mut first, mut second) = (String::new(), String::new(), String::new());
    let mut state = State::Text;
    // Where the open conflict began, to take it back when it never closes.
    let mut raw = String::new();
    for line in text.split_inclusive('\n') {
        match state {
            State::Text if marker(line, "<<<<<<<") => {
                state = State::First;
                raw.clear();
                raw.push_str(line);
            }
            State::Text => plain.push_str(line),
            State::First | State::Base | State::Second => {
                raw.push_str(line);
                if state == State::First && marker(line, "|||||||") {
                    state = State::Base;
                } else if state != State::Second && marker(line, "=======") {
                    state = State::Second;
                } else if state == State::Second && marker(line, ">>>>>>>") {
                    if !plain.is_empty() {
                        segments.push(Segment::Text(std::mem::take(&mut plain)));
                    }
                    segments.push(Segment::Conflict {
                        first: std::mem::take(&mut first),
                        second: std::mem::take(&mut second),
                    });
                    state = State::Text;
                } else {
                    match state {
                        State::First => first.push_str(line),
                        State::Second => second.push_str(line),
                        _ => {}
                    }
                }
            }
        }
    }
    if state != State::Text {
        plain.push_str(&raw);
    }
    if !plain.is_empty() {
        segments.push(Segment::Text(plain));
    }
    segments
}

/// What to put where a conflict was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// The first section.
    First,
    /// The second section.
    Second,
    /// Both, the first one first.
    Both,
}

/// Builds the file from its segments; `choices` are for the conflicts in order. `None` if a
/// conflict has no choice yet.
#[must_use]
pub fn resolve(segments: &[Segment], choices: &[Option<Choice>]) -> Option<String> {
    let mut text = String::new();
    let mut conflicts = choices.iter();
    for segment in segments {
        match segment {
            Segment::Text(plain) => text.push_str(plain),
            Segment::Conflict { first, second } => match (*conflicts.next()?)? {
                Choice::First => text.push_str(first),
                Choice::Second => text.push_str(second),
                Choice::Both => {
                    text.push_str(first);
                    text.push_str(second);
                }
            },
        }
    }
    Some(text)
}

/// A conflict of a three-way comparison: what each side made of the same lines of the base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// The lines of the checked out side ("ours" of git).
    pub ours: String,
    /// The lines of the other side.
    pub theirs: String,
    /// The lines both sides started from.
    pub base: String,
}

/// The changes of one side against the base: `(first line, end, new lines)` with base line numbers.
fn changes(base: &str, side: &str) -> Vec<(usize, usize, Vec<String>)> {
    let diff = TextDiff::from_lines(base, side);
    let lines: Vec<&str> = side.split_inclusive('\n').collect();
    diff.ops()
        .iter()
        .filter_map(|op| match *op {
            DiffOp::Equal { .. } => None,
            DiffOp::Delete {
                old_index, old_len, ..
            } => Some((old_index, old_index + old_len, Vec::new())),
            DiffOp::Insert {
                old_index,
                new_index,
                new_len,
            } => Some((
                old_index,
                old_index,
                lines[new_index..new_index + new_len]
                    .iter()
                    .map(|l| (*l).to_owned())
                    .collect(),
            )),
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => Some((
                old_index,
                old_index + old_len,
                lines[new_index..new_index + new_len]
                    .iter()
                    .map(|l| (*l).to_owned())
                    .collect(),
            )),
        })
        .collect()
}

/// Compares the two sides with their common base and lists the places where both changed the
/// same lines differently. Git's own conflicts are the same places, which is how the base of a
/// conflict in the file is found.
#[must_use]
pub fn three_way_conflicts(base: &str, ours: &str, theirs: &str) -> Vec<Conflict> {
    let base_lines: Vec<&str> = base.split_inclusive('\n').collect();
    let mut hunks: Vec<(usize, usize, Vec<String>, bool)> = Vec::new();
    hunks.extend(
        changes(base, ours)
            .into_iter()
            .map(|(a, b, t)| (a, b, t, true)),
    );
    hunks.extend(
        changes(base, theirs)
            .into_iter()
            .map(|(a, b, t)| (a, b, t, false)),
    );
    hunks.sort_by_key(|hunk| (hunk.0, hunk.1));
    let mut conflicts = Vec::new();
    let mut index = 0;
    while index < hunks.len() {
        // Changes that touch or overlap belong together.
        let (start, mut end) = (hunks[index].0, hunks[index].1);
        let mut group = vec![index];
        index += 1;
        while index < hunks.len() && hunks[index].0 <= end {
            end = end.max(hunks[index].1);
            group.push(index);
            index += 1;
        }
        let apply = |ours_side: bool| {
            let mut text = String::new();
            let mut at = start;
            for &i in &group {
                let (from, to, new, is_ours) = &hunks[i];
                if *is_ours != ours_side {
                    continue;
                }
                base_lines[at..*from].iter().for_each(|l| text.push_str(l));
                new.iter().for_each(|l| text.push_str(l));
                at = *to;
            }
            base_lines[at..end].iter().for_each(|l| text.push_str(l));
            text
        };
        let from_both = group.iter().any(|&i| hunks[i].3) && group.iter().any(|&i| !hunks[i].3);
        let (mine, other) = (apply(true), apply(false));
        if from_both && mine != other {
            conflicts.push(Conflict {
                ours: mine,
                theirs: other,
                base: base_lines[start..end].concat(),
            });
        }
    }
    conflicts
}

impl Repository {
    /// The versions of a file in conflict: the common base, ours and theirs. `None` for one that
    /// the index does not have (a file added on one side) or that is not UTF-8.
    ///
    /// # Errors
    /// Never; a missing stage is `None`.
    pub fn conflict_stages(&self, path: &str) -> Result<[Option<String>; 3], GitError> {
        let stage = |number: u8| {
            self.git()
                .run_bytes(&["cat-file", "blob", &format!(":{number}:{path}")])
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
        };
        Ok([stage(1), stage(2), stage(3)])
    }

    /// Takes one side of a conflicting file as a whole and marks it as resolved.
    ///
    /// # Errors
    /// If git fails, for example because the file is not in conflict.
    pub fn accept(&self, path: &str, side: Side) -> Result<(), GitError> {
        // During a rebase git turns the sides around: its "ours" is the branch rebased onto.
        let rebasing = self.branches()?.operation == Some(Operation::Rebasing);
        let ours = (side == Side::Yours) != rebasing;
        let version = if ours { "--ours" } else { "--theirs" };
        self.change(&["checkout", version, "--", path])?;
        self.mark_resolved(path)
    }

    /// Tells git the conflicts of a file are resolved (`git add`).
    ///
    /// # Errors
    /// If git fails.
    pub fn mark_resolved(&self, path: &str) -> Result<(), GitError> {
        self.change(&["add", "--", path])
    }

    /// Whether a merge has stopped and waits for the commit.
    #[must_use]
    pub fn is_merging(&self) -> bool {
        self.branches()
            .is_ok_and(|branches| branches.operation == Some(Operation::Merging))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "a\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> topic\nz\n";

    #[test]
    fn reads_conflicts_between_text() {
        assert_eq!(
            parse_conflicts(TEXT),
            [
                Segment::Text("a\n".into()),
                Segment::Conflict {
                    first: "mine\n".into(),
                    second: "theirs\n".into()
                },
                Segment::Text("z\n".into()),
            ]
        );
    }

    #[test]
    fn drops_the_base_section_and_keeps_open_markers_as_text() {
        let diff3 = "<<<<<<< HEAD\nx\n||||||| base\nb\n=======\ny\n>>>>>>> t\n";
        assert_eq!(
            parse_conflicts(diff3),
            [Segment::Conflict {
                first: "x\n".into(),
                second: "y\n".into()
            }]
        );
        let open = "a\n<<<<<<< HEAD\nx\n=======\ny\n";
        assert_eq!(parse_conflicts(open), [Segment::Text(open.into())]);
        assert_eq!(
            parse_conflicts("windows\r\n<<<<<<< HEAD\r\nx\r\n=======\r\ny\r\n>>>>>>> t\r\n").len(),
            2
        );
    }

    #[test]
    fn finds_the_base_of_conflicting_changes() {
        let base = "a
b
c
d
e
";
        // Both change `b` differently, only ours changes `d`.
        let ours = "a
B1
c
D
e
";
        let theirs = "a
B2
c
d
e
";
        assert_eq!(
            three_way_conflicts(base, ours, theirs),
            [Conflict {
                ours: "B1
"
                .into(),
                theirs: "B2
"
                .into(),
                base: "b
"
                .into()
            }]
        );
        // The same change on both sides is no conflict.
        assert!(three_way_conflicts(base, ours, ours).is_empty());
        // Insertions at the same place conflict, with an empty base.
        let both = three_way_conflicts(
            "a
z
", "a
x
z
", "a
y
z
",
        );
        assert_eq!(both.len(), 1);
        assert_eq!(both[0].base, "");
    }

    #[test]
    fn resolves_with_a_choice_per_conflict() {
        let segments = parse_conflicts(TEXT);
        assert_eq!(resolve(&segments, &[None]), None);
        assert_eq!(
            resolve(&segments, &[Some(Choice::First)]).as_deref(),
            Some("a\nmine\nz\n")
        );
        assert_eq!(
            resolve(&segments, &[Some(Choice::Second)]).as_deref(),
            Some("a\ntheirs\nz\n")
        );
        assert_eq!(
            resolve(&segments, &[Some(Choice::Both)]).as_deref(),
            Some("a\nmine\ntheirs\nz\n")
        );
    }
}
