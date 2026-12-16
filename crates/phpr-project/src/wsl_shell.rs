//! Starting a program inside a WSL distribution, optionally in the environment the user's
//! login shell and `direnv` set up for the folder (ADR 0003). Used for Git and for the PHP
//! interpreter.

use std::ffi::OsStr;
use std::process::Command;

/// What `env` returns when the program does not exist.
pub const NOT_FOUND: i32 = 127;

/// Run by `sh` in a distribution: starts the user's login shell, interactive so that it reads
/// everything the Terminal reads, and in it `$1` (a script) with the remaining arguments. Shells
/// that do not understand `sh` syntax are replaced by `bash`.
const IN_LOGIN_SHELL: &str = r#"inner=$1; shift
shell=$(getent passwd "$(id -u)" | cut -d: -f7)
case ${shell##*/} in bash|zsh|sh|dash|ksh) ;; *) shell=bash ;; esac
exec "$shell" -ilc 'exec sh -c "$0" sh "$@"' "$inner" "$@""#;

/// What the script below writes in front of the path of the program it runs.
pub const PROGRAM_MARK: &str = "phpr-program:";

/// Loads the environment `direnv` gives the folder, if `direnv` is installed (it refuses folders
/// whose `.envrc` the user has not allowed), says which program is found there and runs it.
const WITH_DIRENV: &str = r#"report='printf "phpr-program:%s\n" "$(command -v "$1")" >&2; exec "$@"'
if command -v direnv >/dev/null 2>&1; then
exec direnv exec . sh -c "$report" sh "$@"
fi
exec sh -c "$report" sh "$@""#;

/// What a shell without a terminal says about that.
#[must_use]
pub fn is_shell_noise(line: &str) -> bool {
    line.contains("cannot set terminal process group")
        || line.contains("no job control in this shell")
}

/// The command that runs `program` with `args` in the folder `directory` (a Linux path) of
/// `distro`. With `shell` the program is found and started the way the user's terminal would:
/// through the login shell and `direnv`, which writes the path of the program found to standard
/// error behind [`PROGRAM_MARK`].
#[must_use]
pub fn command<I, S>(
    distro: &str,
    directory: &str,
    variables: &[(&str, &str)],
    shell: bool,
    program: &str,
    args: I,
) -> Command
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new("wsl.exe");
    command.args(["-d", distro, "--cd", directory, "--exec", "env"]);
    command.args(
        variables
            .iter()
            .map(|(name, value)| format!("{name}={value}")),
    );
    if shell {
        // `direnv` would list the names of all variables it sets.
        command.arg("DIRENV_LOG_FORMAT=");
        command.args(["sh", "-c", IN_LOGIN_SHELL, "sh", WITH_DIRENV]);
    }
    command.arg(program).args(args);
    // The messages of `wsl.exe` itself.
    command.env("WSL_UTF8", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW
        command.creation_flags(0x0800_0000);
    }
    command
}

/// What `ip route` prints for the default route: `default via 172.20.0.1 dev eth0`.
const DEFAULT_GATEWAY: &str = "ip route show default 2>/dev/null | awk '{ print $3; exit }'";

/// The address of the gateway in the answer of [`DEFAULT_GATEWAY`]: one IP address on a line.
#[must_use]
pub fn parse_gateway(output: &str) -> Option<String> {
    let line = output.lines().find(|line| !line.trim().is_empty())?.trim();
    line.parse::<std::net::IpAddr>()
        .ok()
        .map(|ip| ip.to_string())
}

/// The address under which a program in `distro` reaches Windows: the default gateway of the
/// distribution, which is the host in the default (NAT) network mode of WSL 2. `None` if the
/// distribution does not say. Blocks; call it off the UI thread.
#[must_use]
pub fn windows_host(distro: &str) -> Option<String> {
    let mut command = Command::new("wsl.exe");
    command.args(["-d", distro, "--exec", "sh", "-c", DEFAULT_GATEWAY]);
    command.env("WSL_UTF8", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().ok()?;
    parse_gateway(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gateway_is_one_address_on_a_line() {
        assert_eq!(parse_gateway("172.20.0.1\n").as_deref(), Some("172.20.0.1"));
        assert_eq!(
            parse_gateway("\n  10.0.0.2  \n").as_deref(),
            Some("10.0.0.2")
        );
        assert_eq!(parse_gateway("fe80::1\n").as_deref(), Some("fe80::1"));
        for text in ["", "\n", "eth0\n", "default via 1.2.3.4", "1.2.3"] {
            assert_eq!(parse_gateway(text), None, "{text:?}");
        }
    }
}
