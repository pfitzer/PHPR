//! A shell in a real container in a pseudo terminal. Skipped when there is no daemon or the image
//! `php:8.3-cli-alpine` is not pulled.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::time::{Duration, Instant};

use phpr_project::{Docker, DockerKind, DockerTarget};
use phpr_terminal::{Session, docker_shell};

const IMAGE: &str = "php:8.3-cli-alpine";

#[test]
fn an_image_gives_a_shell_in_the_workdir_with_the_project_mounted() {
    let docker = Docker::local();
    if !docker
        .images()
        .is_ok_and(|images| images.iter().any(|image| image == IMAGE))
    {
        return;
    }
    let dir = std::env::temp_dir().join(format!("phpr-dk-shell-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hello.txt"), "from the host").unwrap();
    let target = DockerTarget {
        kind: DockerKind::Image,
        name: IMAGE.to_owned(),
        workdir: "/srv/app".to_owned(),
        ..Default::default()
    };
    let shell = docker_shell(&docker, &target, &dir, true).unwrap();
    let session = Session::start(&shell, 200, 30).unwrap();
    session.send(b"pwd; cat hello.txt; exit\r");
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let text = session.screen().text().join("");
        if text.contains("/srv/appfrom the host") || text.contains("from the host") {
            assert!(text.contains("/srv/app"), "{text}");
            break;
        }
        assert!(Instant::now() < end, "no answer from the container: {text}");
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
