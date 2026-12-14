//! The branch a project's repository is on, read from `HEAD` without running git. That is cheap
//! enough for a whole list of projects, and it runs nothing from the folder, so it is fine for
//! projects that are not trusted. Blocking file reads: call it off the UI thread.

use std::path::{Path, PathBuf};

/// What `HEAD` of a repository points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    /// A branch (`main`).
    Branch(String),
    /// A commit that is checked out without a branch: its abbreviated hash.
    Detached(String),
}

impl Head {
    /// The text to show: the branch name or the abbreviated hash.
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Head::Branch(name) | Head::Detached(name) => name,
        }
    }
}

/// How many hex digits of a commit are shown for a detached `HEAD`.
const SHORT_HASH: usize = 8;

/// The `HEAD` of the repository that holds `directory` (the folder itself or one of its parents;
/// a worktree or submodule with a `.git` file works too). `None` if there is none, if the folder
/// does not exist or if `HEAD` cannot be read.
#[must_use]
pub fn read_head(directory: &Path) -> Option<Head> {
    // A folder that is gone must not take the repository of one of its parents.
    if !directory.is_dir() {
        return None;
    }
    for dir in directory.ancestors() {
        let dot_git = dir.join(".git");
        let Ok(meta) = std::fs::metadata(&dot_git) else {
            continue;
        };
        let git_dir = if meta.is_dir() {
            dot_git
        } else {
            git_dir_of_file(dir, &dot_git)?
        };
        return parse_head(&std::fs::read_to_string(git_dir.join("HEAD")).ok()?);
    }
    None
}

/// The directory a `.git` file (`gitdir: <path>`) points to.
fn git_dir_of_file(dir: &Path, file: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(file).ok()?;
    let target = Path::new(text.trim().strip_prefix("gitdir:")?.trim());
    Some(if target.is_absolute() {
        target.to_owned()
    } else {
        dir.join(target)
    })
}

/// Reads the content of a `HEAD` file.
fn parse_head(text: &str) -> Option<Head> {
    let line = text.trim();
    if let Some(reference) = line.strip_prefix("ref:") {
        let reference = reference.trim();
        let name = reference.strip_prefix("refs/heads/").unwrap_or(reference);
        return (!name.is_empty()).then(|| Head::Branch(name.to_owned()));
    }
    let hex = line.len() >= SHORT_HASH && line.bytes().all(|b| b.is_ascii_hexdigit());
    hex.then(|| Head::Detached(line[..SHORT_HASH].to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for a test, removed at the end.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("phpr-head-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_branch_and_a_detached_commit_are_told_apart() {
        assert_eq!(
            parse_head("ref: refs/heads/feature/x\n"),
            Some(Head::Branch("feature/x".to_owned()))
        );
        assert_eq!(
            parse_head("0123456789abcdef0123456789abcdef01234567\n"),
            Some(Head::Detached("01234567".to_owned()))
        );
        assert_eq!(parse_head(""), None);
        assert_eq!(parse_head("garbage"), None);
        assert_eq!(parse_head("ref: refs/heads/"), None);
    }

    #[test]
    fn the_head_of_a_repository_and_of_a_folder_inside_it_is_read() {
        let scratch = Scratch::new("repo");
        let git = scratch.0.join(".git");
        std::fs::create_dir_all(&git).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let sub = scratch.0.join("app/src");
        std::fs::create_dir_all(&sub).unwrap();
        assert_eq!(
            read_head(&scratch.0).map(|h| h.label().to_owned()),
            Some("main".to_owned())
        );
        assert_eq!(
            read_head(&sub).map(|h| h.label().to_owned()),
            Some("main".to_owned())
        );
    }

    #[test]
    fn a_worktree_follows_its_git_file() {
        let scratch = Scratch::new("worktree");
        let real = scratch.0.join("main/.git/worktrees/w");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("HEAD"), "ref: refs/heads/topic\n").unwrap();
        let tree = scratch.0.join("w");
        std::fs::create_dir_all(&tree).unwrap();
        let target = real.to_string_lossy().replace('\\', "/");
        std::fs::write(tree.join(".git"), format!("gitdir: {target}\n")).unwrap();
        assert_eq!(read_head(&tree), Some(Head::Branch("topic".to_owned())));
    }

    #[test]
    fn no_repository_and_no_folder_have_no_head() {
        let scratch = Scratch::new("none");
        assert_eq!(read_head(&scratch.0), None);
        assert_eq!(read_head(&scratch.0.join("missing")), None);
    }

    #[test]
    fn a_missing_folder_does_not_take_the_head_of_its_parent() {
        let scratch = Scratch::new("parent");
        let git = scratch.0.join(".git");
        std::fs::create_dir_all(&git).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(read_head(&scratch.0.join("gone")), None);
    }
}
