//! The text of the merge dialog's result column and where its conflicts are in it.
//!
//! The result is a text of its own that the user can edit. Each conflict is a region of that
//! text; the regions follow the edits, so a side can be applied at the right place afterwards.

use crate::conflicts::{Choice, Segment, resolve};

/// The place of one conflict in the result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    /// First byte of the region.
    pub start: usize,
    /// End of the region (exclusive).
    pub end: usize,
    /// What the region held when the dialog opened: the base version of the conflict.
    initial: String,
    /// The side that was applied by an arrow, as long as nothing was typed in the region.
    applied: Option<Choice>,
    /// Something was typed or deleted in the region.
    touched: bool,
}

impl Region {
    /// The side an arrow applied, unless the region was edited afterwards.
    #[must_use]
    pub fn applied(&self) -> Option<Choice> {
        self.applied
    }
}

/// The conflicts of the file and where they are in the result text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeResult {
    regions: Vec<Region>,
}

impl MergeResult {
    /// The text the result starts with and its regions: plain text as it is, and the base version
    /// where a conflict was (empty if it is not known).
    #[must_use]
    pub fn start(segments: &[Segment], bases: &[Option<String>]) -> (String, MergeResult) {
        let mut text = String::new();
        let mut regions = Vec::new();
        let mut index = 0;
        for segment in segments {
            match segment {
                Segment::Text(plain) => text.push_str(plain),
                Segment::Conflict { .. } => {
                    let base = bases.get(index).cloned().flatten().unwrap_or_default();
                    index += 1;
                    regions.push(Region {
                        start: text.len(),
                        end: text.len() + base.len(),
                        initial: base.clone(),
                        applied: None,
                        touched: false,
                    });
                    text.push_str(&base);
                }
            }
        }
        (text, MergeResult { regions })
    }

    /// The regions, one for each conflict in the order of the file.
    #[must_use]
    pub fn regions(&self) -> &[Region] {
        &self.regions
    }

    /// Follows an edit of the result: the bytes `start..end` were replaced by `inserted` bytes.
    /// A region in which something was typed is no longer one of the applied sides.
    pub fn changed(&mut self, start: usize, end: usize, inserted: usize) {
        let removed = end - start;
        for region in &mut self.regions {
            let (s, e) = (region.start, region.end);
            let inside = (start < e && end > s)
                || (start == end && s <= start && start <= e && (start < e || s == e));
            if inside {
                region.start = s.min(start);
                region.end = if end > e {
                    start + inserted
                } else {
                    e - removed + inserted
                };
                region.touched = true;
                region.applied = None;
            } else if end <= s {
                region.start = s - removed + inserted;
                region.end = e - removed + inserted;
            }
        }
    }

    /// Whether the region of conflict `index` was dealt with: a side was applied, or the text there
    /// differs from where it started. Going back to the start (undo) makes it open again.
    #[must_use]
    pub fn is_resolved(&self, index: usize, text: &str) -> bool {
        self.regions.get(index).is_some_and(|region| {
            region.applied.is_some()
                || (region.touched && text.get(region.start..region.end) != Some(&region.initial))
        })
    }

    /// Whether every conflict was dealt with.
    #[must_use]
    pub fn all_resolved(&self, text: &str) -> bool {
        (0..self.regions.len()).all(|index| self.is_resolved(index, text))
    }

    /// The number of conflicts that are still open.
    #[must_use]
    pub fn open(&self, text: &str) -> usize {
        (0..self.regions.len())
            .filter(|&index| !self.is_resolved(index, text))
            .count()
    }

    /// Remembers that an arrow applied `choice` to conflict `index`; call it after the edit that
    /// put the text there was passed to [`MergeResult::changed`].
    pub fn set_applied(&mut self, index: usize, choice: Option<Choice>) {
        if let Some(region) = self.regions.get_mut(index) {
            region.applied = choice;
            if choice.is_none() {
                region.touched = false;
            }
        }
    }

