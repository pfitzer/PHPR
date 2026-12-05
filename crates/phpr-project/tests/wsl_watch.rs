//! Watching a project in a real WSL distribution. Runs only if `PHPR_TEST_WSL_DISTRO` names one
//! and `PHPR_TEST_LINUX_WATCHER` the helper (`scripts/backend.sh linux`). Installs it into the
//! user's cache of the distribution.

#![allow(clippy::unwrap_used, clippy::print_stderr, reason = "test code")]

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use phpr_project::{FileIndex, HELPER_BINARY_NAME, ProjectWatcher, WslPath};

fn inside(distro: &str, script: &str, folder: &str) -> String {
    let output = Command::new("wsl.exe")
        .args(["-d", distro, "--exec", "sh", "-c", script, "sh", folder])
        .output()
        .unwrap();
    assert!(output.status.success(), "{script}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Waits for `done`, running `again` now and then: the helper may still be starting.
fn wait(what: &str, mut again: impl FnMut(), mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    let mut next = Instant::now();
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        if Instant::now() >= next {
            again();
            next = Instant::now() + Duration::from_secs(2);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn index_and_tree_follow_changes_made_in_the_distribution() {
    let (Ok(distro), Ok(helper)) = (
        std::env::var("PHPR_TEST_WSL_DISTRO"),
        std::env::var("PHPR_TEST_LINUX_WATCHER"),
    ) else {
        eprintln!("skipped: PHPR_TEST_WSL_DISTRO or PHPR_TEST_LINUX_WATCHER is not set");
        return;
    };
    // PHPR looks for the helper next to its executable, here the test's.
    let beside = std::env::current_exe()
        .unwrap()
        .with_file_name(HELPER_BINARY_NAME);
    std::fs::copy(helper, beside).unwrap();
    let folder = format!("/tmp/phpr watch {}", std::process::id());
    let share = format!(r"\\wsl.localhost\{distro}\tmp");
    let tmp = WslPath::parse(Path::new(&share)).unwrap();
    let root = tmp.to_windows(&folder).unwrap();
    inside(
        &distro,
        "mkdir -p \"$1/src\" \"$1/vendor\" && echo vendor/ > \"$1/.gitignore\"",
        &folder,
    );

    let index = FileIndex::spawn(root.clone());
    wait("the scan", || {}, || index.is_ready());
    let mut tree = ProjectWatcher::for_root(&root).unwrap();
    tree.set_directories(std::slice::from_ref(&root));
    let found = |name: &str| index.search(name, 10, |_| 0).len();

    let mut number = 0;
    let mut changed = Vec::new();
    wait(
        "a new file in the index and the tree",
        || {
            number += 1;
            inside(
                &distro,
                &format!("touch \"$1/src/New{number}.php\" \"$1/top{number}.txt\""),
                &folder,
            );
        },
        || {
            changed.extend(tree.take_changed_directories());
            found("New") > 0 && changed.contains(&root)
        },
    );
    inside(&distro, "rm \"$1\"/src/*.php", &folder);
    wait("the deletion", || {}, || found("New") == 0);
    // A new directory with a file, and a file in an ignored one.
    inside(
        &distro,
        "mkdir \"$1/src/deep\" && sleep 1 && touch \"$1/vendor/Hidden.php\" \"$1/src/deep/Late.php\"",
        &folder,
    );
    wait("a file in a new directory", || {}, || found("Late") == 1);
    assert_eq!(found("Hidden"), 0);

    let running = "pgrep -fc '^[^ ]*/phpr/watch/[^ ]*/phpr-wsl-watch$' || true";
    assert_eq!(inside(&distro, running, &folder).trim(), "2");
    drop(index);
    drop(tree);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(
        inside(&distro, running, &folder).trim(),
        "0",
        "a helper was left behind"
    );
    inside(&distro, "rm -rf \"$1\"", &folder);
}
