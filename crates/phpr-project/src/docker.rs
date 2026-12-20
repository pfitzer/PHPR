//! Finding the Compose services, containers and images a project can run its tools in, through
//! the Docker CLI (ADR 0010). The project folder stays on this system; nothing here reads files
//! of a container. A project in a WSL distribution uses the `docker` of its distribution, found
//! through the login shell like `php` (ADR 0003).

use std::ffi::OsStr;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::docker_run::{DockerKind, DockerTarget, compose_words, host_path};
use crate::location::{Location, WslPath};
use crate::wsl_shell::{self, NOT_FOUND, is_shell_noise};

/// How long a question to Docker may take: the daemon of Docker Desktop answers within a second
/// when it runs.
pub const ASK_LIMIT: Duration = Duration::from_secs(20);

const POLL: Duration = Duration::from_millis(20);

/// Why Docker could not tell.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DockerError {
    /// There is no `docker` program.
    #[error("Docker was not found {place}: is it installed?")]
    NotInstalled {
        /// Where (`on this system`, `in the WSL distribution X`).
        place: String,
    },
    /// The program is there, the daemon does not answer.
    #[error("The Docker daemon is not running ({detail})")]
    DaemonNotRunning {
        /// What `docker` said.
        detail: String,
    },
    /// The folder has no Compose file, or it has no such service.
    #[error("Docker Compose has no such project or service in this folder ({detail})")]
    NoCompose {
        /// What `docker compose` said.
        detail: String,
    },
    /// Docker did not answer in time.
    #[error("Docker did not answer within {seconds} seconds")]
    TimedOut {
        /// How long it was waited for.
        seconds: u64,
    },
    /// Anything else.
    #[error("Docker failed: {message}")]
    Failed {
        /// What went wrong.
        message: String,
    },
}

/// An entry of a folder inside a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEntry {
    /// The name, without the folder.
    pub name: String,
    /// Whether it is a folder (a link to a folder counts as one).
    pub directory: bool,
}

/// A container of the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    /// The short id.
    pub id: String,
    /// The name, without the leading `/`.
    pub name: String,
    /// The image it was made from.
    pub image: String,
    /// Whether it runs (`State` is `running`).
    pub running: bool,
}

/// The Docker CLI of one place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Docker {
    program: String,
    wsl: Option<String>,
}

impl Docker {
    /// The `docker` of the system PHPR runs on.
    #[must_use]
    pub fn local() -> Docker {
        Docker {
            program: "docker".to_owned(),
            wsl: None,
        }
    }

    /// The `docker` that serves a project folder: the one of its WSL distribution for a folder
    /// there, else the local one.
    #[must_use]
    pub fn for_directory(directory: &Path) -> Docker {
        match Location::of(directory) {
            Location::Wsl(wsl) => Docker {
                program: "docker".to_owned(),
                wsl: Some(wsl.distro().to_owned()),
            },
            Location::Local => Docker::local(),
        }
    }

    /// Another program in place of `docker` (tests use a fake).
    #[must_use]
    pub fn with_program(mut self, program: &str) -> Docker {
        self.program = program.to_owned();
        self
    }

    fn place(&self) -> String {
        self.wsl.as_ref().map_or_else(
            || "on this system".to_owned(),
            |distro| format!("in the WSL distribution {distro}"),
        )
    }

