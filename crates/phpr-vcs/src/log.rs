//! The commits of the repository for the `Log` tab, in pages.

use crate::git::{GitError, Repository};

/// What a name next to a commit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefKind {
    /// A local branch.
    Branch,
    /// A branch of a remote.
    Remote,
    /// A tag.
    Tag,
}

/// A branch or tag that points at a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitRef {
    /// The short name (`main`, `origin/main`, `v1.0`).
    pub name: String,
    /// What it is.
    pub kind: RefKind,
    /// The checked out branch, or `HEAD` itself when detached.
    pub head: bool,
}

/// One commit of the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogCommit {
    /// The full id.
    pub id: String,
    /// The ids of the parents; the first one is the line of the branch.
    pub parents: Vec<String>,
    /// Name of the author.
    pub author: String,
    /// When it was written, in seconds since 1970.
    pub time: i64,
    /// The first line of the message.
    pub subject: String,
    /// Branches and tags pointing here.
    pub refs: Vec<CommitRef>,
}

/// The format of one commit: fields separated by `0x1f`, commits started by `0x01`.
const FORMAT: &str = "--format=%x01%H%x1f%P%x1f%an%x1f%at%x1f%D%x1f%s";

/// Reads what `FORMAT` produced.
fn parse_log(output: &str) -> Vec<LogCommit> {
    output
        .split('\u{1}')
        .filter(|record| !record.trim().is_empty())
        .filter_map(|record| {
            let mut fields = record.trim_end().split('\u{1f}');
            let id = fields.next()?.trim().to_owned();
            let parents = fields
                .next()?
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            let author = fields.next()?.to_owned();
            let time = fields.next()?.parse().ok()?;
            let decoration = fields.next()?;
            let subject = fields.next().unwrap_or_default().to_owned();
            (!id.is_empty()).then_some(LogCommit {
                id,
                parents,
                author,
                time,
                subject,
                refs: parse_refs(decoration),
            })
        })
        .collect()
}

/// `HEAD -> main, origin/main, tag: v1` as the decoration (`%D`) of a commit.
fn parse_refs(decoration: &str) -> Vec<CommitRef> {
    let mut refs = Vec::new();
    for part in decoration
        .split(", ")
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        if let Some(branch) = part.strip_prefix("HEAD -> ") {
            refs.push(CommitRef {
                name: branch.to_owned(),
                kind: RefKind::Branch,
                head: true,
            });
        } else if part == "HEAD" {
            refs.push(CommitRef {
                name: "HEAD".to_owned(),
                kind: RefKind::Branch,
                head: true,
            });
        } else if let Some(tag) = part.strip_prefix("tag: ") {
            refs.push(CommitRef {
                name: tag.to_owned(),
                kind: RefKind::Tag,
                head: false,
            });
        } else {
            // A remote branch has the remote's name in front; git does not say which is which.
            let kind = if part.contains('/') {
                RefKind::Remote
            } else {
                RefKind::Branch
            };
            refs.push(CommitRef {
                name: part.to_owned(),
                kind,
                head: false,
            });
        }
    }
    refs
}

impl Repository {
    /// A page of the log of all branches, newest first. With `query` only commits whose message
    /// contains it (ignoring case) or whose id starts with it.
    ///
    /// # Errors
    /// If git fails, for example in a repository without commits.
    pub fn log(
        &self,
        skip: usize,
        limit: usize,
        query: Option<&str>,
    ) -> Result<Vec<LogCommit>, GitError> {
        let (skip, limit) = (format!("--skip={skip}"), format!("--max-count={limit}"));
        let mut args = vec![
            "log",
            "--all",
            "--date-order",
            "--decorate=short",
            &skip,
            &limit,
            FORMAT,
        ];
        let query = query.map(str::trim).filter(|q| !q.is_empty());
        let grep = query.map(|q| format!("--grep={q}"));
        if let Some(grep) = &grep {
            args.extend([grep.as_str(), "--regexp-ignore-case", "--fixed-strings"]);
        }
        let mut commits = parse_log(&self.read(&args)?);
        // A commit named by its id (or the start of it) comes first, on the first page.
        if skip == "--skip=0"
            && let Some(query) = query
            && query.len() >= 4
            && query.chars().all(|c| c.is_ascii_hexdigit())
            && let Ok(output) = self.read(&["log", "-n", "1", "--decorate=short", FORMAT, query])
        {
            for found in parse_log(&output).into_iter().rev() {
                if !commits.iter().any(|c| c.id == found.id) {
                    commits.insert(0, found);
                }
            }
        }
        Ok(commits)
    }

    /// One commit by id, with its branches and tags.
    ///
    /// # Errors
    /// If git fails or the id is unknown.
    pub fn log_commit(&self, id: &str) -> Result<Option<LogCommit>, GitError> {
        let output = self.read(&["log", "-n", "1", "--decorate=short", FORMAT, id])?;
        Ok(parse_log(&output).into_iter().next())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_commits_with_parents_and_refs() {
        let output = "\u{1}aaa\u{1f}bbb ccc\u{1f}Ann\u{1f}100\u{1f}HEAD -> main, origin/main, tag: v1\u{1f}Merge it\n\u{1}bbb\u{1f}\u{1f}Bob\u{1f}50\u{1f}\u{1f}First, and more\n";
        let commits = parse_log(output);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].parents, ["bbb", "ccc"]);
        assert_eq!(commits[0].subject, "Merge it");
        let refs: Vec<_> = commits[0]
            .refs
            .iter()
            .map(|r| (r.name.as_str(), r.kind, r.head))
            .collect();
        assert_eq!(
            refs,
            [
                ("main", RefKind::Branch, true),
                ("origin/main", RefKind::Remote, false),
                ("v1", RefKind::Tag, false)
            ]
        );
        assert!(commits[1].parents.is_empty());
        assert_eq!(commits[1].subject, "First, and more");
    }
}
