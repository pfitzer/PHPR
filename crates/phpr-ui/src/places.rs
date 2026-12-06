//! Places in files: the navigation history, the edit locations and how bookmarks move with edits.

use std::path::PathBuf;

use phpr_editor::TextChange;
use phpr_settings::{Bookmark, Breakpoint};

/// Places closer than this in one file count as the same one.
const NEAR_LINES: usize = 5;

/// The most places remembered per list.
const LIMIT: usize = 50;

/// A caret position in a file, from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) path: PathBuf,
    pub(crate) line: usize,
    pub(crate) column: usize,
}

impl Place {
    fn near(&self, other: &Place) -> bool {
        self.path == other.path && self.line.abs_diff(other.line) <= NEAR_LINES
    }
}

/// Puts a place on top of a list, replacing a near one.
fn remember(list: &mut Vec<Place>, place: Place) {
    list.retain(|p| !p.near(&place));
    list.push(place);
    if list.len() > LIMIT {
        list.remove(0);
    }
}

/// Where the caret has been (`Back`, `Forward`, `Recent Locations`, `Last Edit Location`).
#[derive(Debug, Default)]
pub(crate) struct History {
    back: Vec<Place>,
    forward: Vec<Place>,
    current: Option<Place>,
    edits: Vec<Place>,
    /// How far `Last Edit Location` has gone back.
    edit_steps: usize,
}

impl History {
    /// Follows the caret. A jump (another file or more than a few lines) records where it came
    /// from.
    pub(crate) fn visit(&mut self, place: Place) {
        if let Some(previous) = self.current.take()
            && !previous.near(&place)
        {
            remember(&mut self.back, previous);
            self.forward.clear();
        }
        self.current = Some(place);
    }

    /// The place before the current one.
    pub(crate) fn back(&mut self) -> Option<Place> {
        let target = self.back.pop()?;
        if let Some(current) = self.current.replace(target.clone()) {
            self.forward.push(current);
        }
        Some(target)
    }

    /// Undoes [`History::back`].
    pub(crate) fn forward(&mut self) -> Option<Place> {
        let target = self.forward.pop()?;
        if let Some(current) = self.current.replace(target.clone()) {
            self.back.push(current);
        }
        Some(target)
    }

    /// Records where the text was changed.
    pub(crate) fn edited(&mut self, place: Place) {
        remember(&mut self.edits, place);
        self.edit_steps = 0;
    }

    /// The last edit location; further calls go to older ones. Places near the caret are skipped.
    pub(crate) fn last_edit(&mut self) -> Option<Place> {
        while self.edit_steps < self.edits.len() {
            let place = self.edits[self.edits.len() - 1 - self.edit_steps].clone();
            self.edit_steps += 1;
            if self.current.as_ref().is_none_or(|c| !c.near(&place)) {
                return Some(place);
            }
        }
        None
    }

    /// The places visited before, most recent first.
    pub(crate) fn recent(&self) -> Vec<Place> {
        self.back.iter().rev().cloned().collect()
    }
}

/// Adds a bookmark at the line or removes the one there. A mnemonic moves to the new place, and a
/// toggle with a mnemonic on a bookmarked line renames instead of removing.
pub(crate) fn toggle_bookmark(
    bookmarks: &mut Vec<Bookmark>,
    path: &str,
    line: usize,
    mnemonic: Option<char>,
) {
    let there = bookmarks
        .iter()
        .position(|b| b.path == path && b.line == line);
    let removing = there.is_some_and(|i| mnemonic.is_none() || bookmarks[i].mnemonic == mnemonic);
    if let Some(index) = there {
        bookmarks.remove(index);
    }
    if !removing {
        if mnemonic.is_some() {
            bookmarks.retain(|b| b.mnemonic != mnemonic);
        }
        bookmarks.push(Bookmark {
            path: path.to_owned(),
            line,
            mnemonic,
        });
    }
}

/// Where a marked line is after a change: the line stays on its text.
fn shifted_line(line: usize, change: &TextChange) -> usize {
    let TextChange::Replace {
        start_at,
        end_at,
        text,
        ..
    } = change
    else {
        return line;
    };
    let (first, last) = (start_at.0, end_at.0);
    let added = text.matches('\n').count();
    // Whole lines inserted in front of the marked line push it down.
    let pushed = line == first && start_at.1 == 0 && first == last && text.ends_with('\n');
    if line > last || pushed {
        line - (last - first) + added
    } else if line > first {
        first + (line - first).min(added)
    } else {
        line
    }
}

/// Keeps the bookmarks of a file on their text after a change.
pub(crate) fn shift_bookmarks(bookmarks: &mut [Bookmark], path: &str, change: &TextChange) {
    for bookmark in bookmarks.iter_mut().filter(|b| b.path == path) {
        bookmark.line = shifted_line(bookmark.line, change);
    }
}

/// Adds a breakpoint at the line or removes the one there.
pub(crate) fn toggle_breakpoint(breakpoints: &mut Vec<Breakpoint>, path: &str, line: usize) {
    match breakpoints
        .iter()
        .position(|b| b.path == path && b.line == line)
    {
        Some(index) => {
            breakpoints.remove(index);
        }
        None => breakpoints.push(Breakpoint {
            path: path.to_owned(),
            line,
        }),
    }
}