    pub(crate) fn command<I, S>(&self, directory: Option<&Path>, args: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        match &self.wsl {
            Some(distro) => {
                let linux = directory
                    .and_then(WslPath::parse)
                    .map_or_else(|| "/".to_owned(), |wsl| wsl.linux_path().to_owned());
                wsl_shell::command(distro, &linux, &[], true, &self.program, args)
            }
            None => {
                let mut command = Command::new(&self.program);
                command.args(args);
                if let Some(directory) = directory {
                    command.current_dir(directory);
                }
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt as _;
                    // CREATE_NO_WINDOW
                    command.creation_flags(0x0800_0000);
                }
                command
            }
        }
    }

    /// The program and arguments that run `docker words` in the project folder `directory`: for
    /// a terminal, which starts the program itself.
    #[must_use]
    pub fn invocation(&self, directory: &Path, words: &[String]) -> (String, Vec<String>) {
        let command = self.command(Some(directory), words);
        let mut program = command.get_program().to_string_lossy().into_owned();
        // A pseudo terminal looks the program up itself, and finds the script `docker` without an
        // extension that Docker Desktop keeps next to `docker.exe`.
        if cfg!(windows) && program == "docker" {
            program.push_str(".exe");
        }
        (
            program,
            command
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect(),
        )
    }

    /// Runs `docker args` (in `directory`) and returns its standard output.
    fn ask(&self, directory: Option<&Path>, args: &[&str]) -> Result<String, DockerError> {
        let words: Vec<String> = args.iter().map(|&word| word.to_owned()).collect();
        self.ask_words(directory, &words)
    }

    /// Like `ask` for words that are not all known at compile time.
    fn ask_words(&self, directory: Option<&Path>, args: &[String]) -> Result<String, DockerError> {
        let mut command = self.command(directory, args.iter());
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let not_installed = || DockerError::NotInstalled {
            place: self.place(),
        };
        let mut child = command.spawn().map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                not_installed()
            } else {
                DockerError::Failed {
                    message: err.to_string(),
                }
            }
        })?;
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let output = std::thread::spawn(move || read_all(stdout));
        let errors = std::thread::spawn(move || read_all(stderr));
        let started = Instant::now();
        let status = loop {
            let done = child.try_wait().map_err(|err| DockerError::Failed {
                message: err.to_string(),
            })?;
            if done.is_some() {
                break done;
            }
            if started.elapsed() >= ASK_LIMIT {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(POLL);
        };
        let stdout = output.join().unwrap_or_default();
        let stderr = errors.join().unwrap_or_default();
        let Some(status) = status else {
            return Err(DockerError::TimedOut {
                seconds: ASK_LIMIT.as_secs(),
            });
        };
        if self.wsl.is_some() && status.code() == Some(NOT_FOUND) {
            return Err(not_installed());
        }
        if status.success() {
            return Ok(String::from_utf8_lossy(&stdout).into_owned());
        }
        let stderr = String::from_utf8_lossy(&stderr)
            .lines()
            .filter(|line| !is_shell_noise(line) && !line.starts_with(wsl_shell::PROGRAM_MARK))
            .collect::<Vec<_>>()
            .join("\n");
        Err(classify(
            &stderr,
            args.first().map(String::as_str) == Some("compose"),
        ))
    }

    /// The services of the Compose file in `directory`.
    ///
    /// # Errors
    /// [`DockerError::NoCompose`] without a Compose file, and the errors of every question.
    pub fn services(&self, directory: &Path) -> Result<Vec<String>, DockerError> {
        self.services_in(directory, &[])
    }

    /// The services of the Compose files `config_files` (`-f`), or of the files Compose finds in
    /// `directory` if there are none.
    ///
    /// # Errors
    /// As [`services`](Self::services).
    pub fn services_in(
        &self,
        directory: &Path,
        config_files: &[String],
    ) -> Result<Vec<String>, DockerError> {
        let mut words = compose_words(config_files);
        words.extend(["config", "--services"].map(str::to_owned));
        self.ask_words(Some(directory), &words)
            .map(|output| parse_services(&output))
    }

    /// The Compose configuration of `directory` as JSON (`docker compose config --format json`):
    /// the services with their images, ports and environment, with the variables resolved.
    ///
    /// # Errors
    /// [`DockerError::NoCompose`] without a Compose file, and the errors of every question.
    pub fn compose_config(&self, directory: &Path) -> Result<String, DockerError> {
        let words = ["compose", "config", "--format", "json"].map(str::to_owned);
        self.ask_words(Some(directory), &words)
    }

    /// The details of all running containers as JSON (`docker inspect` of `docker ps -q`); `[]`
    /// if none runs.
    ///
    /// # Errors
    /// The errors of every question.
    pub fn running_inspect(&self) -> Result<String, DockerError> {
        let listed = self.ask(None, &["ps", "-q"])?;
        let mut words = vec!["inspect".to_owned()];
        words.extend(
            listed
                .lines()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned),
        );
        if words.len() == 1 {
            return Ok("[]".to_owned());
        }
        self.ask_words(None, &words)
    }

    /// All containers of the daemon, running ones and stopped ones.
    ///
    /// # Errors
    /// The errors of every question.
    pub fn containers(&self) -> Result<Vec<Container>, DockerError> {
        self.ask(
            None,
            &[
                "ps",
                "-a",
                "--format",
                "{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.State}}",
            ],
        )
        .map(|output| parse_containers(&output))
    }

    /// Whether the service or container of `target` runs now; an image never does.
    ///
    /// # Errors
    /// The errors of every question.
    pub fn is_running(&self, directory: &Path, target: &DockerTarget) -> Result<bool, DockerError> {
        match target.kind {
            DockerKind::Service => {
                let mut words = target.compose_words();
                words.extend(["ps", "--status", "running", "--services"].map(str::to_owned));
                self.ask_words(Some(directory), &words)
                    .map(|output| parse_services(&output).contains(&target.name))
            }
            DockerKind::Container => {
                match self.ask(
                    None,
                    &["inspect", "--format", "{{.State.Running}}", &target.name],
                ) {
                    Ok(output) => Ok(output.trim() == "true"),
                    Err(DockerError::Failed { message }) if message.contains("No such") => {
                        Ok(false)
                    }
                    Err(other) => Err(other),
                }
            }
            DockerKind::Image => Ok(false),
        }
    }

    /// The folder in the container that is the project folder `directory`: the target of the bind
    /// mount of the service or container whose source is the folder or a folder above it. `None`
    /// if the folder is not mounted.
    ///
    /// # Errors
    /// The errors of every question.
    pub fn workdir_of(
        &self,
        directory: &Path,
        target: &DockerTarget,
    ) -> Result<Option<String>, DockerError> {
        self.mount_check(directory, target)
            .map(|check| check.workdir)
    }

    /// Where the project folder is in the container, and which volumes cover folders in it.
    ///
    /// # Errors
    /// The errors of every question.
    pub fn mount_check(
        &self,
        directory: &Path,
        target: &DockerTarget,
    ) -> Result<MountCheck, DockerError> {
        let mounts = match target.kind {
            DockerKind::Service => {
                let mut words = target.compose_words();
                words.extend(["config", "--format", "json"].map(str::to_owned));
                let json = self.ask_words(Some(directory), &words)?;
                parse_compose_mounts(&json, &target.name)
            }
            DockerKind::Container => {
                let json = self.ask(
                    None,
                    &["inspect", "--format", "{{json .Mounts}}", &target.name],
                )?;
                parse_container_mounts(&json)
            }
            DockerKind::Image => Mounts::default(),
        };
        let folder = match &self.wsl {
            Some(_) => WslPath::parse(directory)
                .map_or_else(String::new, |wsl| wsl.linux_path().to_owned()),
            None => directory.to_string_lossy().into_owned(),
        };
        let workdir = workdir_in(&mounts.binds, &folder);
        let covered = workdir
            .as_deref()
            .map(|workdir| covered_in(&mounts.volumes, workdir))
            .unwrap_or_default();
        Ok(MountCheck { workdir, covered })
    }

    /// The entries of the folder `path` inside the container of `target`, folders first, by name:
    /// what the path chooser of the settings shows. `directory` is the project folder, in which
    /// `docker compose` finds its files.
    ///
    /// # Errors
    /// The container does not run, there is no such folder, and the errors of every question.
    pub fn list_directory(
        &self,
        directory: &Path,
        target: &DockerTarget,
        path: &str,
    ) -> Result<Vec<RemoteEntry>, DockerError> {
        let running = match target.kind {
            DockerKind::Image => false,
            _ => self.is_running(directory, target)?,
        };
        let words = listing_words(target, running, path)?;
        match self.ask_words(Some(directory), &words) {
            Ok(output) => Ok(parse_listing(&output)),
            Err(DockerError::Failed { message }) if message.trim().is_empty() => {
                Err(DockerError::Failed {
                    message: format!("there is no folder {path} in the container"),
                })
            }
            Err(other) => Err(other),
        }
    }

    /// The tagged images of the daemon, as `repository:tag`.
    ///
    /// # Errors
    /// The errors of every question.
    pub fn images(&self) -> Result<Vec<String>, DockerError> {
        self.ask(None, &["images", "--format", "{{.Repository}}:{{.Tag}}"])
            .map(|output| parse_images(&output))
    }
}

