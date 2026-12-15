//! Where the executable of a tool (`php`, `git`) comes from for a folder: a path set for its
//! project, for the WSL distribution it is in, for all local projects, or none (the program is
//! found as the terminal finds it). The paths live in the user's settings, never in a file of the
//! project: a repository must not choose a program PHPR starts.

use std::collections::BTreeMap;
use std::path::Path;

use crate::location::{Location, WslPath};

/// The configured executables of one tool.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecutablePaths {
    /// For the projects on the system PHPR runs on; `None` means the program of the `PATH`.
    pub local: Option<String>,
    /// For the projects in a WSL distribution, per distribution.
    pub wsl: BTreeMap<String, String>,
    /// For single projects, by [`project_key`].
    pub projects: BTreeMap<String, String>,
}

/// Which setting decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The setting of the project.
    Project,
    /// The setting of the WSL distribution.
    Distribution,
    /// The setting for all projects on this system.
    General,
    /// None: the program is found as the terminal finds it.
    Default,
}

/// The program to run, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    /// The configured path; `None` for the default.
    pub program: Option<String>,
    /// Which setting it is.
    pub source: Source,
}

/// How a project is named in the settings: written the same way for every spelling of its path
/// (`/` and `\`, the two WSL shares, and, on Windows, any case).
#[must_use]
pub fn project_key(path: &Path) -> String {
    match WslPath::parse(path) {
        // The distribution is not case sensitive, the files inside it are.
        Some(wsl) => format!(
            "//wsl.localhost/{}{}",
            wsl.distro().to_lowercase(),
            wsl.linux_path().trim_end_matches('/')
        ),
        None => {
            let text = path.to_string_lossy().replace('\\', "/");
            let text = text.trim_end_matches('/').to_owned();
            if cfg!(windows) {
                text.to_lowercase()
            } else {
                text
            }
        }
    }
}

fn configured(value: Option<&String>) -> Option<String> {
    value
        .map(|path| path.trim())
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
}

impl ExecutablePaths {
    /// The setting of the project `directory` is in or is: of the project whose key is the
    /// longest start of the folder's.
    fn project_setting(&self, directory: &Path) -> Option<String> {
        let key = project_key(directory);
        self.projects
            .iter()
            .filter(|(project, value)| {
                !value.trim().is_empty()
                    && (key == **project || key.starts_with(&format!("{project}/")))
            })
            .max_by_key(|(project, _)| project.len())
            .and_then(|(_, value)| configured(Some(value)))
    }

    /// What runs for commands in `directory`: the setting of its project, else of its distribution
    /// (a WSL folder) or for all projects (a local folder), else the default.
    #[must_use]
    pub fn choose(&self, directory: &Path) -> Chosen {
        if let Some(program) = self.project_setting(directory) {
            return Chosen {
                program: Some(program),
                source: Source::Project,
            };
        }
        let (program, source) = match Location::of(directory) {
            Location::Wsl(wsl) => (
                configured(
                    self.wsl
                        .iter()
                        .find(|(distro, _)| distro.eq_ignore_ascii_case(wsl.distro()))
                        .map(|(_, path)| path),
                ),
                Source::Distribution,
            ),
            Location::Local => (configured(self.local.as_ref()), Source::General),
        };
        match program {
            Some(program) => Chosen {
                program: Some(program),
                source,
            },
            None => Chosen {
                program: None,
                source: Source::Default,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> ExecutablePaths {
        let mut paths = ExecutablePaths {
            local: Some("C:\\php\\php.exe".to_owned()),
            ..ExecutablePaths::default()
        };
        paths
            .wsl
            .insert("Ubuntu-24.04".to_owned(), "/usr/bin/php".to_owned());
        paths.projects.insert(
            project_key(Path::new(r"\\wsl.localhost\Ubuntu-24.04\home\me\erp")),
            "/nix/store/x/bin/php".to_owned(),
        );
        paths.projects.insert(
            project_key(Path::new(r"C:\Work\app")),
            "D:\\php8\\php.exe".to_owned(),
        );
        paths
    }

    #[test]
    fn the_project_comes_before_the_distribution_before_the_general_setting() {
        let paths = paths();
        let chosen = |path: &str| paths.choose(Path::new(path));
        assert_eq!(
            chosen(r"\\wsl.localhost\Ubuntu-24.04\home\me\erp"),
            Chosen {
                program: Some("/nix/store/x/bin/php".to_owned()),
                source: Source::Project
            }
        );
        // Another project of the distribution: the distribution's.
        assert_eq!(
            chosen(r"\\wsl.localhost\Ubuntu-24.04\home\me\other").source,
            Source::Distribution
        );
        // Another distribution has no setting.
        assert_eq!(
            chosen(r"\\wsl.localhost\Debian\home\me"),
            Chosen {
                program: None,
                source: Source::Default
            }
        );
        // A local project: its own, else the general one.
        assert_eq!(
            chosen(r"C:\Work\app").program.as_deref(),
            Some("D:\\php8\\php.exe")
        );
        assert_eq!(chosen(r"C:\Work\other").source, Source::General);
    }

    #[test]
    fn a_folder_inside_a_project_belongs_to_it_and_a_neighbor_with_the_same_start_does_not() {
        let paths = paths();
        let erp = r"\\wsl.localhost\Ubuntu-24.04\home\me\erp";
        assert_eq!(
            paths.choose(Path::new(&format!(r"{erp}\vendor\x"))).source,
            Source::Project
        );
        assert_eq!(
            paths.choose(Path::new(&format!(r"{erp}-old"))).source,
            Source::Distribution,
            "erp-old is not erp"
        );
    }

    #[test]
    fn a_nested_project_wins_over_the_one_around_it() {
        let mut paths = paths();
        paths.projects.insert(
            project_key(Path::new(r"\\wsl.localhost\Ubuntu-24.04\home\me\erp\tools")),
            "/opt/php".to_owned(),
        );
        let inner = paths.choose(Path::new(
            r"\\wsl.localhost\Ubuntu-24.04\home\me\erp\tools\a",
        ));
        assert_eq!(inner.program.as_deref(), Some("/opt/php"));
    }

    #[test]
    fn every_spelling_of_a_project_is_one_key() {
        let key = project_key(Path::new(r"\\wsl.localhost\Ubuntu-24.04\home\me\erp"));
        for spelling in [
            r"\\wsl$\Ubuntu-24.04\home\me\erp",
            r"\\wsl.localhost\UBUNTU-24.04\home\me\erp\",
            "//wsl.localhost/Ubuntu-24.04/home/me/erp",
            r"\\?\UNC\wsl.localhost\Ubuntu-24.04\home\me\erp",
        ] {
            assert_eq!(project_key(Path::new(spelling)), key, "{spelling}");
        }
        // Inside a distribution the case of a folder counts.
        assert_ne!(
            project_key(Path::new(r"\\wsl.localhost\U\home\Me")),
            project_key(Path::new(r"\\wsl.localhost\U\home\me"))
        );
        if cfg!(windows) {
            assert_eq!(
                project_key(Path::new(r"C:\Work\App")),
                project_key(Path::new("c:/work/app/"))
            );
        }
    }

    #[test]
    fn empty_entries_count_as_none() {
        let mut paths = ExecutablePaths {
            local: Some("  ".to_owned()),
            ..ExecutablePaths::default()
        };
        paths
            .projects
            .insert(project_key(Path::new(r"C:\x")), String::new());
        assert_eq!(paths.choose(Path::new(r"C:\x")).source, Source::Default);
    }
}
