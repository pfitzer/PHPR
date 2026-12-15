//! The commit graph of the `Log` tab: the lane of every commit and the lines that connect it to
//! its parents, made row by row from the commits in the order of the log (children before
//! parents). The rows already made never change, so the next page of the log can be added.

use std::collections::HashSet;

use crate::log::LogCommit;

/// How the graph passes one row of the commit list.
///
/// A line goes from the top of the row to the commit, or straight down, or from the commit to
/// the bottom of the row. Lanes are numbered from the left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphRow {
    /// The lane of the commit.
    pub node: usize,
    /// The color of the commit's lane (an index; the palette is the caller's).
    pub color: usize,
    /// The commit is an ancestor of `HEAD` (or `HEAD` itself); the others are shown greyed.
    pub reachable: bool,
    /// Lines that arrive at the top of the row, per lane: their color, or `None`.
    pub above: Vec<Option<usize>>,
    /// The lanes among them that end in the commit.
    pub joining: Vec<usize>,
    /// Lines that leave at the bottom of the row, per lane.
    pub below: Vec<Option<usize>>,
    /// The lanes at the bottom that the commit's lines go to (its parents).
    pub forking: Vec<usize>,
}

impl GraphRow {
    /// How many lanes the row needs.
    #[must_use]
    pub fn width(&self) -> usize {
        self.above.len().max(self.below.len()).max(self.node + 1)
    }
}

/// A lane that waits for a commit.
#[derive(Debug, Clone)]
struct Lane {
    waiting: String,
    color: usize,
}

/// Makes the rows of the graph, one commit after the other.
#[derive(Debug, Default)]
pub struct GraphBuilder {
    lanes: Vec<Option<Lane>>,
    colors: usize,
    /// Commits that are known to be ancestors of `HEAD` and not yet shown.
    reachable: HashSet<String>,
}

impl GraphBuilder {
    /// A builder for a log from its first commit.
    #[must_use]
    pub fn new() -> GraphBuilder {
        GraphBuilder::default()
    }

    fn new_color(&mut self) -> usize {
        self.colors += 1;
        self.colors - 1
    }

    /// The first free lane, or a new one at the right.
    fn free_lane(&mut self) -> usize {
        match self.lanes.iter().position(Option::is_none) {
            Some(index) => index,
            None => {
                self.lanes.push(None);
                self.lanes.len() - 1
            }
        }
    }

    fn colors_of(&self) -> Vec<Option<usize>> {
        self.lanes
            .iter()
            .map(|lane| lane.as_ref().map(|lane| lane.color))
            .collect()
    }