fn read_all<R: Read>(source: Option<R>) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Some(mut source) = source {
        let _ = source.read_to_end(&mut bytes);
    }
    bytes
}

/// What the message of a failed `docker` says about the reason.
pub(crate) fn classify(stderr: &str, compose: bool) -> DockerError {
    let detail = stderr.trim().to_owned();
    let lower = detail.to_lowercase();
    let daemon = [
        "cannot connect to the docker daemon",
        "error during connect",
        "is the docker daemon running",
        "docker daemon is not running",
        "failed to connect to the docker api",
    ];
    if daemon.iter().any(|text| lower.contains(text)) {
        DockerError::DaemonNotRunning { detail }
    } else if compose
        && [
            "no configuration file",
            "no such service",
            "not a docker command",
            "unknown command",
        ]
        .iter()
        .any(|text| lower.contains(text))
    {
        DockerError::NoCompose { detail }
    } else {
        DockerError::Failed { message: detail }
    }
}

/// A bind mount: a folder of the host and where the container sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mount {
    pub(crate) source: String,
    pub(crate) target: String,
}

/// What the mounts of a service or container say about the project folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountCheck {
    /// The project folder in the container; `None` if it is not mounted.
    pub workdir: Option<String>,
    /// Folders inside it that a volume covers (`/app/vendor`): the files of the host are not what
    /// the container sees there.
    pub covered: Vec<String>,
}

