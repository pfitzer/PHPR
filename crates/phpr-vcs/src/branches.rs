//! Listing, switching, creating, renaming and deleting branches.

use crate::git::{Environment, GitError, Repository};
use crate::status::EntryKind;

/// A branch of this repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalBranch {
    /// Its name.
    pub name: String,
    /// The branch it tracks, if any.
    pub upstream: Option<String>,
    /// Commits it has that the upstream has not.
    pub ahead: u32,
    /// Commits of the upstream it has not.
    pub behind: u32,
}

/// An integration that stopped and waits for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    /// A merge with conflicts.
    Merging,
    /// A rebase that stopped.
    Rebasing,
}

/// All branches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Branches {
    /// The checked out branch; `None` with a detached head.
    pub current: Option<String>,
    /// The local branches, recently committed first.
    pub local: Vec<LocalBranch>,
    /// The branches of remotes (`origin/main`), without a remote's `HEAD`.
    pub remote: Vec<String>,
    /// A merge or rebase that has not ended.
    pub operation: Option<Operation>,
    /// The local branches checked out most recently, newest first, without the current one; at
    /// most [`RECENT_BRANCHES`].
    pub recent: Vec<String>,
}

/// How many recently checked out branches `Branches::recent` holds.
const RECENT_BRANCHES: usize = 5;

/// The branches that `git reflog --format=%gs` shows as checked out (`checkout: moving from a
/// to b` moves to `b`): newest first, only existing local ones, each once, not the current one.
fn recent_from_reflog(reflog: &str, branches: &Branches) -> Vec<String> {
    let mut recent: Vec<String> = Vec::new();
    for line in reflog.lines() {
        let Some(target) = line
            .strip_prefix("checkout: moving from ")
            .and_then(|rest| rest.rsplit_once(" to "))
            .map(|(_, to)| to.trim())
        else {
            continue;
        };
        let known = branches.local.iter().any(|branch| branch.name == target);
        if known
            && branches.current.as_deref() != Some(target)
            && !recent.iter().any(|r| r == target)
        {
            recent.push(target.to_owned());
            if recent.len() == RECENT_BRANCHES {
                break;
            }
        }
    }
    recent
}

