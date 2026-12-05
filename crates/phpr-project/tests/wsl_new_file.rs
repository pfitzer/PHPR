//! Creating files inside a WSL distribution through its share. Needs `PHPR_TEST_WSL_DISTRO`.

#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::PathBuf;
use std::process::Command;

use phpr_project::{Template, create};

#[test]
fn files_created_in_wsl_are_ordinary_linux_files() {
    let Ok(distro) = std::env::var("PHPR_TEST_WSL_DISTRO") else {
        return;
    };
    let id = std::process::id();
    let linux = format!("/tmp/phpr new {id}");
    let sh = |script: &str| {
        let output = Command::new("wsl.exe")
            .args(["-d", &distro, "--exec", "sh", "-c", script, "sh", &linux])
            .output()
            .unwrap();
        assert!(output.status.success(), "{script}: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    sh(r#"mkdir -p "$1" && printf '{"autoload":{"psr-4":{"App\\\\":""}}}' > "$1/composer.json""#);
    let root = PathBuf::from(format!(r"\\wsl.localhost\{distro}\tmp\phpr new {id}"));
    let created = create(Template::PhpClass, &root, &root, "Model/User");
    // Owner, mode and whether there is a carriage return.
    let seen = sh(
        r#"f="$1/Model/User.php"; test "$(stat -c %U "$f")" = "$(id -un)" && echo mine
        stat -c %a "$f"; stat -c %a "$1/Model"; grep -c "$(printf '\r')" "$f"; head -3 "$f" | tail -1"#,
    );
    sh(r#"rm -rf "$1""#);
    created.unwrap();
    assert_eq!(seen, "mine\n644\n755\n0\nnamespace App\\Model;");
}