/// Keeps the breakpoints of a file on their text after a change. Two breakpoints that end up on
/// one line (the lines between them were deleted) become one.
pub(crate) fn shift_breakpoints(
    breakpoints: &mut Vec<Breakpoint>,
    path: &str,
    change: &TextChange,
) {
    for breakpoint in breakpoints.iter_mut().filter(|b| b.path == path) {
        breakpoint.line = shifted_line(breakpoint.line, change);
    }
    let mut seen = std::collections::HashSet::new();
    breakpoints.retain(|b| seen.insert((b.path.clone(), b.line)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(path: &str, line: usize) -> Place {
        Place {
            path: PathBuf::from(path),
            line,
            column: 0,
        }
    }

    #[test]
    fn jumps_are_recorded_and_small_moves_are_not() {
        let mut history = History::default();
        for line in [0, 1, 2, 40, 41] {
            history.visit(place("a", line));
        }
        history.visit(place("b", 0));
        assert_eq!(history.recent(), [place("a", 41), place("a", 2)]);
        assert_eq!(history.back(), Some(place("a", 41)));
        // Arriving there does not record anything.
        history.visit(place("a", 41));
        assert_eq!(history.back(), Some(place("a", 2)));
        assert_eq!(history.back(), None);
        assert_eq!(history.forward(), Some(place("a", 41)));
        history.visit(place("a", 90));
        assert_eq!(history.forward(), None, "a new jump drops the way forward");
    }

    #[test]
    fn edit_locations_go_back_one_by_one() {
        let mut history = History::default();
        history.visit(place("a", 100));
        for line in [1, 50, 52, 100] {
            history.edited(place("a", line));
        }
        assert_eq!(history.last_edit(), Some(place("a", 52)));
        assert_eq!(history.last_edit(), Some(place("a", 1)));
        assert_eq!(history.last_edit(), None);
    }

    #[test]
    fn toggles_bookmarks_and_mnemonics() {
        let mut marks = Vec::new();
        toggle_bookmark(&mut marks, "a", 3, None);
        toggle_bookmark(&mut marks, "a", 3, Some('1'));
        assert_eq!((marks.len(), marks[0].mnemonic), (1, Some('1')));
        toggle_bookmark(&mut marks, "b", 0, Some('1'));
        assert_eq!((marks.len(), marks[0].path.as_str()), (1, "b"));
        toggle_bookmark(&mut marks, "b", 0, None);
        assert!(marks.is_empty());
    }

    #[test]
    fn bookmarks_move_with_their_lines() {
        let shifted = |line: usize, from: (usize, usize), to: (usize, usize), text: &str| {
            let mut marks = vec![Bookmark {
                path: "a".to_owned(),
                line,
                mnemonic: None,
            }];
            let change = TextChange::Replace {
                start: 0,
                end: 0,
                text: text.to_owned(),
                start_at: from,
                end_at: to,
            };
            shift_bookmarks(&mut marks, "a", &change);
            marks[0].line
        };
        assert_eq!(shifted(5, (1, 0), (1, 0), "x\n"), 6);
        assert_eq!(shifted(5, (5, 0), (5, 0), "x\n"), 6);
        assert_eq!(shifted(5, (5, 3), (5, 3), "\n"), 5);
        assert_eq!(shifted(5, (1, 0), (3, 0), ""), 3);
        assert_eq!(shifted(2, (1, 0), (3, 0), ""), 1);
        assert_eq!(shifted(0, (1, 0), (3, 0), "x\n"), 0);
    }

    #[test]
    fn toggles_breakpoints() {
        let mut points = Vec::new();
        toggle_breakpoint(&mut points, "a", 3);
        toggle_breakpoint(&mut points, "a", 4);
        toggle_breakpoint(&mut points, "b", 3);
        assert_eq!(points.len(), 3);
        toggle_breakpoint(&mut points, "a", 3);
        assert_eq!(
            points,
            [
                Breakpoint {
                    path: "a".into(),
                    line: 4
                },
                Breakpoint {
                    path: "b".into(),
                    line: 3
                }
            ]
        );
    }

    #[test]
    fn breakpoints_move_with_their_lines_and_merge() {
        let replace = |from: (usize, usize), to: (usize, usize), text: &str| TextChange::Replace {
            start: 0,
            end: 0,
            text: text.to_owned(),
            start_at: from,
            end_at: to,
        };
        let mut points = vec![
            Breakpoint {
                path: "a".into(),
                line: 5,
            },
            Breakpoint {
                path: "b".into(),
                line: 5,
            },
        ];
        shift_breakpoints(
            &mut points,
            "a",
            &replace(
                (1, 0),
                (1, 0),
                "x
",
            ),
        );
        assert_eq!(
            (points[0].line, points[1].line),
            (6, 5),
            "only the file's own"
        );
        // Deleting the lines between two breakpoints leaves one.
        let mut points = vec![
            Breakpoint {
                path: "a".into(),
                line: 2,
            },
            Breakpoint {
                path: "a".into(),
                line: 4,
            },
        ];
        shift_breakpoints(&mut points, "a", &replace((2, 0), (4, 0), ""));
        assert_eq!(
            points,
            [Breakpoint {
                path: "a".into(),
                line: 2
            }]
        );
    }
}
