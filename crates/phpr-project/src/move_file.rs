//! Renaming, moving and copying files and folders of a project. Nothing that exists is
//! overwritten, and nothing is written outside the project.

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

/// Whether the folder lists an entry under exactly the file name of `target`. A file system that
/// ignores case lists only the name a file was created with.
fn listed(folder: &Path, target: &Path) -> bool {
    let Some(name) = target.file_name() else {
        return false;
    };
    std::fs::read_dir(folder)
        .is_ok_and(|entries| entries.flatten().any(|entry| entry.file_name() == name))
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
    // On a file system that ignores case the old name is the new one; that is not "taken". On a
    // case-sensitive one a sibling that is listed under exactly the new name is another file.
    if taken(&target) && !(only_case && !listed(parent, &target)) {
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

/// How a file or folder goes into another folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    /// The original stays.
    Copy,
    /// The original is gone afterwards.
    Move,
}

/// Copies `from` to `to`, folders with everything in them. A link to a file is copied as the file;
/// a link to a folder is refused, so that nothing outside is copied by accident.
fn copy_tree(from: &Path, to: &Path) -> Result<(), MoveError> {
    let failed = |path: &Path, message: String| MoveError::Failed {
        path: path.to_owned(),
        message,
    };
    let meta = std::fs::symlink_metadata(from).map_err(|err| failed(from, err.to_string()))?;
    let is_folder = if meta.file_type().is_symlink() {
        std::fs::metadata(from).is_ok_and(|target| target.is_dir())
    } else {
        meta.is_dir()
    };
    if is_folder && meta.file_type().is_symlink() {
        return Err(failed(from, "a link to a folder is not copied".to_owned()));
    }
    if !is_folder {
        return std::fs::copy(from, to)
            .map(|_| ())
            .map_err(|err| failed(from, err.to_string()));
    }
    std::fs::create_dir(to).map_err(|err| failed(to, err.to_string()))?;
    let entries = std::fs::read_dir(from).map_err(|err| failed(from, err.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|err| failed(from, err.to_string()))?;
        copy_tree(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

/// Copies or moves `source` into `folder` of the project at `root` under `name`, and returns the new
/// path. A copy may come from outside the project (from the file manager); a move may not. If
/// something fails halfway, what was copied so far is removed again.
///
/// # Errors
/// If `folder` is not inside the project or not a folder, `source` is missing, a move is of
/// something outside the project, the folder is `source` or below it, the name is invalid or taken,
/// or the file system refuses.
pub fn transfer(
    root: &Path,
    source: &Path,
    folder: &Path,
    name: &str,
    mode: Transfer,
) -> Result<PathBuf, MoveError> {
    check_name(name)?;
    if folder != root && !inside(root, folder) {
        return Err(MoveError::Outside(folder.to_owned()));
    }
    if !folder.is_dir() {
        return Err(MoveError::NotAFolder(folder.to_owned()));
    }
    if mode == Transfer::Move && !inside(root, source) {
        return Err(MoveError::Outside(source.to_owned()));
    }
    if std::fs::symlink_metadata(source).is_err() {
        return Err(MoveError::Failed {
            path: source.to_owned(),
            message: "it does not exist any more".to_owned(),
        });
    }
    if folder.starts_with(source) {
        return Err(MoveError::IntoItself);
    }
    let target = folder.join(name);
    if taken(&target) {
        return Err(MoveError::Exists(name.to_owned()));
    }
    match mode {
        Transfer::Move => do_move(source, &target)?,
        Transfer::Copy => {
            if let Err(err) = copy_tree(source, &target) {
                // Only what this call made: the target did not exist.
                let _ = std::fs::remove_dir_all(&target).or_else(|_| std::fs::remove_file(&target));
                return Err(err);
            }
        }
    }
    Ok(target)
}

/// A free name for a copy of `name` in `folder`: `name` itself if it is free, else `a copy.php`,
/// `a copy 2.php` and so on.
#[must_use]
pub fn free_name(folder: &Path, name: &str) -> String {
    if !taken(&folder.join(name)) {
        return name.to_owned();
    }
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    (1..)
        .map(|n| {
            if n == 1 {
                format!("{stem} copy{extension}")
            } else {
                format!("{stem} copy {n}{extension}")
            }
        })
        .find(|candidate| !taken(&folder.join(candidate)))
        .unwrap_or_else(|| name.to_owned())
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
    fn a_case_only_rename_never_replaces_a_sibling_of_that_name() {
        let root = project("case-sibling");
        std::fs::write(root.join("A.php"), "upper").unwrap();
        if root.join("a.php").metadata().unwrap().len() != 1 {
            // The file system ignores case: `A.php` was the same file as `a.php`.
            std::fs::remove_dir_all(root).unwrap();
            return;
        }
        let result = rename(&root, &root.join("A.php"), "a.php");
        assert!(matches!(result, Err(MoveError::Exists(name)) if name == "a.php"));
        assert_eq!(std::fs::read_to_string(root.join("a.php")).unwrap(), "a");
        assert_eq!(
            std::fs::read_to_string(root.join("A.php")).unwrap(),
            "upper"
        );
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
    fn a_file_or_a_folder_is_copied_and_the_original_stays() {
        let root = project("copy");
        std::fs::write(root.join("src/sub/deep.php"), "deep").unwrap();
        let file = transfer(
            &root,
            &root.join("a.php"),
            &root.join("src"),
            "a.php",
            Transfer::Copy,
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "a");
        assert!(root.join("a.php").is_file());
        let folder = transfer(&root, &root.join("src"), &root, "lib", Transfer::Copy).unwrap();
        assert_eq!(
            std::fs::read_to_string(folder.join("sub/deep.php")).unwrap(),
            "deep"
        );
        assert!(root.join("src/sub/deep.php").is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_copy_never_replaces_and_cannot_go_into_itself_or_out_of_the_project() {
        let root = project("copy-rules");
        let busy = transfer(&root, &root.join("a.php"), &root, "b.php", Transfer::Copy);
        assert!(matches!(busy, Err(MoveError::Exists(_))));
        assert_eq!(std::fs::read_to_string(root.join("b.php")).unwrap(), "b");
        let inside_itself = transfer(
            &root,
            &root.join("src"),
            &root.join("src/sub"),
            "x",
            Transfer::Copy,
        );
        assert!(matches!(inside_itself, Err(MoveError::IntoItself)));
        let outside = root.parent().unwrap().to_owned();
        let out = transfer(
            &root,
            &root.join("a.php"),
            &outside,
            "a.php",
            Transfer::Copy,
        );
        assert!(matches!(out, Err(MoveError::Outside(_))));
        let bad_name = transfer(&root, &root.join("a.php"), &root, "x/y", Transfer::Copy);
        assert!(matches!(bad_name, Err(MoveError::InvalidName(_))));
        let missing = transfer(&root, &root.join("nope"), &root, "n", Transfer::Copy);
        assert!(matches!(missing, Err(MoveError::Failed { .. })));
        assert!(!root.join("n").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn something_from_outside_can_be_copied_in_but_not_moved() {
        let root = project("outside-copy");
        let other = project("outside-source");
        let copied = transfer(
            &root,
            &other.join("a.php"),
            &root,
            "from-outside.php",
            Transfer::Copy,
        )
        .unwrap();
        assert!(copied.is_file() && other.join("a.php").is_file());
        let moved = transfer(&root, &other.join("a.php"), &root, "x.php", Transfer::Move);
        assert!(matches!(moved, Err(MoveError::Outside(_))));
        assert!(other.join("a.php").is_file());
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(other).unwrap();
    }

    #[test]
    fn a_move_under_another_name_works() {
        let root = project("move-as");
        let new = transfer(
            &root,
            &root.join("a.php"),
            &root.join("src"),
            "moved.php",
            Transfer::Move,
        )
        .unwrap();
        assert_eq!(new, root.join("src/moved.php"));
        assert!(!root.join("a.php").exists() && new.is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_free_name_is_the_name_or_a_numbered_copy() {
        let root = project("free-name");
        assert_eq!(free_name(&root, "new.php"), "new.php");
        assert_eq!(free_name(&root, "a.php"), "a copy.php");
        std::fs::write(root.join("a copy.php"), "").unwrap();
        assert_eq!(free_name(&root, "a.php"), "a copy 2.php");
        std::fs::create_dir(root.join("lib")).unwrap();
        assert_eq!(free_name(&root, "lib"), "lib copy");
        std::fs::write(root.join(".env"), "").unwrap();
        assert_eq!(free_name(&root, ".env"), ".env copy");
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
