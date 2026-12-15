//! PHPR's side of the watcher inside a WSL distribution: installs the helper, runs it with
//! `wsl.exe` and translates its paths. Everything slow happens on its own threads.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use crate::location::WslPath;
use crate::wsl_install::{Program, hidden, install};

/// The file name of the helper next to the PHPR executable.
pub const HELPER_BINARY_NAME: &str = "phpr-wsl-watch-linux-x86_64";

/// A change reported by the helper, or the confirmation that a tree is watched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Report {
    Ready,
    Changed(PathBuf),
    /// No more directories can be watched.
    LimitReached,
}

/// What to tell the helper.
#[derive(Debug)]
pub(crate) enum Watch<'a> {
    Directory(&'a Path),
    Tree(&'a Path),
    Forget(&'a Path),
}

/// A running helper. Dropping it closes its input, which ends it.
pub(crate) struct Helper {
    commands: Sender<Vec<u8>>,
    project: WslPath,
}

/// The helper next to the running executable.
fn binary() -> Option<PathBuf> {
    Some(
        std::env::current_exe()
            .ok()?
            .parent()?
            .join(HELPER_BINARY_NAME),
    )
}

fn parse(record: &[u8], project: &WslPath) -> Option<Report> {
    match record.split_first()? {
        (b'r', _) => Some(Report::Ready),
        (b'l', _) => Some(Report::LimitReached),
        (b'c', path) => project
            .to_windows(std::str::from_utf8(path).ok()?)
            .map(Report::Changed),
        _ => None,
    }
}

impl Helper {
    /// Starts the helper for the distribution of `project`; its reports go to `reports`. Returns
    /// at once: installing and starting happen on a thread, and `reports` is dropped if that
    /// fails. `None` if the helper was not shipped.
    pub(crate) fn start(project: &WslPath, reports: Sender<Report>) -> Option<Helper> {
        let binary = binary()?;
        if !binary.is_file() {
            tracing::warn!(
                helper = %binary.display(),
                "no file watcher for WSL; build it with scripts/backend.sh linux"
            );
            return None;
        }
        let (commands, queue) = channel::<Vec<u8>>();
        let at = project.clone();
        thread::Builder::new()
            .name("phpr-wsl-watch".to_owned())
            .spawn(move || run(&binary, &at, &queue, reports))
            .ok()?;
        Some(Helper {
            commands,
            project: project.clone(),
        })
    }

    /// Sends a command. Paths outside the distribution are ignored.
    pub(crate) fn send(&self, watch: &Watch<'_>) {
        let (verb, path) = match *watch {
            Watch::Directory(path) => (b'+', path),
            Watch::Tree(path) => (b'*', path),
            Watch::Forget(path) => (b'-', path),
        };
        if let Some(linux) = self.project.to_linux(path) {
            let mut record = vec![verb];
            record.extend_from_slice(linux.as_bytes());
            record.push(0);
            // The thread has ended if the helper could not run; that was logged.
            let _ = self.commands.send(record);
        }
    }
}

fn run(binary: &Path, project: &WslPath, queue: &Receiver<Vec<u8>>, reports: Sender<Report>) {
    let distro = project.distro();
    let program = Program {
        folder: "watch",
        name: "phpr-wsl-watch",
    };
    let installed = match install(distro, &program, binary, None) {
        Ok(path) => path,
        Err(err) => {
            tracing::warn!(%err, "no file watcher in the distribution");
            return;
        }
    };
    let mut command = Command::new("wsl.exe");
    command
        .args(["-d", distro, "--exec", &installed])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hidden(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            tracing::warn!(%err, "cannot start the file watcher in the distribution");
            return;
        }
    };
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return;
    };
    let at = project.clone();
    let reader = thread::Builder::new()
        .name("phpr-wsl-watch-read".to_owned())
        .spawn(move || {
            for record in BufReader::new(output).split(0).map_while(Result::ok) {
                if let Some(report) = parse(&record, &at)
                    && reports.send(report).is_err()
                {
                    break;
                }
            }
        });
    tracing::info!(distro, "watching files inside the distribution");
    // Ends when the owner is dropped.
    for record in queue {
        if input
            .write_all(&record)
            .and_then(|()| input.flush())
            .is_err()
        {
            tracing::warn!(distro, "the file watcher in the distribution ended");
            break;
        }
    }
    // The end of its input stops the helper.
    drop(input);
    if let Err(err) = child.wait() {
        tracing::debug!(%err, "cannot wait for the file watcher");
    }
    if let Ok(reader) = reader
        && reader.join().is_err()
    {
        tracing::warn!("the reader of the file watcher panicked");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_come_back_as_windows_paths() {
        let project = WslPath::parse(Path::new("//wsl.localhost/Ubuntu/home/u")).unwrap();
        assert_eq!(parse(b"r", &project), Some(Report::Ready));
        assert_eq!(parse(b"l", &project), Some(Report::LimitReached));
        assert_eq!(
            parse(b"c/home/u/a.php", &project),
            project.to_windows("/home/u/a.php").map(Report::Changed)
        );
        assert_eq!(parse(b"crelative", &project), None);
        assert_eq!(parse(b"x", &project), None);
        assert_eq!(parse(b"", &project), None);
    }
}
