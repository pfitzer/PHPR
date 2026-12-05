//! The watcher helper's protocol, run in this process on the local file system.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::io::{BufRead, BufReader, Write, pipe};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use phpr_project::watch_helper::serve;

struct Session {
    input: std::io::PipeWriter,
    records: Receiver<String>,
    done: std::thread::JoinHandle<std::io::Result<()>>,
    root: PathBuf,
}

impl Session {
    fn start(name: &str) -> Session {
        let root = std::env::temp_dir().join(format!("phpr-helper-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("vendor")).unwrap();
        std::fs::write(root.join(".gitignore"), "vendor/\n").unwrap();
        let (commands, input) = pipe().unwrap();
        let (output, answers) = pipe().unwrap();
        let done = std::thread::spawn(move || serve(commands, answers));
        let (sender, records) = channel();
        std::thread::spawn(move || {
            for record in BufReader::new(output).split(0).map_while(Result::ok) {
                let _ = sender.send(String::from_utf8_lossy(&record).replace('\\', "/"));
            }
        });
        Session {
            input,
            records,
            done,
            root,
        }
    }

    fn send(&mut self, verb: char, dir: &str) {
        let path = self.root.join(dir);
        write!(self.input, "{verb}{}\0", path.display()).unwrap();
    }

    /// Whether a change of `entry` is reported within `wait`.
    fn reports(&self, entry: &str, wait: Duration) -> bool {
        let wanted = format!("c{}", self.root.join(entry).display()).replace('\\', "/");
        let end = Instant::now() + wait;
        while let Ok(record) = self
            .records
            .recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            if record == wanted {
                return true;
            }
        }
        false
    }

    fn write(&self, file: &str) {
        std::fs::write(self.root.join(file), "x").unwrap();
    }

    /// Closing the input ends the helper.
    fn end(self) {
        drop(self.input);
        self.done.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(self.root);
    }
}

const SOON: Duration = Duration::from_secs(10);
const NOT_AT_ALL: Duration = Duration::from_secs(1);

#[test]
fn a_tree_reports_changes_but_not_in_ignored_directories() {
    let mut session = Session::start("tree");
    session.send('*', "");
    assert_eq!(session.records.recv_timeout(SOON).unwrap(), "r");
    session.write("src/a.php");
    assert!(session.reports("src/a.php", SOON));
    session.write("vendor/b.php");
    assert!(!session.reports("vendor/b.php", NOT_AT_ALL));
    // A new directory is followed.
    std::fs::create_dir(session.root.join("src").join("new")).unwrap();
    assert!(session.reports("src/new", SOON));
    std::thread::sleep(Duration::from_millis(500));
    session.write("src/new/c.php");
    assert!(session.reports("src/new/c.php", SOON));
    std::fs::remove_file(session.root.join("src").join("a.php")).unwrap();
    assert!(session.reports("src/a.php", SOON));
    session.end();
}

#[test]
fn single_directories_can_be_watched_and_released() {
    let mut session = Session::start("single");
    session.send('+', "vendor");
    std::thread::sleep(Duration::from_millis(500));
    session.write("vendor/a.php");
    assert!(session.reports("vendor/a.php", SOON));
    session.send('-', "vendor");
    std::thread::sleep(Duration::from_millis(500));
    session.write("vendor/b.php");
    assert!(!session.reports("vendor/b.php", NOT_AT_ALL));
    session.end();
}
