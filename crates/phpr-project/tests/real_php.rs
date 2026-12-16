//! The run of a script and the start with the debugger against a real PHP. Runs only if
//! `PHPR_TEST_PHP` names a `php` executable (for example `C:\tools\php85\php.exe`); the test with
//! Xdebug also needs the extension to be loaded (`php -m`).

#![allow(clippy::unwrap_used, clippy::print_stderr, reason = "test code")]

use std::ffi::OsString;
use std::io::Read as _;
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use phpr_project::{
    OutputStream, PhpInterpreter, PhpPaths, RunEvent, RunningProcess, xdebug_options,
};

fn php() -> Option<String> {
    let php = std::env::var("PHPR_TEST_PHP").ok();
    if php.is_none() {
        eprintln!("skipped: PHPR_TEST_PHP is not set");
    }
    php
}

/// Xdebug is switched off for the scripts that are not debugged: a `php.ini` with
/// `xdebug.start_with_request=yes` would make every run try to connect and write a warning.
fn quiet() -> OsString {
    OsString::from("-dxdebug.mode=off")
}

/// A folder with a script in it; removed when dropped.
struct Project {
    folder: PathBuf,
}

impl Project {
    fn new(name: &str, script: &str) -> Project {
        let folder =
            std::env::temp_dir().join(format!("phpr-real-php-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("script.php"), script).unwrap();
        Project { folder }
    }

    fn script(&self) -> PathBuf {
        self.folder.join("script.php")
    }

    fn interpreter(&self, php: &str) -> PhpInterpreter {
        let paths = PhpPaths {
            local: Some(php.to_owned()),
            ..PhpPaths::default()
        };
        PhpInterpreter::for_directory(&self.folder, &paths)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn collect(process: &RunningProcess) -> (String, String, RunEvent) {
    let (mut out, mut err) = (String::new(), String::new());
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let event = process
            .events()
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        match event {
            RunEvent::Output {
                stream: OutputStream::Stdout,
                text,
            } => out.push_str(&text),
            RunEvent::Output {
                stream: OutputStream::Stderr,
                text,
            } => err.push_str(&text),
            last => return (out, err, last),
        }
    }
}

#[test]
fn a_real_script_writes_to_both_streams_and_ends_with_its_code() {
    let Some(php) = php() else { return };
    let project = Project::new(
        "streams",
        "<?php\necho \"hello\\n\";\nfprintf(STDERR, \"to stderr\\n\");\necho $argv[1], \"\\n\";\nexit(3);\n",
    );
    let process = project
        .interpreter(&php)
        .start(
            vec![
                quiet(),
                project.script().into_os_string(),
                OsString::from("an argument"),
            ],
            &[],
        )
        .unwrap();
    let (out, err, last) = collect(&process);
    assert_eq!(out.replace("\r\n", "\n"), "hello\nan argument\n");
    assert_eq!(err.trim(), "to stderr");
    assert_eq!(last, RunEvent::Finished { code: Some(3) });
}

#[test]
fn a_real_error_names_the_file_and_the_line() {
    let Some(php) = php() else { return };
    let project = Project::new("error", "<?php\n\nundefined_function();\n");
    let process = project
        .interpreter(&php)
        .start(vec![quiet(), project.script().into_os_string()], &[])
        .unwrap();
    let (out, err, last) = collect(&process);
    let text = format!("{out}{err}");
    assert!(text.contains("undefined_function"), "{text}");
    assert!(text.contains("script.php"), "{text}");
    assert!(text.contains("3"), "{text}");
    assert!(
        matches!(last, RunEvent::Finished { code: Some(code) } if code != 0),
        "{last:?}"
    );
}

#[test]
fn a_real_script_with_the_options_of_the_debugger_connects_to_the_listener() {
    let Some(php) = php() else { return };
    let project = Project::new("xdebug", "<?php\necho \"debugged\\n\";\n");
    let interpreter = project.interpreter(&php);
    let modules = interpreter.run(["-m"]).unwrap();
    if !modules.stdout.to_lowercase().contains("xdebug") {
        eprintln!("skipped: Xdebug is not loaded in {php}");
        return;
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut arguments = xdebug_options("127.0.0.1", port);
    arguments.push(project.script().into_os_string());
    let process = interpreter.start(arguments, &[]).unwrap();
    // Xdebug connects and sends its `init` packet, which names the script.
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let mut packet = vec![0u8; 4096];
    let read = stream.read(&mut packet).unwrap();
    let init = String::from_utf8_lossy(&packet[..read]).into_owned();
    assert!(init.contains("<init "), "{init}");
    assert!(init.contains("language=\"PHP\""), "{init}");
    let script = project
        .script()
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    assert!(
        init.contains(&format!("fileuri=\"file:///{script}\""))
            || init.contains(&format!("fileuri=\"file://{script}\"")),
        "{init}"
    );
    drop(stream);
    let (out, _, last) = collect(&process);
    assert!(out.contains("debugged"), "{out}");
    assert!(matches!(last, RunEvent::Finished { .. }), "{last:?}");
}
