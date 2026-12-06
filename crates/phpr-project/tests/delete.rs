//! Deleting on real file systems. Only throwaway folders are deleted.

#![allow(clippy::unwrap_used, reason = "test code")]
// Everything here is about the Windows recycle bin.
#![cfg(windows)]

use std::path::PathBuf;
use std::process::Command;

use phpr_project::{Disposal, delete};

/// Needs `PHPR_TEST_RECYCLE_BIN=1`: it leaves a small folder in the recycle bin.
#[test]
fn the_recycle_bin_takes_a_folder_without_following_junctions() {
    if std::env::var("PHPR_TEST_RECYCLE_BIN").is_err() {
        return;
    }
    let base = std::env::temp_dir().join(format!("phpr delete {}", std::process::id()));
    let (project, outside) = (base.join("project"), base.join("outside"));
    std::fs::create_dir_all(project.join("folder")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), "keep").unwrap();
    std::fs::write(project.join("folder").join("a.txt"), "a").unwrap();
    let junction = project.join("folder").join("link");
    let made = Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(&junction)
        .arg(&outside)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");

    let disposal = delete(&project, &project.join("folder")).unwrap();
    assert_eq!(disposal, Disposal::RecycleBin);
    assert!(!project.join("folder").exists());
    assert_eq!(
        std::fs::read_to_string(outside.join("keep.txt")).unwrap(),
        "keep"
    );
    std::fs::remove_dir_all(base).unwrap();
}

/// Needs `PHPR_TEST_WSL_DISTRO`.
#[test]
fn deleting_in_wsl_removes_links_but_not_what_they_point_to() {
    let Ok(distro) = std::env::var("PHPR_TEST_WSL_DISTRO") else {
        return;
    };
    let id = std::process::id();
    let linux = format!("/tmp/phpr delete {id}");
    let sh = |script: &str| {
        let output = Command::new("wsl.exe")
            .args(["-d", &distro, "--exec", "sh", "-c", script, "sh", &linux])
            .output()
            .unwrap();
        assert!(output.status.success(), "{script}: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    sh(
        r#"mkdir -p "$1/project/folder/sub" "$1/outside" && cd "$1" &&
        echo keep > outside/keep.txt && ln -s "$1/outside" project/folder/link &&
        ln -s "$1/outside" project/direct && printf x > 'project/folder/sub/a $b.txt' &&
        printf x > project/folder/readonly && chmod 444 project/folder/readonly"#,
    );
    let root = PathBuf::from(format!(
        r"\\wsl.localhost\{distro}\tmp\phpr delete {id}\project"
    ));

    // A folder with a link inside, and a link that is deleted itself.
    let folder = delete(&root, &root.join("folder"));
    let direct = delete(&root, &root.join("direct"));
    let left = sh(r#"cd "$1" && ls -A project; cat outside/keep.txt"#);
    sh(r#"rm -rf "$1""#);
    assert_eq!(folder.unwrap(), Disposal::Permanent);
    direct.unwrap();
    assert_eq!(left, "keep");
}
