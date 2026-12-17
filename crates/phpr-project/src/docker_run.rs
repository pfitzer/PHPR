//! Running PHP in a container while the project folder stays on this system (ADR 0010): which
//! container, how a command is started in it, and how paths are translated between the folder
//! on this system and the folder in the container.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::docker::Docker;
use crate::location::WslPath;

/// What runs the tools of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockerKind {
    /// A service of the Compose file in the project folder.
    Service,
    /// A container by name or id.
    Container,
    /// An image, started per command with the project folder mounted.
    Image,
}

/// The container of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockerTarget {
    /// What `name` is.
    pub kind: DockerKind,
    /// The service, container or image.
    pub name: String,
    /// The project folder inside the container.
    pub workdir: String,
}

/// What a shell in a container runs: bash if the container has it, else `sh`.
const CONTAINER_SHELL: &str =
    "if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi";

impl DockerTarget {
    /// The words after `docker` that start an interactive shell in the container, in the project
    /// folder `directory` of this system: `exec` for a service or container that runs, `run --rm`
    /// for a stopped service or an image (PHPR starts no long-lived containers).
    ///
    /// # Errors
    /// The reason why there is no shell: the folder in the container is not set, or a container
    /// that is named does not run.
    pub fn shell_words(&self, running: bool, directory: &Path) -> Result<Vec<String>, String> {
        if !self.workdir.starts_with('/') {
            return Err("the folder of the project in the container is not set".to_owned());
        }
        let mut words: Vec<&str> = match (self.kind, running) {
            (DockerKind::Service, true) => vec!["compose", "exec"],
            (DockerKind::Service, false) => vec!["compose", "run", "--rm"],
            (DockerKind::Container, true) => vec!["exec", "-it"],
            (DockerKind::Container, false) => {
                return Err("the container is not running: start it first".to_owned());
            }
            (DockerKind::Image, _) => vec!["run", "--rm", "-it"],
        };
        let mount;
        if self.kind == DockerKind::Image {
            let source = WslPath::parse(directory).map_or_else(
                || directory.to_string_lossy().into_owned(),
                |wsl| wsl.linux_path().to_owned(),
            );
            mount = format!("{source}:{}", self.workdir);
            words.extend(["-v", &mount]);
        }
        words.extend(["-w", &self.workdir, &self.name, "sh", "-c", CONTAINER_SHELL]);
        Ok(words.into_iter().map(str::to_owned).collect())
    }
}

/// A path with `/` only, without a trailing `/`.
fn slashes(path: &str) -> String {
    let text = path.replace('\\', "/");
    let trimmed = text.trim_end_matches('/');
    if trimmed.is_empty() && text.starts_with('/') {
        "/".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Whether a path starts with a drive letter, which Windows does not tell apart by case.
fn has_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// What follows `dir` in `path` (both with `/`): `""` for the folder itself, `"/a/b"` below it.
/// A Windows path is compared without regard to case.
fn below<'a>(path: &'a str, dir: &str) -> Option<&'a str> {
    let head = path.get(..dir.len())?;
    let same = if has_drive(dir) {
        head.eq_ignore_ascii_case(dir)
    } else {
        head == dir
    };
    let rest = &path[dir.len()..];
    (same && (rest.is_empty() || rest.starts_with('/') || dir.ends_with('/'))).then_some(rest)
}

/// The path of a folder as Docker Desktop writes the source of a bind mount, back in the form of
/// this system: `/run/desktop/mnt/host/c/work` and `/host_mnt/c/work` are `C:/work`.
#[must_use]
pub fn host_path(source: &str) -> String {
    let text = slashes(source);
    for prefix in ["/run/desktop/mnt/host/", "/host_mnt/"] {
        if let Some(rest) = text.strip_prefix(prefix)
            && let Some((drive, tail)) = rest.split_once('/').or(Some((rest, "")))
            && drive.len() == 1
            && drive.as_bytes()[0].is_ascii_alphabetic()
        {
            return format!("{}:/{tail}", drive.to_ascii_uppercase());
        }
    }
    text
}

/// The translation between the project folder and its folder in the container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathMap {
    local: PathBuf,
    local_slashes: String,
    remote: String,
}

impl PathMap {
    /// The folder `local` is the folder `remote` in the container.
    #[must_use]
    pub fn new(local: &Path, remote: &str) -> PathMap {
        PathMap {
            local: local.to_owned(),
            local_slashes: slashes(&local.to_string_lossy()),
            remote: slashes(remote),
        }
    }

    /// The path in the container of a path of the project, `None` for other paths.
    #[must_use]
    pub fn to_remote(&self, path: &str) -> Option<String> {
        let rest = below(&slashes(path), &self.local_slashes)?.to_owned();
        Some(if self.remote == "/" {
            if rest.is_empty() {
                "/".to_owned()
            } else {
                rest
            }
        } else {
            format!("{}{rest}", self.remote)
        })
    }

    /// The path on this system of a path in the container, `None` for paths outside the folder.
    #[must_use]
    pub fn to_local(&self, path: &str) -> Option<String> {
        let rest = below(path, &self.remote)?;
        let local = self.local.to_string_lossy();
        let separator = if local.contains('\\') { "\\" } else { "/" };
        let rest = rest.trim_start_matches('/').replace('/', separator);
        Some(if rest.is_empty() {
            local.trim_end_matches(['/', '\\']).to_owned()
        } else {
            format!("{}{separator}{rest}", local.trim_end_matches(['/', '\\']))
        })
    }
}

