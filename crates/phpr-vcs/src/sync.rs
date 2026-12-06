//! Bringing in what others pushed: `fetch` and `pull`.

use crate::git::{GitError, Repository};
use crate::status::EntryKind;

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
        self.send(&["pull", "--no-edit", flag]).map_err(|err| {
            // The conflicts are listed on git's standard output, which an error does not carry.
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
                n => self.refuse(&format!(
                    "{err}
The pull stopped with conflicts in {n} file(s). Resolve them, or undo                      it with `git merge --abort` / `git rebase --abort`."
                )),
            }
        })
    }
}
