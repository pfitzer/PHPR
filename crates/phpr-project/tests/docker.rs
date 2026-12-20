//! Asking Docker for services, containers and images, against stand-in programs for `docker`
//! (a shell script, or a batch file on Windows), and once against the real one if there is a
//! daemon.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use phpr_project::{Docker, DockerError};

#[cfg(windows)]
const FAKE: &str = "@echo off\r\n\
    if \"%1\"==\"compose\" (\r\n\
    echo web\r\n\
    echo php\r\n\
    echo cwd:%CD%\r\n\
    exit /b 0\r\n\
    )\r\n\
    if \"%1\"==\"ps\" (\r\n\
    echo a1b2\tshop-php-1\tphp:8.3-cli\trunning\r\n\
    echo c3d4\told\tmysql:8\texited\r\n\
    exit /b 0\r\n\
    )\r\n\
    echo php:8.3-cli\r\n\
    echo ^<none^>:^<none^>\r\n\
    exit /b 0\r\n";

#[cfg(not(windows))]
const FAKE: &str = "#!/bin/sh\n\
    case \"$1\" in\n\
    compose) echo web; echo php; echo \"cwd:$PWD\" ;;\n\
    ps) printf 'a1b2\tshop-php-1\tphp:8.3-cli\trunning\nc3d4\told\tmysql:8\texited\n' ;;\n\
    *) echo php:8.3-cli; echo '<none>:<none>' ;;\n\
    esac\n";

#[cfg(windows)]
const NO_DAEMON: &str =
    "@echo off\r\necho failed to connect to the docker API at npipe 1>&2\r\nexit /b 1\r\n";

#[cfg(not(windows))]
const NO_DAEMON: &str = "#!/bin/sh\necho 'Cannot connect to the Docker daemon at unix:///var/run/docker.sock.' >&2\nexit 1\n";

/// Asks until the stand-in is no longer reported as busy ("Text file busy"): a script that was
/// just written is, while another test of this binary forks.
fn retrying<T>(mut ask: impl FnMut() -> Result<T, DockerError>) -> Result<T, DockerError> {
    for _ in 0..100 {
        match ask() {
            Err(DockerError::Failed { message }) if message.contains("Text file busy") => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            answer => return answer,
        }
    }
    ask()
}

static NUMBER: AtomicUsize = AtomicUsize::new(0);

/// A folder with a stand-in `docker` in it; removed when dropped.
struct Fake {
    directory: PathBuf,
    program: PathBuf,
}

impl Fake {
    fn new(script: &str) -> Fake {
        let directory = std::env::temp_dir().join(format!(
            "phpr-docker-{}-{}",
            std::process::id(),
            NUMBER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let program = directory.join(if cfg!(windows) {
            "docker.cmd"
        } else {
            "docker"
        });
        std::fs::write(&program, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Fake { directory, program }
    }

    fn docker(&self) -> Docker {
        Docker::local().with_program(self.program.to_str().unwrap())
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

#[test]
fn services_are_listed_in_the_project_folder() {
    let fake = Fake::new(FAKE);
    let services = retrying(|| fake.docker().services(&fake.directory)).unwrap();
    assert_eq!(
        &services[..3],
        [
            "cwd:".to_owned() + &services[0][4..],
            "php".into(),
            "web".into()
        ]
    );
    assert!(services[0].contains("phpr-docker-"), "{services:?}");
}

#[cfg(windows)]
const RECORD: &str = "@echo off
echo %* > \"%~dp0args.txt\"
echo web
exit /b 0
";

#[cfg(not(windows))]
const RECORD: &str = "#!/bin/sh
echo \"$*\" > \"$(dirname \"$0\")/args.txt\"
echo web
";

#[test]
fn the_services_come_from_the_configuration_files_that_are_given() {
    let fake = Fake::new(RECORD);
    let files = ["docker-compose.yml".to_owned(), "dev.yml".to_owned()];
    let services = retrying(|| fake.docker().services_in(&fake.directory, &files)).unwrap();
    assert_eq!(services, ["web"]);
    let args = std::fs::read_to_string(fake.directory.join("args.txt")).unwrap();
    assert_eq!(
        args.trim(),
        "compose -f docker-compose.yml -f dev.yml config --services"
    );
    // Without files Compose finds its own.
    retrying(|| fake.docker().services(&fake.directory)).unwrap();
    let args = std::fs::read_to_string(fake.directory.join("args.txt")).unwrap();
    assert_eq!(args.trim(), "compose config --services");
}

#[test]
fn containers_and_images_are_listed() {
    let fake = Fake::new(FAKE);
    let containers = retrying(|| fake.docker().containers()).unwrap();
    assert_eq!(containers.len(), 2);
    assert_eq!(containers[0].name, "shop-php-1");
    assert_eq!(containers[0].image, "php:8.3-cli");
    assert!(containers[0].running && !containers[1].running);
    assert_eq!(
        retrying(|| fake.docker().images()).unwrap(),
        ["php:8.3-cli"]
    );
}

#[test]
fn a_daemon_that_does_not_run_is_named() {
    let fake = Fake::new(NO_DAEMON);
    let err = retrying(|| fake.docker().containers()).unwrap_err();
    assert!(matches!(err, DockerError::DaemonNotRunning { .. }), "{err}");
    assert!(err.to_string().contains("daemon is not running"));
}

/// Against the real Docker: only checks that the answer is a list or a named error. A daemon that
/// is still starting or hangs (as on a CI runner) is named by the time limit.
#[test]
fn the_real_docker_answers_or_is_named() {
    match Docker::local().images() {
        Ok(images) => assert!(images.iter().all(|image| !image.contains("<none>"))),
        Err(
            DockerError::NotInstalled { .. }
            | DockerError::DaemonNotRunning { .. }
            | DockerError::TimedOut { .. },
        ) => {}
        Err(other) => panic!("unexpected: {other}"),
    }
}
