//! How paths of PHPR appear to the language server. A server in a WSL distribution sees Linux
//! paths; everything that crosses the protocol is translated here (ADR 0003).

use std::path::{Path, PathBuf};

use phpr_project::WslPath;

use crate::uri::{path_to_uri, uri_to_path};

/// The path mapping of a server.
#[derive(Debug, Clone, Default)]
pub(crate) enum Paths {
    /// The server sees the same paths as PHPR.
    #[default]
    Same,
    /// The server runs in the distribution of this path.
    Wsl(WslPath),
}

impl Paths {
    /// The URI under which the server knows `path`; `None` if it cannot see the file (a WSL
    /// server gets no files from outside its distribution).
    pub(crate) fn uri(&self, path: &Path) -> Option<String> {
        match self {
            Paths::Same => Some(path_to_uri(path)),
            Paths::Wsl(project) => {
                let linux = project.to_linux(path)?;
                Some(path_to_uri(Path::new(&linux)))
            }
        }
    }

    /// The path of a URI the server sent.
    pub(crate) fn path(&self, uri: &str) -> Option<PathBuf> {
        let path = uri_to_path(uri)?;
        match self {
            Paths::Same => Some(path),
            Paths::Wsl(project) => {
                let linux = path.to_str()?.replace('\\', "/");
                project.to_windows(&linux)
            }
        }
    }

    /// The process the server should watch and exit with. A process id of Windows means nothing
    /// inside a distribution.
    pub(crate) fn process_id(&self) -> Option<u32> {
        match self {
            Paths::Same => Some(std::process::id()),
            Paths::Wsl(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wsl() -> Paths {
        let project = WslPath::parse(Path::new(r"\\wsl.localhost\Ubuntu\home\u\app"));
        Paths::Wsl(project.unwrap())
    }

    #[test]
    fn a_wsl_server_sees_linux_paths() {
        let windows = Path::new(r"\\wsl.localhost\Ubuntu\home\u\app\a b\ü.php");
        let uri = wsl().uri(windows).unwrap();
        assert_eq!(uri, "file:///home/u/app/a%20b/%C3%BC.php");
        assert_eq!(wsl().path(&uri).as_deref(), Some(windows));
        assert_eq!(wsl().process_id(), None);
    }

    #[test]
    fn files_outside_the_distribution_are_not_sent() {
        assert_eq!(wsl().uri(Path::new(r"C:\code\a.php")), None);
        assert_eq!(wsl().uri(Path::new(r"\\wsl$\Debian\a.php")), None);
        assert_eq!(wsl().path("untitled:Untitled-1"), None);
    }

    #[test]
    fn a_local_server_sees_the_same_paths() {
        let uri = Paths::Same.uri(Path::new("/p/a.php")).unwrap();
        assert_eq!(uri, "file:///p/a.php");
        assert!(Paths::Same.process_id().is_some());
    }
}