    /// The text for the region of conflict `index` after the arrow of a side was used: `mine`
    /// replaces the region; if the other side was applied before and the region was not edited
    /// since, both are kept. `None` for an unknown conflict.
    #[must_use]
    pub fn after_arrow(
        &self,
        segments: &[Segment],
        index: usize,
        mine: Choice,
        other: Choice,
    ) -> Option<(Choice, String)> {
        let region = self.regions.get(index)?;
        let choice = if region.applied == Some(other) {
            Choice::Both
        } else {
            mine
        };
        Some((choice, side_text(segments, index, choice)?))
    }

    /// The text of conflict `index` for a choice.
    #[must_use]
    pub fn side(&self, segments: &[Segment], index: usize, choice: Choice) -> Option<String> {
        side_text(segments, index, choice)
    }

    /// The text of the region of conflict `index` as it started.
    #[must_use]
    pub fn initial(&self, index: usize) -> Option<&str> {
        self.regions
            .get(index)
            .map(|region| region.initial.as_str())
    }
}

/// The text a choice puts where conflict `index` is.
fn side_text(segments: &[Segment], index: usize, choice: Choice) -> Option<String> {
    let conflict = segments
        .iter()
        .filter(|segment| matches!(segment, Segment::Conflict { .. }))
        .nth(index)?;
    resolve(std::slice::from_ref(conflict), &[Some(choice)])
}

/// One point of the correspondence between the lines of the columns: the same place of the file
/// is at `left` in the left column, `middle` in the result and `right` in the right column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    /// A line of the left column.
    pub left: f32,
    /// A line of the result.
    pub middle: f32,
    /// A line of the right column.
    pub right: f32,
}

