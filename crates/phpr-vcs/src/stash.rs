//! Stashes: listing, creating, applying, popping, dropping and clearing them.

use crate::git::{GitError, Repository};

/// A stash of this repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stash {
    /// Its name, `stash@{0}` for the newest.
    pub name: String,
    /// The branch the changes were stashed on; empty if git did not say.
    pub branch: String,
    /// The message: the one given when stashing, else git's `abc1234 subject of the commit`.
    pub message: String,
    /// When it was made, in seconds since 1970.
    pub time: i64,
}

/// What `git stash show` says about one file of a stash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashFile {
    /// `A`, `M`, `D`, `R`, ...
    pub status: char,
    /// The path, `/`-separated.
    pub path: String,
}

/// How a stash is taken back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unstash {
    /// Drop the stash when it is applied (`Pop stash`).
    pub pop: bool,
    /// Restore the index as well as the work tree (`Reinstate index`).
    pub reinstate_index: bool,
    /// Check the stash out as a new branch of this name (`As new branch`); the stash is dropped.
    pub branch: Option<String>,
}

/// `%gd`, `%gs` and `%ct` of `git stash list`, split by the unit separator.
const LIST_FORMAT: &str = "--format=%gd%x1f%gs%x1f%ct";

/// Reads the output of `git stash list` with [`LIST_FORMAT`].
fn parse_list(output: &str) -> Vec<Stash> {
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\u{1f}');
            let (name, subject, time) = (fields.next()?, fields.next()?, fields.next()?);
            // `WIP on main: abc1234 subject` or `On main: the message`.
            let rest = subject
                .strip_prefix("WIP on ")
                .or_else(|| subject.strip_prefix("On "));
            let (branch, message) = match rest.and_then(|rest| rest.split_once(": ")) {
                Some((branch, tail)) if subject.starts_with("On ") => (branch, tail),
                Some((branch, _)) => (branch, subject),
                None => ("", subject),
            };
            Some(Stash {
                name: name.to_owned(),
                branch: branch.to_owned(),
                message: message.to_owned(),
                time: time.trim().parse().unwrap_or(0),
            })
        })
        .collect()
}

/// Reads the output of `git stash show --name-status -z`.
fn parse_files(output: &str) -> Vec<StashFile> {
    let mut parts = output.split('\0').filter(|part| !part.is_empty());
    let mut files = Vec::new();
    while let Some(status) = parts.next() {
        let Some(letter) = status.chars().next() else {
            continue;
        };
        // A rename or copy has the old name first; the new one is what is shown.
        let path = if matches!(letter, 'R' | 'C') {
            parts.next();
            parts.next()
        } else {
            parts.next()
        };
        if let Some(path) = path {
            files.push(StashFile {
                status: letter,
                path: path.to_owned(),
            });
        }
    }
    files
}

impl Repository {
    /// The stashes, newest first.
    ///
    /// # Errors
    /// What git said.
    pub fn stashes(&self) -> Result<Vec<Stash>, GitError> {
        self.read(&["stash", "list", LIST_FORMAT])
            .map(|output| parse_list(&output))
    }

    /// The files of a stash (tracked changes only).
    ///
    /// # Errors
    /// What git said, or that the name is not a stash.
    pub fn stash_files(&self, name: &str) -> Result<Vec<StashFile>, GitError> {
        self.check_stash_name(name)?;
        self.read(&["stash", "show", "--name-status", "-z", name])
            .map(|output| parse_files(&output))
    }

    /// Stashes the local changes (`Git | Stash...`); `message` may be empty.
    ///
    /// # Errors
    /// What git said, or that there was nothing to stash.
    pub fn stash(
        &self,
        message: &str,
        include_untracked: bool,
        keep_index: bool,
    ) -> Result<(), GitError> {
        let before = self.stashes()?.len();
        let mut args = vec!["stash", "push"];
        if include_untracked {
            args.push("--include-untracked");
        }
        if keep_index {
            args.push("--keep-index");
        }
        let message = message.trim();
        if !message.is_empty() {
            args.extend(["--message", message]);
        }
        self.change(&args)?;
        // Without changes git succeeds and says so, but makes no stash.
        if self.stashes()?.len() == before {
            return Err(self.refuse("No local changes to save"));
        }
        Ok(())
    }

    /// Takes a stash back.
    ///
    /// # Errors
    /// What git said; after conflicts the stash is kept.
    pub fn unstash(&self, name: &str, how: &Unstash) -> Result<(), GitError> {
        self.check_stash_name(name)?;
        if let Some(branch) = how
            .branch
            .as_deref()
            .map(str::trim)
            .filter(|b| !b.is_empty())
        {
            return self.change(&["stash", "branch", branch, name]);
        }
        let mut args = vec!["stash", if how.pop { "pop" } else { "apply" }];
        if how.reinstate_index {
            args.push("--index");
        }
        args.push(name);
        self.change(&args)
    }

    /// Deletes a stash.
    ///
    /// # Errors
    /// What git said.
    pub fn drop_stash(&self, name: &str) -> Result<(), GitError> {
        self.check_stash_name(name)?;
        self.change(&["stash", "drop", name])
    }

    /// Deletes all stashes.
    ///
    /// # Errors
    /// What git said.
    pub fn clear_stashes(&self) -> Result<(), GitError> {
        self.change(&["stash", "clear"])
    }

    /// Only `stash@{n}` is taken as a stash name, so that no option or other revision gets in.
    fn check_stash_name(&self, name: &str) -> Result<(), GitError> {
        let valid = name
            .strip_prefix("stash@{")
            .and_then(|rest| rest.strip_suffix('}'))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if valid {
            Ok(())
        } else {
            Err(self.refuse(&format!("{name} is not a stash")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list_of_stashes() {
        let output = "stash@{0}\u{1f}On main: my message: with colon\u{1f}1700000100\n\
                      stash@{1}\u{1f}WIP on feature/x: abc1234 Subject here\u{1f}1700000000\n\
                      stash@{2}\u{1f}custom\u{1f}5\n";
        let stashes = parse_list(output);
        assert_eq!(stashes.len(), 3);
        assert_eq!(
            (stashes[0].branch.as_str(), stashes[0].message.as_str()),
            ("main", "my message: with colon")
        );
        assert_eq!(stashes[0].time, 1_700_000_100);
        assert_eq!(
            (stashes[1].branch.as_str(), stashes[1].message.as_str()),
            ("feature/x", "WIP on feature/x: abc1234 Subject here")
        );
        assert_eq!(
            (stashes[2].branch.as_str(), stashes[2].message.as_str()),
            ("", "custom")
        );
        assert!(parse_list("").is_empty());
    }

    #[test]
    fn reads_the_files_of_a_stash() {
        let files = parse_files("M\0src/a.php\0A\0b.php\0R100\0old.php\0new.php\0D\0c.php\0");
        let shown: Vec<(char, &str)> = files.iter().map(|f| (f.status, f.path.as_str())).collect();
        assert_eq!(
            shown,
            [
                ('M', "src/a.php"),
                ('A', "b.php"),
                ('R', "new.php"),
                ('D', "c.php")
            ]
        );
    }
}
