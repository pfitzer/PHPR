//! Real shells of the system in a pseudo terminal.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use phpr_terminal::{Session, Shell, TerminalError};

/// A directory with a space in its name.
fn directory(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phpr term {name} {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn shell(directory: PathBuf) -> Shell {
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("powershell.exe", &["-NoLogo", "-NoProfile"])
    } else {
        ("/bin/sh", &[])
    };
    Shell {
        program: program.to_owned(),
        args: args.iter().map(|&a| a.to_owned()).collect(),
        directory,
    }
}

fn wait(session: &Session, what: &str, done: impl Fn(&str) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        // Joined without breaks: long paths wrap.
        let text = session.screen().text().join("");
        if done(&text) {
            return;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}: {text}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn the_shell_starts_in_its_directory_and_follows_input() {
    let dir = directory("input");
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    let session = Session::start(&shell(dir.clone()), 200, 30).unwrap();
    wait(&session, "a prompt", |text| text.contains(['>', '$']));
    // Written by the shell where it started.
    session.send(b"echo made > marker.txt\r");
    let marker = dir.join("marker.txt");
    wait(&session, "the marker file", |_| marker.is_file());
    session.send(b"echo (1+1)\r");
    if cfg!(windows) {
        wait(&session, "the result", |text| text.contains("echo (1+1)2"));
        assert!(session.screen().text().join("").contains(&name));
    }
    session.resize(100, 20);
    let screen = session.screen();
    assert_eq!((screen.lines.len(), screen.lines[0].len()), (20, 100));
    assert!(!session.has_exited());
    session.send(b"exit\r");
    let end = Instant::now() + Duration::from_secs(20);
    while !session.has_exited() {
        assert!(Instant::now() < end, "the shell did not exit");
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn text_can_be_selected_and_pasted() {
    let dir = directory("select");
    let session = Session::start(&shell(dir.clone()), 80, 24).unwrap();
    wait(&session, "a prompt", |text| text.contains(['>', '$']));
    session.paste("echo selectme");
    wait(&session, "the pasted text", |text| {
        text.contains("selectme")
    });
    let screen = session.screen();
    let (line, column) = screen
        .text()
        .iter()
        .enumerate()
        .find_map(|(line, text)| {
            text.find("selectme")
                .map(|at| (line, text[..at].chars().count()))
        })
        .unwrap();
    session.start_selection(line, column);
    session.extend_selection(line, column + 5);
    assert_eq!(session.selected_text().as_deref(), Some("select"));
    assert!(session.screen().lines[line][column].selected);
    // Typing removes the selection.
    session.send(b" ");
    assert_eq!(session.selected_text(), None);
    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_missing_directory_is_not_silently_replaced() {
    let missing = std::env::temp_dir().join("phpr-term-no-such-directory");
    assert!(matches!(
        Session::start(&shell(missing), 80, 24),
        Err(TerminalError::Directory(_))
    ));
}

/// Needs `PHPR_TEST_WSL_DISTRO`.
#[cfg(windows)]
#[test]
fn a_wsl_directory_gets_the_shell_of_the_distribution_there() {
    let Ok(distro) = std::env::var("PHPR_TEST_WSL_DISTRO") else {
        return;
    };
    let share = PathBuf::from(format!(r"\\wsl.localhost\{distro}\tmp"));
    let shell = phpr_terminal::default_shell(None, &share, |_| None);
    let session = Session::start(&shell, 120, 30).unwrap();
    wait(&session, "a prompt", |text| text.contains('$'));
    session.send(b"echo \"$(pwd) in $WSL_DISTRO_NAME\"\r");
    let expected = format!("/tmp in {distro}");
    wait(&session, "the directory", |text| text.contains(&expected));
}

/// Every entry of the menu for a local directory starts there.
#[cfg(windows)]
#[test]
fn every_installed_shell_of_the_menu_starts_in_the_directory() {
    use phpr_terminal::{Launch, detect, menu, shell_for};
    let dir = directory("menu");
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    let sections = menu(&dir, &detect(&dir));
    let choices: Vec<_> = sections.iter().flat_map(|s| &s.choices).collect();
    assert!(!choices.is_empty());
    for choice in choices {
        // Distributions are covered by the WSL test; starting all of them is slow.
        if matches!(choice.launch, Launch::Wsl { .. }) {
            continue;
        }
        let session = Session::start(&shell_for(&choice.launch, &dir), 250, 30).unwrap();
        // The prompt (or `pwd`) names the directory.
        std::thread::sleep(Duration::from_secs(2));
        session.send(b"pwd\r");
        wait(&session, &choice.label, |text| text.contains(&name));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn everything_is_selected_and_the_buffer_cleared() {
    let dir = directory("clear");
    let session = Session::start(&shell(dir.clone()), 80, 5).unwrap();
    wait(&session, "a prompt", |text| text.contains(['>', '$']));
    session.send(b"echo clearme1\r");
    session.send(b"echo clearme2\r");
    wait(&session, "the output", |text| text.contains("clearme2"));
    // More lines than the screen has: the first ones are in the scrollback.
    for n in 3..12 {
        session.send(format!("echo clearme{n}\r").as_bytes());
    }
    // The marker is built by the shell, so that the typed command does not hold it: once it
    // shows up, the shell has run every `echo` before it and nothing is left to arrive.
    let done = if cfg!(windows) {
        "echo ('clear'+'done')"
    } else {
        "echo clear\"\"done"
    };
    session.send(format!("{done}\r").as_bytes());
    wait(&session, "the end marker", |_| {
        session.select_all();
        session.selected_text().is_some_and(|text| {
            text.lines()
                .any(|line| line.trim_end().ends_with("cleardone"))
        })
    });
    // Let the prompt after the marker settle before clearing.
    let mut last = session.screen().text().join("\n");
    loop {
        std::thread::sleep(Duration::from_millis(300));
        let now = session.screen().text().join("\n");
        if now == last {
            break;
        }
        last = now;
    }
    session.select_all();
    let all = session.selected_text().unwrap();
    assert!(
        all.contains("clearme1") && all.contains("clearme11"),
        "{all}"
    );
    session.clear_buffer();
    session.select_all();
    let left = session.selected_text().unwrap_or_default();
    assert!(!left.contains("clearme"), "still there: {left}");
    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_view_stays_where_it_is_while_output_arrives() {
    let dir = directory("stay");
    let session = Session::start(&shell(dir.clone()), 80, 10).unwrap();
    wait(&session, "a prompt", |text| text.contains(['>', '$']));
    for n in 1..=60 {
        session.send(format!("echo stay{n}\r").as_bytes());
    }
    wait(&session, "the output", |text| text.contains("stay60"));
    let position = session.scroll_position();
    assert_eq!((position.offset, position.lines), (0, 10));
    assert!(position.history >= 50, "{position:?}");
    // The marker is built by the shell, so that the typed command does not hold it.
    let late = if cfg!(windows) {
        "Start-Sleep -Milliseconds 800; echo ('la'+'te')"
    } else {
        "sleep 1; echo la\"\"te"
    };
    session.send(format!("{late}\r").as_bytes());
    // Scrolled up before the output comes; `send` brought the view to the end.
    session.scroll_to(20);
    assert_eq!(session.scroll_position().offset, 20);
    wait(&session, "the late output", |_| {
        session.select_all();
        session
            .selected_text()
            .is_some_and(|text| text.lines().any(|line| line.trim() == "late"))
    });
    // The new lines pushed the old ones further up instead of moving the view.
    assert!(session.scroll_position().offset >= 20);
    session.scroll_to(0);
    assert_eq!(session.scroll_position().offset, 0);
    session.scroll_to(1_000_000);
    let position = session.scroll_position();
    assert_eq!(position.offset, position.history);
    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}
