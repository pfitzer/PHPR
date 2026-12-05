//! Real repositories with the git of the system.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};
use std::process::Command;

use phpr_vcs::{Change, EntryKind, Git, GitError, GitPaths, System};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("phpr vcs {name} {}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    fn git(&self, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(&self.0)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(status.status.success(), "git {args:?}: {status:?}");
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Objects are read-only, which keeps Windows from removing them.
        fn writable(dir: &Path) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    writable(&entry.path());
                } else if let Ok(metadata) = entry.metadata() {
                    let mut permissions = metadata.permissions();
                    #[allow(clippy::permissions_set_readonly_false, reason = "temporary files")]
                    permissions.set_readonly(false);
                    let _ = std::fs::set_permissions(entry.path(), permissions);
                }
            }
        }
        writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(directory: &Path) -> Result<phpr_vcs::Repository, GitError> {
    Git::for_directory(directory, &GitPaths::default(), &[directory])?.repository()
}

#[test]
fn status_of_a_real_repository() {
    let folder = Folder::new("status");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write("kept.php", "<?php\n");
    folder.write(
        "src/renamed me.php",
        "<?php // enough content to be recognized\n",
    );
    folder.write("gone.php", "<?php\n");
    folder.write(".gitignore", "ignored.txt\n");
    folder.git(&["add", "-A"]);
    folder.git(&["commit", "-qm", "first"]);
    folder.write("kept.php", "<?php // changed\n");
    folder.git(&["mv", "src/renamed me.php", "src/new näme.php"]);
    std::fs::remove_file(folder.0.join("gone.php")).unwrap();
    folder.write("new folder/untracked.txt", "x");
    folder.write("ignored.txt", "x");

    // Opened from a subfolder, the whole repository is meant.
    let repository = open(&folder.0.join("src")).unwrap();
    assert_eq!(
        std::fs::canonicalize(repository.root()).unwrap(),
        std::fs::canonicalize(&folder.0).unwrap()
    );
    let status = repository.status().unwrap();
    assert_eq!(status.branch.name.as_deref(), Some("main"));
    assert!(status.branch.commit.is_some());
    assert_eq!(status.branch.upstream, None);
    let mut entries: Vec<_> = status
        .entries
        .iter()
        .map(|e| (e.path.as_str(), e.kind, e.staged, e.unstaged))
        .collect();
    entries.sort_by_key(|e| e.0);
    use Change::{Added, Deleted, Modified, Renamed, Unchanged};
    use EntryKind::{Tracked, Untracked};
    assert_eq!(
        entries,
        [
            ("gone.php", Tracked, Unchanged, Deleted),
            ("kept.php", Tracked, Unchanged, Modified),
            ("new folder/untracked.txt", Untracked, Unchanged, Added),
            ("src/new näme.php", Tracked, Renamed, Unchanged),
        ]
    );
}

#[test]
fn an_untrusted_folder_runs_nothing() {
    let folder = Folder::new("untrusted");
    let result = Git::for_directory::<PathBuf>(&folder.0, &GitPaths::default(), &[]);
    assert!(matches!(result, Err(GitError::Untrusted(_))));
}

#[test]
fn says_when_there_is_no_repository_or_no_git() {
    let folder = Folder::new("none");
    // A repository above the temporary folder would be found.
    assert!(matches!(open(&folder.0), Err(GitError::NotARepository(_))));
    let paths = GitPaths {
        local: Some("no-such-git-program".to_owned()),
        ..GitPaths::default()
    };
    let git = Git::for_directory(&folder.0, &paths, &[&folder.0]).unwrap();
    let err = git.version().unwrap_err();
    assert!(matches!(
        err,
        GitError::Missing {
            system: System::Local,
            ..
        }
    ));
    assert!(err.to_string().contains("no-such-git-program"));
}

/// Needs `PHPR_TEST_WSL_DISTRO` with git installed.
#[cfg(windows)]
#[test]
fn a_repository_in_wsl_uses_the_git_of_the_distribution() {
    let Ok(distro) = std::env::var("PHPR_TEST_WSL_DISTRO") else {
        return;
    };
    let linux = format!("/tmp/phpr vcs {}", std::process::id());
    let sh = |script: &str| {
        let status = Command::new("wsl.exe")
            .args(["-d", &distro, "--exec", "sh", "-c", script, "sh", &linux])
            .status()
            .unwrap();
        assert!(status.success(), "{script}");
    };
    sh("mkdir -p \"$1\" && cd \"$1\" && git init -q -b main && echo x > 'a file.php'");
    let share = PathBuf::from(format!(
        r"\\wsl.localhost\{distro}\tmp\phpr vcs {}",
        std::process::id()
    ));
    let repository = open(&share).unwrap();
    assert_eq!(repository.git().system(), &System::Wsl(distro.clone()));
    assert_eq!(repository.root(), share);
    let status = repository.status().unwrap();
    assert_eq!(status.branch.name.as_deref(), Some("main"));
    assert_eq!(status.entries[0].path, "a file.php");

    // No fallback to the Windows git.
    let paths = GitPaths {
        local: None,
        wsl: [(distro.clone(), "/no/such/git".to_owned())].into(),
    };
    let git = Git::for_directory(&share, &paths, &[&share]).unwrap();
    assert!(matches!(
        git.version(),
        Err(GitError::Missing {
            system: System::Wsl(_),
            ..
        })
    ));
    sh("rm -rf \"$1\"");
}

#[test]
fn the_committed_text_of_a_file() {
    let folder = Folder::new("committed");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write(
        "src/a file.php",
        "<?php // committed ä
",
    );
    let repository = open(&folder.0.join("src")).unwrap();
    let file = folder.0.join("src").join("a file.php");
    // Before the first commit.
    assert_eq!(repository.committed_text(&file).unwrap(), None);
    folder.git(&["add", "-A"]);
    folder.git(&["commit", "-qm", "first"]);
    folder.write(
        "src/a file.php",
        "<?php // changed
",
    );
    // A staged change is not committed.
    folder.git(&["add", "-A"]);
    assert_eq!(
        repository.committed_text(&file).unwrap().as_deref(),
        Some(
            "<?php // committed ä
"
        )
    );
    folder.write("new.php", "x");
    let new = folder.0.join("new.php");
    assert_eq!(repository.committed_text(&new).unwrap(), None);
    let outside = std::env::temp_dir().join("elsewhere.php");
    assert_eq!(repository.committed_text(&outside).unwrap(), None);
}
