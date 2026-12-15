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

/// What the log is narrowed to (the filters of the `Log` tab).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogFilter {
    /// Words of the message, or the start of an id.
    pub text: String,
    /// `text` and `user` are regular expressions, else they are taken literally.
    pub regex: bool,
    /// The case of `text` and `user` counts.
    pub case_sensitive: bool,
    /// Only the commits reachable from these (`HEAD`, `refs/heads/main`, `refs/tags/v1`); all
    /// branches and tags if empty.
    pub revisions: Vec<String>,
    /// Name or email of the author.
    pub user: String,
    /// Not older than this day (`2026-01-31`, or what git understands, `2 weeks ago`).
    pub since: String,
    /// Not newer than this day.
    pub until: String,
    /// Only commits that change one of these paths or folders.
    pub paths: Vec<String>,
}

impl LogFilter {
    /// Whether nothing narrows the log.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == LogFilter::default() || self.is_only_default_options()
    }

    fn is_only_default_options(&self) -> bool {
        self.text.trim().is_empty()
            && self.revisions.is_empty()
            && self.user.trim().is_empty()
            && self.since.trim().is_empty()
            && self.until.trim().is_empty()
            && self.paths.is_empty()
    }

    /// Whether the commits found are all the ancestors of some commits, so that the graph of the
    /// history is complete: only the branches are chosen.
    #[must_use]
    pub fn keeps_history_connected(&self) -> bool {
        self.text.trim().is_empty()
            && self.user.trim().is_empty()
            && self.since.trim().is_empty()
            && self.until.trim().is_empty()
            && self.paths.is_empty()
    }
}

/// The arguments of `git log` for a page of the log with this filter.
fn log_args(skip: usize, limit: usize, filter: &LogFilter) -> Vec<String> {
    let mut args: Vec<String> = [
        "log",
        "--date-order",
        "--decorate=short",
        &format!("--skip={skip}"),
        &format!("--max-count={limit}"),
        FORMAT,
    ]
    .map(str::to_owned)
    .to_vec();
    let (text, user) = (filter.text.trim(), filter.user.trim());
    if !text.is_empty() {
        args.push(format!("--grep={text}"));
    }
    if !user.is_empty() {
        args.push(format!("--author={user}"));
    }
    if !text.is_empty() || !user.is_empty() {
        if !filter.case_sensitive {
            args.push("--regexp-ignore-case".to_owned());
        }
        // Both patterns are literal, or both are regular expressions.
        args.push(
            if filter.regex {
                "--extended-regexp"
            } else {
                "--fixed-strings"
            }
            .to_owned(),
        );
    }
    for (option, day) in [("--since", &filter.since), ("--until", &filter.until)] {
        if !day.trim().is_empty() {
            args.push(format!("{option}={}", day.trim()));
        }
    }
    if filter.revisions.is_empty() {
        args.push("--all".to_owned());
    } else {
        args.extend(filter.revisions.iter().cloned());
    }
    if !filter.paths.is_empty() {
        args.push("--".to_owned());
        args.extend(filter.paths.iter().cloned());
    }
    args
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
        let filter = LogFilter {
            text: query.unwrap_or_default().to_owned(),
            ..LogFilter::default()
        };
        self.log_filtered(skip, limit, &filter)
    }

    /// A page of the log, newest first, narrowed by `filter`. A commit named by its id (or the
    /// start of it, four digits or more) comes first on the first page.
    ///
    /// # Errors
    /// If git fails, for example in a repository without commits, or when a regular expression
    /// is not valid.
    pub fn log_filtered(
        &self,
        skip: usize,
        limit: usize,
        filter: &LogFilter,
    ) -> Result<Vec<LogCommit>, GitError> {
        let args = log_args(skip, limit, filter);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut commits = parse_log(&self.read(&args)?);
        let query = filter.text.trim();
        if skip == 0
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

    /// The tags, the newest first.
    ///
    /// # Errors
    /// What git said.
    pub fn tags(&self) -> Result<Vec<String>, GitError> {
        Ok(self
            .read(&["tag", "--list", "--sort=-creatordate"])?
            .lines()
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// The names of the authors in all branches, those with the most commits first.
    ///
    /// # Errors
    /// What git said.
    pub fn authors(&self) -> Result<Vec<String>, GitError> {
        Ok(self
            .read(&["shortlog", "--summary", "--numbered", "--all"])?
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(_, name)| name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .collect())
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

    fn args(filter: &LogFilter) -> Vec<String> {
        log_args(30, 300, filter)
    }

    #[test]
    fn without_a_filter_all_branches_are_listed() {
        let args = args(&LogFilter::default());
        assert!(args.contains(&"--all".to_owned()));
        assert!(args.contains(&"--skip=30".to_owned()));
        assert!(!args.iter().any(|a| a.starts_with("--grep")));
        assert!(!args.contains(&"--".to_owned()));
    }

    #[test]
    fn the_text_is_literal_and_ignores_case_unless_told_otherwise() {
        let literal = args(&LogFilter {
            text: "fix (a)".to_owned(),
            ..LogFilter::default()
        });
        assert!(literal.contains(&"--grep=fix (a)".to_owned()));
        assert!(literal.contains(&"--fixed-strings".to_owned()));
        assert!(literal.contains(&"--regexp-ignore-case".to_owned()));
        let regex = args(&LogFilter {
            text: "fix|bug".to_owned(),
            regex: true,
            case_sensitive: true,
            ..LogFilter::default()
        });
        assert!(regex.contains(&"--extended-regexp".to_owned()));
        assert!(!regex.contains(&"--regexp-ignore-case".to_owned()));
        assert!(!regex.contains(&"--fixed-strings".to_owned()));
    }

    #[test]
    fn user_dates_branches_and_paths_become_options_and_a_path_list() {
        let filter = LogFilter {
            user: "A.B (x)".to_owned(),
            since: "2026-01-01".to_owned(),
            until: " 2026-02-01 ".to_owned(),
            revisions: vec!["refs/heads/main".to_owned(), "refs/tags/v1".to_owned()],
            paths: vec!["src/a.php".to_owned(), "docs".to_owned()],
            ..LogFilter::default()
        };
        let args = args(&filter);
        // Literal as typed (`--fixed-strings` is in the arguments too).
        assert!(args.contains(&"--author=A.B (x)".to_owned()), "{args:?}");
        assert!(args.contains(&"--fixed-strings".to_owned()));
        assert!(args.contains(&"--since=2026-01-01".to_owned()));
        assert!(args.contains(&"--until=2026-02-01".to_owned()));
        assert!(!args.contains(&"--all".to_owned()));
        let tail: Vec<&str> = args
            .iter()
            .rev()
            .take(5)
            .rev()
            .map(String::as_str)
            .collect();
        assert_eq!(
            tail,
            ["refs/heads/main", "refs/tags/v1", "--", "src/a.php", "docs"]
        );
    }

    #[test]
    fn only_the_branches_keep_the_history_connected() {
        let mut filter = LogFilter::default();
        assert!(filter.is_empty() && filter.keeps_history_connected());
        filter.revisions = vec!["HEAD".to_owned()];
        assert!(!filter.is_empty() && filter.keeps_history_connected());
        filter.user = "ann".to_owned();
        assert!(!filter.keeps_history_connected());
    }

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