/// Reads `git for-each-ref` with the format of [`Repository::branches`].
fn parse_branches(output: &str) -> Branches {
    let mut branches = Branches::default();
    for line in output.lines() {
        let mut fields = line.split('\u{1f}');
        let (Some(name), Some(upstream), Some(track), Some(head)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if let Some(local) = name.strip_prefix("refs/heads/") {
            let (mut ahead, mut behind) = (0, 0);
            // `ahead 2, behind 1`, `ahead 2`, `behind 1` or `gone`.
            for part in track.split(',').map(str::trim) {
                if let Some(count) = part.strip_prefix("ahead ") {
                    ahead = count.parse().unwrap_or(0);
                } else if let Some(count) = part.strip_prefix("behind ") {
                    behind = count.parse().unwrap_or(0);
                }
            }
            if head.trim() == "*" {
                branches.current = Some(local.to_owned());
            }
            branches.local.push(LocalBranch {
                name: local.to_owned(),
                upstream: (!upstream.is_empty() && track != "gone").then(|| upstream.to_owned()),
                ahead,
                behind,
            });
        } else if let Some(remote) = name.strip_prefix("refs/remotes/")
            && !remote.ends_with("/HEAD")
        {
            branches.remote.push(remote.to_owned());
        }
    }
    branches
}

impl Repository {
    /// The branches, local ones with their upstream and distance from it.
    ///
    /// # Errors
    /// If git fails.
    pub fn branches(&self) -> Result<Branches, GitError> {
        let output = self.read(&[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname)%1f%(upstream:short)%1f%(upstream:track,nobracket)%1f%(HEAD)",
            "refs/heads",
            "refs/remotes",
        ])?;
        let mut branches = parse_branches(&output);
        // `rev-parse` fails for a name that does not exist.
        branches.operation = if self
            .read(&["rev-parse", "-q", "--verify", "MERGE_HEAD"])
            .is_ok()
        {
            Some(Operation::Merging)
        } else if self.read(&["rebase", "--show-current-patch"]).is_ok() {
            Some(Operation::Rebasing)
        } else {
            None
        };
        // A repository without commits has no reflog; the list is only a convenience.
        if let Ok(reflog) = self.read(&["reflog", "--format=%gs", "-n", "300"]) {
            branches.recent = recent_from_reflog(&reflog, &branches);
        }
        Ok(branches)
    }

    /// Merges `branch` into the checked out one. Stops with conflicts, which stay in the working
    /// tree; [`Repository::abort`] undoes the merge.
    ///
    /// # Errors
    /// What git said; with conflicts also how many files are affected.
    pub fn merge(&self, branch: &str) -> Result<(), GitError> {
        self.change(&["merge", "--no-edit", branch])
            .map_err(|err| self.with_conflicts(err))
    }

    /// Replays the checked out branch on top of `onto`.
    ///
    /// # Errors
    /// What git said; with conflicts also how many files are affected.
    pub fn rebase(&self, onto: &str) -> Result<(), GitError> {
        self.change(&["rebase", onto])
            .map_err(|err| self.with_conflicts(err))
    }

    /// Ends a merge or rebase that stopped, once the conflicts are resolved and staged.
    ///
    /// # Errors
    /// If files are still in conflict, or git fails.
    pub fn continue_operation(&self, operation: Operation) -> Result<(), GitError> {
        let variables = [("GIT_TERMINAL_PROMPT", "0"), ("GIT_EDITOR", "true")];
        let args: &[&str] = match operation {
            Operation::Merging => &["merge", "--continue"],
            Operation::Rebasing => &["rebase", "--continue"],
        };
        self.run_with_input(args, &variables, Environment::Shell, &[])
            .map(|_| ())
            .map_err(|err| self.with_conflicts(err))
    }

    /// Gives up a merge or rebase that stopped and restores the state from before.
    ///
    /// # Errors
    /// If git fails.
    pub fn abort(&self, operation: Operation) -> Result<(), GitError> {
        match operation {
            Operation::Merging => self.change(&["merge", "--abort"]),
            Operation::Rebasing => self.change(&["rebase", "--abort"]),
        }
    }

    /// Adds the number of conflicting files to a failure; conflicts are listed on git's standard
    /// output, which an error does not carry.
    pub(crate) fn with_conflicts(&self, err: GitError) -> GitError {
        let conflicts = self
            .status()
            .map(|status| {
                status
                    .entries
                    .iter()
                    .filter(|entry| entry.kind == EntryKind::Conflict)
                    .count()
            })
            .unwrap_or(0);
        match conflicts {
            0 => err,
            n => self.refuse(&format!("{err}\nStopped with conflicts in {n} file(s).")),
        }
    }

    /// Checks whether git accepts `name` for a branch.
    ///
    /// # Errors
    /// With a message that says what is wrong with the name.
    pub fn check_branch_name(&self, name: &str) -> Result<(), GitError> {
        if name.trim().is_empty() {
            return Err(self.refuse("Enter a name for the branch"));
        }
        self.read(&["check-ref-format", "--branch", name])
            .map(|_| ())
            .map_err(|_| self.refuse(&format!("'{name}' is not a valid branch name")))
    }

    /// Runs a command that changes the repository, in the user's environment and recorded in the
    /// console.
    pub(crate) fn change(&self, args: &[&str]) -> Result<(), GitError> {
        let variables = [("GIT_TERMINAL_PROMPT", "0")];
        self.run_with_input(args, &variables, Environment::Shell, &[])
            .map(|_| ())
    }

    /// Checks out a local branch. A remote branch (`origin/feature`) gets a local one that tracks
    /// it, if there is none yet.
    ///
    /// # Errors
    /// What git says, for example about changes that would be overwritten.
    pub fn checkout(&self, branch: &str) -> Result<(), GitError> {
        let remote = self.branches()?.remote.iter().any(|name| name == branch);
        if remote {
            self.change(&["switch", "--track", branch])
        } else {
            self.change(&["switch", branch])
        }
    }

    /// Creates a branch and checks it out; `from` is where it starts (default: the current one).
    ///
    /// # Errors
    /// If the name is invalid or taken, or git refuses.
    pub fn create_branch(&self, name: &str, from: Option<&str>) -> Result<(), GitError> {
        self.check_branch_name(name)?;
        match from {
            Some(from) => self.change(&["switch", "--create", name, from]),
            None => self.change(&["switch", "--create", name]),
        }
    }

    /// Renames a local branch.
    ///
    /// # Errors
    /// If the new name is invalid or taken.
    pub fn rename_branch(&self, old: &str, new: &str) -> Result<(), GitError> {
        self.check_branch_name(new)?;
        self.change(&["branch", "--move", old, new])
    }

    /// Deletes a local branch. Without `force` git refuses one with commits that are nowhere
    /// else, and says so.
    ///
    /// # Errors
    /// For the checked out branch, and for unmerged commits unless `force`.
    pub fn delete_branch(&self, name: &str, force: bool) -> Result<(), GitError> {
        let flag = if force { "-D" } else { "-d" };
        self.change(&["branch", flag, name])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_local_and_remote_branches() {
        let output = [
            "refs/heads/main\u{1f}origin/main\u{1f}ahead 2, behind 1\u{1f}*",
            "refs/heads/feature\u{1f}\u{1f}\u{1f} ",
            "refs/heads/old\u{1f}origin/old\u{1f}gone\u{1f} ",
            "refs/remotes/origin/HEAD\u{1f}\u{1f}\u{1f} ",
            "refs/remotes/origin/main\u{1f}\u{1f}\u{1f} ",
            "refs/remotes/origin/topic\u{1f}\u{1f}\u{1f} ",
        ]
        .join("\n");
        let branches = parse_branches(&output);
        assert_eq!(branches.current.as_deref(), Some("main"));
        let main = &branches.local[0];
        assert_eq!((main.ahead, main.behind), (2, 1));
        assert_eq!(main.upstream.as_deref(), Some("origin/main"));
        assert_eq!(branches.local[1].upstream, None);
        assert_eq!(branches.local[2].upstream, None);
        assert_eq!(branches.remote, ["origin/main", "origin/topic"]);
    }

    #[test]
    fn recent_branches_come_from_the_checkouts_in_the_reflog() {
        let output = [
            "refs/heads/main\u{1f}\u{1f}\u{1f}*",
            "refs/heads/a\u{1f}\u{1f}\u{1f} ",
            "refs/heads/b\u{1f}\u{1f}\u{1f} ",
            "refs/heads/c\u{1f}\u{1f}\u{1f} ",
        ]
        .join("\n");
        let branches = parse_branches(&output);
        let reflog = [
            "checkout: moving from b to main",
            "commit: work",
            "checkout: moving from a to b",
            "checkout: moving from main to a",
            // A revision and a branch that is gone are no recent branches.
            "checkout: moving from c to 0123abcd",
            "checkout: moving from main to deleted",
            "checkout: moving from b to a",
        ]
        .join("\n");
        assert_eq!(recent_from_reflog(&reflog, &branches), ["b", "a"]);
    }
}
