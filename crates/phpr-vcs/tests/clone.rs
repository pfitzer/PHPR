//! Cloning with the git of the system.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use phpr_vcs::{Console, GitError, GitPaths, clone_repository};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("phpr clone {name} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

/// A repository with one commit.
fn source(base: &Folder) -> PathBuf {
    let source = base.0.join("source");
    std::fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "-q", "-b", "main"]);
    std::fs::write(source.join("index.php"), "<?php\n").unwrap();
    git(&source, &["add", "."]);
    git(&source, &["commit", "-q", "-m", "first"]);
    source
}

#[test]
fn a_local_repository_is_cloned_with_progress() {
    let base = Folder::new("ok");
    let source = source(&base);
    // The folders above the target do not exist yet: git makes them.
    let target = base.0.join("deep/er/app");
    let mut lines = Vec::new();
    clone_repository(
        &GitPaths::default(),
        &source.to_string_lossy(),
        &target,
        &Console::default(),
        &AtomicBool::new(false),
        |line| lines.push(line.to_owned()),
    )
    .unwrap();
    // The clone is made with the user's own git settings, which may turn line endings into CRLF
    // on checkout (`core.autocrlf` of Git for Windows).
    let text = std::fs::read_to_string(target.join("index.php")).unwrap();
    assert_eq!(text.replace("\r\n", "\n"), "<?php\n");
    assert!(target.join(".git").is_dir());
    assert!(
        lines.iter().any(|line| line.contains("Cloning into")),
        "{lines:?}"
    );
}

#[test]
fn a_clone_of_something_that_is_not_there_says_why_and_leaves_nothing() {
    let base = Folder::new("fail");
    let target = base.0.join("app");
    let url = base.0.join("no such repository");
    let console = Console::default();
    let err = clone_repository(
        &GitPaths::default(),
        &url.to_string_lossy(),
        &target,
        &console,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap_err();
    let GitError::Failed { message, .. } = &err else {
        panic!("{err:?}");
    };
    assert!(message.contains("fatal"), "{message}");
    assert!(!target.exists());
}

#[test]
fn a_folder_the_user_chose_stays_but_is_emptied_after_a_failure() {
    let base = Folder::new("kept");
    let target = base.0.join("app");
    std::fs::create_dir_all(&target).unwrap();
    let err = clone_repository(
        &GitPaths::default(),
        &base.0.join("none").to_string_lossy(),
        &target,
        &Console::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(err.is_err());
    assert!(target.is_dir());
    assert!(std::fs::read_dir(&target).unwrap().next().is_none());
}

#[test]
fn a_cancelled_clone_does_not_start_and_leaves_nothing() {
    let base = Folder::new("cancel");
    let source = source(&base);
    let target = base.0.join("app");
    let cancel = AtomicBool::new(true);
    let result = clone_repository(
        &GitPaths::default(),
        &source.to_string_lossy(),
        &target,
        &Console::default(),
        &cancel,
        |_| {},
    );
    assert!(matches!(result, Err(GitError::Cancelled)), "{result:?}");
    assert!(!target.exists());
    cancel.store(false, Ordering::Relaxed);
}

#[test]
fn a_missing_git_is_reported_as_such() {
    let base = Folder::new("nogit");
    let paths = GitPaths {
        local: Some("definitely-not-a-git-program".to_owned()),
        ..GitPaths::default()
    };
    let result = clone_repository(
        &paths,
        "https://example.invalid/x.git",
        &base.0.join("app"),
        &Console::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(
        matches!(result, Err(GitError::Missing { .. })),
        "{result:?}"
    );
}
