//! The shells a new tab can run, as in the menu next to `+`: what is installed, which of it is
//! offered for a directory and how each one is started there.

use std::path::{Path, PathBuf};
use std::process::Command;

use phpr_project::WslPath;

use crate::shell::Shell;

/// Shells of `/etc/shells` that are offered; the others (`sh`, `dash`, `rbash`, `tmux`) are not
/// meant for interactive work, and PhpStorm does not list them either.
const INTERACTIVE: [&str; 3] = ["bash", "zsh", "fish"];

/// What is installed. [`detect`] fills it; tests build it by hand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Installed {
    /// Windows PowerShell.
    pub windows_powershell: Option<String>,
    /// The Command Prompt.
    pub cmd: Option<String>,
    /// PowerShell 7 and later.
    pub powershell: Option<String>,
    /// The `bash.exe` of Git for Windows.
    pub git_bash: Option<String>,
    /// The WSL distributions.
    pub distributions: Vec<String>,
    /// The shells of the distribution the directory is in.
    pub distribution_shells: Vec<String>,
    /// The shells of a system other than Windows.
    pub unix_shells: Vec<String>,
}

/// How a chosen shell is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    /// A program of the system, started in the directory.
    Program {
        /// The program.
        program: String,
        /// Its arguments.
        args: Vec<String>,
    },
    /// A shell inside a WSL distribution.
    Wsl {
        /// The distribution.
        distro: String,
        /// The shell; `None` is the user's login shell.
        shell: Option<String>,
    },
}

/// One entry of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// The text of the entry.
    pub label: String,
    /// The name of a tab running it.
    pub tab: String,
    /// What it starts.
    pub launch: Launch,
}

/// A section of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// The heading (`WSL`, `Host`).
    pub title: &'static str,
    /// The entries, never empty.
    pub choices: Vec<Choice>,
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn with_path(path: &str) -> String {
    format!("{} ({path})", file_name(path))
}

/// The menu for terminals of `directory`.
#[must_use]
pub fn menu(directory: &Path, installed: &Installed) -> Vec<Section> {
    let wsl = WslPath::parse(directory);
    let mut sections = Vec::new();
    if let Some(wsl) = &wsl {
        let choices = installed
            .distribution_shells
            .iter()
            .map(|shell| Choice {
                label: with_path(shell),
                tab: file_name(shell).to_owned(),
                launch: Launch::Wsl {
                    distro: wsl.distro().to_owned(),
                    shell: Some(shell.clone()),
                },
            })
            .collect();
        sections.push(Section {
            title: "WSL",
            choices,
        });
    }

    let mut host = Vec::new();
    let mut program = |label: &str, path: &Option<String>, args: &[&str]| {
        if let Some(path) = path {
            host.push(Choice {
                label: label.to_owned(),
                tab: label.to_owned(),
                launch: Launch::Program {
                    program: path.clone(),
                    args: args.iter().map(|&a| a.to_owned()).collect(),
                },
            });
        }
    };
    program(
        "Windows PowerShell",
        &installed.windows_powershell,
        &["-NoLogo"],
    );
    // `cmd.exe` cannot start in a share. `pushd` would map a drive letter that stays behind
    // when the tab is closed, so it is not offered there.
    if wsl.is_none() {
        program("Command Prompt", &installed.cmd, &[]);
    }
    program("PowerShell", &installed.powershell, &["-NoLogo"]);
    program("Git Bash", &installed.git_bash, &["--login", "-i"]);
    for distro in &installed.distributions {
        host.push(Choice {
            label: distro.clone(),
            tab: distro.clone(),
            launch: Launch::Wsl {
                distro: distro.clone(),
                shell: None,
            },
        });
    }
    for shell in &installed.unix_shells {
        host.push(Choice {
            label: with_path(shell),
            tab: file_name(shell).to_owned(),
            launch: Launch::Program {
                program: shell.clone(),
                args: Vec::new(),
            },
        });
    }
    sections.push(Section {
        title: "Host",
        choices: host,
    });
    sections.retain(|section| !section.choices.is_empty());
    sections
}

