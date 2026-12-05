//! Which program a terminal runs, and where.

use std::path::{Path, PathBuf};

use phpr_project::WslPath;

/// A program to run in a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    /// The program.
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// The directory it starts in.
    pub directory: PathBuf,
}

/// The shell for `directory`. A directory inside a WSL distribution gets the user's shell of
/// exactly that distribution (ADR 0003), whatever is configured for Windows. Otherwise it is the
/// shell of the system: the configured program if there is one, else Windows PowerShell on Windows and `$SHELL` (or `/bin/sh`) elsewhere.
#[must_use]
pub fn default_shell(
    configured: Option<&str>,
    directory: &Path,
    env: impl Fn(&str) -> Option<String>,
) -> Shell {
    if let Some(wsl) = WslPath::parse(directory) {
        // Without a command `wsl.exe` starts the user's login shell, which reads their profile.
        let args = ["-d", wsl.distro(), "--cd", wsl.linux_path()];
        return Shell {
            program: "wsl.exe".to_owned(),
            args: args.map(str::to_owned).to_vec(),
            directory: directory.to_owned(),
        };
    }
    let configured = configured.map(str::trim).filter(|path| !path.is_empty());
    let (program, args) = match configured {
        Some(program) => (program.to_owned(), Vec::new()),
        None if cfg!(windows) => ("powershell.exe".to_owned(), vec!["-NoLogo".to_owned()]),
        None => (
            env("SHELL")
                .filter(|shell| !shell.is_empty())
                .unwrap_or_else(|| "/bin/sh".to_owned()),
            Vec::new(),
        ),
    };
    Shell {
        program,
        args,
        directory: directory.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_configured_program_wins() {
        let shell = default_shell(Some(" fish "), Path::new("/p"), |_| None);
        assert_eq!((shell.program.as_str(), shell.args.len()), ("fish", 0));
        assert_eq!(shell.directory, Path::new("/p"));
    }

    #[test]
    fn without_a_setting_the_shell_of_the_system() {
        let shell = default_shell(Some(""), Path::new("."), |_| Some("/bin/zsh".to_owned()));
        let expected = if cfg!(windows) {
            "powershell.exe"
        } else {
            "/bin/zsh"
        };
        assert_eq!(shell.program, expected);
    }

    #[cfg(windows)]
    #[test]
    fn a_project_in_wsl_gets_the_shell_of_its_distribution() {
        let project = Path::new(r"\\wsl.localhost\Ubuntu-24.04\home\me\my code");
        // A configured Windows program does not replace the shell of the distribution.
        let shell = default_shell(Some("pwsh.exe"), project, |_| None);
        assert_eq!(shell.program, "wsl.exe");
        assert_eq!(
            shell.args,
            ["-d", "Ubuntu-24.04", "--cd", "/home/me/my code"]
        );
        assert_eq!(shell.directory, project);
    }
}
