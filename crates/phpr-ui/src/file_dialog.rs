//! The file and folder choosers of the system, opened in a folder of our choice: the folder of
//! the path in a field, else the project folder, else the home folder. The UI library has no
//! starting folder in its chooser, so the dialog comes from `rfd` (ADR in the PR of #497).

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{App, AppContext as _, Task, Window};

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

/// Opens the chooser over `window`, starting in `start`; resolves to the path, `None` if the
/// user cancelled. The dialog runs off the UI thread.
pub(crate) fn choose(
    window: &Window,
    cx: &App,
    pick: Pick,
    start: Option<PathBuf>,
) -> Task<Option<PathBuf>> {
    let mut dialog = rfd::AsyncFileDialog::new().set_parent(window);
    if let Some(start) = start {
        dialog = dialog.set_directory(start);
    }
    cx.background_spawn(async move {
        let handle = match pick {
            Pick::File => dialog.pick_file().await,
            Pick::Folder => dialog.pick_folder().await,
        };
        handle.map(|handle| handle.path().to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
