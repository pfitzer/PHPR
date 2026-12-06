//! Conflicting files: taking one side, and reading the conflict markers git leaves in a file.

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

impl Repository {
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
