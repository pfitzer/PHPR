//! The status of a work tree, read from `git status --porcelain=v2 --branch -z`.

/// What happened to a file in the index or in the work tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Nothing.
    Unchanged,
    /// Content or mode changed.
    Modified,
    /// The type changed (file, link, submodule).
    TypeChanged,
    /// Added.
    Added,
    /// Deleted.
    Deleted,
    /// Renamed.
    Renamed,
    /// Copied.
    Copied,
    /// Part of a conflict.
    Unmerged,
}

impl Change {
    fn from_code(code: char) -> Option<Change> {
        Some(match code {
            '.' => Change::Unchanged,
            'M' => Change::Modified,
            'T' => Change::TypeChanged,
            'A' => Change::Added,
            'D' => Change::Deleted,
            'R' => Change::Renamed,
            'C' => Change::Copied,
            'U' => Change::Unmerged,
            _ => return None,
        })
    }
}

/// The kind of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A tracked file with changes.
    Tracked,
    /// A conflict.
    Conflict,
    /// A file git does not track.
    Untracked,
}

/// One file that differs from the last commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The path from the root of the repository, with `/`.
    pub path: String,
    /// The former path of a renamed or copied file.
    pub original: Option<String>,
    /// The kind.
    pub kind: EntryKind,
    /// The change that is staged.
    pub staged: Change,
    /// The change in the work tree that is not staged.
    pub unstaged: Change,
}

/// The checked out branch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Branch {
    /// Its name; `None` with a detached head.
    pub name: Option<String>,
    /// The commit; `None` before the first one.
    pub commit: Option<String>,
    /// The branch it tracks.
    pub upstream: Option<String>,
    /// Commits not in the upstream.
    pub ahead: u32,
    /// Commits of the upstream that are missing.
    pub behind: u32,
}

/// The status of a repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// The branch.
    pub branch: Branch,
    /// The changed, conflicting and untracked files.
    pub entries: Vec<Entry>,
}

/// The two change letters and the path of a record with `fields` space separated fields, of
/// which the path is the last and may contain spaces.
fn record(rest: &str, fields: usize) -> Option<(Change, Change, &str)> {
    let mut parts = rest.splitn(fields, ' ');
    let mut codes = parts.next()?.chars();
    let staged = Change::from_code(codes.next()?)?;
    let unstaged = Change::from_code(codes.next()?)?;
    let path = parts.nth(fields - 2)?;
    Some((staged, unstaged, path))
}

impl Status {
    /// Reads the output. `Err` holds the first record that is not understood.
    pub(crate) fn parse(output: &str) -> Result<Status, String> {
        let mut status = Status::default();
        let mut records = output.split('\0').filter(|r| !r.is_empty());
        while let Some(line) = records.next() {
            let unknown = || line.to_owned();
            let (kind, rest) = line.split_once(' ').ok_or_else(unknown)?;
            let entry = match kind {
                "#" => {
                    status.branch.read_header(rest);
                    continue;
                }
                "1" => record(rest, 8).map(|(s, u, path)| (EntryKind::Tracked, s, u, path, None)),
                // The former path follows as a record of its own.
                "2" => record(rest, 9)
                    .map(|(s, u, path)| (EntryKind::Tracked, s, u, path, records.next())),
                "u" => record(rest, 10).map(|(s, u, path)| (EntryKind::Conflict, s, u, path, None)),
                "?" => Some((
                    EntryKind::Untracked,
                    Change::Unchanged,
                    Change::Added,
                    rest,
                    None,
                )),
                // Ignored files, if somebody asks for them.
                "!" => continue,
                _ => None,
            };
            let (kind, staged, unstaged, path, original) = entry.ok_or_else(unknown)?;
            status.entries.push(Entry {
                path: path.to_owned(),
                original: original.map(str::to_owned),
                kind,
                staged,
                unstaged,
            });
        }
        Ok(status)
    }
}

impl Branch {
    fn read_header(&mut self, header: &str) {
        let Some((key, value)) = header.split_once(' ') else {
            return;
        };
        match key {
            "branch.oid" => {
                self.commit = (value != "(initial)").then(|| value.to_owned());
            }
            "branch.head" => {
                self.name = (value != "(detached)").then(|| value.to_owned());
            }
            "branch.upstream" => self.upstream = Some(value.to_owned()),
            "branch.ab" => {
                for part in value.split(' ') {
                    if let Some(ahead) = part.strip_prefix('+') {
                        self.ahead = ahead.parse().unwrap_or(0);
                    } else if let Some(behind) = part.strip_prefix('-') {
                        self.behind = behind.parse().unwrap_or(0);
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_all_kinds_of_records() {
        let output = [
            "# branch.oid 1234",
            "# branch.head main",
            "# branch.upstream origin/main",
            "# branch.ab +2 -1",
            "1 .M N... 100644 100644 100644 aaa bbb src/with space.php",
            "2 R. N... 100644 100644 100644 aaa bbb R100 new name.php",
            "old name.php",
            "u UU N... 100644 100644 100644 100644 aaa bbb ccc conflict.php",
            "? not tracked.txt",
            "",
        ]
        .join("\0");
        let status = Status::parse(&output).unwrap_or_default();
        let branch = &status.branch;
        assert_eq!(branch.name.as_deref(), Some("main"));
        assert_eq!(branch.upstream.as_deref(), Some("origin/main"));
        assert_eq!((branch.ahead, branch.behind), (2, 1));
        let files: Vec<_> = status
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.kind, e.staged, e.unstaged))
            .collect();
        use Change::{Added, Modified, Renamed, Unchanged, Unmerged};
        use EntryKind::{Conflict, Tracked, Untracked};
        assert_eq!(
            files,
            [
                ("src/with space.php", Tracked, Unchanged, Modified),
                ("new name.php", Tracked, Renamed, Unchanged),
                ("conflict.php", Conflict, Unmerged, Unmerged),
                ("not tracked.txt", Untracked, Unchanged, Added),
            ]
        );
        assert_eq!(status.entries[1].original.as_deref(), Some("old name.php"));
    }

    #[test]
    fn a_new_repository_with_a_detached_head() {
        let output = "# branch.oid (initial)\0# branch.head (detached)\0";
        let status = Status::parse(output).unwrap_or_default();
        assert_eq!(status.branch, Branch::default());
        assert_eq!(Status::parse("9 what\0"), Err("9 what".to_owned()));
    }
}
