//! Which projects may run git. The configuration of a repository can make git execute programs
//! (hooks, `core.fsmonitor`), so a project the user has not trusted gets no git at all.

use std::path::{Component, Path};

fn parts(path: &Path) -> Option<Vec<String>> {
    path.components()
        .filter(|part| *part != Component::CurDir)
        .map(|part| match part {
            // `..` could leave a trusted folder.
            Component::ParentDir => None,
            part => {
                let text = part.as_os_str().to_string_lossy();
                // Windows file names do not distinguish case; those inside WSL do.
                let share = matches!(part, Component::Prefix(_));
                Some(if cfg!(windows) && (share || !is_wsl(path)) {
                    text.to_lowercase()
                } else {
                    text.into_owned()
                })
            }
        })
        .collect()
}

fn is_wsl(path: &Path) -> bool {
    phpr_project::WslPath::parse(path).is_some()
}

/// Whether `directory` is a trusted folder or lies inside one.
#[must_use]
pub fn is_trusted<P: AsRef<Path>>(directory: &Path, trusted: &[P]) -> bool {
    let Some(directory) = parts(directory) else {
        return false;
    };
    trusted.iter().any(|folder| {
        parts(folder.as_ref())
            .is_some_and(|folder| !folder.is_empty() && directory.starts_with(&folder))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trusted_folder_covers_what_is_inside_and_nothing_else() {
        let trusted = ["/home/me/code"];
        let yes = |path: &str| is_trusted(Path::new(path), &trusted);
        assert!(yes("/home/me/code"));
        assert!(yes("/home/me/code/app/"));
        assert!(!yes("/home/me/code-evil"));
        assert!(!yes("/home/me"));
        assert!(!yes("/home/me/code/../other"));
        assert!(!is_trusted::<&str>(Path::new("/home/me/code"), &[]));
        assert!(!is_trusted(Path::new("/home/me/code"), &[""]));
    }

    #[cfg(windows)]
    #[test]
    fn case_matters_inside_wsl_but_not_on_windows() {
        assert!(is_trusted(Path::new(r"C:\Code\App"), &[r"c:\code"]));
        let share = r"\\wsl.localhost\Ubuntu\home\me\App";
        assert!(is_trusted(Path::new(share), &[share]));
        assert!(!is_trusted(
            Path::new(share),
            &[r"\\wsl.localhost\Ubuntu\home\me\app"]
        ));
    }
}
