//! Linux desktop integration: the application ID and `Tools | Create Desktop Entry`.
//!
//! The desktop matches a window to its desktop entry by the application ID (the Wayland `app_id`,
//! the X11 `WM_CLASS`), which therefore is also the name of the entry and of its icon.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The action that creates the desktop entry.
pub(crate) const ACTION: &str = "CreateDesktopEntry";

/// Whether this platform has freedesktop.org desktop entries (Linux and the BSDs, as in PhpStorm).
pub(crate) const SUPPORTED: bool = cfg!(all(unix, not(target_os = "macos")));

/// The application ID of PHPR (reverse DNS, as the freedesktop.org specifications recommend).
pub(crate) const APP_ID: &str = "io.github.pfitzer.PHPR";

/// The application icon (scalable).
pub(crate) const ICON_SVG: &[u8] = include_bytes!("../assets/icons/io.github.pfitzer.PHPR.svg");

/// The name the desktop shows for PHPR.
const NAME: &str = "PHPR";

/// Shown when the entry was written; PhpStorm's `desktop.entry.success` text.
pub(crate) const SUCCESS_MESSAGE: &str = "Desktop entry created. You may now exit PHPR and start it from \
     the system menu. If a new menu entry is not shown, restart your login session.";

/// Why the desktop entry could not be created.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DesktopEntryError {
    /// Neither `XDG_DATA_HOME` nor `HOME` names a directory.
    #[error("cannot find the user data directory (neither XDG_DATA_HOME nor HOME is set)")]
    NoDataDirectory,
    /// The path of the running program is unknown.
    #[error("cannot find the PHPR launcher: {0}")]
    NoLauncher(#[source] std::io::Error),
    /// A file could not be written.
    #[error("cannot write {}: {source}", path.display())]
    Write {
        /// The file or directory.
        path: PathBuf,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
}

/// The files that [`install`] wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Installed {
    /// The `.desktop` file.
    pub entry: PathBuf,
    /// The icon.
    pub icon: PathBuf,
}