/// The lines of the left and the right column that are at the line `middle` of the result.
/// `anchors` are ordered; between two of them the columns are stretched linearly, before the
/// first and after the last one the lines go one to one.
#[must_use]
pub fn follow(anchors: &[Anchor], middle: f32) -> (f32, f32) {
    let after = anchors.partition_point(|anchor| anchor.middle <= middle);
    match (
        after.checked_sub(1).and_then(|i| anchors.get(i)),
        anchors.get(after),
    ) {
        (Some(from), Some(to)) => {
            let span = to.middle - from.middle;
            let at = if span > 0.0 {
                (middle - from.middle) / span
            } else {
                0.0
            };
            (
                from.left + (to.left - from.left) * at,
                from.right + (to.right - from.right) * at,
            )
        }
        (Some(last), None) => (
            last.left + (middle - last.middle),
            last.right + (middle - last.middle),
        ),
        (None, Some(first)) => (
            first.left - (first.middle - middle),
            first.right - (first.middle - middle),
        ),
        (None, None) => (middle, middle),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test code")]

    use super::*;

    fn segments() -> Vec<Segment> {
        vec![
            Segment::Text("top\n".into()),
            Segment::Conflict {
                first: "mine\n".into(),
                second: "theirs\n".into(),
            },
            Segment::Text("middle\n".into()),
            Segment::Conflict {
                first: "a\n".into(),
                second: "b\n".into(),
            },
            Segment::Text("end\n".into()),
        ]
    }

    fn start() -> (String, MergeResult) {
        MergeResult::start(&segments(), &[Some("base\n".into()), None])
    }

    #[test]
    fn the_result_starts_with_the_base_of_each_conflict() {
        let (text, result) = start();
        assert_eq!(text, "top\nbase\nmiddle\nend\n");
        let places: Vec<_> = result.regions().iter().map(|r| (r.start, r.end)).collect();
        assert_eq!(places, [(4, 9), (16, 16)]);
        assert_eq!(result.open(&text), 2);
        assert!(!result.all_resolved(&text));
    }

    #[test]
    fn edits_before_a_region_move_it_and_edits_after_leave_it() {
        let (_, mut result) = start();
        // "top\n" becomes "header\ntop\n".
        result.changed(0, 0, 7);
        assert_eq!(
            (result.regions()[0].start, result.regions()[0].end),
            (11, 16)
        );
        // Something after the first region: only the second one moves.
        result.changed(30, 30, 4);
        assert_eq!(
            (result.regions()[0].start, result.regions()[0].end),
            (11, 16)
        );
        assert!(!result.regions()[0].touched);
    }

    #[test]
    fn typing_in_a_region_grows_it_and_resolves_it() {
        let (mut text, mut result) = start();
        // At the start of the region, in it and at its end (the next line, outside).
        text.insert(4, 'x');
        result.changed(4, 4, 1);
        text.insert_str(7, "yy");
        result.changed(7, 7, 2);
        assert_eq!(
            (result.regions()[0].start, result.regions()[0].end),
            (4, 12)
        );
        assert!(result.is_resolved(0, &text));
        let end = result.regions()[0].end;
        text.insert(end, 'z');
        result.changed(end, end, 1);
        assert_eq!(result.regions()[0].end, end);
        assert_eq!(result.regions()[1].start, 20);
    }

    #[test]
    fn deleting_across_a_border_shrinks_the_region() {
        let (_, mut result) = start();
        // From inside the top text into the region: "p\nba" is gone.
        result.changed(2, 6, 0);
        assert_eq!((result.regions()[0].start, result.regions()[0].end), (2, 5));
        // All of it.
        result.changed(0, 5, 0);
        assert_eq!((result.regions()[0].start, result.regions()[0].end), (0, 0));
    }

    #[test]
    fn undoing_an_edit_opens_the_conflict_again() {
        let (mut text, mut result) = start();
        text.insert(4, 'x');
        result.changed(4, 4, 1);
        assert!(result.is_resolved(0, &text));
        text.replace_range(4..5, "");
        result.changed(4, 5, 0);
        assert!(!result.is_resolved(0, &text));
    }

    #[test]
    fn an_arrow_replaces_the_region_and_a_second_one_keeps_both() {
        let (mut text, mut result) = start();
        let segments = segments();
        let (choice, new) = result
            .after_arrow(&segments, 0, Choice::First, Choice::Second)
            .unwrap();
        assert_eq!((choice, new.as_str()), (Choice::First, "mine\n"));
        let (start, end) = (result.regions()[0].start, result.regions()[0].end);
        text.replace_range(start..end, &new);
        result.changed(start, end, new.len());
        result.set_applied(0, Some(choice));
        assert_eq!(text, "top\nmine\nmiddle\nend\n");
        assert!(result.is_resolved(0, &text));
        // The other side as well.
        let (choice, new) = result
            .after_arrow(&segments, 0, Choice::Second, Choice::First)
            .unwrap();
        assert_eq!((choice, new.as_str()), (Choice::Both, "mine\ntheirs\n"));
    }

    #[test]
    fn an_arrow_after_an_edit_applies_at_the_new_place() {
        let (mut text, mut result) = start();
        let segments = segments();
        // Two lines are added at the top, then the second conflict gets its side.
        text.insert_str(0, "one\ntwo\n");
        result.changed(0, 0, 8);
        let (choice, new) = result
            .after_arrow(&segments, 1, Choice::Second, Choice::First)
            .unwrap();
        let (start, end) = (result.regions()[1].start, result.regions()[1].end);
        text.replace_range(start..end, &new);
        result.changed(start, end, new.len());
        result.set_applied(1, Some(choice));
        assert_eq!(text, "one\ntwo\ntop\nbase\nmiddle\nb\nend\n");
        // An edit in the region clears the applied side: the arrow starts again.
        result.changed(start, start, 1);
        assert_eq!(result.regions()[1].applied(), None);
    }

    #[test]
    fn the_columns_follow_the_result() {
        let anchors = [
            Anchor {
                left: 2.0,
                middle: 2.0,
                right: 2.0,
            },
            Anchor {
                left: 6.0,
                middle: 4.0,
                right: 3.0,
            },
        ];
        assert_eq!(follow(&anchors, 0.0), (0.0, 0.0));
        assert_eq!(follow(&anchors, 2.0), (2.0, 2.0));
        assert_eq!(follow(&anchors, 3.0), (4.0, 2.5));
        assert_eq!(follow(&anchors, 5.0), (7.0, 4.0));
        assert_eq!(follow(&[], 3.0), (3.0, 3.0));
    }
}