/// How PHP is started in the container of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DockerRun {
    pub(crate) target: DockerTarget,
    pub(crate) running: bool,
    pub(crate) docker: Docker,
    pub(crate) map: PathMap,
    /// The folder the command runs in inside the container: the one of the working folder.
    pub(crate) cwd: String,
}

impl DockerRun {
    /// Where the tools run, for messages.
    pub(crate) fn place(&self) -> String {
        match self.target.kind {
            DockerKind::Service => format!("in the Compose service {}", self.target.name),
            DockerKind::Container => format!("in the container {}", self.target.name),
            DockerKind::Image => format!("in a container of the image {}", self.target.name),
        }
    }

    /// An argument that is a path of the project, in the form of the container.
    pub(crate) fn argument(&self, argument: &OsStr) -> OsString {
        argument
            .to_str()
            .and_then(|text| self.map.to_remote(text))
            .map_or_else(|| argument.to_owned(), OsString::from)
    }

    /// `docker ... <program> <args>`: `exec` in a container that runs (0.16 s), `run --rm` for one
    /// that must be started (0.7 s and more).
    pub(crate) fn command(
        &self,
        directory: &Path,
        program: &str,
        args: Vec<OsString>,
        variables: &[(String, String)],
    ) -> Command {
        let workdir = self.target.workdir.as_str();
        let cwd = self.cwd.as_str();
        let mut words: Vec<OsString> = Vec::new();
        let mut push = |word: &str| words.push(OsString::from(word));
        let (verb, name): (&[&str], &str) = match (self.target.kind, self.running) {
            (DockerKind::Service, true) => (&["compose", "exec", "-T"], &self.target.name),
            (DockerKind::Service, false) => (&["compose", "run", "--rm", "-T"], &self.target.name),
            (DockerKind::Container, _) => (&["exec"], &self.target.name),
            (DockerKind::Image, _) => (&["run", "--rm"], &self.target.name),
        };
        for word in verb {
            push(word);
        }
        if self.target.kind == DockerKind::Image {
            let source = WslPath::parse(directory).map_or_else(
                || directory.to_string_lossy().into_owned(),
                |wsl| wsl.linux_path().to_owned(),
            );
            push("-v");
            push(&format!("{source}:{workdir}"));
        }
        push("-w");
        push(cwd);
        for (key, value) in variables {
            push("-e");
            push(&format!("{key}={value}"));
        }
        push(name);
        push(program);
        words.extend(args);
        self.docker.command(Some(directory), words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> PathMap {
        PathMap::new(Path::new(r"C:\work\shop"), "/app")
    }

    #[test]
    fn paths_of_the_project_are_translated_both_ways() {
        let map = map();
        assert_eq!(map.to_remote(r"C:\work\shop").as_deref(), Some("/app"));
        assert_eq!(
            map.to_remote(r"c:\Work\shop\src\A.php").as_deref(),
            Some("/app/src/A.php")
        );
        assert_eq!(map.to_remote(r"C:\work\shop2\a.php"), None);
        assert_eq!(map.to_remote("--version"), None);
        assert_eq!(map.to_local("/app").as_deref(), Some(r"C:\work\shop"));
        assert_eq!(
            map.to_local("/app/src/A.php").as_deref(),
            Some(r"C:\work\shop\src\A.php")
        );
        assert_eq!(map.to_local("/application/a.php"), None);
        assert_eq!(map.to_local("/usr/share/php/x.php"), None);
    }

    #[test]
    fn a_posix_project_keeps_its_slashes() {
        let map = PathMap::new(Path::new("/home/me/shop/"), "/var/www/");
        assert_eq!(
            map.to_remote("/home/me/shop/a.php").as_deref(),
            Some("/var/www/a.php")
        );
        assert_eq!(
            map.to_local("/var/www/x/y.php").as_deref(),
            Some("/home/me/shop/x/y.php")
        );
        // Case matters on POSIX.
        assert_eq!(map.to_remote("/home/me/Shop/a.php"), None);
    }

    #[test]
    fn the_root_of_the_container_can_be_the_folder() {
        let map = PathMap::new(Path::new("/p"), "/");
        assert_eq!(map.to_remote("/p/a.php").as_deref(), Some("/a.php"));
        assert_eq!(map.to_remote("/p").as_deref(), Some("/"));
        assert_eq!(map.to_local("/a.php").as_deref(), Some("/p/a.php"));
    }

    #[test]
    fn docker_desktop_sources_are_written_like_windows_paths() {
        assert_eq!(
            host_path("/run/desktop/mnt/host/c/work/shop"),
            "C:/work/shop"
        );
        assert_eq!(host_path("/host_mnt/d"), "D:/");
        assert_eq!(host_path(r"C:\work\shop\"), "C:/work/shop");
        assert_eq!(host_path("/home/me/shop"), "/home/me/shop");
        assert_eq!(host_path("/host_mnt/home/me"), "/host_mnt/home/me");
    }
}
