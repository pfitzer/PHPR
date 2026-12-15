//! Committing parts of files: the commit is made from a temporary index that holds the chosen
//! content, so the real index (what the user staged) and the work tree stay as they are.

use crate::git::{CommitFile, Environment, GitError, Repository};

/// The content of a tracked file as it is to be committed, when that is less than its work tree
/// version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitPart {
    /// The path from the root of the repository.
    pub path: String,
    /// The text to commit.
    pub text: String,
}

/// The name of the temporary index, below the git directory.
const TEMPORARY_INDEX: &str = "phpr-partial-index";

impl Repository {
    /// Commits `files` with their work tree content and the `parts` with the text given, in one
    /// commit. Hooks run (they see the temporary index). Nothing that is staged otherwise goes
    /// into the commit. Afterwards the index of the committed paths equals the new commit; the
    /// rest of the work tree changes of a part stay as changes.
    ///
    /// # Errors
    /// What git or a hook said; nothing is committed then. During a merge parts are refused, as
    /// git commits a merge as a whole.
    pub fn commit_with_parts(
        &self,
        files: &[CommitFile],
        parts: &[CommitPart],
        message: &str,
    ) -> Result<(), GitError> {
        if parts.is_empty() {
            return self.commit(files, message, false);
        }
        if self.is_merging() {
            return Err(self.refuse("Parts of a file cannot be committed during a merge"));
        }
        let index = self
            .read(&["rev-parse", "--git-path", TEMPORARY_INDEX])?
            .trim()
            .to_owned();
        let variables = [
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_INDEX_FILE", index.as_str()),
        ];
        let result = self.commit_from_index(files, parts, message, &variables);
        // Best effort: the file is inside the git directory and overwritten the next time.
        let _ = std::fs::remove_file(self.root().join(&index));
        let paths: Vec<&str> = files
            .iter()
            .flat_map(|file| std::iter::once(&file.path).chain(&file.original))
            .chain(parts.iter().map(|part| &part.path))
            .map(String::as_str)
            .collect();
        if result.is_ok() {
            // The real index follows the commit for the paths it contains.
            self.run_with_input(
                &[
                    "reset",
                    "-q",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ],
                &[("GIT_TERMINAL_PROMPT", "0")],
                Environment::Shell,
                &pathspecs(&paths),
            )?;
        }
        result
    }

    fn commit_from_index(
        &self,
        files: &[CommitFile],
        parts: &[CommitPart],
        message: &str,
        variables: &[(&str, &str)],
    ) -> Result<(), GitError> {
        let run = |args: &[&str], input: &[u8]| {
            self.run_with_input(args, variables, Environment::Shell, input)
        };
        run(&["read-tree", "HEAD"], &[])?;
        // The content of the parts goes into the temporary index with the mode of the file.
        let mut entries = Vec::new();
        for part in parts {
            let hash = String::from_utf8_lossy(&run(
                &["hash-object", "-w", "--stdin"],
                part.text.as_bytes(),
            )?)
            .trim()
            .to_owned();
            let listing = self.read(&["ls-tree", "-z", "HEAD", "--", &literal(&part.path)])?;
            let mode = listing
                .split(' ')
                .next()
                .filter(|mode| !mode.is_empty())
                .ok_or_else(|| {
                    self.refuse(&format!(
                        "{} is not in the last commit, so only all of it can be committed",
                        part.path
                    ))
                })?;
            entries.extend_from_slice(format!("{mode} {hash}\t{}\0", part.path).as_bytes());
        }
        run(&["update-index", "-z", "--index-info"], &entries)?;
        let whole: Vec<&str> = files
            .iter()
            .flat_map(|file| std::iter::once(&file.path).chain(&file.original))
            .map(String::as_str)
            .collect();
        if !whole.is_empty() {
            run(
                &["add", "-A", "--pathspec-from-file=-", "--pathspec-file-nul"],
                &pathspecs(&whole),
            )?;
        }
        run(&["commit", "-m", message], &[]).map(|_| ())
    }
}

/// A path that is a file, not a pattern.
fn literal(path: &str) -> String {
    format!(":(literal){path}")
}

/// Pathspecs for `--pathspec-from-file`, separated by NUL.
fn pathspecs(paths: &[&str]) -> Vec<u8> {
    paths
        .iter()
        .flat_map(|path| format!(":(literal){path}\0").into_bytes())
        .collect()
}
