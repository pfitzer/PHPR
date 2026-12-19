//! Running PHP in a container while the project folder stays on this system (ADR 0010): which
//! container, how a command is started in it, and how paths are translated between the folder
//! on this system and the folder in the container.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::docker::Docker;
use crate::location::WslPath;

/// What runs the tools of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DockerKind {
    /// A service of the Compose file in the project folder.
    #[default]
    Service,
    /// A container by name or id.
    Container,
    /// An image, started per command with the project folder mounted.
    Image,
}

/// How a command goes into a Compose service: PhpStorm's `Lifecycle` of the Docker Compose
/// interpreter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lifecycle {
    /// `exec` in the service if it runs, else a new container (`run --rm`).
    #[default]
    Automatic,
    /// Always a new container (`docker compose run --rm`).
    Run,
    /// Always the container that runs (`docker compose exec`); a service that does not run is an
    /// error.
    Exec,
}

/// The container of a project.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DockerTarget {
    /// What `name` is.
    pub kind: DockerKind,
    /// The service, container or image.
    pub name: String,
    /// The project folder inside the container.
    pub workdir: String,
    /// The Compose files of a service (`docker compose -f ...`), relative to the project folder
    /// or absolute; none means the files Compose finds itself.
    pub config_files: Vec<String>,
    /// Variables that every command in the container gets (`-e NAME=value`).
    pub environment: Vec<(String, String)>,
    /// The PHP in the container; empty means `php`.
    pub php_path: String,
    /// For a Compose service: `exec` in the running container or a new one with `run --rm`.
    pub lifecycle: Lifecycle,
}

/// What a shell in a container runs: bash if the container has it, else `sh`.
const CONTAINER_SHELL: &str =
    "if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi";

impl DockerTarget {
    /// The PHP to run in the container: the interpreter path, or `php`.
    #[must_use]
    pub fn php(&self) -> &str {
        let path = self.php_path.trim();
        if path.is_empty() { "php" } else { path }
    }

    /// Whether a command for a Compose service goes into the container that runs (`exec`) and not
    /// into a new one (`run --rm`), as the [`Lifecycle`] and whether the service `running` say.
    ///
    /// # Errors
    /// The reason why there is no way: the `Exec` lifecycle and a service that does not run.
    pub fn service_uses_exec(&self, running: bool) -> Result<bool, String> {
        match self.lifecycle {
            Lifecycle::Automatic => Ok(running),
            Lifecycle::Run => Ok(false),
            Lifecycle::Exec if running => Ok(true),
            Lifecycle::Exec => Err(format!(
                "the service {} is not running: start it first (docker compose up -d {})",
                self.name, self.name
            )),
        }
    }

    /// `compose` with the `-f` of every configuration file: what a Compose command starts with.
    #[must_use]
    pub fn compose_words(&self) -> Vec<String> {
        compose_words(&self.config_files)
    }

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
        let mut words: Vec<String> = match (self.kind, running) {
            (DockerKind::Service, _) => {
                let mut words = self.compose_words();
                if self.service_uses_exec(running)? {
                    words.push("exec".to_owned());
                } else {
                    words.extend(["run", "--rm"].map(str::to_owned));
                }
                words
            }
            (DockerKind::Container, true) => vec!["exec".to_owned(), "-it".to_owned()],
            (DockerKind::Container, false) => {
                return Err("the container is not running: start it first".to_owned());
            }
            (DockerKind::Image, _) => ["run", "--rm", "-it"].map(str::to_owned).to_vec(),
        };
        if self.kind == DockerKind::Image {
            let source = WslPath::parse(directory).map_or_else(
                || directory.to_string_lossy().into_owned(),
                |wsl| wsl.linux_path().to_owned(),
            );
            words.extend(["-v".to_owned(), format!("{source}:{}", self.workdir)]);
        }
        for (name, value) in &self.environment {
            words.extend(["-e".to_owned(), format!("{name}={value}")]);
        }
        words.extend(
            ["-w", &self.workdir, &self.name, "sh", "-c", CONTAINER_SHELL].map(str::to_owned),
        );
        Ok(words)
    }
}