/// The shell to run for a chosen entry, started in `directory`.
///
/// A distribution other than the one the directory is in cannot see it; its shell starts in the
/// home directory there.
#[must_use]
pub fn shell_for(launch: &Launch, directory: &Path) -> Shell {
    match launch {
        Launch::Program { program, args } => Shell {
            program: program.clone(),
            args: args.clone(),
            directory: directory.to_owned(),
        },
        Launch::Wsl { distro, shell } => {
            let start = match WslPath::parse(directory) {
                Some(wsl) if wsl.distro().eq_ignore_ascii_case(distro) => {
                    wsl.linux_path().to_owned()
                }
                Some(_) => "~".to_owned(),
                // `wsl.exe` translates a Windows path itself (`/mnt/c/...`).
                None => directory.to_string_lossy().into_owned(),
            };
            let mut args = vec!["-d".to_owned(), distro.clone(), "--cd".to_owned(), start];
            if let Some(shell) = shell {
                args.extend(["--exec".to_owned(), shell.clone(), "-l".to_owned()]);
            }
            Shell {
                program: "wsl.exe".to_owned(),
                args,
                directory: directory.to_owned(),
            }
        }
    }
}

/// The interactive shells in the content of `/etc/shells`.
fn parse_shells(content: &str) -> Vec<String> {
    content
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('/') && INTERACTIVE.contains(&file_name(line)))
        .map(str::to_owned)
        .collect()
}

/// The distributions in the output of `wsl.exe --list --quiet` (UTF-16). Docker's own
/// distributions have no shell to work in.
fn parse_distributions(output: &[u8]) -> Vec<String> {
    let units: Vec<u16> = output
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    String::from_utf16_lossy(&units)
        .lines()
        .map(|line| line.trim_matches(['\u{feff}', ' ', '\r', '\0']))
        .filter(|name| !name.is_empty() && !name.starts_with("docker-desktop"))
        .map(str::to_owned)
        .collect()
}

/// The output of a command, without opening a console window.
fn output(program: &str, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = Command::new(program);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW
        command.creation_flags(0x0800_0000);
    }
    match command.output() {
        Ok(output) if output.status.success() => Some(output.stdout),
        Ok(output) => {
            tracing::debug!(program, status = %output.status, "command failed");
            None
        }
        Err(err) => {
            tracing::debug!(program, %err, "command could not be run");
            None
        }
    }
}

fn existing(path: PathBuf) -> Option<String> {
    path.is_file().then(|| path.to_string_lossy().into_owned())
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|file| file.is_file())
}

fn git_bash() -> Option<String> {
    // `<git>\cmd\git.exe` is on the path, bash is in `<git>\bin`.
    let beside_git = on_path("git.exe").and_then(|git| {
        let root = git.parent()?.parent()?;
        existing(root.join("bin").join("bash.exe"))
    });
    beside_git.or_else(|| {
        let programs = PathBuf::from(std::env::var_os("ProgramFiles")?);
        existing(programs.join("Git").join("bin").join("bash.exe"))
    })
}

