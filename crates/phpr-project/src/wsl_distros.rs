//! The WSL distributions a project can live in, and the folders of a file system a project can
//! be picked from (the *New Project* dialog, ADR 0003).

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::wsl_install::{hidden, run, text};
use crate::{DirEntry, EntryKind, ProjectError, Vfs, WslPath};

/// Docker Desktop's own distributions have no code to open.
const DOCKER_PREFIX: &str = "docker-desktop";

/// The distribution names in the output of `wsl.exe --list --running --quiet`. Without a running
/// distribution `wsl.exe` prints a sentence instead; a name has no white space, so it is skipped.
#[must_use]
pub fn parse_distributions(output: &[u8]) -> Vec<String> {
    text(output)
        .lines()
        .map(|line| line.trim_matches(['\u{feff}', ' ', '\r', '\0']))
        .filter(|name| {
            !name.is_empty()
                && !name.starts_with(DOCKER_PREFIX)
                && !name.contains(char::is_whitespace)
        })
        .map(str::to_owned)
        .collect()
}

/// The running WSL distributions; empty where there is no WSL.
#[must_use]
pub fn running_distributions() -> Vec<String> {
    let mut command = Command::new("wsl.exe");
    command.args(["--list", "--running", "--quiet"]);
    hidden(&mut command);
    match command.output() {
        Ok(output) if output.status.success() => parse_distributions(&output.stdout),
        Ok(output) => {
            tracing::debug!(status = %output.status, "wsl.exe could not list the distributions");
            Vec::new()
        }
        Err(err) => {
            tracing::debug!(%err, "wsl.exe could not be run");
            Vec::new()
        }
    }
}

/// The root of the file system of a distribution, as Windows reads it.
#[must_use]
pub fn distribution_root(distro: &str) -> Option<PathBuf> {
    WslPath::parse(Path::new(&format!(r"\\wsl.localhost\{distro}")))?.to_windows("/")
}

/// The home folder of the user of a distribution, as Windows reads it; the root when it cannot
/// be found.
#[must_use]
pub fn distribution_home(distro: &str) -> Option<PathBuf> {
    let root = WslPath::parse(Path::new(&format!(r"\\wsl.localhost\{distro}")))?;
    let home = run(distro, &["printenv", "HOME"], &[])
        .ok()
        .map(|home| home.trim().to_owned())
        .filter(|home| home.starts_with('/'));
    match home {
        Some(home) => root.to_windows(&home),
        None => root.to_windows("/"),
    }
}

/// The parent of a folder to browse; `None` at the root of a drive or of a distribution.
#[must_use]
pub fn parent_folder(folder: &Path) -> Option<PathBuf> {
    if let Some(wsl) = WslPath::parse(folder) {
        let linux = wsl.linux_path();
        if linux == "/" {
            return None;
        }
        let parent = linux
            .rfind('/')
            .map_or("/", |at| if at == 0 { "/" } else { &linux[..at] });
        return wsl.to_windows(parent);
    }
    folder.parent().map(Path::to_path_buf)
}

/// The folders in `folder`, sorted by name without regard to case.
///
/// # Errors
/// Returns an error if the folder cannot be read.
pub fn list_folders(vfs: &dyn Vfs, folder: &Path) -> Result<Vec<DirEntry>, ProjectError> {
    let mut folders: Vec<DirEntry> = vfs
        .read_dir(folder)?
        .into_iter()
        .filter(|entry| entry.kind == EntryKind::Directory)
        .collect();
    folders.sort_by_cached_key(|entry| entry.name.to_lowercase());
    Ok(folders)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OsFs;

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn distributions_are_read_from_the_utf16_output() {
        let output = utf16("\u{feff}Ubuntu-24.04\r\ndocker-desktop\r\nDebian\r\n");
        assert_eq!(parse_distributions(&output), ["Ubuntu-24.04", "Debian"]);
    }

    #[test]
    fn the_message_without_a_running_distribution_is_no_name() {
        let output = utf16("There are no running distributions.\r\n");
        assert!(parse_distributions(&output).is_empty());
        assert!(parse_distributions(b"").is_empty());
    }

    #[test]
    fn the_root_and_parents_of_a_distribution_are_shares() {
        assert_eq!(
            distribution_root("Debian"),
            Some(PathBuf::from(r"\\wsl.localhost\Debian"))
        );
        let at =
            |path: &str| parent_folder(Path::new(path)).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(
            at(r"\\wsl.localhost\Debian\home\me").as_deref(),
            Some(r"\\wsl.localhost\Debian\home")
        );
        assert_eq!(
            at(r"\\wsl.localhost\Debian\home").as_deref(),
            Some(r"\\wsl.localhost\Debian")
        );
        assert_eq!(at(r"\\wsl.localhost\Debian"), None);
    }

    #[test]
    fn the_parent_of_a_local_folder_is_its_directory() {
        let folder = std::env::temp_dir().join("phpr-parent").join("child");
        assert_eq!(
            parent_folder(&folder),
            folder.parent().map(Path::to_path_buf)
        );
    }

    #[test]
    fn only_folders_are_listed_sorted_without_regard_to_case() {
        let base = std::env::temp_dir().join(format!("phpr-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for name in ["beta", "Alpha", "gamma"] {
            std::fs::create_dir_all(base.join(name)).unwrap();
        }
        std::fs::write(base.join("file.txt"), "x").unwrap();
        let names: Vec<String> = list_folders(&OsFs, &base)
            .unwrap()
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, ["Alpha", "beta", "gamma"]);
        assert!(list_folders(&OsFs, &base.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