/// `compose` followed by `-f file` for each of the configuration files.
#[must_use]
pub(crate) fn compose_words(config_files: &[String]) -> Vec<String> {
    let mut words = vec!["compose".to_owned()];
    for file in config_files {
        words.extend(["-f".to_owned(), file.clone()]);
    }
    words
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
        let compose = self.target.compose_words();
        // A service that has to run but does not was refused when the interpreter was made.
        let exec = self.target.service_uses_exec(self.running).unwrap_or(false);
        let (verb, name): (Vec<&str>, &str) = match (self.target.kind, exec) {
            (DockerKind::Service, true) => (
                compose
                    .iter()
                    .map(String::as_str)
                    .chain(["exec", "-T"])
                    .collect(),
                &self.target.name,
            ),
            (DockerKind::Service, false) => (
                compose
                    .iter()
                    .map(String::as_str)
                    .chain(["run", "--rm", "-T"])
                    .collect(),
                &self.target.name,
            ),
            (DockerKind::Container, _) => (vec!["exec"], &self.target.name),
            (DockerKind::Image, _) => (vec!["run", "--rm"], &self.target.name),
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
        for (key, value) in self.target.environment.iter().chain(variables) {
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
    fn compose_words_name_every_file() {
        assert_eq!(compose_words(&[]), ["compose"]);
        assert_eq!(
            compose_words(&["a.yml".to_owned(), "b.yml".to_owned()]),
            ["compose", "-f", "a.yml", "-f", "b.yml"]
        );
        let target = DockerTarget::default();
        assert_eq!(target.php(), "php");
        let target = DockerTarget {
            php_path: " /opt/php ".to_owned(),
            ..DockerTarget::default()
        };
        assert_eq!(target.php(), "/opt/php");
    }

    #[test]
    fn a_shell_in_the_container_gets_the_files_and_the_variables() {
        let target = DockerTarget {
            kind: DockerKind::Service,
            name: "web".to_owned(),
            workdir: "/app".to_owned(),
            config_files: vec!["dev.yml".to_owned()],
            environment: vec![("K".to_owned(), "v".to_owned())],
            php_path: String::new(),
            lifecycle: Lifecycle::Automatic,
        };
        let words = target.shell_words(true, Path::new("/work/shop")).unwrap();
        assert_eq!(
            &words[..7],
            ["compose", "-f", "dev.yml", "exec", "-e", "K=v", "-w"]
        );
        let words = target.shell_words(false, Path::new("/work/shop")).unwrap();
        assert_eq!(
            &words[..6],
            ["compose", "-f", "dev.yml", "run", "--rm", "-e"]
        );
    }

    #[test]
    fn the_lifecycle_decides_between_exec_and_a_new_container() {
        let service = |lifecycle| DockerTarget {
            kind: DockerKind::Service,
            name: "web".to_owned(),
            lifecycle,
            ..DockerTarget::default()
        };
        let uses = |lifecycle, running| service(lifecycle).service_uses_exec(running);
        // Automatic follows the service.
        assert_eq!(uses(Lifecycle::Automatic, true), Ok(true));
        assert_eq!(uses(Lifecycle::Automatic, false), Ok(false));
        // `run` is a new container although the service runs.
        assert_eq!(uses(Lifecycle::Run, true), Ok(false));
        assert_eq!(uses(Lifecycle::Run, false), Ok(false));
        // `exec` needs the service, and says what to do if it does not run.
        assert_eq!(uses(Lifecycle::Exec, true), Ok(true));
        let err = uses(Lifecycle::Exec, false).unwrap_err();
        assert!(
            err.contains("web is not running") && err.contains("up -d web"),
            "{err}"
        );
    }

    #[test]
    fn the_shell_of_a_service_follows_its_lifecycle() {
        let target = |lifecycle| DockerTarget {
            kind: DockerKind::Service,
            name: "web".to_owned(),
            workdir: "/app".to_owned(),
            lifecycle,
            ..DockerTarget::default()
        };
        let dir = Path::new("/work/shop");
        let words = target(Lifecycle::Run).shell_words(true, dir).unwrap();
        assert_eq!(&words[..3], ["compose", "run", "--rm"]);
        let words = target(Lifecycle::Exec).shell_words(true, dir).unwrap();
        assert_eq!(&words[..2], ["compose", "exec"]);
        assert!(target(Lifecycle::Exec).shell_words(false, dir).is_err());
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