/// The mounts of a service or container.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Mounts {
    /// Folders of the host.
    pub(crate) binds: Vec<Mount>,
    /// Targets of named and anonymous volumes.
    pub(crate) volumes: Vec<String>,
}

/// The targets among `volumes` that are `workdir` or inside it, sorted.
pub(crate) fn covered_in(volumes: &[String], workdir: &str) -> Vec<String> {
    let base = workdir.trim_end_matches('/');
    let mut covered: Vec<String> = volumes
        .iter()
        .filter(|target| {
            let target = target.trim_end_matches('/');
            target == base || target.starts_with(&format!("{base}/"))
        })
        .cloned()
        .collect();
    covered.sort();
    covered.dedup();
    covered
}

/// The bind mounts of a service in the answer of `docker compose config --format json`. Anything
/// that does not parse is no mounts.
pub(crate) fn parse_compose_mounts(json: &str, service: &str) -> Mounts {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Mounts::default();
    };
    let mut mounts = Mounts::default();
    for volume in value["services"][service]["volumes"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let Some(target) = volume["target"].as_str() else {
            continue;
        };
        match (volume["type"].as_str(), volume["source"].as_str()) {
            (Some("bind"), Some(source)) => mounts.binds.push(Mount {
                source: source.to_owned(),
                target: target.to_owned(),
            }),
            (Some("volume"), _) => mounts.volumes.push(target.to_owned()),
            _ => {}
        }
    }
    mounts
}

/// The mounts in the answer of `docker inspect --format "{{json .Mounts}}"`.
pub(crate) fn parse_container_mounts(json: &str) -> Mounts {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Mounts::default();
    };
    let mut mounts = Mounts::default();
    for mount in value.as_array().into_iter().flatten() {
        let Some(target) = mount["Destination"].as_str() else {
            continue;
        };
        match (mount["Type"].as_str(), mount["Source"].as_str()) {
            (Some("bind"), Some(source)) => mounts.binds.push(Mount {
                source: source.to_owned(),
                target: target.to_owned(),
            }),
            (Some("volume"), _) => mounts.volumes.push(target.to_owned()),
            _ => {}
        }
    }
    mounts
}

/// Where the folder `directory` is in the container: through the mount whose source is the folder
/// itself, else the deepest one above it.
pub(crate) fn workdir_in(mounts: &[Mount], directory: &str) -> Option<String> {
    mounts
        .iter()
        .filter_map(|mount| {
            let source = host_path(&mount.source);
            let map = crate::docker_run::PathMap::new(Path::new(&source), &mount.target);
            map.to_remote(directory)
                .map(|remote| (source.len(), remote))
        })
        .max_by_key(|(length, _)| *length)
        .map(|(_, remote)| remote)
}

/// The service names `docker compose config --services` prints, one per line.
#[must_use]
pub(crate) fn parse_services(output: &str) -> Vec<String> {
    let mut services: Vec<String> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    services.sort();
    services.dedup();
    services
}

