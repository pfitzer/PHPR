//! Bringing in what others pushed: `fetch` and `pull`.

use crate::git::{GitError, Repository};

/// How `pull` combines the remote's commits with the local ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PullMode {
    /// Merge the remote branch into the current one.
    #[default]
    Merge,
    /// Replay the local commits on top of the remote branch.
    Rebase,
}

impl Repository {
    /// Asks the remotes for new commits and drops branches they deleted. Credentials are those of
    /// the user; nothing is prompted for.
    ///
    /// # Errors
    /// What git or the remote said.
    pub fn fetch(&self) -> Result<(), GitError> {
        self.send(&["fetch", "--all", "--prune"])
    }

    /// Fetches and integrates the upstream of the current branch. Never opens an editor for the
    /// merge message.
    ///
    /// # Errors
    /// What git said: no upstream, changes that would be overwritten, or conflicts.
    pub fn pull(&self, mode: PullMode) -> Result<(), GitError> {
        let flag = match mode {
            PullMode::Merge => "--no-rebase",
            PullMode::Rebase => "--rebase",
        };
        self.send(&["pull", "--no-edit", flag])
            .map_err(|err| self.with_conflicts(err))
    }
}
