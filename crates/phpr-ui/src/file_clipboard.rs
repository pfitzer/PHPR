//! Cut, copy and paste of files: what the Project view puts on the clipboard and takes from it.
//! The system clipboard carries the paths as a file list on Windows (so that Explorer can paste
//! them, as a copy or a move) and as text elsewhere; a paste also takes files from the file manager.

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{App, ClipboardEntry, ClipboardItem};

/// Files that were cut or copied in the Project view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Copied {
    pub(crate) paths: Vec<PathBuf>,
    /// `Cut`: the files move when pasted.
    pub(crate) cut: bool,
}

impl Copied {
    /// The paths as text, one per line.
    fn text(&self) -> String {
        text_of(&self.paths)
    }
}

fn text_of(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Puts `copied` on the system clipboard.
pub(crate) fn write(cx: &mut App, copied: &Copied) {
    // Not in the tests, which must not touch the clipboard of the machine.
    #[cfg(all(windows, not(test)))]
    {
        match windows::write(&copied.paths, copied.cut, &copied.text()) {
            Ok(()) => return,
            Err(err) => tracing::warn!(%err, "cannot put the files on the clipboard"),
        }
    }
    cx.write_to_clipboard(ClipboardItem::new_string(copied.text()));
}

/// What the system clipboard holds: files from the file manager and its text.
fn read(cx: &App) -> (Vec<PathBuf>, Option<String>) {
    let mut files = Vec::new();
    let mut text = None;
    if let Some(item) = cx.read_from_clipboard() {
        for entry in item.entries() {
            match entry {
                ClipboardEntry::ExternalPaths(paths) => files.extend(paths.paths().iter().cloned()),
                ClipboardEntry::String(string) => text = Some(string.text().to_owned()),
                ClipboardEntry::Image(_) => {}
            }
        }
    }
    (files, text)
}

/// The files a paste means and whether they are moved. What was cut or copied here wins as long as
/// the system clipboard still holds it (that is where the cut mark is); otherwise the files of the
/// clipboard are copied.
fn resolve(
    system_files: &[PathBuf],
    system_text: Option<&str>,
    internal: Option<&Copied>,
) -> Option<Copied> {
    if let Some(internal) = internal {
        let same_files = !system_files.is_empty() && same_set(system_files, &internal.paths);
        let same_text = system_files.is_empty() && system_text == Some(internal.text().as_str());
        if same_files || same_text {
            return Some(internal.clone());
        }
    }
    (!system_files.is_empty()).then(|| Copied {
        paths: system_files.to_vec(),
        cut: false,
    })
}

fn same_set(a: &[PathBuf], b: &[PathBuf]) -> bool {
    a.len() == b.len() && a.iter().all(|path| b.contains(path))
}

/// The files to paste now, if the clipboard holds any.
pub(crate) fn paste_source(cx: &App, internal: Option<&Copied>) -> Option<Copied> {
    let (files, text) = read(cx);
    resolve(&files, text.as_deref(), internal)
}

/// The folder a paste goes into for the selected `path`: itself, or the folder it is in.
pub(crate) fn paste_folder(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        Some(path.to_owned())
    } else {
        path.parent().map(Path::to_owned)
    }
}

#[cfg(windows)]
mod windows {
    //! The file list (`CF_HDROP`) with its drop effect, which Explorer reads to copy or move.

    use std::path::PathBuf;

    use clipboard_win::options::NoClear;
    use clipboard_win::{Clipboard, raw};

    /// `DROPEFFECT_COPY` and `DROPEFFECT_MOVE`.
    const COPY: u32 = 1;
    const MOVE: u32 = 2;

    pub(super) fn write(paths: &[PathBuf], cut: bool, text: &str) -> Result<(), String> {
        let files: Vec<String> = paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let failed = |what: &str, err: clipboard_win::SysResult<()>| {
            err.map_err(|err| format!("{what}: {err}"))
        };
        let _clipboard =
            Clipboard::new_attempts(10).map_err(|err| format!("cannot open it: {err}"))?;
        failed("empty", raw::empty())?;
        failed("files", raw::set_file_list_with(&files, NoClear))?;
        failed("text", raw::set_string_with(text, NoClear))?;
        if let Some(format) = raw::register_format("Preferred DropEffect") {
            let effect = if cut { MOVE } else { COPY };
            failed(
                "drop effect",
                raw::set_without_clear(format.get(), &effect.to_le_bytes()),
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test code")]

    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    fn cut(names: &[&str]) -> Copied {
        Copied {
            paths: paths(names),
            cut: true,
        }
    }

    #[test]
    fn what_was_cut_here_stays_a_cut_while_the_clipboard_holds_it() {
        let internal = cut(&["/p/a.php", "/p/b.php"]);
        // The file list of the clipboard, in any order.
        let resolved = resolve(&paths(&["/p/b.php", "/p/a.php"]), None, Some(&internal));
        assert_eq!(resolved, Some(internal.clone()));
        // Only text, as on systems without a file list.
        let text = "/p/a.php\n/p/b.php";
        assert_eq!(resolve(&[], Some(text), Some(&internal)), Some(internal));
    }

    #[test]
    fn files_from_the_file_manager_are_copied() {
        let internal = cut(&["/p/a.php"]);
        let resolved = resolve(&paths(&["/elsewhere/x.txt"]), None, Some(&internal));
        assert_eq!(
            resolved,
            Some(Copied {
                paths: paths(&["/elsewhere/x.txt"]),
                cut: false,
            })
        );
        assert_eq!(resolve(&paths(&["/elsewhere/x.txt"]), None, None), resolved);
    }

    #[test]
    fn something_else_on_the_clipboard_is_nothing_to_paste() {
        let internal = cut(&["/p/a.php"]);
        assert_eq!(resolve(&[], Some("hello"), Some(&internal)), None);
        assert_eq!(resolve(&[], None, Some(&internal)), None);
        assert_eq!(resolve(&[], Some("/p/a.php"), None), None);
    }

    /// Run by hand: it replaces the content of the system clipboard.
    #[cfg(windows)]
    #[test]
    #[ignore = "overwrites the system clipboard"]
    fn the_file_list_and_the_drop_effect_reach_the_windows_clipboard() {
        use clipboard_win::{Clipboard, formats, raw};

        let files = paths(&[r"C:\Windows\notepad.exe", r"C:\Windows\System32"]);
        for (cut, effect) in [(false, 1_u32), (true, 2)] {
            windows::write(&files, cut, "text of the paths").unwrap();
            let _clipboard = Clipboard::new_attempts(10).unwrap();
            let mut read: Vec<PathBuf> = Vec::new();
            raw::get_file_list_path(&mut read).unwrap();
            assert_eq!(read, files);
            let mut text = String::new();
            clipboard_win::Getter::read_clipboard(&formats::Unicode, &mut text).unwrap();
            assert_eq!(text, "text of the paths");
            let format = raw::register_format("Preferred DropEffect").unwrap();
            let mut bytes = Vec::new();
            raw::get_vec(format.get(), &mut bytes).unwrap();
            assert_eq!(bytes, effect.to_le_bytes());
        }
    }

    #[test]
    fn a_paste_goes_into_the_folder_or_the_folder_of_the_file() {
        let dir = std::env::temp_dir();
        assert_eq!(paste_folder(&dir), Some(dir.clone()));
        let file = dir.join("not-there-for-sure.php");
        assert_eq!(paste_folder(&file), Some(dir));
    }
}
