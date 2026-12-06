//! Listing, switching, creating, renaming and deleting branches.

use crate::git::{Environment, GitError, Repository};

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

/// All branches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Branches {
    /// The checked out branch; `None` with a detached head.
    pub current: Option<String>,
    /// The local branches, recently committed first.
    pub local: Vec<LocalBranch>,
    /// The branches of remotes (`origin/main`), without a remote's `HEAD`.
    pub remote: Vec<String>,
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
        Ok(parse_branches(&output))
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
    fn change(&self, args: &[&str]) -> Result<(), GitError> {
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
}
