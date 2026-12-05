//! Where the code of a path lives: on this system or in a WSL distribution (ADR 0003, ADR 0004),
//! and the translation between the Windows and the Linux form of such a path.
//!
//! The paths are taken apart as text, so this works (and is tested) on every platform.

use std::path::{Path, PathBuf};

/// The two names under which Windows shares the files of its distributions.
const HOSTS: [&str; 2] = ["wsl.localhost", "wsl$"];

/// A path inside a WSL distribution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WslPath {
    /// The share name the path was written with (`wsl.localhost` or `wsl$`).
    host: String,
    distro: String,
    /// Absolute, `/`-separated, without a trailing slash (except the root itself).
    linux: String,
}

/// Where the code of a path lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// On the system PHPR runs on.
    Local,
    /// In a WSL distribution.
    Wsl(WslPath),
}

impl Location {
    /// The location of an absolute path.
    #[must_use]
    pub fn of(path: &Path) -> Location {
        WslPath::parse(path).map_or(Location::Local, Location::Wsl)
    }
}

impl WslPath {
    /// Reads `\\wsl.localhost\<distro>\...` or `\\wsl$\<distro>\...`, also written with `/` or as
    /// `\\?\UNC\...`. `None` for every other path, and for paths that are not UTF-8.
    #[must_use]
    pub fn parse(path: &Path) -> Option<WslPath> {
        let text = path.to_str()?.replace('\\', "/");
        let share = text
            .strip_prefix("//?/UNC/")
            .or_else(|| text.strip_prefix("//"))?;
        let mut parts = share.split('/');
        let host = parts.next()?;
        if !HOSTS.iter().any(|known| host.eq_ignore_ascii_case(known)) {
            return None;
        }
        let distro = parts.next().filter(|name| !name.is_empty())?;
        let mut linux = String::new();
        for part in parts.filter(|part| !part.is_empty() && *part != ".") {
            if part == ".." {
                linux.truncate(linux.rfind('/').unwrap_or(0));
            } else {
                linux.push('/');
                linux.push_str(part);
            }
        }
        if linux.is_empty() {
            linux.push('/');
        }
        Some(WslPath {
            host: host.to_owned(),
            distro: distro.to_owned(),
            linux,
        })
    }

    /// The name of the distribution.
    #[must_use]
    pub fn distro(&self) -> &str {
        &self.distro
    }

    /// The path as the distribution sees it.
    #[must_use]
    pub fn linux_path(&self) -> &str {
        &self.linux
    }

    /// The Linux form of a Windows path in the same distribution. `None` for paths elsewhere:
    /// nothing is translated across distributions.
    #[must_use]
    pub fn to_linux(&self, windows: &Path) -> Option<String> {
        let other = WslPath::parse(windows)?;
        other
            .distro
            .eq_ignore_ascii_case(&self.distro)
            .then_some(other.linux)
    }

    /// The Windows form of an absolute path of this distribution, written like this path. `None`
    /// for relative paths and for names Windows cannot express (with a `\`).
    #[must_use]
    pub fn to_windows(&self, linux: &str) -> Option<PathBuf> {
        let rest = linux.strip_prefix('/')?;
        if rest.contains('\\') {
            return None;
        }
        let mut windows = format!(r"\\{}\{}", self.host, self.distro);
        for part in rest.split('/').filter(|part| !part.is_empty()) {
            windows.push('\\');
            windows.push_str(part);
        }
        Some(PathBuf::from(windows))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn wsl(path: &str) -> Option<(String, String)> {
        match Location::of(Path::new(path)) {
            Location::Wsl(at) => Some((at.distro().to_owned(), at.linux_path().to_owned())),
            Location::Local => None,
        }
    }

    fn at(distro: &str, linux: &str) -> Option<(String, String)> {
        Some((distro.to_owned(), linux.to_owned()))
    }

    #[test]
    fn recognizes_the_shares_of_a_distribution() {
        let expected = at("Ubuntu-24.04", "/home/u/app");
        for path in [
            r"\\wsl.localhost\Ubuntu-24.04\home\u\app",
            r"\\wsl$\Ubuntu-24.04\home\u\app",
            r"\\WSL.LocalHost\Ubuntu-24.04\home\u\app\",
            r"\\?\UNC\wsl.localhost\Ubuntu-24.04\home\u\app",
            "//wsl.localhost/Ubuntu-24.04/home//u/./x/../app",
        ] {
            assert_eq!(wsl(path), expected, "{path}");
        }
        assert_eq!(wsl(r"\\wsl$\Debian"), at("Debian", "/"));
        assert_eq!(wsl(r"\\wsl$\Debian\.."), at("Debian", "/"));
    }

    #[test]
    fn everything_else_is_local() {
        for path in [
            r"C:\wsl.localhost\Ubuntu\home",
            r"\\server\share\app",
            r"\\wsl.localhost",
            r"\\wsl.localhost\",
            "/home/u/app",
            "relative",
        ] {
            assert_eq!(wsl(path), None, "{path}");
        }
    }

    #[test]
    fn translates_within_the_distribution_only() {
        let project = WslPath::parse(Path::new(r"\\wsl$\Ubuntu\home\u\app")).unwrap();
        assert_eq!(
            project.to_linux(Path::new(r"\\wsl.localhost\ubuntu\etc\hosts")),
            Some("/etc/hosts".to_owned())
        );
        assert_eq!(project.to_linux(Path::new(r"\\wsl$\Debian\etc")), None);
        assert_eq!(project.to_linux(Path::new(r"C:\etc")), None);
        // The share name stays as the project was opened, so that paths compare equal.
        assert_eq!(
            project.to_windows("/home/u/app/a b.php"),
            Some(PathBuf::from(r"\\wsl$\Ubuntu\home\u\app\a b.php"))
        );
        assert_eq!(
            project.to_windows("/"),
            Some(PathBuf::from(r"\\wsl$\Ubuntu"))
        );
        assert_eq!(project.to_windows("home"), None);
        assert_eq!(project.to_windows(r"/a\b"), None);
    }

    proptest! {
        /// A Linux path survives the way to Windows and back.
        #[test]
        fn round_trip(parts in proptest::collection::vec("[a-zA-Z0-9 äö_.-]{1,8}", 0..5)) {
            prop_assume!(parts.iter().all(|p| p != "." && p != ".."));
            let project = WslPath::parse(Path::new(r"\\wsl.localhost\Ubuntu\home")).unwrap();
            let linux = format!("/{}", parts.join("/"));
            let windows = project.to_windows(&linux).unwrap();
            prop_assert_eq!(project.to_linux(&windows), Some(linux));
        }
    }
}
