//! The file and folder choosers of the system, opened in a folder of our choice: the folder of
//! the path in a field, else the project folder, else the home folder. The UI library has no
//! starting folder in its chooser, so the dialog comes from `rfd` (ADR in the PR of #497).

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{App, AppContext as _, Task, Window};

/// Why there is no path although the user did not cancel.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ChooserError {
    /// The system has nothing that shows a chooser.
    #[error("The file chooser could not be opened. Install zenity or xdg-desktop-portal")]
    Missing,
    /// The chooser for a new file failed.
    #[error("The file chooser could not be opened: {0}")]
    Failed(String),
}

/// A chosen path, `None` if the user cancelled.
pub(crate) type Chosen = Result<Option<PathBuf>, ChooserError>;

/// What the chooser lets the user pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pick {
    /// One file.
    File,
    /// One folder.
    Folder,
}

/// The folder a chooser starts in: the folder of `text` (a path of a field, absolute or relative
/// to the project) if it exists, else the project folder, else the home folder.
pub(crate) fn start_folder(text: &str, project: Option<&Path>) -> Option<PathBuf> {
    let text = text.trim();
    if !text.is_empty() {
        let typed = Path::new(text);
        let full = match project {
            Some(project) if typed.is_relative() => project.join(typed),
            _ => typed.to_owned(),
        };
        if full.is_dir() {
            return Some(full);
        }
        if let Some(parent) = full.parent()
            && parent.is_dir()
        {
            return Some(parent.to_owned());
        }
    }
    project
        .filter(|project| project.is_dir())
        .map(Path::to_owned)
        .or_else(home_folder)
}

fn home_folder() -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|home| home.is_dir())
}

/// Whether a chooser can be shown on Linux: by the desktop portal, which D-Bus starts from its
/// service file, or by `zenity`. These are the ways `rfd` tries.
fn has_chooser(data: &[PathBuf], programs: &[PathBuf]) -> bool {
    data.iter().any(|folder| {
        folder
            .join("dbus-1/services/org.freedesktop.portal.Desktop.service")
            .is_file()
    }) || programs
        .iter()
        .any(|folder| folder.join("zenity").is_file())
}

/// The folders of a variable like `PATH`, or of `default` if it is not set.
fn folders(variable: &str, default: &str) -> Vec<PathBuf> {
    let value = std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default.into());
    std::env::split_paths(&value).collect()
}

/// Tells a cancelled chooser from one that could not be shown: `rfd` returns nothing for both.
fn without_path() -> Chosen {
    if cfg!(target_os = "linux") {
        let mut data = folders("XDG_DATA_DIRS", "/usr/local/share:/usr/share");
        data.extend(home_folder().map(|home| home.join(".local/share")));
        if !has_chooser(&data, &folders("PATH", "")) {
            return Err(ChooserError::Missing);
        }
    }
    Ok(None)
}

/// The answer of the chooser for a new file, which comes from the UI library.
pub(crate) fn chosen_new<E: std::fmt::Display, C>(
    answer: Result<Result<Option<PathBuf>, E>, C>,
) -> Chosen {
    match answer {
        Ok(Ok(path)) => Ok(path),
        Ok(Err(err)) => Err(ChooserError::Failed(err.to_string())),
        // The window went away.
        Err(_) => Ok(None),
    }
}

/// Opens the chooser over `window`, starting in `start`. The dialog runs off the UI thread.
pub(crate) fn choose(
    window: &Window,
    cx: &App,
    pick: Pick,
    start: Option<PathBuf>,
) -> Task<Chosen> {
    let mut dialog = rfd::AsyncFileDialog::new().set_parent(window);
    if let Some(start) = start {
        dialog = dialog.set_directory(start);
    }
    cx.background_spawn(async move {
        let handle = match pick {
            Pick::File => dialog.pick_file().await,
            Pick::Folder => dialog.pick_folder().await,
        };
        match handle {
            Some(handle) => Ok(Some(handle.path().to_owned())),
            None => without_path(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chooser_needs_the_portal_or_zenity() {
        let dir = std::env::temp_dir().join(format!("phpr-chooser-{}", std::process::id()));
        let (data, programs) = (dir.join("share"), dir.join("bin"));
        let services = data.join("dbus-1/services");
        std::fs::create_dir_all(&services).unwrap();
        std::fs::create_dir_all(&programs).unwrap();
        let found = || has_chooser(std::slice::from_ref(&data), std::slice::from_ref(&programs));
        assert!(!found());
        std::fs::write(programs.join("zenity"), "").unwrap();
        assert!(found());
        std::fs::remove_file(programs.join("zenity")).unwrap();
        std::fs::write(services.join("org.freedesktop.portal.Desktop.service"), "").unwrap();
        assert!(found());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_failed_chooser_for_a_new_file_is_not_a_cancelled_one() {
        let path = PathBuf::from("a.sql");
        assert_eq!(
            chosen_new::<String, ()>(Ok(Ok(Some(path.clone())))),
            Ok(Some(path))
        );
        assert_eq!(chosen_new::<String, ()>(Ok(Ok(None))), Ok(None));
        assert_eq!(chosen_new::<String, ()>(Err(())), Ok(None));
        assert_eq!(
            chosen_new::<_, ()>(Ok(Err("no portal"))),
            Err(ChooserError::Failed("no portal".to_owned()))
        );
    }

    #[test]
    fn the_start_is_the_folder_of_the_field_else_the_project() {
        let dir = std::env::temp_dir().join(format!("phpr-start-{}", std::process::id()));
        let tools = dir.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        // A file that does not exist yet: the folder it would be in.
        assert_eq!(
            start_folder("tools/composer.phar", Some(&dir)),
            Some(tools.clone())
        );
        assert_eq!(start_folder("tools", Some(&dir)), Some(tools));
        // An empty field or a folder that is not there: the project.
        assert_eq!(start_folder("", Some(&dir)), Some(dir.clone()));
        assert_eq!(start_folder("nope/x", Some(&dir)), Some(dir.clone()));
        // Without a project: the home folder, if there is one.
        assert_eq!(start_folder("", None), home_folder());
        std::fs::remove_dir_all(&dir).ok();
    }
}
