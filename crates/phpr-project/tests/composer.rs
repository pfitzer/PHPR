//! Starting Composer for a project: its own `composer.phar` runs with the PHP of the project, else
//! `composer` of the terminal. A stand-in for `php` shows what reaches it.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use phpr_project::{
    ComposerCommand, OutputStream, PhpInterpreter, PhpPaths, RunEvent, composer_launch,
};

#[cfg(windows)]
const FAKE_PHP: &str = "@echo off\r\necho args:%*\r\nexit /b 0\r\n";

#[cfg(not(windows))]
const FAKE_PHP: &str = "#!/bin/sh\necho \"args:$*\"\nexit 0\n";

fn project(name: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("phpr-composer-run-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn interpreter(directory: &std::path::Path) -> PhpInterpreter {
    let program = directory.join(if cfg!(windows) { "php.cmd" } else { "php" });
    std::fs::write(&program, FAKE_PHP).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let paths = PhpPaths {
        local: Some(program.display().to_string()),
        ..PhpPaths::default()
    };
    PhpInterpreter::for_directory(directory, &paths)
}

#[test]
fn a_composer_phar_of_the_project_runs_with_its_php() {
    let directory = project("phar");
    std::fs::write(directory.join("composer.phar"), "").unwrap();
    let launch = composer_launch(&interpreter(&directory), &directory);
    assert_eq!(launch.prefix, ["composer.phar"]);

    let mut args: Vec<OsString> = launch.prefix.iter().map(OsString::from).collect();
    args.extend(
        ComposerCommand::Install
            .arguments()
            .into_iter()
            .map(OsString::from),
    );
    // A script that was just written can be reported as busy while another test forks.
    let process = (0..100)
        .find_map(|_| match launch.interpreter.start(args.clone(), &[]) {
            Err(err) if err.to_string().contains("Text file busy") => {
                std::thread::sleep(Duration::from_millis(50));
                None
            }
            started => Some(started.unwrap()),
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut out = String::new();
    loop {
        match process
            .events()
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap()
        {
            RunEvent::Output {
                stream: OutputStream::Stdout,
                text,
            } => out.push_str(&text),
            RunEvent::Finished { code } => {
                assert_eq!(code, Some(0));
                break;
            }
            RunEvent::Failed(message) => panic!("{message}"),
            RunEvent::Output { .. } => {}
        }
    }
    assert!(
        out.contains("args:composer.phar install --no-interaction --no-ansi"),
        "{out}"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn without_a_phar_the_composer_of_the_terminal_is_run() {
    let directory = project("plain");
    let launch = composer_launch(&interpreter(&directory), &directory);
    assert!(launch.prefix.is_empty());
    let expected = if cfg!(windows) {
        "composer.bat"
    } else {
        "composer"
    };
    assert_eq!(launch.interpreter.program(), expected);
    let _ = std::fs::remove_dir_all(&directory);
}