/// Finds out what is installed. Runs programs and may take seconds (a stopped distribution is
/// started to read its shells): not for the UI thread.
#[must_use]
pub fn detect(directory: &Path) -> Installed {
    if !cfg!(windows) {
        let shells = std::fs::read_to_string("/etc/shells").unwrap_or_default();
        return Installed {
            unix_shells: parse_shells(&shells),
            ..Installed::default()
        };
    }
    let system = std::env::var_os("SystemRoot").map(PathBuf::from);
    let in_system = |parts: &[&str]| {
        let mut path = system.clone()?;
        path.extend(parts);
        existing(path)
    };
    let distribution_shells = WslPath::parse(directory)
        .and_then(|wsl| {
            let args = ["-d", wsl.distro(), "--exec", "cat", "/etc/shells"];
            output("wsl.exe", &args)
        })
        .map(|content| parse_shells(&String::from_utf8_lossy(&content)))
        .unwrap_or_default();
    Installed {
        windows_powershell: in_system(&["System32", "WindowsPowerShell", "v1.0", "powershell.exe"]),
        cmd: in_system(&["System32", "cmd.exe"]),
        powershell: on_path("pwsh.exe").map(|path| path.to_string_lossy().into_owned()),
        git_bash: git_bash(),
        distributions: output("wsl.exe", &["--list", "--quiet"])
            .map(|list| parse_distributions(&list))
            .unwrap_or_default(),
        distribution_shells,
        unix_shells: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed() -> Installed {
        Installed {
            windows_powershell: Some("ps.exe".to_owned()),
            cmd: Some("cmd.exe".to_owned()),
            powershell: None,
            git_bash: Some("bash.exe".to_owned()),
            distributions: vec!["Ubuntu-24.04".to_owned(), "Debian".to_owned()],
            distribution_shells: vec!["/bin/bash".to_owned(), "/usr/bin/bash".to_owned()],
            unix_shells: Vec::new(),
        }
    }

    fn labels(sections: &[Section]) -> Vec<(&str, Vec<&str>)> {
        sections
            .iter()
            .map(|s| {
                (
                    s.title,
                    s.choices.iter().map(|c| c.label.as_str()).collect(),
                )
            })
            .collect()
    }

    const IN_WSL: &str = r"\\wsl.localhost\Ubuntu-24.04\home\me\my code";

    #[test]
    fn a_project_in_wsl_lists_its_shells_first_and_no_command_prompt() {
        let sections = menu(Path::new(IN_WSL), &installed());
        assert_eq!(
            labels(&sections),
            [
                ("WSL", vec!["bash (/bin/bash)", "bash (/usr/bin/bash)"]),
                (
                    "Host",
                    vec!["Windows PowerShell", "Git Bash", "Ubuntu-24.04", "Debian"]
                ),
            ]
        );
    }

    #[test]
    fn a_local_project_has_only_the_host_section() {
        let installed = Installed {
            distribution_shells: Vec::new(),
            ..installed()
        };
        let sections = menu(Path::new(r"C:\code"), &installed);
        assert_eq!(
            labels(&sections),
            [(
                "Host",
                vec![
                    "Windows PowerShell",
                    "Command Prompt",
                    "Git Bash",
                    "Ubuntu-24.04",
                    "Debian"
                ]
            )]
        );
    }

    #[test]
    fn a_distribution_shell_starts_in_the_directory_as_the_distribution_sees_it() {
        let launch = |distro: &str, shell: Option<&str>| Launch::Wsl {
            distro: distro.to_owned(),
            shell: shell.map(str::to_owned),
        };
        let args = |launch: &Launch, directory: &str| shell_for(launch, Path::new(directory)).args;
        assert_eq!(
            args(&launch("Ubuntu-24.04", Some("/bin/bash")), IN_WSL),
            [
                "-d",
                "Ubuntu-24.04",
                "--cd",
                "/home/me/my code",
                "--exec",
                "/bin/bash",
                "-l"
            ]
        );
        // Another distribution cannot see the project.
        assert_eq!(
            args(&launch("Debian", None), IN_WSL),
            ["-d", "Debian", "--cd", "~"]
        );
        assert_eq!(
            args(&launch("Debian", None), r"C:\code"),
            ["-d", "Debian", "--cd", r"C:\code"]
        );
    }

    #[test]
    fn reads_etc_shells_and_the_distribution_list() {
        let shells = "# comment\n/bin/sh\n/bin/bash\n/usr/bin/tmux\n/usr/bin/zsh\n";
        assert_eq!(parse_shells(shells), ["/bin/bash", "/usr/bin/zsh"]);
        let list: Vec<u8> = "Ubuntu-24.04\r\ndocker-desktop\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(parse_distributions(&list), ["Ubuntu-24.04"]);
    }
}
