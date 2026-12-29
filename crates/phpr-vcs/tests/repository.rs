//! Real repositories with the git of the system.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};
use std::process::Command;

use phpr_vcs::{
    Change, CommitFile, EntryKind, Git, GitError, GitPaths, LineKind, Operation, PullMode,
    PushOptions, Side, System,
};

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
        // The code under test runs git without these `-c` options, so a new repository carries
        // them itself: CI runners have no identity, and Git for Windows converts line endings.
        if args.first() == Some(&"init") && !args.contains(&"--bare") {
            for (key, value) in [
                ("user.name", "t"),
                ("user.email", "t@example.com"),
                ("commit.gpgsign", "false"),
                ("core.autocrlf", "false"),
            ] {
                self.git(&["config", key, value]);
            }
        }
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
    sh("cd \"$1\" && git config user.name t && git config user.email t@example.com");
    repository
        .commit(
            &[file("a file.php", None, true)],
            "Subject\n\nTwo $HOME 'lines'",
            false,
        )
        .unwrap();
    assert!(repository.status().unwrap().entries.is_empty());
    sh("cd \"$1\" && test \"$(git log -1 --format=%b)\" = \"Two \\$HOME 'lines'\"");

    // No fallback to the Windows git.
    let paths = GitPaths {
        local: None,
        wsl: [(distro.clone(), "/no/such/git".to_owned())].into(),
        projects: Default::default(),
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

fn file(path: &str, original: Option<&str>, untracked: bool) -> CommitFile {
    CommitFile {
        path: path.to_owned(),
        original: original.map(str::to_owned),
        untracked,
    }
}

fn paths(repository: &phpr_vcs::Repository) -> Vec<(String, EntryKind, Change)> {
    let mut entries: Vec<_> = repository
        .status()
        .unwrap()
        .entries
        .into_iter()
        .map(|e| (e.path, e.kind, e.staged))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

#[test]
fn commits_exactly_the_chosen_files() {
    let folder = Folder::new("commit");
    folder.git(&["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        folder.git(&["config", key, value]);
    }
    folder.git(&["config", "commit.gpgsign", "false"]);
    folder.write("changed.php", "1");
    folder.write("gone.php", "2");
    folder.write("old name.php", "<?php // long enough to be seen as renamed");
    folder.write("staged.php", "3");
    folder.git(&["add", "-A"]);
    folder.git(&["commit", "-qm", "first"]);
    folder.write("changed.php", "changed");
    std::fs::remove_file(folder.0.join("gone.php")).unwrap();
    folder.git(&["mv", "old name.php", "new name.php"]);
    folder.write("staged.php", "staged, but not chosen");
    folder.git(&["add", "staged.php"]);
    folder.write("src/[new] ä.php", "new");

    let repository = open(&folder.0.join("src")).unwrap();
    let chosen = [
        file("changed.php", None, false),
        file("gone.php", None, false),
        file("new name.php", Some("old name.php"), false),
        file("src/[new] ä.php", None, true),
    ];
    repository
        .commit(&chosen, "Subject\n\nA body with \"quotes\".", false)
        .unwrap();
    assert_eq!(
        paths(&repository),
        [(
            "staged.php".to_owned(),
            EntryKind::Tracked,
            Change::Modified
        )]
    );
    let message = Command::new("git")
        .arg("-C")
        .arg(&folder.0)
        .args(["log", "-1", "--format=%B"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&message.stdout).trim(),
        "Subject\n\nA body with \"quotes\"."
    );
}

#[test]
fn a_refusing_hook_commits_nothing() {
    let folder = Folder::new("hook");
    folder.git(&["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        folder.git(&["config", key, value]);
    }
    folder.write(
        ".git/hooks/pre-commit",
        "#!/bin/sh\necho not today >&2\nexit 1\n",
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let hook = folder.0.join(".git/hooks/pre-commit");
        std::fs::set_permissions(hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    folder.write("new.php", "x");
    let repository = open(&folder.0).unwrap();
    let err = repository
        .commit(&[file("new.php", None, true)], "message", false)
        .unwrap_err();
    assert!(err.to_string().contains("not today"), "{err}");
    // The new file is unversioned again.
    assert_eq!(
        paths(&repository),
        [(
            "new.php".to_owned(),
            EntryKind::Untracked,
            Change::Unchanged
        )]
    );
}

/// A hook needs a tool the shell profile puts on the `PATH` (`~/.local/bin`, as Ubuntu's
/// profile does) and, with `direnv` installed, one that the project's `.envrc` provides.
/// Needs `PHPR_TEST_WSL_DISTRO`.
#[cfg(windows)]
#[test]
fn hooks_in_wsl_see_the_environment_of_the_shell() {
    let Ok(distro) = std::env::var("PHPR_TEST_WSL_DISTRO") else {
        return;
    };
    let id = std::process::id();
    let linux = format!("/tmp/phpr env {id}");
    let tool = format!("phpr-test-tool-{id}");
    let sh = |script: &str| {
        let output = Command::new("wsl.exe")
            .args([
                "-d", &distro, "--exec", "bash", "-lic", script, "sh", &linux, &tool,
            ])
            .output()
            .unwrap();
        assert!(output.status.success(), "{script}: {output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    sh(
        r#"mkdir -p "$1/bin" "$HOME/.local/bin" && cd "$1" && git init -q -b main &&
        git config user.name t && git config user.email t@example.com &&
        printf '#!/bin/sh\necho ran\n' > "$HOME/.local/bin/$2" && chmod +x "$HOME/.local/bin/$2""#,
    );
    let direnv = sh("command -v direnv >/dev/null && echo yes || true").contains("yes");
    let mut hook = format!("#!/bin/sh\nset -e\n{tool} >&2\n");
    if direnv {
        hook.push_str("phpr-envrc-tool >&2\n");
        sh(
            r#"cd "$1" && printf '#!/bin/sh\necho ran\n' > bin/phpr-envrc-tool &&
            chmod +x bin/phpr-envrc-tool && echo 'PATH_add bin' > .envrc && direnv allow ."#,
        );
    }
    sh(&format!(
        r#"cd "$1" && printf '%s' '{hook}' > .git/hooks/pre-commit && chmod +x .git/hooks/pre-commit &&
        printf 'x' > 'a file.php'"#
    ));

    let share = PathBuf::from(format!(r"\\wsl.localhost\{distro}\tmp\phpr env {id}"));
    let repository = open(&share).unwrap();
    let new = [file("a file.php", None, true)];
    // An `.envrc` the user has not allowed is not run, and nothing is committed without it.
    let blocked = direnv.then(|| {
        sh(r#"cd "$1" && direnv deny ."#);
        let result = repository.commit(&new, "without direnv", false);
        sh(r#"cd "$1" && direnv allow ."#);
        result
    });
    let result = repository.commit(&new, "with hooks", false);
    // The tools are removed before the result is checked, so that nothing stays behind.
    sh(
        r#"cd "$1" && { command -v direnv >/dev/null && direnv deny . || true; } &&
        rm -rf "$1" "$HOME/.local/bin/$2""#,
    );
    if let Some(blocked) = blocked {
        let message = blocked.unwrap_err().to_string();
        assert!(message.contains("envrc"), "{message}");
    }
    result.unwrap();
}

fn repository_with_remote(name: &str) -> (Folder, Folder) {
    let server = Folder::new(&format!("{name} server"));
    server.git(&["init", "-q", "--bare", "-b", "main"]);
    let folder = Folder::new(name);
    folder.git(&["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        folder.git(&["config", key, value]);
    }
    folder.git(&["config", "commit.gpgsign", "false"]);
    folder.git(&["remote", "add", "origin", &server.0.to_string_lossy()]);
    (folder, server)
}

fn log(folder: &Folder, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(&folder.0)
        .arg("log")
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn amending_changes_the_last_commit_only() {
    let (folder, _server) = repository_with_remote("amend");
    folder.write("a.php", "1");
    let repository = open(&folder.0).unwrap();
    repository
        .commit(&[file("a.php", None, true)], "first", false)
        .unwrap();
    folder.write("staged.php", "stays staged");
    folder.git(&["add", "staged.php"]);
    // Only the message.
    repository.commit(&[], "better message", true).unwrap();
    assert_eq!(repository.last_message().unwrap(), "better message");
    assert_eq!(
        log(&folder, &["--format=%s", "--name-only"]),
        "better message\n\na.php"
    );
    // With a file.
    folder.write("a.php", "2");
    repository
        .commit(&[file("a.php", None, false)], "with change", true)
        .unwrap();
    assert_eq!(log(&folder, &["--format=%s"]), "with change");
    assert_eq!(
        paths(&repository),
        [("staged.php".to_owned(), EntryKind::Tracked, Change::Added)]
    );
}

#[test]
fn pushes_the_outgoing_commits_and_refuses_to_overwrite() {
    let (folder, server) = repository_with_remote("push");
    folder.write("a.php", "1");
    let repository = open(&folder.0).unwrap();
    repository
        .commit(&[file("a.php", None, true)], "first", false)
        .unwrap();

    let target = repository.push_target().unwrap();
    assert_eq!(
        (target.remote.as_str(), target.remote_branch.as_str()),
        ("origin", "main")
    );
    assert!(target.new_upstream);
    let subjects: Vec<_> = target.commits.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(subjects, ["first"]);
    let changes = repository.commit_changes(&target.commits[0].id).unwrap();
    assert_eq!((changes[0].path.as_str(), changes[0].kind), ("a.php", 'A'));

    repository.push(&target, PushOptions::default()).unwrap();
    assert_eq!(log(&server, &["--format=%s", "main"]), "first");
    let target = repository.push_target().unwrap();
    assert!(!target.new_upstream && target.commits.is_empty());

    // A rewritten commit is only accepted with force.
    repository.commit(&[], "rewritten", true).unwrap();
    let target = repository.push_target().unwrap();
    assert_eq!(target.commits.len(), 1);
    assert!(repository.push(&target, PushOptions::default()).is_err());
    assert_eq!(log(&server, &["--format=%s", "main"]), "first");
    let force = PushOptions {
        force: true,
        ..PushOptions::default()
    };
    repository.push(&target, force).unwrap();
    assert_eq!(log(&server, &["--format=%s", "main"]), "rewritten");
}

#[test]
fn a_refusing_pre_push_hook_sends_nothing_unless_hooks_are_off() {
    let (folder, server) = repository_with_remote("prepush");
    folder.write("a.php", "1");
    folder.write(".git/hooks/pre-push", "#!/bin/sh\necho stop >&2\nexit 1\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let hook = folder.0.join(".git/hooks/pre-push");
        std::fs::set_permissions(hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let repository = open(&folder.0).unwrap();
    repository
        .commit(&[file("a.php", None, true)], "first", false)
        .unwrap();
    let target = repository.push_target().unwrap();
    let err = repository
        .push(&target, PushOptions::default())
        .unwrap_err();
    assert!(err.to_string().contains("stop"), "{err}");
    assert_eq!(log(&server, &["--format=%s", "main"]), "");
    let without = PushOptions {
        hooks: false,
        ..PushOptions::default()
    };
    repository.push(&target, without).unwrap();
    assert_eq!(log(&server, &["--format=%s", "main"]), "first");
}

/// Needs `PHPR_TEST_WSL_DISTRO`.
#[cfg(windows)]
#[test]
fn pushes_from_a_repository_in_wsl() {
    let Ok(distro) = std::env::var("PHPR_TEST_WSL_DISTRO") else {
        return;
    };
    let id = std::process::id();
    let linux = format!("/tmp/phpr push {id}");
    let sh = |script: &str| {
        let output = Command::new("wsl.exe")
            .args(["-d", &distro, "--exec", "sh", "-c", script, "sh", &linux])
            .output()
            .unwrap();
        assert!(output.status.success(), "{script}: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    sh(
        r#"mkdir -p "$1" && cd "$1" && git init -q --bare -b main server.git &&
        git init -q -b main work && cd work && git remote add origin ../server.git &&
        git config user.name t && git config user.email t@example.com && echo x > a.php"#,
    );
    let share = PathBuf::from(format!(r"\\wsl.localhost\{distro}\tmp\phpr push {id}\work"));
    let repository = open(&share).unwrap();
    repository
        .commit(&[file("a.php", None, true)], "from wsl", false)
        .unwrap();
    let target = repository.push_target().unwrap();
    let pushed = repository.push(&target, PushOptions::default());
    let log = sh(r#"git -C "$1/server.git" log --format=%s main || true"#);
    sh(r#"rm -rf "$1""#);
    pushed.unwrap();
    assert_eq!(log, "from wsl");
}

#[test]
fn the_console_shows_changing_commands_and_their_output() {
    let folder = Folder::new("console");
    folder.git(&["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        folder.git(&["config", key, value]);
    }
    folder.git(&["config", "commit.gpgsign", "false"]);
    folder.write("a.php", "1");
    let console = phpr_vcs::Console::default();
    let repository = Git::for_directory(&folder.0, &GitPaths::default(), &[&folder.0])
        .unwrap()
        .logging_to(console.clone())
        .repository()
        .unwrap();
    repository.status().unwrap();
    // Reading is not recorded.
    assert!(console.lines().is_empty());
    repository
        .commit(&[file("a.php", None, true)], "first", false)
        .unwrap();
    let lines = console.lines();
    let commands: Vec<_> = lines
        .iter()
        .filter(|line| line.kind == LineKind::Command)
        .map(|line| line.text.as_str())
        .collect();
    assert_eq!(commands.len(), 2, "{commands:?}");
    assert!(commands[0].contains(" add "));
    assert!(commands[1].contains(" commit -m first "), "{commands:?}");
    assert!(
        lines
            .iter()
            .any(|line| line.text.contains("1 file changed"))
    );
    assert!(lines.iter().all(|line| line.kind != LineKind::Error));

    console.clear();
    assert!(repository.commit(&[], "x", false).is_err());
    let lines = console.lines();
    assert_eq!(lines.last().unwrap().kind, LineKind::Error);
    assert!(lines.last().unwrap().text.starts_with("failed"));
}

#[test]
fn history_and_blame_of_a_file() {
    let folder = Folder::new("history");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write(
        "old name.php",
        "one
two
three
four
",
    );
    folder.git(&["add", "-A"]);
    folder.git(&["commit", "-qm", "Add the file"]);
    folder.git(&["mv", "old name.php", "new name.php"]);
    folder.git(&["commit", "-qm", "Rename it"]);
    folder.write(
        "new name.php",
        "one
TWO
three
four
",
    );
    folder.git(&["add", "-A"]);
    folder.git(&["-c", "user.name=Bob", "commit", "-qm", "Change two"]);
    let repository = open(&folder.0).unwrap();
    let file = folder.0.join("new name.php");

    let history = repository.file_history(&file).unwrap();
    let subjects: Vec<_> = history.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(subjects, ["Change two", "Rename it", "Add the file"]);
    // The name at that time.
    let paths: Vec<_> = history.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["new name.php", "new name.php", "old name.php"]);
    assert_eq!(history[0].author, "Bob");
    assert_eq!(history[2].parent, None);
    // The file as it was.
    let old = repository
        .text_at(&history[2].id, &folder.0.join("old name.php"))
        .unwrap();
    assert_eq!(
        old.as_deref(),
        Some(
            "one
two
three
four
"
        )
    );

    // Blame of what the editor holds: line 3 is not committed.
    let text = "one
TWO
EDITED
four
";
    let lines = repository.blame(&file, text).unwrap().unwrap();
    let who: Vec<_> = lines
        .iter()
        .map(|l| {
            if l.is_uncommitted() {
                "-"
            } else {
                l.author.as_str()
            }
        })
        .collect();
    assert_eq!(who, ["t", "Bob", "-", "t"]);
    assert_eq!(lines[1].summary, "Change two");
    // A file git does not know.
    folder.write(
        "new.php", "x
",
    );
    assert!(
        repository
            .blame(
                &folder.0.join("new.php"),
                "x
"
            )
            .unwrap()
            .is_none()
    );
}

#[test]
fn switching_creating_renaming_and_deleting_branches() {
    let (folder, _server) = repository_with_remote("branches");
    folder.write("a.php", "1");
    let repository = open(&folder.0).unwrap();
    repository
        .commit(&[file("a.php", None, true)], "first", false)
        .unwrap();
    repository
        .push(&repository.push_target().unwrap(), PushOptions::default())
        .unwrap();
    // A branch of the remote that does not exist locally.
    folder.git(&["branch", "topic"]);
    folder.git(&["push", "-q", "origin", "topic"]);
    folder.git(&["branch", "-D", "topic"]);
    folder.git(&["fetch", "-q"]);

    let before = repository.branches().unwrap();
    assert_eq!(before.current.as_deref(), Some("main"));
    assert_eq!(before.local.len(), 1);
    assert_eq!(before.local[0].upstream.as_deref(), Some("origin/main"));
    assert_eq!(before.remote, ["origin/main", "origin/topic"]);

    // Invalid and taken names are refused before git changes anything.
    for name in ["", "a b", "x..y", "-x", "end."] {
        assert!(repository.create_branch(name, None).is_err(), "{name:?}");
    }
    repository.create_branch("feature", None).unwrap();
    assert_eq!(
        repository.branches().unwrap().current.as_deref(),
        Some("feature")
    );
    assert!(repository.create_branch("feature", None).is_err());
    // A remote branch gets a tracking local one.
    repository.checkout("origin/topic").unwrap();
    let after = repository.branches().unwrap();
    assert_eq!(after.current.as_deref(), Some("topic"));
    let topic = after.local.iter().find(|b| b.name == "topic").unwrap();
    assert_eq!(topic.upstream.as_deref(), Some("origin/topic"));
    repository.checkout("main").unwrap();
    repository.rename_branch("feature", "renamed").unwrap();

    // Commits that are only on this branch need force to be deleted; the current one never.
    repository.checkout("renamed").unwrap();
    folder.write("b.php", "2");
    repository
        .commit(&[file("b.php", None, true)], "only here", false)
        .unwrap();
    repository.checkout("main").unwrap();
    assert!(repository.delete_branch("renamed", false).is_err());
    assert!(repository.delete_branch("main", true).is_err());
    repository.delete_branch("renamed", true).unwrap();
    let names: Vec<_> = repository
        .branches()
        .unwrap()
        .local
        .into_iter()
        .map(|b| b.name)
        .collect();
    assert_eq!(names, ["main", "topic"]);
}

/// A second working copy of `server` where somebody else commits `name`.
fn push_from_elsewhere(server: &Folder, label: &str, name: &str, text: &str) -> Folder {
    let other = Folder::new(&format!("{label} other"));
    other.git(&["clone", "-q", &server.0.to_string_lossy(), "."]);
    for (key, value) in [("user.name", "o"), ("user.email", "o@example.com")] {
        other.git(&["config", key, value]);
    }
    other.git(&["config", "commit.gpgsign", "false"]);
    other.write(name, text);
    other.git(&["add", "-A"]);
    other.git(&["commit", "-qm", &format!("add {name}")]);
    other.git(&["push", "-q"]);
    other
}

#[test]
fn fetch_counts_the_incoming_commits_and_pull_brings_them_in() {
    let (folder, server) = repository_with_remote("pull");
    folder.write("a.php", "1");
    let repository = open(&folder.0).unwrap();
    repository
        .commit(&[file("a.php", None, true)], "first", false)
        .unwrap();
    repository
        .push(&repository.push_target().unwrap(), PushOptions::default())
        .unwrap();
    let _other = push_from_elsewhere(&server, "pull", "b.php", "2");

    // Nothing is known about it before `fetch`.
    assert_eq!(repository.status().unwrap().branch.behind, 0);
    repository.fetch().unwrap();
    assert_eq!(repository.status().unwrap().branch.behind, 1);
    repository.pull(PullMode::Merge).unwrap();
    assert!(folder.0.join("b.php").exists());
    assert_eq!(repository.status().unwrap().branch.behind, 0);
}

#[test]
fn pull_rebases_local_commits_and_reports_a_conflict() {
    let (folder, server) = repository_with_remote("rebase");
    folder.write("a.php", "1");
    let repository = open(&folder.0).unwrap();
    repository
        .commit(&[file("a.php", None, true)], "first", false)
        .unwrap();
    repository
        .push(&repository.push_target().unwrap(), PushOptions::default())
        .unwrap();
    let _other = push_from_elsewhere(&server, "rebase", "b.php", "remote");
    folder.write("c.php", "local");
    repository
        .commit(&[file("c.php", None, true)], "local", false)
        .unwrap();
    repository.pull(PullMode::Rebase).unwrap();
    // The local commit is on top and the history is linear.
    let history = log(&folder, &["--format=%s"]);
    assert_eq!(
        history.lines().collect::<Vec<_>>(),
        ["local", "add b.php", "first"]
    );

    // The same file changed on both sides cannot be integrated by itself.
    let _more = push_from_elsewhere(&server, "rebase2", "d.php", "remote");
    folder.write("d.php", "local");
    repository
        .commit(&[file("d.php", None, true)], "same file", false)
        .unwrap();
    let err = repository.pull(PullMode::Merge).unwrap_err().to_string();
    assert!(
        err.to_lowercase().contains("conflict") || err.contains("overwritten"),
        "{err}"
    );
}

#[test]
fn recent_messages_are_distinct_and_newest_first() {
    let folder = Folder::new("messages");
    folder.git(&["init", "-q", "-b", "main"]);
    let repository = open(&folder.0).unwrap();
    for (name, message) in [
        ("a", "Fix the cart"),
        (
            "b",
            "Add the limit

With a body.",
        ),
        ("c", "Fix the cart"),
    ] {
        folder.write(&format!("{name}.php"), name);
        repository
            .commit(&[file(&format!("{name}.php"), None, true)], message, false)
            .unwrap();
    }
    assert_eq!(
        repository.recent_messages(10).unwrap(),
        [
            "Fix the cart",
            "Add the limit

With a body."
        ]
    );
    assert_eq!(repository.recent_messages(1).unwrap(), ["Fix the cart"]);
}

#[test]
fn merge_and_rebase_stop_on_conflicts_and_can_be_aborted_or_continued() {
    let folder = Folder::new("integrate");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write("a.php", "base\n");
    let repository = open(&folder.0).unwrap();
    repository
        .commit(&[file("a.php", None, true)], "base", false)
        .unwrap();
    repository.create_branch("topic", None).unwrap();
    folder.write("a.php", "topic\n");
    repository
        .commit(&[file("a.php", None, true)], "topic change", false)
        .unwrap();
    repository.checkout("main").unwrap();
    folder.write("a.php", "main\n");
    repository
        .commit(&[file("a.php", None, true)], "main change", false)
        .unwrap();

    // A merge with a conflict stops and says so; aborting restores the file.
    let err = repository.merge("topic").unwrap_err().to_string();
    assert!(err.contains("Stopped with conflicts in 1 file"), "{err}");
    assert_eq!(
        repository.branches().unwrap().operation,
        Some(Operation::Merging)
    );
    repository.abort(Operation::Merging).unwrap();
    assert_eq!(repository.branches().unwrap().operation, None);
    assert_eq!(
        std::fs::read_to_string(folder.0.join("a.php")).unwrap(),
        "main\n"
    );

    // The same for a rebase; resolving and continuing finishes it.
    repository.checkout("topic").unwrap();
    let err = repository.rebase("main").unwrap_err().to_string();
    assert!(err.contains("Stopped with conflicts"), "{err}");
    assert_eq!(
        repository.branches().unwrap().operation,
        Some(Operation::Rebasing)
    );
    // Still in conflict: continuing is refused.
    assert!(repository.continue_operation(Operation::Rebasing).is_err());
    folder.write("a.php", "resolved\n");
    folder.git(&["add", "a.php"]);
    repository.continue_operation(Operation::Rebasing).unwrap();
    assert_eq!(repository.branches().unwrap().operation, None);
    assert_eq!(
        log(&folder, &["--format=%s"]).lines().next(),
        Some("topic change")
    );

    // A merge without conflicts just happens.
    repository.checkout("main").unwrap();
    repository.merge("topic").unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.0.join("a.php")).unwrap(),
        "resolved\n"
    );
}

/// `main` and `topic` both changed `a.php` and `b.php`; `main` is checked out and `topic` merged.
fn conflicting_merge(name: &str) -> (Folder, phpr_vcs::Repository) {
    let folder = Folder::new(name);
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write(
        "a.php", "base
",
    );
    folder.write(
        "b.php", "base
",
    );
    let repository = open(&folder.0).unwrap();
    let both = [file("a.php", None, true), file("b.php", None, true)];
    repository.commit(&both, "base", false).unwrap();
    repository.create_branch("topic", None).unwrap();
    folder.write(
        "a.php", "topic
",
    );
    folder.write(
        "b.php", "topic
",
    );
    repository.commit(&both, "topic", false).unwrap();
    repository.checkout("main").unwrap();
    folder.write(
        "a.php", "main
",
    );
    folder.write(
        "b.php", "main
",
    );
    repository.commit(&both, "main", false).unwrap();
    assert!(repository.merge("topic").is_err());
    (folder, repository)
}

#[test]
fn taking_a_side_resolves_a_file_and_the_merge_is_committed_as_a_whole() {
    let (folder, repository) = conflicting_merge("accept");
    let conflicts = |r: &phpr_vcs::Repository| {
        r.status()
            .unwrap()
            .entries
            .iter()
            .filter(|e| e.kind == EntryKind::Conflict)
            .count()
    };
    assert_eq!(conflicts(&repository), 2);
    repository.accept("a.php", Side::Yours).unwrap();
    repository.accept("b.php", Side::Theirs).unwrap();
    assert_eq!(conflicts(&repository), 0);
    assert_eq!(
        std::fs::read_to_string(folder.0.join("a.php")).unwrap(),
        "main
"
    );
    assert_eq!(
        std::fs::read_to_string(folder.0.join("b.php")).unwrap(),
        "topic
"
    );
    // Committing only one of the files still commits the merge.
    repository
        .commit(&[file("a.php", None, false)], "Merge topic", false)
        .unwrap();
    assert_eq!(repository.branches().unwrap().operation, None);
    assert_eq!(log(&folder, &["-1", "--format=%P"]).split(' ').count(), 2);
}

#[test]
fn during_a_rebase_yours_is_the_commit_that_is_replayed() {
    let folder = Folder::new("accept rebase");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write(
        "a.php", "base
",
    );
    let repository = open(&folder.0).unwrap();
    repository
        .commit(&[file("a.php", None, true)], "base", false)
        .unwrap();
    repository.create_branch("topic", None).unwrap();
    folder.write(
        "a.php", "topic
",
    );
    repository
        .commit(&[file("a.php", None, false)], "topic", false)
        .unwrap();
    repository.checkout("main").unwrap();
    folder.write(
        "a.php", "main
",
    );
    repository
        .commit(&[file("a.php", None, false)], "main", false)
        .unwrap();
    repository.checkout("topic").unwrap();
    assert!(repository.rebase("main").is_err());
    repository.accept("a.php", Side::Yours).unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.0.join("a.php")).unwrap(),
        "topic
"
    );
}

#[test]
fn the_base_of_a_conflict_comes_from_the_stages_of_the_index() {
    let (_folder, repository) = conflicting_merge("stages");
    let [base, ours, theirs] = repository.conflict_stages("a.php").unwrap();
    let (base, ours, theirs) = (base.unwrap(), ours.unwrap(), theirs.unwrap());
    assert_eq!(
        (base.as_str(), ours.as_str(), theirs.as_str()),
        ("base\n", "main\n", "topic\n")
    );
    let conflicts = phpr_vcs::three_way_conflicts(&base, &ours, &theirs);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].base, "base\n");
}

#[test]
fn rollback_restores_modified_deleted_and_renamed_files_and_unstages_new_ones() {
    let folder = Folder::new("rollback");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write(
        "kept.php",
        "kept 1
kept 2
kept 3
kept 4
",
    );
    folder.write(
        "gone.php", "gone
",
    );
    folder.write(
        "old name.php",
        "same content of a file to be renamed
",
    );
    let repository = open(&folder.0).unwrap();
    let all = [
        file("kept.php", None, true),
        file("gone.php", None, true),
        file("old name.php", None, true),
    ];
    repository.commit(&all, "base", false).unwrap();

    folder.write(
        "kept.php", "changed
",
    );
    std::fs::remove_file(folder.0.join("gone.php")).unwrap();
    folder.git(&["mv", "old name.php", "new name.php"]);
    folder.write(
        "added.php",
        "new
",
    );
    folder.git(&["add", "added.php"]);
    folder.write(
        "keep me.php",
        "unversioned
",
    );
    let changes = [
        file("kept.php", None, false),
        file("gone.php", None, false),
        file("new name.php", Some("old name.php"), false),
        file("added.php", None, false),
    ];
    repository.rollback(&changes, false).unwrap();

    let read = |name: &str| std::fs::read_to_string(folder.0.join(name)).unwrap();
    assert_eq!(
        read("kept.php"),
        "kept 1
kept 2
kept 3
kept 4
"
    );
    assert_eq!(
        read("gone.php"),
        "gone
"
    );
    assert!(folder.0.join("old name.php").exists());
    assert!(!folder.0.join("new name.php").exists());
    // The new file is not added any more, but stays on disk, like the unversioned one.
    assert_eq!(
        read("added.php"),
        "new
"
    );
    let status = repository.status().unwrap();
    let mut left: Vec<_> = status
        .entries
        .iter()
        .map(|e| (e.path.as_str(), e.kind))
        .collect();
    left.sort_by_key(|(path, _)| *path);
    assert_eq!(
        left,
        [
            ("added.php", EntryKind::Untracked),
            ("keep me.php", EntryKind::Untracked)
        ]
    );

    // Added files can be deleted with the rollback; the commit-less case works as well.
    folder.git(&["add", "added.php"]);
    repository
        .rollback(&[file("added.php", None, false)], true)
        .unwrap();
    assert!(!folder.0.join("added.php").exists());
    let fresh = Folder::new("rollback fresh");
    fresh.git(&["init", "-q", "-b", "main"]);
    fresh.write(
        "a.php", "a
",
    );
    fresh.git(&["add", "a.php"]);
    open(&fresh.0)
        .unwrap()
        .rollback(&[file("a.php", None, false)], false)
        .unwrap();
    assert_eq!(
        open(&fresh.0).unwrap().status().unwrap().entries[0].kind,
        EntryKind::Untracked
    );
}

#[test]
fn the_log_lists_all_branches_in_pages_and_finds_text_and_ids() {
    let folder = Folder::new("log");
    folder.git(&["init", "-q", "-b", "main"]);
    let repository = open(&folder.0).unwrap();
    for n in 1..=5 {
        folder.write(&format!("f{n}.php"), "x");
        repository
            .commit(
                &[file(&format!("f{n}.php"), None, true)],
                &format!("Change {n}"),
                false,
            )
            .unwrap();
    }
    repository.create_branch("topic", None).unwrap();
    folder.write("t.php", "t");
    repository
        .commit(&[file("t.php", None, true)], "On the topic", false)
        .unwrap();
    repository.checkout("main").unwrap();
    folder.git(&["tag", "v1"]);

    let all = repository.log(0, 100, None).unwrap();
    let subjects: Vec<_> = all.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(subjects.len(), 6);
    assert!(
        subjects.contains(&"On the topic"),
        "all branches are listed"
    );
    // Pages follow each other without overlapping.
    let first = repository.log(0, 4, None).unwrap();
    let second = repository.log(4, 4, None).unwrap();
    assert_eq!((first.len(), second.len()), (4, 2));
    assert!(first.iter().all(|c| second.iter().all(|d| d.id != c.id)));
    // The labels of the commits.
    let tip = all.iter().find(|c| c.subject == "Change 5").unwrap();
    assert!(tip.refs.iter().any(|r| r.name == "main" && r.head));
    assert!(tip.refs.iter().any(|r| r.name == "v1"));
    // Text and ids.
    let found = repository.log(0, 100, Some("CHANGE 3")).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].subject, "Change 3");
    let by_id = repository.log(0, 100, Some(&all[2].id[..8])).unwrap();
    assert_eq!(by_id[0].id, all[2].id);
    assert_eq!(
        repository.log_commit(&all[1].id).unwrap().unwrap().id,
        all[1].id
    );
}

#[test]
fn a_merge_commit_lists_its_changes_against_the_first_parent() {
    let folder = Folder::new("merge changes");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write("a.php", "1");
    folder.git(&["add", "."]);
    folder.git(&["commit", "-q", "-m", "first"]);
    folder.git(&["switch", "-q", "-c", "topic"]);
    folder.write("b.php", "2");
    folder.git(&["add", "."]);
    folder.git(&["commit", "-q", "-m", "topic"]);
    folder.git(&["switch", "-q", "main"]);
    folder.write("a.php", "3");
    folder.git(&["commit", "-q", "-am", "main"]);
    folder.git(&["merge", "-q", "--no-edit", "topic"]);

    let repository = open(&folder.0).unwrap();
    let changes = repository.commit_changes("HEAD").unwrap();
    let changes: Vec<_> = changes.iter().map(|c| (c.path.as_str(), c.kind)).collect();
    assert_eq!(changes, [("b.php", 'A')]);
}

#[test]
fn stashing_listing_applying_popping_and_dropping() {
    let folder = Folder::new("stash");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write("a.php", "1\n");
    folder.git(&["add", "."]);
    folder.git(&["commit", "-q", "-m", "first"]);
    let repository = open(&folder.0).unwrap();
    assert!(repository.stashes().unwrap().is_empty());

    // Nothing to stash: git says nothing is wrong, PHPR does.
    let err = repository.stash("", false, false).unwrap_err();
    assert!(err.to_string().contains("No local changes"), "{err}");

    folder.write("a.php", "2\n");
    folder.write("new.php", "x\n");
    repository.stash("first stash", false, false).unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.0.join("a.php")).unwrap(),
        "1\n"
    );
    assert!(folder.0.join("new.php").exists(), "untracked files stay");
    let stashes = repository.stashes().unwrap();
    assert_eq!(stashes.len(), 1);
    assert_eq!(stashes[0].name, "stash@{0}");
    assert_eq!(
        (stashes[0].branch.as_str(), stashes[0].message.as_str()),
        ("main", "first stash")
    );
    let files = repository.stash_files("stash@{0}").unwrap();
    assert_eq!(
        files
            .iter()
            .map(|f| (f.status, f.path.as_str()))
            .collect::<Vec<_>>(),
        [('M', "a.php")]
    );

    // Apply keeps the stash, pop drops it.
    repository
        .unstash("stash@{0}", &phpr_vcs::Unstash::default())
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.0.join("a.php")).unwrap(),
        "2\n"
    );
    assert_eq!(repository.stashes().unwrap().len(), 1);
    folder.git(&["checkout", "--", "a.php"]);
    let pop = phpr_vcs::Unstash {
        pop: true,
        ..Default::default()
    };
    repository.unstash("stash@{0}", &pop).unwrap();
    assert!(repository.stashes().unwrap().is_empty());

    // Untracked files are stashed on request, and a stash can become a branch.
    repository.stash("with untracked", true, false).unwrap();
    assert!(!folder.0.join("new.php").exists());
    let branch = phpr_vcs::Unstash {
        branch: Some("rescue".to_owned()),
        ..Default::default()
    };
    repository.unstash("stash@{0}", &branch).unwrap();
    assert_eq!(
        repository.branches().unwrap().current.as_deref(),
        Some("rescue")
    );
    assert!(repository.stashes().unwrap().is_empty());

    // Drop and clear; names that are no stash are refused.
    folder.git(&["stash", "push", "-q", "-m", "one"]);
    folder.write("a.php", "3\n");
    repository.stash("two", false, false).unwrap();
    repository.drop_stash("stash@{0}").unwrap();
    assert_eq!(repository.stashes().unwrap().len(), 1);
    repository.clear_stashes().unwrap();
    assert!(repository.stashes().unwrap().is_empty());
    for name in ["", "HEAD", "--all", "stash@{}", "stash@{x}"] {
        assert!(repository.drop_stash(name).is_err(), "{name:?}");
    }
}

#[test]
fn commits_parts_of_a_file_and_leaves_the_rest_of_the_work_tree_and_index_alone() {
    let folder = Folder::new("parts");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write("a.php", "1\n2\n3\n4\n5\n");
    folder.write("c.php", "c\n");
    folder.git(&["add", "."]);
    folder.git(&["commit", "-q", "-m", "first"]);
    // The hook writes down what it is going to commit.
    let hook = folder.0.join(".git").join("hooks").join("pre-commit");
    std::fs::write(
        &hook,
        "#!/bin/sh\ngit diff --cached --name-only > \"$(git rev-parse --git-dir)/seen\"\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // Two changes in a.php, a new file, and a change of c.php that the user staged.
    folder.write("a.php", "1\ntwo\n3\n4\nfive\n");
    folder.write("b.php", "b\n");
    folder.write("c.php", "c changed\n");
    folder.git(&["add", "c.php"]);
    let repository = open(&folder.0).unwrap();
    let part = phpr_vcs::CommitPart {
        path: "a.php".to_owned(),
        text: "1\ntwo\n3\n4\n5\n".to_owned(),
    };
    repository
        .commit_with_parts(&[file("b.php", None, true)], &[part], "partial")
        .unwrap();

    let show = |args: &[&str]| {
        let output = Command::new("git")
            .arg("-C")
            .arg(&folder.0)
            .args(args)
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
    };
    assert_eq!(show(&["show", "HEAD:a.php"]), "1\ntwo\n3\n4\n5\n");
    assert_eq!(show(&["show", "HEAD:b.php"]), "b\n");
    assert_eq!(
        show(&["show", "HEAD:c.php"]),
        "c\n",
        "staged c.php is not in it"
    );
    assert_eq!(
        std::fs::read_to_string(folder.0.join("a.php")).unwrap(),
        "1\ntwo\n3\n4\nfive\n",
        "the work tree keeps all changes"
    );
    // a.php has its second change left, c.php is still staged, nothing is left over.
    assert_eq!(
        show(&["status", "--porcelain"]).lines().collect::<Vec<_>>(),
        [" M a.php", "M  c.php"]
    );
    let seen = std::fs::read_to_string(folder.0.join(".git").join("seen")).unwrap();
    assert_eq!(seen.lines().collect::<Vec<_>>(), ["a.php", "b.php"]);
    assert!(!folder.0.join(".git").join("phpr-partial-index").exists());
}

#[test]
fn a_part_of_a_file_the_last_commit_does_not_have_is_refused() {
    let folder = Folder::new("parts new");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write("a.php", "1\n");
    folder.git(&["add", "."]);
    folder.git(&["commit", "-q", "-m", "first"]);
    folder.write("new.php", "x\n");
    let repository = open(&folder.0).unwrap();
    let part = phpr_vcs::CommitPart {
        path: "new.php".to_owned(),
        text: String::new(),
    };
    assert!(
        repository
            .commit_with_parts(&[], &[part], "partial")
            .is_err()
    );
    // Nothing was committed, and the failed attempt left nothing behind.
    assert_eq!(
        Command::new("git")
            .arg("-C")
            .arg(&folder.0)
            .args(["rev-list", "--count", "HEAD"])
            .output()
            .unwrap()
            .stdout,
        b"1\n"
    );
}

#[test]
fn adding_listing_removing_and_pruning_worktrees() {
    let folder = Folder::new("worktrees");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write("a.php", "1\n");
    folder.git(&["add", "."]);
    folder.git(&["commit", "-q", "-m", "first"]);
    let repository = open(&folder.0).unwrap();
    let only = repository.worktrees().unwrap();
    assert_eq!(only.len(), 1);
    assert!(only[0].main && only[0].current);
    assert_eq!(only[0].branch.as_deref(), Some("main"));

    let other = folder
        .0
        .with_file_name(format!("phpr vcs worktree other {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&other);
    let new = phpr_vcs::NewWorktree {
        path: other.clone(),
        branch: "topic".to_owned(),
        create: true,
        start: None,
    };
    repository.add_worktree(&new).unwrap();
    assert!(other.join("a.php").is_file());
    let list = repository.worktrees().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].branch.as_deref(), Some("topic"));
    assert!(!list[1].main && !list[1].current);

    // A branch that is checked out in a worktree cannot be used a second time; bad input is
    // refused before git runs.
    let again = phpr_vcs::NewWorktree {
        path: other.with_extension("again"),
        create: false,
        ..new.clone()
    };
    assert!(repository.add_worktree(&again).is_err());
    for branch in ["", "-x"] {
        let bad = phpr_vcs::NewWorktree {
            branch: branch.to_owned(),
            ..new.clone()
        };
        assert!(repository.add_worktree(&bad).is_err(), "{branch:?}");
    }

    // The main worktree and the open one stay; a worktree with changes needs `force`.
    let refused = repository.remove_worktree(&only[0].path, true).unwrap_err();
    assert!(refused.to_string().contains("main worktree"), "{refused}");
    std::fs::write(other.join("untracked.php"), "x\n").unwrap();
    assert!(repository.remove_worktree(&other, false).is_err());
    assert!(other.exists(), "nothing was discarded");
    repository.remove_worktree(&other, true).unwrap();
    assert!(!other.exists());
    assert_eq!(repository.worktrees().unwrap().len(), 1);

    // A worktree whose folder is gone is prunable.
    let gone = folder
        .0
        .with_file_name(format!("phpr vcs worktree gone {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&gone);
    let second = phpr_vcs::NewWorktree {
        path: gone.clone(),
        branch: "other".to_owned(),
        create: true,
        start: Some("main".to_owned()),
    };
    repository.add_worktree(&second).unwrap();
    std::fs::remove_dir_all(&gone).unwrap();
    let list = repository.worktrees().unwrap();
    assert!(list.iter().any(|tree| tree.prunable.is_some()), "{list:?}");
    repository.prune_worktrees().unwrap();
    assert_eq!(repository.worktrees().unwrap().len(), 1);
}

#[test]
fn a_locked_worktree_is_neither_deleted_nor_pruned_until_it_is_unlocked() {
    let folder = Folder::new("worktree lock");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write("a.php", "1\n");
    folder.git(&["add", "."]);
    folder.git(&["commit", "-q", "-m", "first"]);
    let repository = open(&folder.0).unwrap();
    let other = folder
        .0
        .with_file_name(format!("phpr vcs worktree locked {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&other);
    repository
        .add_worktree(&phpr_vcs::NewWorktree {
            path: other.clone(),
            branch: "topic".to_owned(),
            create: true,
            start: None,
        })
        .unwrap();

    repository.lock_worktree(&other).unwrap();
    assert_eq!(
        repository.worktrees().unwrap()[1].locked.as_deref(),
        Some("")
    );
    assert!(repository.lock_worktree(&other).is_err(), "locked twice");
    for force in [false, true] {
        let refused = repository.remove_worktree(&other, force).unwrap_err();
        assert!(
            matches!(refused, phpr_vcs::GitError::WorktreeLocked(_)),
            "{refused}"
        );
        assert!(refused.to_string().contains("Unlock it"), "{refused}");
    }
    assert!(other.join("a.php").is_file(), "nothing was deleted");

    repository.unlock_worktree(&other).unwrap();
    assert_eq!(repository.worktrees().unwrap()[1].locked, None);
    assert!(repository.unlock_worktree(&other).is_err(), "not locked");

    // A reason given on the command line is part of the refusal.
    folder.git(&[
        "worktree",
        "lock",
        "--reason",
        "on a stick",
        &other.to_string_lossy(),
    ]);
    let refused = repository.remove_worktree(&other, true).unwrap_err();
    assert!(refused.to_string().contains("(on a stick)"), "{refused}");

    // Pruning leaves it alone while its folder is missing, and unlocking works all the same. The
    // path is the one git lists: short names cannot be resolved once the folder is gone.
    let listed = repository.worktrees().unwrap()[1].path.clone();
    std::fs::remove_dir_all(&other).unwrap();
    repository.prune_worktrees().unwrap();
    assert_eq!(repository.worktrees().unwrap().len(), 2);
    repository.unlock_worktree(&listed).unwrap();
    repository.prune_worktrees().unwrap();
    assert_eq!(repository.worktrees().unwrap().len(), 1);

    let refused = repository.lock_worktree(&folder.0).unwrap_err();
    assert!(refused.to_string().contains("main worktree"), "{refused}");
}

/// Commits a change of `file` as `author` on `date` (`2026-01-10`).
fn commit_as(folder: &Folder, file: &str, text: &str, message: &str, author: &str, date: &str) {
    folder.write(file, text);
    folder.git(&["add", file]);
    let when = format!("{date}T12:00:00");
    let output = Command::new("git")
        .arg("-C")
        .arg(&folder.0)
        .args(["commit", "-q", "-m", message])
        .env("GIT_AUTHOR_NAME", author)
        .env(
            "GIT_AUTHOR_EMAIL",
            format!("{}@example.com", author.to_lowercase().replace(' ', ".")),
        )
        .env("GIT_AUTHOR_DATE", &when)
        .env("GIT_COMMITTER_NAME", author)
        .env("GIT_COMMITTER_EMAIL", "c@example.com")
        .env("GIT_COMMITTER_DATE", &when)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

fn subjects(commits: &[phpr_vcs::LogCommit]) -> Vec<&str> {
    commits.iter().map(|c| c.subject.as_str()).collect()
}

#[test]
fn the_log_is_narrowed_by_text_user_date_path_and_branch() {
    let folder = Folder::new("log filters");
    folder.git(&["init", "-q", "-b", "main"]);
    commit_as(
        &folder,
        "src/a.php",
        "1\n",
        "Add a",
        "Ann Lee",
        "2026-01-10",
    );
    commit_as(
        &folder,
        "docs/readme.md",
        "r\n",
        "Fix the Docs (draft)",
        "Bob Roe",
        "2026-02-10",
    );
    commit_as(
        &folder,
        "src/a.php",
        "2\n",
        "fix a bug",
        "Ann Lee",
        "2026-03-10",
    );
    folder.git(&["switch", "-q", "-c", "topic"]);
    commit_as(
        &folder,
        "src/t.php",
        "t\n",
        "Topic work",
        "Bob Roe",
        "2026-04-10",
    );
    folder.git(&["tag", "v1", "main"]);
    folder.git(&["switch", "-q", "main"]);
    let repository = open(&folder.0).unwrap();
    let filter = phpr_vcs::LogFilter::default;
    let log = |f: &phpr_vcs::LogFilter| repository.log_filtered(0, 50, f).unwrap();

    // Everything: all branches, newest first.
    assert_eq!(
        subjects(&log(&filter())),
        ["Topic work", "fix a bug", "Fix the Docs (draft)", "Add a"]
    );
    // Text: literal and without regard to case by default, also with parentheses.
    let text = |t: &str| phpr_vcs::LogFilter {
        text: t.to_owned(),
        ..filter()
    };
    assert_eq!(
        subjects(&log(&text("fix"))),
        ["fix a bug", "Fix the Docs (draft)"]
    );
    assert_eq!(
        subjects(&log(&text("docs (draft)"))),
        ["Fix the Docs (draft)"]
    );
    // The case counts when asked, and a regular expression when asked.
    let exact = phpr_vcs::LogFilter {
        text: "fix".to_owned(),
        case_sensitive: true,
        ..filter()
    };
    assert_eq!(subjects(&log(&exact)), ["fix a bug"]);
    let regex = phpr_vcs::LogFilter {
        text: "^(Add|Topic)".to_owned(),
        regex: true,
        ..filter()
    };
    assert_eq!(subjects(&log(&regex)), ["Topic work", "Add a"]);
    // A regular expression that is not valid is an error, not an empty list.
    let invalid = phpr_vcs::LogFilter {
        text: "(".to_owned(),
        regex: true,
        ..filter()
    };
    assert!(repository.log_filtered(0, 50, &invalid).is_err());
    // User: by name, literally.
    let user = |u: &str| phpr_vcs::LogFilter {
        user: u.to_owned(),
        ..filter()
    };
    assert_eq!(subjects(&log(&user("Ann Lee"))), ["fix a bug", "Add a"]);
    assert_eq!(
        subjects(&log(&user("bob"))),
        ["Topic work", "Fix the Docs (draft)"]
    );
    // The dot is not a wild card: `A.n Lee` would match `Ann Lee` as an expression.
    assert!(log(&user("A.n Lee")).is_empty());
    let as_regex = phpr_vcs::LogFilter {
        user: "A.n Lee".to_owned(),
        regex: true,
        ..filter()
    };
    assert_eq!(subjects(&log(&as_regex)), ["fix a bug", "Add a"]);
    // Dates.
    let days = |since: &str, until: &str| phpr_vcs::LogFilter {
        since: since.to_owned(),
        until: until.to_owned(),
        ..filter()
    };
    assert_eq!(
        subjects(&log(&days("2026-02-01", "2026-03-31"))),
        ["fix a bug", "Fix the Docs (draft)"]
    );
    assert_eq!(subjects(&log(&days("2026-04-01", ""))), ["Topic work"]);
    assert_eq!(subjects(&log(&days("", "2026-01-31"))), ["Add a"]);
    // Paths: a file, a folder.
    let paths = |p: &[&str]| phpr_vcs::LogFilter {
        paths: p.iter().map(|p| (*p).to_owned()).collect(),
        ..filter()
    };
    assert_eq!(
        subjects(&log(&paths(&["src/a.php"]))),
        ["fix a bug", "Add a"]
    );
    assert_eq!(subjects(&log(&paths(&["docs"]))), ["Fix the Docs (draft)"]);
    // Branches: only what is reachable from them.
    let on = |r: &[&str]| phpr_vcs::LogFilter {
        revisions: r.iter().map(|r| (*r).to_owned()).collect(),
        ..filter()
    };
    assert_eq!(
        subjects(&log(&on(&["refs/heads/main"]))),
        ["fix a bug", "Fix the Docs (draft)", "Add a"]
    );
    assert_eq!(
        subjects(&log(&on(&["refs/tags/v1"]))),
        ["fix a bug", "Fix the Docs (draft)", "Add a"]
    );
    assert_eq!(subjects(&log(&on(&["HEAD", "refs/heads/topic"]))).len(), 4);
    // Everything together: Bob, in the second quarter, in `src`, on `topic`.
    let all = phpr_vcs::LogFilter {
        text: "work".to_owned(),
        user: "Bob".to_owned(),
        since: "2026-04-01".to_owned(),
        paths: vec!["src".to_owned()],
        revisions: vec!["refs/heads/topic".to_owned()],
        ..filter()
    };
    assert_eq!(subjects(&log(&all)), ["Topic work"]);
    // The id still finds its commit, with the other filters off.
    let id = log(&filter())[3].id.clone();
    assert_eq!(subjects(&log(&text(&id[..8])))[0], "Add a");
    // Tags and authors, for the lists of the Log.
    assert_eq!(repository.tags().unwrap(), ["v1"]);
    assert_eq!(repository.authors().unwrap(), ["Ann Lee", "Bob Roe"]);
}

#[test]
fn add_puts_unknown_files_into_the_index_by_their_literal_names() {
    let folder = Folder::new("add");
    folder.git(&["init", "-q", "-b", "main"]);
    folder.write(
        "a [1].php",
        "a
",
    );
    folder.write(
        "b.php", "b
",
    );
    folder.write(
        "a 1.php", "other
",
    );
    let repository = open(&folder.0).unwrap();
    repository.add(&[]).unwrap();
    repository
        .add(&["a [1].php".to_owned(), "b.php".to_owned()])
        .unwrap();
    assert_eq!(
        paths(&repository),
        [
            (
                "a 1.php".to_owned(),
                EntryKind::Untracked,
                Change::Unchanged
            ),
            ("a [1].php".to_owned(), EntryKind::Tracked, Change::Added),
            ("b.php".to_owned(), EntryKind::Tracked, Change::Added),
        ]
    );
}
