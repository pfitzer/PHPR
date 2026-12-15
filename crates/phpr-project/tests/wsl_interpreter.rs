//! The PHP interpreter of a project in a real WSL distribution. Runs only if
//! `PHPR_TEST_WSL_DISTRO` names one. The distribution needs no PHP: a script that behaves like
//! `php` stands in for it and shows what reaches the distribution.

#![allow(clippy::unwrap_used, clippy::print_stderr, reason = "test code")]

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use phpr_project::{InterpreterError, PhpInterpreter, PhpPaths, WslPath};

/// What the stand-in answers to `-r`, as `php -r 'echo PHP_VERSION, "\n", PHP_BINARY;'` would, and
/// otherwise: the folder it runs in, its arguments one per line, a path in a message on standard
/// error, and the exit code asked for by `--exit=N`.
const FAKE_PHP: &str = r#"#!/bin/sh
if [ "$1" = "-r" ]; then
    printf '8.3.99\n%s\n' "$0"
    exit 0
fi
pwd
for argument in "$@"; do
    printf 'arg:%s\n' "$argument"
done
printf 'PHP Warning: x in %s/src/a.php on line 3\n' "$PWD" >&2
for argument in "$@"; do
    case $argument in --exit=*) exit "${argument#--exit=}";; esac
done
"#;

fn distro() -> Option<String> {
    let distro = std::env::var("PHPR_TEST_WSL_DISTRO").ok();
    if distro.is_none() {
        eprintln!("skipped: PHPR_TEST_WSL_DISTRO is not set");
    }
    distro
}

fn inside(distro: &str, script: &str, input: &[u8]) -> String {
    let mut child = Command::new("wsl.exe")
        .args(["-d", distro, "--exec", "sh", "-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{script}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The stand-in installed in the distribution; removed when dropped. Every one has names of its
/// own, as the tests run side by side.
struct Fake {
    distro: String,
    /// The script, a Linux path.
    path: String,
    /// The project folder, a Linux path.
    folder: String,
}

impl Fake {
    fn new(distro: &str) -> Fake {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let id = format!(
            "{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::SeqCst)
        );
        let path = format!("/tmp/phpr-fake-php-{id}");
        let folder = format!("/tmp/phpr-fake-project-{id}");
        inside(
            distro,
            &format!("cat > {path} && chmod +x {path} && mkdir -p {folder}"),
            FAKE_PHP.as_bytes(),
        );
        Fake {
            distro: distro.to_owned(),
            path,
            folder,
        }
    }

    /// The project folder as Windows writes it.
    fn project(&self) -> PathBuf {
        WslPath::parse(&PathBuf::from(format!(r"\\wsl.localhost\{}", self.distro)))
            .and_then(|root| root.to_windows(&self.folder))
            .unwrap()
    }

    fn paths(&self) -> PhpPaths {
        let mut paths = PhpPaths::default();
        paths.wsl.insert(self.distro.clone(), self.path.clone());
        paths
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        inside(
            &self.distro,
            &format!("rm -rf {} {}", self.path, self.folder),
            b"",
        );
    }
}

#[test]
fn the_version_and_the_executable_of_the_distribution_are_found() {
    let Some(distro) = distro() else { return };
    let fake = Fake::new(&distro);
    let interpreter = PhpInterpreter::for_directory(&fake.project(), &fake.paths());
    let info = interpreter.detect().unwrap();
    assert_eq!(info.version, "8.3.99");
    assert_eq!(info.binary, fake.path, "as the distribution writes it");
}

#[test]
fn commands_run_in_the_project_folder_with_paths_translated_both_ways() {
    let Some(distro) = distro() else { return };
    let fake = Fake::new(&distro);
    let project = fake.project();
    let interpreter = PhpInterpreter::for_directory(&project, &fake.paths());
    let script = project.join("bin").join("console");
    let output = interpreter
        .run([
            script.as_os_str(),
            std::ffi::OsStr::new("--flag"),
            std::ffi::OsStr::new("--exit=3"),
        ])
        .unwrap();
    // The folder and the script as the distribution sees them.
    let linux = fake.folder.clone();
    let lines: Vec<&str> = output.stdout.lines().collect();
    assert_eq!(lines[0], linux);
    assert_eq!(lines[1], format!("arg:{linux}/bin/console"));
    assert_eq!(lines[2], "arg:--flag");
    // An error code is a result, and the shell's noise is not in the message.
    assert_eq!(output.code, Some(3));
    assert_eq!(
        output.stderr,
        format!("PHP Warning: x in {linux}/src/a.php on line 3")
    );
    // The path in the message can be opened from Windows.
    let translated = interpreter.local_paths_in(&output.stderr);
    let expected = project.join("src").join("a.php");
    assert!(
        translated.contains(&expected.to_string_lossy().into_owned()),
        "{translated}"
    );
}

#[test]
fn a_missing_interpreter_is_not_found() {
    let Some(distro) = distro() else { return };
    let fake = Fake::new(&distro);
    let mut paths = PhpPaths::default();
    paths
        .wsl
        .insert(distro.clone(), "/nonexistent/phpr-php".to_owned());
    let interpreter = PhpInterpreter::for_directory(&fake.project(), &paths);
    match interpreter.detect() {
        Err(InterpreterError::NotFound { program, place }) => {
            assert_eq!(program, "/nonexistent/phpr-php");
            assert!(place.contains(&distro), "{place}");
        }
        other => panic!("{other:?}"),
    }
}
