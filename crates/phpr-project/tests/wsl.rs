//! The path translation against a real WSL distribution. Runs only if
//! `PHPR_TEST_WSL_DISTRO` names one.

#![allow(clippy::unwrap_used, clippy::print_stderr, reason = "test code")]

use std::path::PathBuf;
use std::process::Command;

use phpr_project::{Location, Project, WslPath};

/// Runs a program in the distribution and returns its output.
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
fn paths_mean_the_same_files_on_both_sides() {
    let Ok(distro) = std::env::var("PHPR_TEST_WSL_DISTRO") else {
        eprintln!("skipped: PHPR_TEST_WSL_DISTRO is not set");
        return;
    };
    let linux = format!("/tmp/phpr-wsl-test-{}", std::process::id());
    inside(&distro, &["mkdir", "-p", &format!("{linux}/sub dir")]);
    inside(
        &distro,
        &[
            "sh",
            "-c",
            "printf 'from linux' > \"$1\"",
            "sh",
            &format!("{linux}/sub dir/ä.php"),
        ],
    );

    let share = PathBuf::from(format!(r"\\wsl.localhost\{distro}\tmp"));
    let tmp = WslPath::parse(&share).unwrap();
    let windows = tmp.to_windows(&format!("{linux}/sub dir/ä.php")).unwrap();
    // Windows reads what Linux wrote.
    assert_eq!(std::fs::read_to_string(&windows).unwrap(), "from linux");
    // Linux reads what Windows wrote, under the translated path.
    let written = windows.with_file_name("from-windows.php");
    std::fs::write(&written, "from windows").unwrap();
    let seen = inside(&distro, &["cat", &tmp.to_linux(&written).unwrap()]);
    assert_eq!(seen, "from windows");

    // A project opened through the share knows where it is.
    let project = Project::open(tmp.to_windows(&linux).unwrap()).unwrap();
    let Location::Wsl(at) = project.location() else {
        panic!("not recognized: {:?}", project.root());
    };
    assert_eq!(
        (at.distro(), at.linux_path()),
        (distro.as_str(), linux.as_str())
    );

    inside(&distro, &["rm", "-rf", &linux]);
}
