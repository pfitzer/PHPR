//! `.worktreeinclude`: files a new worktree takes over from the one it is created from.
//!
//! The file lists patterns in `.gitignore` syntax, one per line. Git leaves ignored files such as
//! `.env` out of a new worktree, so this is how a project says which of them belong in it.

use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use ignore::gitignore::GitignoreBuilder;

/// The name of the file in the top folder of the repository.
pub const WORKTREE_INCLUDE: &str = ".worktreeinclude";

/// What [`copy_worktree_include`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IncludeReport {
    /// How many files were copied.
    pub copied: usize,
    /// Files that could not be copied, relative to the source folder.
    pub failed: Vec<PathBuf>,
}

/// Copies the files that `<source>/.worktreeinclude` lists from `source` into `target`, keeping
/// their relative paths. A file that already exists in `target` stays as it is (git put it there,
/// or the user did). Links are not followed and the `.git` folder is never read.
///
/// Without a `.worktreeinclude` nothing happens. A file that cannot be copied is reported in
/// [`IncludeReport::failed`]; the others are still copied.
///
/// # Errors
/// If the `.worktreeinclude` exists but cannot be read.
pub fn copy_worktree_include(source: &Path, target: &Path) -> std::io::Result<IncludeReport> {
    let list = source.join(WORKTREE_INCLUDE);
    let text = match std::fs::read_to_string(&list) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(IncludeReport::default());
        }
        Err(err) => return Err(err),
    };
    let mut builder = GitignoreBuilder::new(source);
    for line in text.lines() {
        // A line that is not a valid pattern is skipped, as git does.
        if builder.add_line(None, line).is_err() {
            tracing::warn!(line, "invalid pattern in .worktreeinclude");
        }
    }
    let Ok(patterns) = builder.build() else {
        return Ok(IncludeReport::default());
    };
    let mut report = IncludeReport::default();
    let walk = WalkBuilder::new(source)
        .standard_filters(false)
        .follow_links(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();
    for entry in walk.flatten() {
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let Ok(relative) = entry.path().strip_prefix(source) else {
            continue;
        };
        if relative == Path::new(WORKTREE_INCLUDE)
            || !patterns
                .matched_path_or_any_parents(relative, false)
                .is_ignore()
        {
            continue;
        }
        let destination = target.join(relative);
        if destination.exists() {
            continue;
        }
        let copied = destination
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::copy(entry.path(), &destination).map(|_| ()));
        match copied {
            Ok(()) => report.copied += 1,
            Err(err) => {
                tracing::warn!(%err, file = %relative.display(), "copying into the worktree failed");
                report.failed.push(relative.to_owned());
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path =
                std::env::temp_dir().join(format!("phpr-include-{name}-{}", std::process::id()));
            std::fs::remove_dir_all(&path).ok();
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        fn write(&self, relative: &str, text: &str) {
            let path = self.0.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn copies_the_listed_files_and_nothing_else() {
        let source = Folder::new("src");
        let target = Folder::new("dst");
        source.write(
            ".worktreeinclude",
            "# local setup\n.env\n.idea/\n*.local.php\n!keep.local.php\n",
        );
        source.write(".env", "SECRET=1");
        source.write(".idea/workspace.xml", "<x/>");
        source.write("config/app.local.php", "<?php");
        source.write("keep.local.php", "<?php");
        source.write("src/index.php", "<?php");
        source.write(".git/config", "[core]");

        let report = copy_worktree_include(&source.0, &target.0).unwrap();

        assert_eq!(
            report,
            IncludeReport {
                copied: 3,
                failed: vec![]
            }
        );
        assert_eq!(
            std::fs::read_to_string(target.0.join(".env")).unwrap(),
            "SECRET=1"
        );
        assert!(target.0.join(".idea/workspace.xml").exists());
        assert!(target.0.join("config/app.local.php").exists());
        assert!(!target.0.join("keep.local.php").exists());
        assert!(!target.0.join("src/index.php").exists());
        assert!(!target.0.join(".git").exists());
        assert!(!target.0.join(WORKTREE_INCLUDE).exists());
    }

    #[test]
    fn an_existing_file_is_not_overwritten() {
        let source = Folder::new("keep-src");
        let target = Folder::new("keep-dst");
        source.write(".worktreeinclude", ".env\n");
        source.write(".env", "new");
        target.write(".env", "old");

        let report = copy_worktree_include(&source.0, &target.0).unwrap();

        assert_eq!(report.copied, 0);
        assert_eq!(
            std::fs::read_to_string(target.0.join(".env")).unwrap(),
            "old"
        );
    }

    #[test]
    fn without_the_file_nothing_is_copied() {
        let source = Folder::new("none-src");
        let target = Folder::new("none-dst");
        source.write(".env", "x");

        assert_eq!(
            copy_worktree_include(&source.0, &target.0).unwrap(),
            IncludeReport::default()
        );
        assert!(!target.0.join(".env").exists());
    }
}
