//! PHP in a real container: a script of the project folder, started in an image and in a running
//! container, with the paths translated. Skipped when there is no daemon or the image
//! `php:8.3-cli-alpine` is not pulled.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::PathBuf;
use std::process::Command;

use phpr_project::{Docker, DockerKind, DockerTarget, PhpInterpreter};

const IMAGE: &str = "php:8.3-cli-alpine";

fn available() -> bool {
    Docker::local()
        .images()
        .is_ok_and(|images| images.iter().any(|image| image == IMAGE))
}

/// A project folder with `a.php` in it; removed when dropped.
struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Project {
        let dir = std::env::temp_dir().join(format!("phpr-dk-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("a.php"),
            "<?php echo __FILE__, \"\n\", $argv[1] ?? '-';\n",
        )
        .unwrap();
        Project(dir)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_image_runs_a_script_of_the_project_and_the_paths_come_back() {
    if !available() {
        return;
    }
    let project = Project::new("image");
    let target = DockerTarget {
        kind: DockerKind::Image,
        name: IMAGE.to_owned(),
        workdir: "/app".to_owned(),
        ..Default::default()
    };
    let interpreter = PhpInterpreter::for_docker(&project.0, &target, false, true).unwrap();
    let script = project.0.join("a.php");
    let output = interpreter.run([script.as_os_str()]).unwrap();
    assert_eq!(output.code, Some(0), "{}", output.stderr);
    assert!(output.stdout.starts_with("/app/a.php"), "{}", output.stdout);
    let shown = interpreter.local_paths_in(&output.stdout);
    let slashes = |text: &str| text.replace('\\', "/");
    assert!(
        slashes(&shown).starts_with(&slashes(&project.0.to_string_lossy())),
        "{shown}"
    );
    let info = interpreter.detect().unwrap();
    assert!(info.version.starts_with("8.3"), "{info:?}");
}

#[test]
fn a_running_container_is_found_mounted_and_used() {
    if !available() {
        return;
    }
    let project = Project::new("exec");
    let name = format!("phpr-test-{}", std::process::id());
    let started = Command::new("docker")
        .args(["run", "-d", "--rm", "--name", &name, "-v"])
        .arg(format!("{}:/srv/app", project.0.display()))
        .args([IMAGE, "sleep", "120"])
        .output()
        .unwrap();
    assert!(started.status.success(), "{started:?}");
    let _stop = Stop(name.clone());

    let docker = Docker::local();
    let target = DockerTarget {
        kind: DockerKind::Container,
        name,
        workdir: String::new(),
        ..Default::default()
    };
    assert!(docker.is_running(&project.0, &target).unwrap());
    let workdir = docker.workdir_of(&project.0, &target).unwrap();
    assert_eq!(workdir.as_deref(), Some("/srv/app"));
    let target = DockerTarget {
        workdir: workdir.unwrap(),
        ..target
    };
    let interpreter = PhpInterpreter::for_docker(&project.0, &target, true, true).unwrap();
    let script = project.0.join("a.php");
    let output = interpreter.run([script.as_os_str(), "x".as_ref()]).unwrap();
    assert_eq!(output.stdout, "/srv/app/a.php\nx", "{}", output.stderr);
}

/// Stops the container of a test.
struct Stop(String);

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["stop", "-t", "0", &self.0])
            .output();
    }
}