    /// The row of the next commit of the log.
    pub fn push(&mut self, commit: &LogCommit) -> GraphRow {
        let above = self.colors_of();
        let joining: Vec<usize> = self
            .lanes
            .iter()
            .enumerate()
            .filter(|(_, lane)| lane.as_ref().is_some_and(|lane| lane.waiting == commit.id))
            .map(|(index, _)| index)
            .collect();
        let (node, color) = match joining.first() {
            Some(&first) => (
                first,
                self.lanes[first].as_ref().map_or(0, |lane| lane.color),
            ),
            None => {
                let color = self.new_color();
                (self.free_lane(), color)
            }
        };
        for &index in &joining {
            self.lanes[index] = None;
        }
        // `HEAD` is where the commits that count start: it and its ancestors.
        let reachable = self.reachable.remove(&commit.id) || commit.refs.iter().any(|r| r.head);
        let mut forking = Vec::new();
        for (position, parent) in commit.parents.iter().enumerate() {
            if reachable {
                self.reachable.insert(parent.clone());
            }
            // A lane that waits for the parent already takes the line: the lines meet there.
            let existing = self
                .lanes
                .iter()
                .position(|lane| lane.as_ref().is_some_and(|lane| lane.waiting == *parent));
            match existing {
                Some(other) => forking.push(other),
                None if position == 0 => {
                    self.lanes[node] = Some(Lane {
                        waiting: parent.clone(),
                        color,
                    });
                    forking.push(node);
                }
                None => {
                    let lane = self.free_lane();
                    let color = self.new_color();
                    self.lanes[lane] = Some(Lane {
                        waiting: parent.clone(),
                        color,
                    });
                    forking.push(lane);
                }
            }
        }
        while self.lanes.last().is_some_and(Option::is_none) {
            self.lanes.pop();
        }
        GraphRow {
            node,
            color,
            reachable,
            above,
            joining,
            below: self.colors_of(),
            forking,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::{CommitRef, RefKind};

    fn commit(id: &str, parents: &[&str]) -> LogCommit {
        LogCommit {
            id: id.to_owned(),
            parents: parents.iter().map(|p| (*p).to_owned()).collect(),
            author: String::new(),
            time: 0,
            subject: String::new(),
            refs: Vec::new(),
        }
    }

    fn head(mut commit: LogCommit) -> LogCommit {
        commit.refs.push(CommitRef {
            name: "main".to_owned(),
            kind: RefKind::Branch,
            head: true,
        });
        commit
    }

    fn rows(commits: &[LogCommit]) -> Vec<GraphRow> {
        let mut builder = GraphBuilder::new();
        commits.iter().map(|c| builder.push(c)).collect()
    }

    #[test]
    fn a_linear_history_is_one_lane_with_one_color() {
        let rows = rows(&[commit("a", &["b"]), commit("b", &["c"]), commit("c", &[])]);
        assert_eq!(rows.iter().map(|r| r.node).collect::<Vec<_>>(), [0, 0, 0]);
        assert!(rows.iter().all(|r| r.color == rows[0].color));
        assert_eq!(rows[0].above, []);
        assert_eq!(rows[0].forking, [0]);
        assert_eq!(rows[1].joining, [0]);
        assert_eq!(rows[1].forking, [0]);
        // The root has no line below.
        assert_eq!(rows[2].joining, [0]);
        assert_eq!(rows[2].below, []);
        assert_eq!(rows[2].forking, Vec::<usize>::new());
    }

    #[test]
    fn a_merge_opens_a_lane_and_the_branch_joins_back() {
        // m merges p1 (the line of the branch) and p2; both come from r.
        let rows = rows(&[
            commit("m", &["p1", "p2"]),
            commit("p1", &["r"]),
            commit("p2", &["r"]),
            commit("r", &[]),
        ]);
        let m = &rows[0];
        assert_eq!((m.node, m.forking.clone()), (0, vec![0, 1]));
        assert_ne!(
            m.below[0], m.below[1],
            "the second parent has a color of its own"
        );
        // p1 continues in lane 0, p2 is in lane 1 and its line goes over to lane 0.
        assert_eq!((rows[1].node, rows[1].forking.clone()), (0, vec![0]));
        assert_eq!((rows[2].node, rows[2].forking.clone()), (1, vec![0]));
        assert_eq!(rows[2].below, [rows[1].below[0]], "lane 1 is free below p2");
        assert_eq!((rows[3].node, rows[3].width()), (0, 1));
    }

    #[test]
    fn two_children_of_one_commit_meet_in_it() {
        // a and b are tips; both are children of c.
        let rows = rows(&[commit("a", &["c"]), commit("b", &["c"]), commit("c", &[])]);
        assert_eq!(rows[0].node, 0);
        assert_eq!(rows[1].node, 1, "a second tip gets a lane of its own");
        // b's line goes into the lane of a, so c has one line from above.
        assert_eq!(rows[1].forking, [0]);
        assert_eq!(rows[2].joining, [0]);
        assert_eq!(rows[2].above.len(), 1);
    }

    #[test]
    fn an_octopus_merge_has_a_line_to_every_parent() {
        let rows = rows(&[
            commit("o", &["a", "b", "c"]),
            commit("a", &[]),
            commit("b", &[]),
            commit("c", &[]),
        ]);
        assert_eq!(rows[0].forking, [0, 1, 2]);
        assert_eq!(rows[0].below.iter().flatten().count(), 3);
        let nodes: Vec<usize> = rows.iter().map(|r| r.node).collect();
        assert_eq!(nodes, [0, 0, 1, 2]);
        // Every lane ends in its parent; the graph is empty at the end.
        assert!(rows[3].below.is_empty());
    }

    #[test]
    fn several_roots_reuse_the_free_lane() {
        let rows = rows(&[
            commit("a", &[]),
            commit("b", &[]),
            commit("c", &["d"]),
            commit("d", &[]),
        ]);
        // A root closes its lane at once, so the next tip uses lane 0 again, with a new color.
        assert_eq!(
            rows.iter().map(|r| r.node).collect::<Vec<_>>(),
            [0, 0, 0, 0]
        );
        assert_ne!(rows[0].color, rows[1].color);
        assert_eq!(rows[0].forking, Vec::<usize>::new());
        assert_eq!(rows[0].below, []);
    }

    #[test]
    fn rows_do_not_change_when_the_next_page_is_added() {
        let all = [
            commit("m", &["p1", "p2"]),
            commit("p1", &["r"]),
            commit("p2", &["r"]),
            commit("r", &[]),
        ];
        let at_once = rows(&all);
        let mut builder = GraphBuilder::new();
        let mut paged: Vec<GraphRow> = all[..2].iter().map(|c| builder.push(c)).collect();
        paged.extend(all[2..].iter().map(|c| builder.push(c)));
        assert_eq!(paged, at_once);
    }

    #[test]
    fn a_long_history_with_many_merges_is_made_quickly_and_stays_narrow() {
        // A main line of 100,000 commits; every tenth is a merge of a short branch.
        let mut commits = Vec::new();
        for n in 0..100_000_u32 {
            let parent = format!("c{}", n + 1);
            let merges = n % 10 == 0 && n + 3 < 100_000;
            if merges {
                commits.push(commit(&format!("c{n}"), &[&parent, &format!("b{n}")]));
                commits.push(commit(&format!("b{n}"), &[&format!("c{}", n + 2)]));
            } else {
                commits.push(commit(&format!("c{n}"), &[&parent]));
            }
        }
        let started = std::time::Instant::now();
        let rows = rows(&commits);
        assert_eq!(rows.len(), commits.len());
        assert!(rows.iter().map(GraphRow::width).max().unwrap_or(0) <= 3);
        // Far more than needed: it takes well under a second, also on a slow machine.
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
    }

    #[test]
    fn only_head_and_its_ancestors_are_reachable() {
        // `side` is a branch that is not in main; both end in the root.
        let rows = rows(&[
            commit("side", &["root"]),
            head(commit("main", &["old"])),
            commit("old", &["root"]),
            commit("root", &[]),
        ]);
        let reachable: Vec<bool> = rows.iter().map(|r| r.reachable).collect();
        assert_eq!(reachable, [false, true, true, true]);
    }

    #[test]
    fn a_merge_of_head_makes_both_parents_reachable() {
        let rows = rows(&[
            head(commit("m", &["a", "b"])),
            commit("a", &["r"]),
            commit("b", &["r"]),
            commit("x", &["r"]),
            commit("r", &[]),
        ]);
        let reachable: Vec<bool> = rows.iter().map(|r| r.reachable).collect();
        assert_eq!(reachable, [true, true, true, false, true]);
    }
}