/// The containers of `docker ps -a --format "{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.State}}"`.
/// Lines that do not have the four columns are skipped.
#[must_use]
pub(crate) fn parse_containers(output: &str) -> Vec<Container> {
    output
        .lines()
        .filter_map(|line| {
            let mut columns = line.split('\t');
            let (id, name, image, state) = (
                columns.next()?,
                columns.next()?,
                columns.next()?,
                columns.next()?,
            );
            if columns.next().is_some() || id.is_empty() || name.is_empty() {
                return None;
            }
            Some(Container {
                id: id.to_owned(),
                // A container that is linked is listed as `a,b/alias`; the first name is its own.
                name: name
                    .split(',')
                    .next()
                    .unwrap_or(name)
                    .trim_start_matches('/')
                    .to_owned(),
                image: image.to_owned(),
                running: state.trim() == "running",
            })
        })
        .collect()
}

/// The images of `docker images --format "{{.Repository}}:{{.Tag}}"` that have a name and a tag:
/// the `<none>` ones cannot be started by name.
#[must_use]
pub(crate) fn parse_images(output: &str) -> Vec<String> {
    let mut images: Vec<String> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.contains("<none>"))
        .map(str::to_owned)
        .collect();
    images.sort();
    images.dedup();
    images
}

/// The words after `docker` that list a folder in the container: `ls` for the entries (a link to
/// a folder is shown as a folder), and a failure if the folder does not exist.
pub(crate) fn listing_words(
    target: &DockerTarget,
    running: bool,
    path: &str,
) -> Result<Vec<String>, DockerError> {
    let mut words: Vec<String> = match target.kind {
        DockerKind::Service => {
            let mut words = target.compose_words();
            if target
                .service_uses_exec(running)
                .map_err(|message| DockerError::Failed { message })?
            {
                words.extend(["exec", "-T"].map(str::to_owned));
            } else {
                words.extend(["run", "--rm", "-T"].map(str::to_owned));
            }
            words
        }
        DockerKind::Container if running => vec!["exec".to_owned()],
        DockerKind::Container => {
            return Err(DockerError::Failed {
                message: format!(
                    "the container {} is not running: start it first",
                    target.name
                ),
            });
        }
        DockerKind::Image => ["run", "--rm"].map(str::to_owned).to_vec(),
    };
    words.push(target.name.clone());
    words.extend(
        [
            "sh",
            "-c",
            "ls -1ApL -- \"$1\" 2>/dev/null; [ -d \"$1\" ]",
            "sh",
            path,
        ]
        .map(str::to_owned),
    );
    Ok(words)
}

