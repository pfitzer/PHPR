//! Installs the Linux backend into a real WSL distribution. Runs only if
//! `PHPR_TEST_WSL_DISTRO` names one and `PHPR_TEST_LINUX_BACKEND` a Linux build
//! (`scripts/backend.sh linux`).

#![allow(clippy::unwrap_used, clippy::print_stderr, reason = "test code")]

use std::path::PathBuf;
use std::process::Command;

use phpr_project::{InstallError, Program, install_in_wsl};

const PROGRAM: Program<'static> = Program {
    folder: "backend",
    name: "phpantom_lsp",
};

fn inside(distro: &str, args: &[&str]) -> String {
    let output = Command::new("wsl.exe")
        .args(["-d", distro, "--exec"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn installs_once_updates_and_runs() {
    let (Ok(distro), Ok(binary)) = (
        std::env::var("PHPR_TEST_WSL_DISTRO"),
        std::env::var("PHPR_TEST_LINUX_BACKEND"),
    ) else {
        eprintln!("skipped: PHPR_TEST_WSL_DISTRO or PHPR_TEST_LINUX_BACKEND is not set");
        return;
    };
    let binary = PathBuf::from(binary);
    // A cache of its own, so that the user's installation stays untouched.
    let cache = format!("/tmp/phpr install test {}", std::process::id());

    let path = install_in_wsl(&distro, &PROGRAM, &binary, Some(&cache)).unwrap();
    assert!(path.starts_with(&cache), "{path}");
    assert!(inside(&distro, &[&path, "--version"]).contains("phpantom"));
    let changed = inside(&distro, &["stat", "-c", "%Y %i", &path]);
    // Installing again leaves the file alone.
    assert_eq!(
        install_in_wsl(&distro, &PROGRAM, &binary, Some(&cache)).unwrap(),
        path
    );
    assert_eq!(inside(&distro, &["stat", "-c", "%Y %i", &path]), changed);

    // Another version goes next to it and replaces it: here a script standing in for one.
    let other = std::env::temp_dir().join(format!("phpr-other-backend-{}", std::process::id()));
    std::fs::write(&other, "#!/bin/sh\necho phpantom_lsp other\n").unwrap();
    let updated = install_in_wsl(&distro, &PROGRAM, &other, Some(&cache)).unwrap();
    assert_ne!(updated, path);
    let left = inside(&distro, &["ls", &format!("{cache}/phpr/backend")]);
    assert_eq!(left.lines().count(), 1, "{left}");

    // A binary that does not run is reported.
    std::fs::write(&other, "not a program").unwrap();
    assert!(matches!(
        install_in_wsl(&distro, &PROGRAM, &other, Some(&cache)),
        Err(InstallError::Command { .. })
    ));
    assert!(matches!(
        install_in_wsl("phpr-no-such-distribution", &PROGRAM, &binary, None),
        Err(InstallError::Command { .. })
    ));
    std::fs::remove_file(other).unwrap();
    inside(&distro, &["rm", "-rf", &cache]);
}

/// Installs a directory (the program and its files) once, replaces it on an update and reports a
/// program that does not run. Needs `PHPR_TEST_WSL_DISTRO`; the program is a shell script.
#[test]
fn installs_a_bundle_and_replaces_it() {
    use phpr_project::{Bundle, install_bundle_in_wsl};
    let Ok(distro) = std::env::var("PHPR_TEST_WSL_DISTRO") else {
        eprintln!("skipped: PHPR_TEST_WSL_DISTRO is not set");
        return;
    };
    let dir = std::env::temp_dir().join(format!("phpr-bundle-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let program = |text: &str| {
        std::fs::write(
            dir.join("prog"),
            format!("#!/bin/sh\ncat \"$(dirname \"$0\")/data.txt\" >/dev/null && echo {text}\n"),
        )
        .unwrap();
    };
    std::fs::write(dir.join("data.txt"), "x").unwrap();
    program("one");
    let cache = format!("/tmp/phpr bundle test {}", std::process::id());
    let one = Bundle {
        folder: "bundle",
        tag: "1",
        program: "prog",
    };
    let path = install_bundle_in_wsl(&distro, &one, &dir, Some(&cache)).unwrap();
    assert!(
        path.starts_with(&cache) && path.ends_with("/1/prog"),
        "{path}"
    );
    assert_eq!(inside(&distro, &[&path]).trim(), "one");
    let changed = inside(&distro, &["stat", "-c", "%Y %i", &path]);
    assert_eq!(
        install_bundle_in_wsl(&distro, &one, &dir, Some(&cache)).unwrap(),
        path
    );
    assert_eq!(inside(&distro, &["stat", "-c", "%Y %i", &path]), changed);

    // Another version replaces the old one.
    program("two");
    let two = Bundle { tag: "2", ..one };
    let updated = install_bundle_in_wsl(&distro, &two, &dir, Some(&cache)).unwrap();
    assert_ne!(updated, path);
    assert_eq!(inside(&distro, &[&updated]).trim(), "two");
    let left = inside(&distro, &["ls", &format!("{cache}/phpr/bundle")]);
    assert_eq!(left.lines().count(), 1, "{left}");

    // A program that does not run is reported.
    std::fs::write(dir.join("prog"), "not a program").unwrap();
    let three = Bundle { tag: "3", ..one };
    assert!(matches!(
        install_bundle_in_wsl(&distro, &three, &dir, Some(&cache)),
        Err(InstallError::Command { .. })
    ));
    std::fs::remove_dir_all(dir).unwrap();
    inside(&distro, &["rm", "-rf", &cache]);
}
