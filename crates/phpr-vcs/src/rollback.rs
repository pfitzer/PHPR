//! `Rollback`: restoring files to the last commit.

use std::collections::HashSet;

use crate::git::{CommitFile, GitError, Repository};

/// A path that is a file, not a pattern.
fn literal(path: &str) -> String {
    format!(":(literal){path}")
}

impl Repository {
    /// Discards the changes of the files and restores them from the last commit. Files that are
    /// new to git (added, not committed) are removed from the index; they are kept on disk unless
    /// `delete_added`. Files git does not know are not touched; that is up to the caller.
    ///
    /// # Errors
    /// What git said; some files may be restored then.
    pub fn rollback(&self, files: &[CommitFile], delete_added: bool) -> Result<(), GitError> {
        let paths: Vec<&str> = files
            .iter()
            .filter(|file| !file.untracked)
            .flat_map(|file| std::iter::once(&file.path).chain(&file.original))
            .map(String::as_str)
            .collect();
        if paths.is_empty() {
            return Ok(());
        }
        // Without a commit nothing can be restored: everything is new.
        let mut args = vec!["ls-tree", "-r", "-z", "--name-only", "HEAD", "--"];
        args.extend(paths.iter().copied());
        let in_head: HashSet<String> = self
            .read(&args)
            .map(|output| {
                output
                    .split('\0')
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let (known, added): (Vec<&str>, Vec<&str>) =
            paths.iter().partition(|path| in_head.contains(**path));
        // The new name of a rename goes first, so that the old name is free to come back. It
        // is the same file as the old one, so it is removed; other new files stay unless asked.
        let renamed: HashSet<&str> = files
            .iter()
            .filter(|file| file.original.is_some())
            .map(|file| file.path.as_str())
            .collect();
        for (remove_from_disk, group) in [
            (
                true,
                added
                    .iter()
                    .copied()
                    .filter(|p| renamed.contains(p))
                    .collect::<Vec<_>>(),
            ),
            (
                delete_added,
                added
                    .iter()
                    .copied()
                    .filter(|p| !renamed.contains(p))
                    .collect(),
            ),
        ] {
            if group.is_empty() {
                continue;
            }
            let specs: Vec<String> = group.iter().map(|path| literal(path)).collect();
            let mut args = vec!["rm", "-q", "-f"];
            if !remove_from_disk {
                args.push("--cached");
            }
            args.extend(["--ignore-unmatch", "--"]);
            args.extend(specs.iter().map(String::as_str));
            self.change(&args)?;
        }
        if !known.is_empty() {
            let specs: Vec<String> = known.iter().map(|path| literal(path)).collect();
            let mut args = vec!["restore", "--source=HEAD", "--staged", "--worktree", "--"];
            args.extend(specs.iter().map(String::as_str));
            self.change(&args)?;
        }
        Ok(())
    }
}