/// The entries of an `ls -1Ap` listing: folders (marked with `/`) first, each group by name.
pub(crate) fn parse_listing(output: &str) -> Vec<RemoteEntry> {
    let mut entries: Vec<RemoteEntry> = output
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .filter(|line| !line.is_empty())
        .map(|line| match line.strip_suffix('/') {
            Some(name) => RemoteEntry {
                name: name.to_owned(),
                directory: true,
            },
            None => RemoteEntry {
                name: line.to_owned(),
                directory: false,
            },
        })
        .collect();
    entries.sort_by_key(|entry| (!entry.directory, entry.name.to_lowercase()));
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_are_sorted_and_unique() {
        assert_eq!(
            parse_services("web\r\nphp\n\n  db \nphp\n"),
            ["db", "php", "web"]
        );
        assert!(parse_services("").is_empty());
    }

    #[test]
    fn containers_have_four_columns() {
        let output = "a1b2\tshop-php-1\tphp:8.3-cli\trunning\n\
                      c3d4\t/old\tmysql:8\texited\n\
                      broken line\n\
                      e5f6\tx\ty\tz\tw\n";
        let containers = parse_containers(output);
        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].name, "shop-php-1");
        assert!(containers[0].running);
        assert_eq!(containers[1].name, "old");
        assert!(!containers[1].running);
    }

    #[test]
    fn the_project_folder_is_found_among_the_mounts() {
        let compose = r#"{"services":{"php":{"volumes":[
            {"type":"bind","source":"C:\\work\\shop","target":"/app"},
            {"type":"volume","source":"cache","target":"/cache"},
            {"type":"bind","source":"C:\\work\\shop\\vendor","target":"/app/vendor"}]}}}"#;
        let all = parse_compose_mounts(compose, "php");
        assert_eq!(all.volumes, ["/cache"]);
        let mounts = all.binds;
        assert_eq!(mounts.len(), 2);
        assert_eq!(
            workdir_in(&mounts, r"C:\work\shop").as_deref(),
            Some("/app")
        );
        assert_eq!(
            workdir_in(&mounts, r"C:\work\shop\src").as_deref(),
            Some("/app/src")
        );
        assert_eq!(workdir_in(&mounts, r"C:\work\other"), None);
        assert_eq!(parse_compose_mounts(compose, "db"), Mounts::default());
        assert_eq!(parse_compose_mounts("not json", "php"), Mounts::default());
        let inspect = r#"[{"Type":"bind","Source":"/run/desktop/mnt/host/c/work/shop","Destination":"/var/www"},
            {"Type":"volume","Source":"x","Destination":"/data"}]"#;
        let mounts = parse_container_mounts(inspect).binds;
        assert_eq!(
            workdir_in(&mounts, r"C:\work\shop").as_deref(),
            Some("/var/www")
        );
    }

    #[test]
    fn volumes_inside_the_project_folder_are_named() {
        let volumes = [
            "/app/vendor",
            "/cache",
            "/application",
            "/app/",
            "/app/node_modules/",
        ]
        .map(str::to_owned);
        assert_eq!(
            covered_in(&volumes, "/app"),
            ["/app/", "/app/node_modules/", "/app/vendor"]
        );
        assert!(covered_in(&volumes, "/srv").is_empty());
    }

    #[test]
    fn images_without_a_name_or_tag_are_left_out() {
        assert_eq!(
            parse_images("php:8.3-cli\n<none>:<none>\nphp:<none>\nphp:8.3-cli\nnode:22\n"),
            ["node:22", "php:8.3-cli"]
        );
    }

    #[test]
    fn failures_are_named() {
        let daemon = classify(
            "failed to connect to the docker API at npipe:////./pipe/docker_engine",
            false,
        );
        assert!(matches!(daemon, DockerError::DaemonNotRunning { .. }));
        let daemon = classify(
            "Cannot connect to the Docker daemon at unix:///var/run/docker.sock.",
            true,
        );
        assert!(matches!(daemon, DockerError::DaemonNotRunning { .. }));
        let none = classify("no configuration file provided: not found", true);
        assert!(matches!(none, DockerError::NoCompose { .. }));
        assert!(matches!(
            classify("no configuration file provided", false),
            DockerError::Failed { .. }
        ));
    }

    #[test]
    fn a_missing_program_is_not_installed() {
        let docker = Docker::local().with_program("phpr-no-such-docker-program");
        let err = docker.images().expect_err("no program");
        assert_eq!(
            err,
            DockerError::NotInstalled {
                place: "on this system".to_owned()
            }
        );
        assert!(err.to_string().contains("on this system"));
    }

    #[test]
    fn a_wsl_folder_uses_the_docker_of_its_distribution() {
        let docker = Docker::for_directory(Path::new(r"\\wsl.localhost\Ubuntu\home\me\shop"));
        assert_eq!(docker.place(), "in the WSL distribution Ubuntu");
        assert_eq!(
            Docker::for_directory(Path::new("C:/work")).place(),
            "on this system"
        );
    }

    #[test]
    fn a_listing_has_folders_first() {
        let entries = parse_listing(
            "php
bin/
Composer.phar

android/
",
        );
        let names: Vec<(&str, bool)> = entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.directory))
            .collect();
        assert_eq!(
            names,
            [
                ("android", true),
                ("bin", true),
                ("Composer.phar", false),
                ("php", false)
            ]
        );
        assert!(parse_listing("").is_empty());
    }

    #[test]
    fn a_listing_goes_through_exec_or_run_like_the_tools() {
        let mut target = DockerTarget {
            kind: DockerKind::Service,
            name: "php".to_owned(),
            ..DockerTarget::default()
        };
        let running = listing_words(&target, true, "/usr/bin").unwrap_or_default();
        assert_eq!(&running[..4], ["compose", "exec", "-T", "php"]);
        assert_eq!(running.last().map(String::as_str), Some("/usr/bin"));
        let stopped = listing_words(&target, false, "/").unwrap_or_default();
        assert_eq!(&stopped[..5], ["compose", "run", "--rm", "-T", "php"]);
        target.kind = DockerKind::Container;
        let words = listing_words(&target, true, "/").unwrap_or_default();
        assert_eq!(&words[..2], ["exec", "php"]);
        assert!(matches!(
            listing_words(&target, false, "/"),
            Err(DockerError::Failed { message }) if message.contains("not running")
        ));
        target.kind = DockerKind::Image;
        let words = listing_words(&target, false, "/").unwrap_or_default();
        assert_eq!(&words[..3], ["run", "--rm", "php"]);
    }
}
