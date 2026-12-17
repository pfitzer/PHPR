//! Running a script with streaming output, against a stand-in program for `php` (a shell script, or
//! a batch file on Windows) that shows what reaches it.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use phpr_project::{OutputStream, PhpInterpreter, PhpPaths, RunEvent, RunningProcess};

const WAIT: Duration = Duration::from_secs(30);

#[cfg(windows)]
const FAKE_PHP: &str = "@echo off\r\n\
    echo out:%CD%\r\n\
    echo env:%PHPR_TEST_VAR%\r\n\
    echo args:%*\r\n\
    echo err:a warning 1>&2\r\n\
    exit /b 3\r\n";

#[cfg(not(windows))]
const FAKE_PHP: &str = "#!/bin/sh\n\
    echo \"out:$PWD\"\n\
    echo \"env:$PHPR_TEST_VAR\"\n\
    echo \"args:$*\"\n\
    echo \"err:a warning\" >&2\n\
    exit 3\n";

#[cfg(windows)]
const SLOW_PHP: &str = "@echo off\r\necho first\r\nping -n 30 127.0.0.1 > nul\r\necho never\r\n";

#[cfg(not(windows))]
const SLOW_PHP: &str = "#!/bin/sh\necho first\nsleep 30\necho never\n";

static NUMBER: AtomicUsize = AtomicUsize::new(0);

/// A folder with a stand-in `php` in it; removed when dropped.
struct Fake {
    directory: PathBuf,
    program: PathBuf,
}

impl Fake {
    fn new(script: &str) -> Fake {
        let directory = std::env::temp_dir().join(format!(
            "phpr-run-{}-{}",
            std::process::id(),
            NUMBER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let name = if cfg!(windows) { "php.cmd" } else { "php" };
        let program = directory.join(name);
        std::fs::write(&program, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Fake { directory, program }
    }

    /// Starts the stand-in. A script that was just written can be reported as busy ("Text file
    /// busy") while another test of this binary forks: the child holds the file open for a moment.
    fn start(&self, args: Vec<OsString>, variables: &[(String, String)]) -> RunningProcess {
        let interpreter = self.interpreter();
        for _ in 0..100 {
            match interpreter.start(args.clone(), variables) {
                Err(err) if err.to_string().contains("Text file busy") => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                started => return started.unwrap(),
            }
        }
        interpreter.start(args, variables).unwrap()
    }

    fn interpreter(&self) -> PhpInterpreter {
        let paths = PhpPaths {
            local: Some(self.program.display().to_string()),
            ..PhpPaths::default()
        };
        PhpInterpreter::for_directory(&self.directory, &paths)
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

/// Everything until the end: the stdout text, the stderr text and the last event.
fn collect(process: &RunningProcess) -> (String, String, RunEvent) {
    let (mut out, mut err) = (String::new(), String::new());
    let deadline = Instant::now() + WAIT;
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

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn same(a: &str, b: &Path) -> bool {
    Path::new(a.trim()) == b
        || std::fs::canonicalize(a.trim()).ok() == std::fs::canonicalize(b).ok()
}

#[test]
fn the_output_of_both_streams_the_code_the_folder_and_the_variables_arrive() {
    let fake = Fake::new(FAKE_PHP);
    let process = fake.start(
        os(&["a.php", "--x"]),
        &[("PHPR_TEST_VAR".to_owned(), "hello".to_owned())],
    );
    let (out, err, last) = collect(&process);
    let line = |prefix: &str| {
        out.lines()
            .find_map(|line| line.trim().strip_prefix(prefix))
            .unwrap_or_default()
            .to_owned()
    };
    assert!(same(&line("out:"), &fake.directory), "{out}");
    assert_eq!(line("env:"), "hello");
    assert_eq!(line("args:"), "a.php --x");
    assert_eq!(err.trim(), "err:a warning");
    assert_eq!(last, RunEvent::Finished { code: Some(3) });
}

#[test]
fn output_comes_before_the_program_ends_and_stop_ends_it() {
    let fake = Fake::new(SLOW_PHP);
    let started = Instant::now();
    let process = fake.start(os(&["slow.php"]), &[]);
    // The first line is there long before the program ends.
    let first = loop {
        match process.events().recv_timeout(WAIT).unwrap() {
            RunEvent::Output { text, .. } if text.contains("first") => break text,
            RunEvent::Output { .. } => {}
            other => panic!("ended early: {other:?}"),
        }
    };
    assert!(first.contains("first"));
    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(!process.was_stopped());
    process.stop();
    assert!(process.was_stopped());
    let (out, _, last) = collect(&process);
    assert!(!out.contains("never"), "{out}");
    assert!(matches!(last, RunEvent::Finished { .. }), "{last:?}");
    assert!(started.elapsed() < Duration::from_secs(25));
}

#[test]
fn a_program_that_does_not_exist_is_not_found() {
    let paths = PhpPaths {
        local: Some("phpr-no-such-php".to_owned()),
        ..PhpPaths::default()
    };
    let interpreter = PhpInterpreter::for_directory(&std::env::temp_dir(), &paths);
    let error = interpreter.start(os(&["a.php"]), &[]).unwrap_err();
    assert!(error.to_string().contains("phpr-no-such-php"), "{error}");
}
