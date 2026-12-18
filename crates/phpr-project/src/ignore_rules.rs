//! `.gitignore` rules for the directories of a project.

use std::path::{Path, PathBuf};

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

use crate::Vfs;

/// The ignore files that apply to the entries of one directory: those of the directory and of its
/// ancestors up to the project root, deepest last.
#[derive(Debug, Clone, Default)]
pub struct IgnoreRules {
    layers: Vec<Gitignore>,
}

impl IgnoreRules {
    /// Rules without any ignore file.
    pub fn none() -> IgnoreRules {
        IgnoreRules::default()
    }

    /// The rules for the entries of `dir`: `parent` extended by the `.gitignore` of `dir`. The
    /// project root also reads `.git/info/exclude`.
    pub fn for_directory(
        parent: &IgnoreRules,
        dir: &Path,
        is_root: bool,
        vfs: &dyn Vfs,
    ) -> IgnoreRules {
        let mut layers = parent.layers.clone();
        // Later lines win, and git ranks `.gitignore` above `.git/info/exclude`.
        let mut candidates: Vec<PathBuf> = Vec::new();
        if is_root {
            candidates.push(dir.join(".git").join("info").join("exclude"));
        }
        candidates.push(dir.join(".gitignore"));
        let mut builder = GitignoreBuilder::new(dir);
        let mut any = false;
        for file in candidates {
            if let Some(text) = vfs.read_to_string(&file) {
                for line in text.lines() {
                    if builder.add_line(Some(file.clone()), line).is_ok() {
                        any = true;
                    }
                }
            }
        }
        if any {
            match builder.build() {
                Ok(layer) => layers.push(layer),
                Err(err) => tracing::warn!(%err, dir = %dir.display(), "invalid ignore rules"),
            }
        }
        IgnoreRules { layers }
    }

    /// Whether an entry of the directory is ignored. The deepest ignore file with an opinion wins,
    /// so a nested `!pattern` can re-include what a parent file ignored.
    pub fn is_ignored(&self, path: &Path, is_dir: bool) -> bool {
        for layer in self.layers.iter().rev() {
            match layer.matched(path, is_dir) {
                Match::Ignore(_) => return true,
                Match::Whitelist(_) => return false,
                Match::None => {}
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test code")]

    use super::*;
    use crate::vfs::OsFs;

    #[test]
    fn gitignore_wins_over_info_exclude() {
        let root = std::env::temp_dir().join(format!("phpr-ignore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".git/info")).unwrap();
        std::fs::write(
            root.join(".git/info/exclude"),
            "x.log
y.log
",
        )
        .unwrap();
        std::fs::write(
            root.join(".gitignore"),
            "!x.log
z.log
",
        )
        .unwrap();
        let rules = IgnoreRules::for_directory(&IgnoreRules::none(), &root, true, &OsFs);
        assert!(!rules.is_ignored(&root.join("x.log"), false));
        assert!(rules.is_ignored(&root.join("y.log"), false));
        assert!(rules.is_ignored(&root.join("z.log"), false));
        std::fs::remove_dir_all(root).unwrap();
    }
}
