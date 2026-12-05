//! What a push would send, and sending it.

use crate::git::{GitError, Repository};

/// Commits listed at most.
const SHOWN_COMMITS: &str = "--max-count=200";

/// A commit that is not on the remote yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingCommit {
    /// The full id.
    pub id: String,
    /// The first line of the message.
    pub subject: String,
}

/// A file of a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitChange {
    /// The path from the root of the repository.
    pub path: String,
    /// `A`, `M`, `D`, `R`, `C` or `T`, as git names the change.
    pub kind: char,
}

/// Where the checked out branch is pushed to, and what that would send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushTarget {
    /// The local branch.
    pub branch: String,
    /// The name of the remote.
    pub remote: String,
    /// The branch on the remote.
    pub remote_branch: String,
    /// The branch tracks nothing yet; pushing makes it track the target.
    pub new_upstream: bool,
    /// The commits to send, newest first.
    pub commits: Vec<OutgoingCommit>,
}

/// How to push.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushOptions {
    /// Overwrite the remote branch, if it is still where it was last seen.
    pub force: bool,
    /// Send all tags too.
    pub tags: bool,
    /// Run the `pre-push` hook.
    pub hooks: bool,
}

impl Default for PushOptions {
    fn default() -> PushOptions {
        PushOptions {
            force: false,
            tags: false,
            hooks: true,
        }
    }
}

impl Repository {
    /// The message of the last commit, for `Amend`.
    ///
    /// # Errors
    /// If git fails, for example before the first commit.
    pub fn last_message(&self) -> Result<String, GitError> {
        let message = self.read(&["log", "-1", "--format=%B"])?;
        Ok(message.trim_end().to_owned())
    }

    /// The first line git answers, or `None` if it has no answer (it exits with 1 then).
    fn answer(&self, args: &[&str]) -> Option<String> {
        let output = self.read(args).ok()?;
        let line = output.lines().next()?.trim();
        (!line.is_empty()).then(|| line.to_owned())
    }

    /// What pushing the checked out branch would do.
    ///
    /// # Errors
    /// With a detached head, without a remote, or if git fails.
    pub fn push_target(&self) -> Result<PushTarget, GitError> {
        let branch = self
            .answer(&["symbolic-ref", "--quiet", "--short", "HEAD"])
            .ok_or_else(|| self.refuse("no branch is checked out"))?;
        let configured = self.answer(&["config", &format!("branch.{branch}.remote")]);
        let merge = self.answer(&["config", &format!("branch.{branch}.merge")]);
        let upstream = configured
            .filter(|remote| remote != ".")
            .zip(merge.and_then(|m| m.strip_prefix("refs/heads/").map(str::to_owned)));
        let new_upstream = upstream.is_none();
        let (remote, remote_branch) = match upstream {
            Some(upstream) => upstream,
            None => {
                let remotes = self.read(&["remote"])?;
                let remotes: Vec<&str> = remotes.lines().collect();
                let remote = remotes
                    .iter()
                    .find(|&&name| name == "origin")
                    .or_else(|| remotes.first())
                    .ok_or_else(|| self.refuse("the repository has no remote"))?;
                ((*remote).to_owned(), branch.clone())
            }
        };
        // What the remote had when it was last asked.
        let known = format!("refs/remotes/{remote}/{remote_branch}");
        let exclude = format!("--remotes={remote}");
        let mut args = vec!["log", SHOWN_COMMITS, "--format=%H %s", "HEAD"];
        if self
            .answer(&["rev-parse", "--verify", "--quiet", &known])
            .is_some()
        {
            args.extend(["--not", &known]);
        } else {
            args.extend(["--not", &exclude]);
        }
        let commits = self
            .read(&args)?
            .lines()
            .filter_map(|line| {
                let (id, subject) = line.split_once(' ')?;
                Some(OutgoingCommit {
                    id: id.to_owned(),
                    subject: subject.to_owned(),
                })
            })
            .collect();
        Ok(PushTarget {
            branch,
            remote,
            remote_branch,
            new_upstream,
            commits,
        })
    }

    /// The files a commit changed.
    ///
    /// # Errors
    /// If git fails.
    pub fn commit_changes(&self, id: &str) -> Result<Vec<CommitChange>, GitError> {
        let output = self.read(&[
            "diff-tree",
            "-r",
            "--root",
            "--no-commit-id",
            "--name-status",
            "-M",
            "-z",
            id,
        ])?;
        let mut fields = output.split('\0').filter(|field| !field.is_empty());
        let mut changes = Vec::new();
        while let Some(status) = fields.next() {
            let kind = status.chars().next().unwrap_or('M');
            // A rename or copy names the old path first.
            if matches!(kind, 'R' | 'C') {
                fields.next();
            }
            if let Some(path) = fields.next() {
                changes.push(CommitChange {
                    path: path.to_owned(),
                    kind,
                });
            }
        }
        Ok(changes)
    }

    /// Sends the branch. Hooks and credential helpers are those of the user.
    ///
    /// # Errors
    /// What git, the hook or the remote said.
    pub fn push(&self, target: &PushTarget, options: PushOptions) -> Result<(), GitError> {
        let refspec = format!(
            "refs/heads/{}:refs/heads/{}",
            target.branch, target.remote_branch
        );
        let mut args = vec!["push"];
        if options.force {
            // Refused if somebody else has pushed since the remote was last asked.
            args.push("--force-with-lease");
        }
        if options.tags {
            args.push("--tags");
        }
        if !options.hooks {
            args.push("--no-verify");
        }
        if target.new_upstream {
            args.push("--set-upstream");
        }
        args.extend([target.remote.as_str(), refspec.as_str()]);
        self.send(&args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_push_runs_the_hooks_and_forces_nothing() {
        let options = PushOptions::default();
        assert!(options.hooks && !options.force && !options.tags);
    }
}
