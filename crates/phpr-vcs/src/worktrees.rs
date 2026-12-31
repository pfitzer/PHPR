//! Worktrees: listing, adding, removing and pruning them.

use std::path::{Path, PathBuf};

use phpr_project::WslPath;

use crate::git::{GitError, Repository};

/// A worktree of this repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// Where it is, written as the system this program runs on reads it.
    pub path: PathBuf,
    /// The commit that is checked out.
    pub head: String,
    /// The branch that is checked out; `None` with a detached head.
    pub branch: Option<String>,
    /// The first entry of the list: the worktree that has the repository itself.
    pub main: bool,
    /// The worktree this repository was opened in.
    pub current: bool,
    /// It is locked against pruning and removing; the reason, possibly empty.
    pub locked: Option<String>,
    /// Its folder is gone and git would prune it; why git thinks so.
    pub prunable: Option<String>,
}

/// A worktree to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWorktree {
    /// The folder, which must not exist yet or be empty.
    pub path: PathBuf,
    /// The branch to check out in it, or the name of the branch to create if `create`.
    pub branch: String,
    /// Create the branch (from `start`, else from the current head) instead of using an existing
    /// one.
    pub create: bool,
    /// Where a new branch starts: a branch, tag or commit.
    pub start: Option<String>,
}

