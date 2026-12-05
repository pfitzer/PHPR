//! Deleting files and folders of a project. Links and junctions are removed themselves; what
//! they point to is never touched.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::location::WslPath;

/// What happens to something that is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposal {
    /// It can be restored from the recycle bin (trash).
    RecycleBin,
    /// It is gone.
    Permanent,
}

impl Disposal {
    /// What deleting `path` does. A WSL distribution and a network share have no recycle bin.
    #[must_use]
    pub fn of(path: &Path) -> Disposal {
        let share = path
            .to_str()
            .is_some_and(|text| text.starts_with(r"\\") && !text.starts_with(r"\\?\"));
        if WslPath::parse(path).is_some() || (cfg!(windows) && share) {
            Disposal::Permanent
        } else {
            Disposal::RecycleBin
        }
    }
}

/// Why something was not (completely) deleted.
#[derive(Debug, thiserror::Error)]
pub enum DeleteError {
    /// Only what is inside the project can be deleted, not the project itself.
    #[error("'{0}' is not inside the project")]
    Outside(PathBuf),
    /// The file system, the recycle bin or the distribution refused.
    #[error("cannot delete '{path}': {message}")]
    Failed {
        /// What was to be deleted.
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

/// Removes inside the distribution: `rm` never follows links, while the share of Windows can
/// show a Linux link to a folder as the folder itself.
fn delete_in_wsl(wsl: &WslPath) -> Result<(), String> {
    let mut command = Command::new("wsl.exe");
    command
        .args(["-d", wsl.distro(), "--cd", "/", "--exec", "rm", "-rf", "--"])
        .arg(wsl.linux_path())
        .env("WSL_UTF8", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().map_err(|err| err.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(if message.is_empty() {
        format!("rm failed ({})", output.status)
    } else {
        message
    })
}

/// Removes for good. The standard library does not follow links or junctions.
fn delete_permanently(path: &Path) -> io::Result<()> {
    let kind = std::fs::symlink_metadata(path)?.file_type();
    if kind.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        // A file, or a link to a file; a link to a folder is removed as a folder on Windows.
        std::fs::remove_file(path).or_else(|err| std::fs::remove_dir(path).map_err(|_| err))
    }
}

/// Deletes a file or folder of the project at `root`, as [`Disposal::of`] says. Runs programs
/// and may take long: not for the UI thread.
///
/// # Errors
/// If `path` is not inside the project, or deleting fails (part of a folder may be gone then).
pub fn delete(root: &Path, path: &Path) -> Result<Disposal, DeleteError> {
    if !inside(root, path) {
        return Err(DeleteError::Outside(path.to_owned()));
    }
    let failed = |message: String| DeleteError::Failed {
        path: path.to_owned(),
        message,
    };
    // The link itself has to be there, whatever it points to.
    std::fs::symlink_metadata(path).map_err(|err| failed(err.to_string()))?;
    let disposal = Disposal::of(path);
    match (disposal, WslPath::parse(path)) {
        (_, Some(wsl)) => delete_in_wsl(&wsl).map_err(failed)?,
        (Disposal::RecycleBin, None) => {
            trash::delete(path).map_err(|err| failed(err.to_string()))?;
        }
        (Disposal::Permanent, None) => {
            delete_permanently(path).map_err(|err| failed(err.to_string()))?;
        }
    }
    Ok(disposal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_project_and_what_is_outside_cannot_be_deleted() {
        let root = Path::new("/p/project");
        for path in [
            "/p/project",
            "/p",
            "/p/project-other/x",
            "/p/project/../x",
            "/p/project/a/../../x",
            "x",
        ] {
            let result = delete(root, Path::new(path));
            assert!(matches!(result, Err(DeleteError::Outside(_))), "{path}");
        }
        assert!(inside(root, Path::new("/p/project/a/b")));
    }

    #[cfg(windows)]
    #[test]
    fn shares_have_no_recycle_bin() {
        let of = |path: &str| Disposal::of(Path::new(path));
        assert_eq!(of(r"\\wsl.localhost\Ubuntu\home\x"), Disposal::Permanent);
        assert_eq!(of(r"\\server\share\x"), Disposal::Permanent);
        assert_eq!(of(r"C:\code\x"), Disposal::RecycleBin);
    }
}
