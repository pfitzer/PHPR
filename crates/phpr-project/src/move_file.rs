//! Renaming and moving files and folders of a project. Nothing that exists is overwritten, and
//! nothing leaves the project.

use std::path::{Component, Path, PathBuf};

/// Why something was not renamed or moved.
#[derive(Debug, thiserror::Error)]
pub enum MoveError {
    /// Only what is inside the project can be renamed or moved, not the project itself.
    #[error("'{0}' is not inside the project")]
    Outside(PathBuf),
    /// The new name cannot be a file name.
    #[error("{0}")]
    InvalidName(String),
    /// The target is taken; it is never replaced.
    #[error("A file named '{0}' already exists")]
    Exists(String),
    /// The folder to move into is missing or is a file.
    #[error("'{0}' is not a folder")]
    NotAFolder(PathBuf),
    /// A folder cannot go into itself.
    #[error("A folder cannot be moved into itself")]
    IntoItself,
    /// The file system refused.
    #[error("cannot move '{path}': {message}")]
    Failed {
        /// What was to be moved.
        path: PathBuf,
        /// Why not.
        message: String,
    },
}

/// Whether `path` lies strictly inside `root`, without `..` that could lead out again.
fn inside(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|rest| {
        rest.components().next().is_some()
            && rest
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
    })
}

/// Checks that `name` can be the name of one file or folder.
///
/// # Errors
/// [`MoveError::InvalidName`] with the reason.
pub fn check_name(name: &str) -> Result<(), MoveError> {
    let invalid = |reason: String| Err(MoveError::InvalidName(reason));
    if name.trim().is_empty() {
        return invalid("The name cannot be empty".to_owned());
    }
    if name.contains(['/', '\\']) {
        return invalid("The name cannot contain a path separator".to_owned());
    }
    if name == "." || name == ".." || name.contains('\0') {
        return invalid(format!("'{name}' is not a valid file name"));
    }
    let windows_invalid =
        name.contains(['<', '>', ':', '"', '|', '?', '*']) || name.ends_with(['.', ' ']);
    if cfg!(windows) && windows_invalid {
        return invalid(format!("'{name}' is not a valid file name"));
    }
    Ok(())
}