/// A path as git writes it: without trailing separators, `/` between parts, compared without
/// regard to case (Windows and most WSL shares do not distinguish it).
fn normal(path: &str) -> String {
    path.replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

/// Whether two folders are the same one: written alike, or, where both exist, the same folder
/// after links and short names (`RUNNER~1`) are resolved.
fn same_folder(a: &Path, b: &Path) -> bool {
    if normal(&a.to_string_lossy()) == normal(&b.to_string_lossy()) {
        return true;
    }
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Reads `git worktree list --porcelain`. `to_path` turns the paths of git into local ones;
/// `current` is the top folder of the repository as git writes it.
fn parse_list(output: &str, current: &str, to_path: &dyn Fn(&str) -> PathBuf) -> Vec<Worktree> {
    let mut list: Vec<Worktree> = Vec::new();
    let mut open = false;
    for line in output.lines() {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "worktree" => {
                list.push(Worktree {
                    path: to_path(value),
                    head: String::new(),
                    branch: None,
                    main: list.is_empty(),
                    current: normal(value) == normal(current),
                    locked: None,
                    prunable: None,
                });
                open = true;
            }
            _ if !open => {}
            "HEAD" => {
                if let Some(last) = list.last_mut() {
                    last.head = value.to_owned();
                }
            }
            "branch" => {
                if let Some(last) = list.last_mut() {
                    last.branch = Some(
                        value
                            .strip_prefix("refs/heads/")
                            .unwrap_or(value)
                            .to_owned(),
                    );
                }
            }
            "locked" => {
                if let Some(last) = list.last_mut() {
                    last.locked = Some(value.to_owned());
                }
            }
            "prunable" => {
                if let Some(last) = list.last_mut() {
                    last.prunable = Some(value.to_owned());
                }
            }
            "" => open = false,
            _ => {}
        }
    }
    list
}

impl Repository {
    /// How git writes a path of this repository's system.
    fn git_path(&self, path: &Path) -> String {
        match WslPath::parse(self.root()) {
            Some(wsl) => wsl
                .to_linux(path)
                .unwrap_or_else(|| path.to_string_lossy().into_owned()),
            None => path.to_string_lossy().into_owned(),
        }
    }

    /// The worktrees, the one with the repository first.
    ///
    /// # Errors
    /// What git said.
    pub fn worktrees(&self) -> Result<Vec<Worktree>, GitError> {
        let output = self.read(&["worktree", "list", "--porcelain"])?;
        // Git names the worktree this runs in the way it lists it, whatever the path this
        // repository was opened with looks like (short names, links, case).
        let top = self.read(&["rev-parse", "--show-toplevel"])?;
        let wsl = WslPath::parse(self.root());
        let to_path = |path: &str| match &wsl {
            Some(wsl) => wsl.to_windows(path).unwrap_or_else(|| PathBuf::from(path)),
            None => PathBuf::from(path),
        };
        let mut list = parse_list(&output, top.trim(), &to_path);
        // Where git's names do not match, the folder itself decides.
        if !list.iter().any(|tree| tree.current) {
            for tree in &mut list {
                tree.current = same_folder(&tree.path, self.root());
            }
        }
        Ok(list)
    }

    /// Adds a worktree.
    ///
    /// # Errors
    /// What git said, for example that the branch is checked out elsewhere.
    pub fn add_worktree(&self, new: &NewWorktree) -> Result<(), GitError> {
        let branch = new.branch.trim();
        if branch.is_empty() || branch.starts_with('-') {
            return Err(self.refuse("Enter the name of a branch"));
        }
        if new.path.as_os_str().is_empty() {
            return Err(self.refuse("Enter the folder of the worktree"));
        }
        let path = self.git_path(&new.path);
        let start = new
            .start
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if start.is_some_and(|start| start.starts_with('-')) {
            return Err(self.refuse("The start point is not a branch, tag or commit"));
        }
        let mut args = vec!["worktree", "add"];
        if new.create {
            args.extend(["-b", branch, "--", &path]);
            args.extend(start);
        } else {
            args.extend(["--", &path, branch]);
        }
        self.change(&args)
    }

    /// Deletes a worktree: its folder and git's record of it. Without `force` git refuses when
    /// the worktree has changes that are not committed, or files it does not know.
    ///
    /// # Errors
    /// What git said; the main worktree, the one this repository was opened in and locked ones
    /// are refused, also with `force`.
    pub fn remove_worktree(&self, path: &Path, force: bool) -> Result<(), GitError> {
        let target = self.listed_worktree(path)?;
        if target.main {
            return Err(self.refuse("The main worktree cannot be deleted"));
        }
        if target.current {
            return Err(self
                .refuse("This worktree is the open project. Open another one before deleting it"));
        }
        if let Some(reason) = target.locked {
            return Err(GitError::WorktreeLocked(reason));
        }
        // The way git wrote it, so that it finds it.
        let git_path = self.git_path(&target.path);
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.extend(["--", &git_path]);
        self.change(&args)
    }

    /// Locks a worktree, so that it is neither pruned nor deleted.
    ///
    /// # Errors
    /// What git said, for example that it is locked already; the main worktree is refused.
    pub fn lock_worktree(&self, path: &Path) -> Result<(), GitError> {
        self.change_lock(path, "lock")
    }

    /// Unlocks a worktree.
    ///
    /// # Errors
    /// What git said, for example that it is not locked; the main worktree is refused.
    pub fn unlock_worktree(&self, path: &Path) -> Result<(), GitError> {
        self.change_lock(path, "unlock")
    }

    fn change_lock(&self, path: &Path, command: &str) -> Result<(), GitError> {
        let target = self.listed_worktree(path)?;
        if target.main {
            return Err(self.refuse("The main worktree cannot be locked"));
        }
        // The way git wrote it, so that it finds it.
        let git_path = self.git_path(&target.path);
        self.change(&["worktree", command, "--", &git_path])
    }

    /// The worktree in this folder, as git lists it.
    fn listed_worktree(&self, path: &Path) -> Result<Worktree, GitError> {
        self.worktrees()?
            .into_iter()
            .find(|tree| same_folder(&tree.path, path))
            .ok_or_else(|| self.refuse("This is not a worktree of the repository"))
    }

    /// Removes git's records of worktrees whose folders are gone.
    ///
    /// # Errors
    /// What git said.
    pub fn prune_worktrees(&self) -> Result<(), GitError> {
        self.change(&["worktree", "prune"])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list_of_worktrees() {
        let output = "worktree /home/me/app\nHEAD aaaa\nbranch refs/heads/main\n\n\
                      worktree /home/me/app-fix\nHEAD bbbb\nbranch refs/heads/fix/x\nlocked in use\n\n\
                      worktree /home/me/old\nHEAD cccc\ndetached\nprunable gitdir file points to non-existent location\n\n";
        let list = parse_list(output, "/home/me/app-fix/", &|path| PathBuf::from(path));
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].branch.as_deref(), Some("main"));
        assert!(list[0].main && !list[0].current);
        assert_eq!(list[1].branch.as_deref(), Some("fix/x"));
        assert!(list[1].current && !list[1].main);
        assert_eq!(list[1].locked.as_deref(), Some("in use"));
        assert_eq!(list[2].branch, None);
        assert_eq!(list[2].head, "cccc");
        assert!(list[2].prunable.is_some());
        assert!(parse_list("", "/x", &|path| PathBuf::from(path)).is_empty());
    }

    #[test]
    fn paths_are_compared_the_way_git_writes_them() {
        assert_eq!(normal("C:\\Users\\Me\\App\\"), normal("c:/users/me/app"));
    }

    #[test]
    fn folders_are_the_same_when_they_are_written_alike_or_resolve_to_one() {
        let folder = std::env::temp_dir().join(format!("phpr-same-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("a")).unwrap();
        assert!(same_folder(&folder.join("a"), &folder.join("a")));
        assert!(same_folder(
            &folder.join("a"),
            &folder.join("a").join("..").join("a")
        ));
        assert!(!same_folder(&folder.join("a"), &folder.join("b")));
        std::fs::remove_dir_all(&folder).ok();
    }
}