/// The per-user data directory: `$XDG_DATA_HOME` if it is an absolute path, else
/// `~/.local/share` (XDG Base Directory Specification). `env` reads an environment variable.
pub(crate) fn data_home(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let non_empty = |name: &str| {
        env(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    non_empty("XDG_DATA_HOME")
        .filter(|dir| dir.is_absolute())
        .or_else(|| non_empty("HOME").map(|home| home.join(".local").join("share")))
}

/// The text of the desktop entry that starts `exec` (with an optional file or folder to open).
pub(crate) fn entry_text(exec: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Version=1.0\n\
         Type=Application\n\
         Name={NAME}\n\
         GenericName=PHP IDE\n\
         Comment=Develop PHP applications\n\
         Icon={APP_ID}\n\
         Exec={exec} %f\n\
         Categories=Development;IDE;\n\
         Terminal=false\n\
         StartupWMClass={APP_ID}\n\
         StartupNotify=true\n"
    )
}

/// `path` as the program of an `Exec` key: quoted if needed, with the escapes of the Desktop
/// Entry Specification (quoting rules first, then the general string escapes).
pub(crate) fn exec_program(path: &Path) -> String {
    let text = path.to_string_lossy();
    const RESERVED: &[char] = &[
        ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(',
        ')', '`',
    ];
    let quoted = if text.contains(RESERVED) {
        let mut out = String::from("\"");
        for c in text.chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
        out
    } else {
        text.into_owned()
    };
    // A literal percent sign is doubled; then the string escapes of every value apply.
    quoted.replace('%', "%%").replace('\\', "\\\\")
}

/// Writes the desktop entry for the program `exe` and the icon below `data_home`
/// (`applications/` and `icons/hicolor/scalable/apps/`), replacing earlier ones.
///
/// # Errors
/// Returns an error if a directory or file cannot be written.
pub(crate) fn install(data_home: &Path, exe: &Path) -> Result<Installed, DesktopEntryError> {
    let icon = data_home
        .join("icons")
        .join("hicolor")
        .join("scalable")
        .join("apps")
        .join(format!("{APP_ID}.svg"));
    let entry = data_home
        .join("applications")
        .join(format!("{APP_ID}.desktop"));
    // The icon first: the desktop shows the entry as soon as it appears.
    write(&icon, ICON_SVG)?;
    write(&entry, entry_text(&exec_program(exe)).as_bytes())?;
    Ok(Installed { entry, icon })
}

/// Creates the desktop entry of the running program for the current user.
///
/// # Errors
/// As [`install`], and if the data directory or the program cannot be found.
pub(crate) fn install_for_current_user() -> Result<Installed, DesktopEntryError> {
    let data_home =
        data_home(|name| std::env::var_os(name)).ok_or(DesktopEntryError::NoDataDirectory)?;
    let exe = std::env::current_exe().map_err(DesktopEntryError::NoLauncher)?;
    install(
        &data_home,
        &launcher(std::env::var_os("APPIMAGE").as_deref(), exe),
    )
}

/// The program the entry starts: inside an AppImage (which names its file in `APPIMAGE`) that file,
/// since the running program lies in a mount that is gone when the AppImage ends.
pub(crate) fn launcher(appimage: Option<&std::ffi::OsStr>, exe: PathBuf) -> PathBuf {
    appimage
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or(exe)
}

fn write(path: &Path, contents: &[u8]) -> Result<(), DesktopEntryError> {
    let error = |source| DesktopEntryError::Write {
        path: path.to_owned(),
        source,
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(error)?;
    }
    std::fs::write(path, contents).map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(*value))
        }
    }

    #[test]
    fn the_app_id_is_a_valid_reverse_dns_name() {
        let parts: Vec<&str> = APP_ID.split('.').collect();
        assert!(parts.len() >= 3);
        for part in parts {
            assert!(!part.is_empty() && !part.starts_with(|c: char| c.is_ascii_digit()));
            assert!(part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        }
    }

    #[test]
    fn inside_an_appimage_the_entry_starts_the_appimage() {
        let exe = std::env::temp_dir().join("mount").join("phpr");
        let image = std::env::temp_dir().join("PHPR.AppImage");
        assert_eq!(launcher(Some(image.as_os_str()), exe.clone()), image);
        // Not in one, or an unusable value: the running program.
        assert_eq!(launcher(None, exe.clone()), exe);
        assert_eq!(
            launcher(Some("relative.AppImage".as_ref()), exe.clone()),
            exe
        );
        assert_eq!(launcher(Some("".as_ref()), exe.clone()), exe);
    }

    #[test]
    fn the_icon_is_scalable_vector_graphics() {
        let text = std::str::from_utf8(ICON_SVG).expect("utf-8");
        assert!(text.contains("<svg") && text.contains("viewBox=\"0 0 128 128\""));
    }

    #[test]
    fn data_home_follows_the_xdg_base_directory_specification() {
        // Absolute on every platform (`/data` is not absolute on Windows).
        let data = std::env::temp_dir().join("data");
        let home = std::env::temp_dir().join("home");
        let env_with = |xdg: OsString| {
            let home = home.clone();
            move |name: &str| match name {
                "XDG_DATA_HOME" => Some(xdg.clone()),
                "HOME" => Some(home.clone().into_os_string()),
                _ => None,
            }
        };
        assert_eq!(
            data_home(env_with(data.clone().into_os_string())),
            Some(data)
        );
        // A relative or empty XDG_DATA_HOME is ignored.
        for xdg in ["relative/dir", ""] {
            assert_eq!(
                data_home(env_with(OsString::from(xdg))),
                Some(home.join(".local").join("share"))
            );
        }
        assert_eq!(data_home(env_of(&[])), None);
    }

    #[test]
    fn plain_paths_are_not_quoted() {
        assert_eq!(
            exec_program(Path::new("/opt/phpr/bin/phpr")),
            "/opt/phpr/bin/phpr"
        );
    }

    #[test]
    fn reserved_characters_are_quoted_and_escaped() {
        assert_eq!(
            exec_program(Path::new("/home/u/My Apps/phpr")),
            "\"/home/u/My Apps/phpr\""
        );
        // `$` is escaped for the quoting, the backslash again for the string value.
        assert_eq!(exec_program(Path::new("/a$b/phpr")), "\"/a\\\\$b/phpr\"");
        assert_eq!(exec_program(Path::new("/100%/phpr")), "/100%%/phpr");
    }

    #[test]
    fn the_shipped_desktop_file_is_the_entry_for_phpr_on_the_path() {
        let shipped = include_str!("../../../packaging/linux/io.github.pfitzer.PHPR.desktop");
        assert_eq!(shipped, entry_text("phpr"));
    }

    #[test]
    fn the_entry_names_the_window_class_and_the_icon() {
        let text = entry_text("/usr/bin/phpr");
        assert!(text.starts_with("[Desktop Entry]\n"));
        assert!(text.contains("\nName=PHPR\n"));
        assert!(text.contains("\nExec=/usr/bin/phpr %f\n"));
        assert!(text.contains(&format!("\nIcon={APP_ID}\n")));
        assert!(text.contains(&format!("\nStartupWMClass={APP_ID}\n")));
    }

    #[test]
    fn install_writes_the_entry_and_the_icon_and_replaces_old_ones() {
        let dir = std::env::temp_dir().join(format!("phpr-desktop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let exe = Path::new("/opt/phpr/phpr");
        let installed = install(&dir, exe).expect("install");
        assert_eq!(
            installed.entry,
            dir.join("applications/io.github.pfitzer.PHPR.desktop")
        );
        assert_eq!(
            installed.icon,
            dir.join("icons/hicolor/scalable/apps/io.github.pfitzer.PHPR.svg")
        );
        assert_eq!(std::fs::read(&installed.icon).expect("icon"), ICON_SVG);
        std::fs::write(&installed.entry, "old").expect("overwrite");
        let again = install(&dir, exe).expect("install again");
        assert_eq!(
            std::fs::read_to_string(&again.entry).expect("entry"),
            entry_text("/opt/phpr/phpr")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn install_reports_a_directory_it_cannot_create() {
        let dir = std::env::temp_dir().join(format!("phpr-desktop-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::write(&dir, "a file, not a directory").expect("file");
        let err = install(&dir, Path::new("/opt/phpr/phpr")).expect_err("must fail");
        assert!(matches!(err, DesktopEntryError::Write { .. }), "{err}");
        let _ = std::fs::remove_file(dir);
    }
}
