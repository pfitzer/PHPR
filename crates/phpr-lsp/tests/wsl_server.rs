//! The language server of a project in a real WSL distribution, asked with Windows paths. Runs
//! only if `PHPR_TEST_WSL_DISTRO` names one and `PHPR_TEST_LINUX_BACKEND` the Linux build
//! (`scripts/backend.sh linux`). Installs it into the user's cache of the distribution.

#![allow(clippy::unwrap_used, clippy::print_stderr, reason = "test code")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use phpr_lsp::{LanguageServer, ServerHandle};
use phpr_project::WslPath;
use phpr_settings::IntelligenceSettings;

fn inside(distro: &str, args: &[&str]) -> String {
    let output = Command::new("wsl.exe")
        .args(["-d", distro, "--exec"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The server processes of the distribution that work in `folder`.
fn servers_in(distro: &str, folder: &str) -> usize {
    inside(
        distro,
        &[
            "sh",
            "-c",
            "n=0; for p in /proc/[0-9]*; do case \"$(readlink $p/cwd 2>/dev/null)\" in \"$1\"*) \
             grep -q phpantom $p/comm 2>/dev/null && n=$((n+1));; esac; done; echo $n",
            "sh",
            folder,
        ],
    )
    .trim()
    .parse()
    .unwrap()
}

#[test]
fn resolves_and_completes_with_windows_paths() {
    let (Ok(distro), Ok(binary)) = (
        std::env::var("PHPR_TEST_WSL_DISTRO"),
        std::env::var("PHPR_TEST_LINUX_BACKEND"),
    ) else {
        eprintln!("skipped: PHPR_TEST_WSL_DISTRO or PHPR_TEST_LINUX_BACKEND is not set");
        return;
    };
    let install_dir = PathBuf::from(binary).parent().unwrap().to_owned();
    let folder = format!("/tmp/phpr wsl project {}", std::process::id());
    let tmp = WslPath::parse(Path::new(&format!(r"\\wsl.localhost\{distro}\tmp"))).unwrap();
    let root = tmp.to_windows(&folder).unwrap();
    inside(&distro, &["mkdir", "-p", &format!("{folder}/src")]);
    let target = root.join("src").join("Greeter.php");
    std::fs::write(
        &target,
        "<?php\nnamespace App;\nclass Greeter { public function greet(): void {} }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("composer.json"),
        r#"{"autoload": {"psr-4": {"App\\": "src/"}}}"#,
    )
    .unwrap();
    let user = root.join("src").join("main.php");
    let text = "<?php\nnamespace App;\n$g = new Greeter();\n$g->gr\n";
    std::fs::write(&user, text).unwrap();

    let server =
        LanguageServer::for_project(&IntelligenceSettings::default(), &install_dir, &root).unwrap();
    let handle = ServerHandle::spawn(server).unwrap();
    handle.open(user.clone(), text.to_owned());

    // The first answers may come before the project is indexed.
    let end = Instant::now() + Duration::from_secs(60);
    let found = loop {
        let found = handle
            .definition(user.clone(), 2, 10)
            .recv_timeout(Duration::from_secs(60))
            .unwrap()
            .unwrap();
        if !found.is_empty() || Instant::now() > end {
            break found;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    // The declaration comes back as the Windows path of the file.
    assert_eq!(
        found.first().map(|l| (l.path.clone(), l.line)),
        Some((target, 2))
    );
    let completion = handle
        .completion(user, 3, 6)
        .recv_timeout(Duration::from_secs(60))
        .unwrap()
        .unwrap();
    assert!(
        completion
            .items
            .iter()
            .any(|i| i.filter_text.starts_with("greet")),
        "{:?}",
        completion
            .items
            .iter()
            .map(|i| &i.label)
            .collect::<Vec<_>>()
    );

    assert_eq!(servers_in(&distro, &folder), 1);
    drop(handle);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(servers_in(&distro, &folder), 0, "a server was left behind");
    inside(&distro, &["rm", "-rf", &folder]);
}

/// The bundled Linux TypeScript is installed into the distribution and answers for a project
/// there. Runs if `PHPR_TEST_WSL_DISTRO` and `PHPR_TEST_LINUX_TYPESCRIPT` (the
/// `typescript-linux-x64` directory made by `scripts/typescript.sh linux`) are set.
#[test]
fn the_typescript_server_runs_in_the_distribution() {
    let (Ok(distro), Ok(linux)) = (
        std::env::var("PHPR_TEST_WSL_DISTRO"),
        std::env::var("PHPR_TEST_LINUX_TYPESCRIPT"),
    ) else {
        eprintln!("skipped: PHPR_TEST_WSL_DISTRO or PHPR_TEST_LINUX_TYPESCRIPT is not set");
        return;
    };
    let linux = PathBuf::from(linux);
    // The directory next to the executable that holds `typescript-linux-x64`.
    let install_dir = linux.parent().unwrap().to_owned();
    let folder = format!("/tmp/phpr wsl ts project {}", std::process::id());
    let tmp = WslPath::parse(Path::new(&format!(r"\\wsl.localhost\{distro}\tmp"))).unwrap();
    let root = tmp.to_windows(&folder).unwrap();
    inside(&distro, &["mkdir", "-p", &folder]);
    std::fs::write(root.join("tsconfig.json"), "{}").unwrap();
    let util = root.join("util.ts");
    let util_text = "export function greetEveryone(name: string): string { return name; }\n";
    std::fs::write(&util, util_text).unwrap();
    let main = root.join("main.ts");
    let main_text = "import { greetEveryone } from \"./util\";\ngreetEveryone(\"a\");\ngre";
    std::fs::write(&main, main_text).unwrap();

    let backend = phpr_lsp::backend::resolve_typescript(
        &IntelligenceSettings::default(),
        &install_dir,
        &root,
    )
    .unwrap();
    assert!(backend.install.is_some(), "{backend:?}");
    let server = LanguageServer::for_typescript(&backend, &root);
    let handle = ServerHandle::spawn(server).unwrap();
    handle.open(util.clone(), util_text.to_owned());
    handle.open(main.clone(), main_text.to_owned());

    let definition = handle
        .definition(main.clone(), 1, 3)
        .recv_timeout(Duration::from_secs(120))
        .unwrap()
        .unwrap();
    assert!(
        definition.iter().any(|l| l.path.ends_with("util.ts")),
        "{definition:?}"
    );
    let completion = handle
        .completion(main, 2, 3)
        .recv_timeout(Duration::from_secs(120))
        .unwrap()
        .unwrap();
    assert!(
        completion.items.iter().any(|i| i.label == "greetEveryone"),
        "{} items",
        completion.items.len()
    );
    drop(handle);
    inside(&distro, &["rm", "-rf", &folder]);
}
