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
if [ "$1" = "--sleep" ]; then
    sleep 20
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
fn a_script_streams_its_output_with_the_environment_and_the_shells_noise_left_out() {
    let Some(distro) = distro() else { return };
    let fake = Fake::new(&distro);
    let project = fake.project();
    let interpreter = PhpInterpreter::for_directory(&project, &fake.paths());
    let script = project.join("run.php");
    let process = interpreter
        .start(
            vec![script.into_os_string(), "--exit=4".into()],
            &[("PHPR_TEST_VAR".to_owned(), "hello".to_owned())],
        )
        .unwrap();
    let (mut out, mut err) = (String::new(), String::new());
    let last = loop {
        match process
            .events()
            .recv_timeout(std::time::Duration::from_secs(60))
            .unwrap()
        {
            phpr_project::RunEvent::Output { stream, text } => match stream {
                phpr_project::OutputStream::Stdout => out.push_str(&text),
                phpr_project::OutputStream::Stderr => err.push_str(&text),
            },
            last => break last,
        }
    };
    assert!(
        out.contains(&format!("arg:{}/run.php", fake.folder)),
        "{out}"
    );
    assert_eq!(
        err.trim(),
        format!("PHP Warning: x in {}/src/a.php on line 3", fake.folder)
    );
    assert_eq!(last, phpr_project::RunEvent::Finished { code: Some(4) });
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

/// A project whose `php` exists only in a Nix environment loaded by `direnv`, named by
/// `PHPR_TEST_PHP_PROJECT` (`\\wsl.localhost\<distribution>\...`). The first run may build or
/// download the environment and take minutes. Prints what it found.
#[test]
fn the_php_of_a_nix_project_is_found() {
    let Ok(project) = std::env::var("PHPR_TEST_PHP_PROJECT") else {
        eprintln!("skipped: PHPR_TEST_PHP_PROJECT is not set");
        return;
    };
    let interpreter = PhpInterpreter::for_directory(&PathBuf::from(&project), &PhpPaths::default());
    let started = std::time::Instant::now();
    let found = interpreter.detect();
    eprintln!("detect() took {:?}: {found:?}", started.elapsed());
    let info = found.unwrap();
    assert!(!info.version.is_empty());
    assert!(info.binary.starts_with("/nix/store/"), "{}", info.binary);
}

#[test]
fn a_slow_start_is_ended_and_said() {
    let Some(distro) = distro() else { return };
    let fake = Fake::new(&distro);
    let interpreter = PhpInterpreter::for_directory(&fake.project(), &fake.paths());
    let started = std::time::Instant::now();
    let error = interpreter
        .run_within(["--sleep"], Some(std::time::Duration::from_secs(1)))
        .unwrap_err();
    match error {
        InterpreterError::TimedOut { place, seconds } => {
            assert_eq!(seconds, 1);
            assert!(place.contains(&distro), "{place}");
        }
        other => panic!("{other:?}"),
    }
    // The wait ended with the limit, not with the program (which sleeps for 20 seconds).
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

/// A folder with an `.envrc` that `direnv` has not been told to allow. Needs `direnv` in the login
/// shell of the distribution.
#[test]
fn an_environment_that_is_not_allowed_is_said() {
    let Some(distro) = distro() else { return };
    let login = |script: &str| {
        Command::new("wsl.exe")
            .args(["-d", &distro, "--exec", "bash", "-ilc", script])
            .output()
            .unwrap()
    };
    if !login("command -v direnv").status.success() {
        eprintln!("skipped: no direnv in the login shell of {distro}");
        return;
    }
    let folder = format!("/tmp/phpr-blocked-{}", std::process::id());
    inside(
        &distro,
        &format!("mkdir -p {folder} && printf 'export PHPR_TEST=1\n' > {folder}/.envrc"),
        b"",
    );
    let project = WslPath::parse(&PathBuf::from(format!(r"\\wsl.localhost\{distro}")))
        .and_then(|root| root.to_windows(&folder))
        .unwrap();
    let interpreter = PhpInterpreter::for_directory(&project, &PhpPaths::default());
    let found = interpreter.detect();
    inside(&distro, &format!("rm -rf {folder}"), b"");
    match found {
        Err(InterpreterError::Blocked { detail }) => {
            assert!(detail.contains("is blocked"), "{detail}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_distribution_tells_where_windows_is() {
    let Some(distro) = distro() else { return };
    // A WSL 2 distribution in the default network mode has a default route to the host.
    let host = phpr_project::wsl_shell::windows_host(&distro);
    eprintln!("windows_host({distro}) = {host:?}");
    if let Some(host) = host {
        assert!(host.parse::<std::net::IpAddr>().is_ok(), "{host}");
    }
}