/// Whether something is at `path`, also a link that leads nowhere.
fn taken(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn do_move(from: &Path, to: &Path) -> Result<(), MoveError> {
    std::fs::rename(from, to).map_err(|err| MoveError::Failed {
        path: from.to_owned(),
        message: err.to_string(),
    })
}

/// Gives the file or folder at `path` another name in the same folder, and returns the new path.
/// A change of letter case alone is allowed (`a.php` to `A.php`).
///
/// # Errors
/// If `path` is not inside the project at `root`, the name is invalid or taken, or the file system
/// refuses.
pub fn rename(root: &Path, path: &Path, new_name: &str) -> Result<PathBuf, MoveError> {
    if !inside(root, path) {
        return Err(MoveError::Outside(path.to_owned()));
    }
    check_name(new_name)?;
    let parent = path
        .parent()
        .ok_or_else(|| MoveError::Outside(path.to_owned()))?;
    let target = parent.join(new_name);
    if target == path {
        return Ok(target);
    }
    let only_case = target
        .file_name()
        .zip(path.file_name())
        .is_some_and(|(new, old)| {
            new.to_string_lossy().to_lowercase() == old.to_string_lossy().to_lowercase()
        });
    // On a file system that ignores case the old name is the new one; that is not "taken".
    if taken(&target) && !only_case {
        return Err(MoveError::Exists(new_name.to_owned()));
    }
    do_move(path, &target)?;
    Ok(target)
}

/// Moves the file or folder at `path` into `folder`, keeping its name, and returns the new path.
///
/// # Errors
/// If `path` or `folder` is not inside the project at `root`, `folder` is not a folder or is
/// `path` itself or below it, a file of that name is in `folder`, or the file system refuses.
pub fn move_into(root: &Path, path: &Path, folder: &Path) -> Result<PathBuf, MoveError> {
    if !inside(root, path) {
        return Err(MoveError::Outside(path.to_owned()));
    }
    if folder != root && !inside(root, folder) {
        return Err(MoveError::Outside(folder.to_owned()));
    }
    if !folder.is_dir() {
        return Err(MoveError::NotAFolder(folder.to_owned()));
    }
    if folder.starts_with(path) {
        return Err(MoveError::IntoItself);
    }
    let name = path
        .file_name()
        .ok_or_else(|| MoveError::Outside(path.to_owned()))?;
    let target = folder.join(name);
    if target == path {
        return Ok(target);
    }
    if taken(&target) {
        return Err(MoveError::Exists(name.to_string_lossy().into_owned()));
    }
    do_move(path, &target)?;
    Ok(target)
}

/// The path `old` has after `from` was moved to `to`, if it was `from` or below it.
#[must_use]
pub fn moved_path(old: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    old.strip_prefix(from).ok().map(|rest| {
        if rest.as_os_str().is_empty() {
            to.to_owned()
        } else {
            to.join(rest)
        }
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test code")]

    use super::*;

    fn project(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("phpr-move-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src/sub")).unwrap();
        std::fs::write(root.join("a.php"), "a").unwrap();
        std::fs::write(root.join("b.php"), "b").unwrap();
        std::fs::write(root.join("src/c.php"), "c").unwrap();
        root
    }

    #[test]
    fn a_file_is_renamed_in_its_folder() {
        let root = project("rename");
        let new = rename(&root, &root.join("a.php"), "z.php").unwrap();
        assert_eq!(new, root.join("z.php"));
        assert!(!root.join("a.php").exists() && new.is_file());
        // A folder with its content.
        let folder = rename(&root, &root.join("src"), "lib").unwrap();
        assert!(folder.join("c.php").is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_existing_target_is_never_replaced() {
        let root = project("exists");
        let result = rename(&root, &root.join("a.php"), "b.php");
        assert!(matches!(result, Err(MoveError::Exists(name)) if name == "b.php"));
        assert_eq!(std::fs::read_to_string(root.join("b.php")).unwrap(), "b");
        assert_eq!(std::fs::read_to_string(root.join("a.php")).unwrap(), "a");
        let result = move_into(&root, &root.join("src/c.php"), &root);
        assert!(result.is_ok());
        std::fs::write(root.join("src/c.php"), "other").unwrap();
        let result = move_into(&root, &root.join("src/c.php"), &root);
        assert!(matches!(result, Err(MoveError::Exists(_))));
        assert_eq!(std::fs::read_to_string(root.join("c.php")).unwrap(), "c");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_that_cannot_be_file_names_are_refused() {
        for name in ["", "  ", "a/b", "a\\b", ".", "..", "x\0y"] {
            assert!(
                matches!(check_name(name), Err(MoveError::InvalidName(_))),
                "{name:?}"
            );
        }
        assert!(check_name("my file.php").is_ok());
        assert!(check_name(".gitignore").is_ok());
        let root = project("invalid");
        assert!(rename(&root, &root.join("a.php"), "../x.php").is_err());
        assert!(root.join("a.php").is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_same_name_changes_nothing_and_a_change_of_case_is_allowed() {
        let root = project("case");
        assert_eq!(
            rename(&root, &root.join("a.php"), "a.php").unwrap(),
            root.join("a.php")
        );
        let new = rename(&root, &root.join("a.php"), "A.php").unwrap();
        assert_eq!(new, root.join("A.php"));
        let names: Vec<String> = std::fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.contains(&"A.php".to_owned()), "{names:?}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_moves_into_a_folder_and_a_folder_not_into_itself() {
        let root = project("move");
        let new = move_into(&root, &root.join("a.php"), &root.join("src/sub")).unwrap();
        assert_eq!(new, root.join("src/sub/a.php"));
        assert!(new.is_file() && !root.join("a.php").exists());
        let result = move_into(&root, &root.join("src"), &root.join("src/sub"));
        assert!(matches!(result, Err(MoveError::IntoItself)));
        let result = move_into(&root, &root.join("src"), &root.join("src"));
        assert!(matches!(result, Err(MoveError::IntoItself)));
        let result = move_into(&root, &root.join("b.php"), &root.join("a-missing"));
        assert!(matches!(result, Err(MoveError::NotAFolder(_))));
        let result = move_into(&root, &root.join("b.php"), &root.join("src/c.php"));
        assert!(matches!(result, Err(MoveError::NotAFolder(_))));
        // Moving to where it is changes nothing.
        assert_eq!(
            move_into(&root, &root.join("b.php"), &root).unwrap(),
            root.join("b.php")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_project_and_what_is_outside_stay_where_they_are() {
        let root = project("outside");
        let outside = root.parent().unwrap().to_owned();
        assert!(matches!(
            rename(&root, &root, "x"),
            Err(MoveError::Outside(_))
        ));
        assert!(matches!(
            move_into(&root, &root.join("a.php"), &outside),
            Err(MoveError::Outside(_))
        ));
        assert!(matches!(
            move_into(&root, &outside.join("x"), &root),
            Err(MoveError::Outside(_))
        ));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn paths_below_a_moved_folder_follow_it() {
        let (from, to) = (Path::new("/p/src"), Path::new("/p/lib"));
        assert_eq!(
            moved_path(Path::new("/p/src/a/b.php"), from, to),
            Some(PathBuf::from("/p/lib/a/b.php"))
        );
        assert_eq!(moved_path(from, from, to), Some(to.to_owned()));
        assert_eq!(moved_path(Path::new("/p/src2/a.php"), from, to), None);
    }
}
