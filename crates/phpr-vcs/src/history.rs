//! The history of a file and who wrote which line.

use std::path::Path;

use crate::git::{Environment, GitError, Repository};

/// Commits listed at most for one file.
const HISTORY_LIMIT: &str = "--max-count=1000";

/// A commit that changed a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCommit {
    /// The full id.
    pub id: String,
    /// The first parent, if the commit has one.
    pub parent: Option<String>,
    /// Name of the author.
    pub author: String,
    /// When it was written, in seconds since 1970.
    pub time: i64,
    /// The first line of the message.
    pub subject: String,
    /// The path the file had in this commit (it can differ after a rename).
    pub path: String,
}

/// Who wrote one line, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameLine {
    /// The commit; all zeros for a line that is not committed yet.
    pub commit: String,
    /// Name of the author.
    pub author: String,
    /// When it was written, in seconds since 1970.
    pub time: i64,
    /// The first line of the commit's message.
    pub summary: String,
}

impl BlameLine {
    /// Whether the line is not part of any commit yet.
    #[must_use]
    pub fn is_uncommitted(&self) -> bool {
        self.commit.bytes().all(|b| b == b'0')
    }
}

/// The path of `path` in the repository, written with `/`.
fn relative(repository: &Repository, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(repository.root()).ok()?;
    let parts: Vec<_> = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Reads the output of `git log --name-only` with the format below.
fn parse_history(output: &str) -> Vec<FileCommit> {
    let mut commits = Vec::new();
    let mut lines = output.lines();
    while let Some(line) = lines.next() {
        let Some(header) = line.strip_prefix('\u{1}') else {
            continue;
        };
        let mut fields = header.split('\u{1f}');
        let (Some(id), Some(parents), Some(author), Some(time), Some(subject)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        // The file names follow after an empty line.
        let path = lines
            .by_ref()
            .find(|line| !line.is_empty())
            .unwrap_or_default();
        commits.push(FileCommit {
            id: id.to_owned(),
            parent: parents
                .split(' ')
                .next()
                .filter(|p| !p.is_empty())
                .map(str::to_owned),
            author: author.to_owned(),
            time: time.parse().unwrap_or(0),
            subject: subject.to_owned(),
            path: path.to_owned(),
        });
    }
    commits
}

/// Reads `git blame --line-porcelain`: every line comes with all its facts.
fn parse_blame(output: &str) -> Vec<BlameLine> {
    let mut lines = Vec::new();
    let mut current: Option<BlameLine> = None;
    for line in output.lines() {
        if line.starts_with('\t') {
            lines.extend(current.take());
        } else if let Some(entry) = &mut current {
            if let Some(author) = line.strip_prefix("author ") {
                entry.author = author.to_owned();
            } else if let Some(time) = line.strip_prefix("author-time ") {
                entry.time = time.parse().unwrap_or(0);
            } else if let Some(summary) = line.strip_prefix("summary ") {
                entry.summary = summary.to_owned();
            }
        } else if let Some((commit, _)) = line.split_once(' ')
            && commit.len() >= 40
            && commit.bytes().all(|b| b.is_ascii_hexdigit())
        {
            current = Some(BlameLine {
                commit: commit.to_owned(),
                author: String::new(),
                time: 0,
                summary: String::new(),
            });
        }
    }
    lines
}

impl Repository {
    /// The commits that changed a file, newest first, following renames.
    ///
    /// # Errors
    /// If git fails.
    pub fn file_history(&self, path: &Path) -> Result<Vec<FileCommit>, GitError> {
        let Some(relative) = relative(self, path) else {
            return Ok(Vec::new());
        };
        let output = self.read(&[
            "log",
            "--follow",
            "--name-only",
            HISTORY_LIMIT,
            "--format=%x01%H%x1f%P%x1f%an%x1f%at%x1f%s",
            "--",
            &relative,
        ])?;
        Ok(parse_history(&output))
    }

    /// Who wrote each line of `text`, as the file would be if it held this text. `None` for a
    /// file git does not know.
    ///
    /// # Errors
    /// If git fails.
    pub fn blame(&self, path: &Path, text: &str) -> Result<Option<Vec<BlameLine>>, GitError> {
        let Some(relative) = relative(self, path) else {
            return Ok(None);
        };
        let args = [
            "blame",
            "--line-porcelain",
            "--contents",
            "-",
            "--",
            &relative,
        ];
        let variables = [
            ("LC_ALL", "C"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_OPTIONAL_LOCKS", "0"),
        ];
        match self.run_with_input(&args, &variables, Environment::Plain, text.as_bytes()) {
            Ok(output) => Ok(Some(parse_blame(&String::from_utf8_lossy(&output)))),
            // The file is not in the repository (a new file).
            Err(GitError::Failed { message, .. })
                if message.contains("no such path") || message.contains("fatal: no such ref") =>
            {
                Ok(None)
            }
            Err(err) => Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_history() {
        let output = "\u{1}aaa\u{1f}bbb ccc\u{1f}Ann\u{1f}100\u{1f}Change it\n\nnew name.php\n\
                      \u{1}bbb\u{1f}\u{1f}Bob\u{1f}50\u{1f}Add it\n\nold name.php\n";
        let commits = parse_history(output);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].parent.as_deref(), Some("bbb"));
        assert_eq!((commits[0].author.as_str(), commits[0].time), ("Ann", 100));
        assert_eq!(commits[0].path, "new name.php");
        assert_eq!(commits[1].parent, None);
        assert_eq!(commits[1].path, "old name.php");
    }

    #[test]
    fn reads_the_blame_with_uncommitted_lines() {
        let hash = "a".repeat(40);
        let zero = "0".repeat(40);
        let output = format!(
            "{hash} 1 1 1\nauthor Ann\nauthor-mail <a@x>\nauthor-time 100\nsummary Add\nfilename f\n\tline one\n\
             {zero} 2 2 1\nauthor Not Committed Yet\nauthor-time 200\nsummary Version of f\nfilename f\n\tline two\n"
        );
        let lines = parse_blame(&output);
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].author.as_str(), lines[0].time), ("Ann", 100));
        assert_eq!(lines[0].summary, "Add");
        assert!(!lines[0].is_uncommitted() && lines[1].is_uncommitted());
    }
}
