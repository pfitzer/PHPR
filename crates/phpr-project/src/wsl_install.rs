//! Installing the Linux programs PHPR ships (the language server, the file watcher) into a WSL
//! distribution (ADR 0003).
//!
//! A binary goes to `$XDG_CACHE_HOME/phpr/<folder>/<tag>/` (usually `~/.cache`) of the
//! distribution's user. The tag names its content, so an update installs next to the old one,
//! which is then removed.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

/// Why a program could not be installed.
#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    /// The Linux binary next to PHPR cannot be read.
    #[error("cannot read the Linux program {path}: {source}")]
    Binary {
        /// The binary.
        path: String,
        /// Why.
        source: std::io::Error,
    },
    /// `wsl.exe` cannot be started.
    #[error("cannot run wsl.exe: {0}")]
    Wsl(std::io::Error),
    /// A command in the distribution failed.
    #[error("in the WSL distribution {distro}: {message}")]
    Command {
        /// The distribution.
        distro: String,
        /// What it said.
        message: String,
    },
    /// The bundled build does not fit the processor of the distribution.
    #[error("the program is built for x86_64, the distribution {distro} runs on {machine}")]
    Machine {
        /// The distribution.
        distro: String,
        /// Its `uname -m`.
        machine: String,
    },
}

/// Stands for "no cache directory" in the arguments of [`LOCATE`]. An empty argument is not
/// used for that: some versions of `wsl.exe` reject it with `E_INVALIDARG`.
const NO_CACHE: &str = "-";

/// The cache directory as an argument of [`LOCATE`].
fn cache_argument(cache: Option<&str>) -> &str {
    cache.filter(|dir| !dir.is_empty()).unwrap_or(NO_CACHE)
}

/// Prints the processor, whether the binary is there and its path. `$1` is the tag, `$2` an
/// optional cache directory (`-` for none), `$3` the folder and `$4` the file name.
const LOCATE: &str = r#"
set -eu
cache="$2"
[ "$cache" = "-" ] && cache=""
dir="${cache:-${XDG_CACHE_HOME:-$HOME/.cache}}/phpr/$3/$1"
uname -m
if [ -x "$dir/$4" ]; then echo present; else echo missing; fi
printf '%s\n' "$dir/$4"
"#;

/// Writes standard input to `$1` if it has `$2` bytes, and removes other versions.
const WRITE: &str = r#"
set -eu
file="$1"
dir="$(dirname "$file")"
mkdir -p "$dir"
cat > "$file.new.$$"
if [ "$(wc -c < "$file.new.$$")" -ne "$2" ]; then
    rm -f "$file.new.$$"
    echo "the transfer was cut short" >&2
    exit 1
fi
chmod 755 "$file.new.$$"
mv "$file.new.$$" "$file"
for other in "$(dirname "$dir")"/*; do
    [ "$other" = "$dir" ] || rm -rf "$other"
done
"#;

/// Unpacks the tar archive on standard input into the directory of `$1` (a program inside it),
/// checks that the program `$2` is there and removes other versions.
const UNPACK: &str = r#"
set -eu
file="$1"
dir="$(dirname "$file")"
tmp="$dir.new.$$"
rm -rf "$tmp"
mkdir -p "$tmp"
if ! tar -x -C "$tmp"; then
    rm -rf "$tmp"
    echo "the transfer was cut short" >&2
    exit 1
fi
if [ ! -x "$tmp/$2" ]; then
    rm -rf "$tmp"
    echo "the archive has no program $2" >&2
    exit 1
fi
rm -rf "$dir"
mv "$tmp" "$dir"
for other in "$(dirname "$dir")"/*; do
    [ "$other" = "$dir" ] || rm -rf "$other"
done
"#;

/// A name for the content of a binary: its FNV-1a hash and length. For telling versions apart,
/// not for security.
fn tag(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}-{}", bytes.len())
}

/// `wsl.exe` writes its own messages in UTF-16, programs in the distribution in UTF-8.
pub(crate) fn text(output: &[u8]) -> String {
    if output.starts_with(&[0xff, 0xfe]) || (output.len() >= 2 && output[1] == 0) {
        let units: Vec<u16> = output
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(output).into_owned()
    }
}

/// Keeps Windows from opening a console window for `command`.
pub(crate) fn hidden(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Runs a program in the distribution with `input` on its standard input and returns its output.
pub(crate) fn run(distro: &str, args: &[&str], input: &[u8]) -> Result<String, InstallError> {
    let mut command = Command::new("wsl.exe");
    command
        .args(["-d", distro, "--exec"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hidden(&mut command);
    let mut child = command.spawn().map_err(InstallError::Wsl)?;
    // A program that does not read its input closes the pipe; its result decides.
    if let Some(mut stdin) = child.stdin.take()
        && let Err(err) = stdin.write_all(input)
    {
        tracing::debug!(%err, "the program did not take all of its input");
    }
    let output = child.wait_with_output().map_err(InstallError::Wsl)?;
    if !output.status.success() {
        let mut message = text(&output.stderr);
        if message.trim().is_empty() {
            message = text(&output.stdout);
        }
        return Err(InstallError::Command {
            distro: distro.to_owned(),
            message: message.trim().to_owned(),
        });
    }
    Ok(text(&output.stdout))
}

/// A program PHPR installs: its folder below `phpr/` and its file name there.
#[derive(Debug, Clone, Copy)]
pub struct Program<'a> {
    /// The folder.
    pub folder: &'a str,
    /// The file name.
    pub name: &'a str,
}

/// Makes sure `binary` is installed in `distro` and returns its path there. `cache` replaces the
/// user's cache directory. The program must answer `--version`. This starts the distribution if
/// needed and may take seconds, so it is not for the UI thread.
///
/// # Errors
/// If the binary cannot be read, WSL cannot be used, the processor does not fit, or the
/// installed program does not run.
pub fn install(
    distro: &str,
    program: &Program<'_>,
    binary: &Path,
    cache: Option<&str>,
) -> Result<String, InstallError> {
    let bytes = std::fs::read(binary).map_err(|source| InstallError::Binary {
        path: binary.display().to_string(),
        source,
    })?;
    let tag = tag(&bytes);
    let found = run(
        distro,
        &[
            "sh",
            "-c",
            LOCATE,
            "sh",
            &tag,
            cache_argument(cache),
            program.folder,
            program.name,
        ],
        &[],
    )?;
    let mut lines = found.lines();
    let (Some(machine), Some(state), Some(path)) = (lines.next(), lines.next(), lines.next())
    else {
        return Err(InstallError::Command {
            distro: distro.to_owned(),
            message: format!("unexpected answer: {found}"),
        });
    };
    if machine != "x86_64" {
        return Err(InstallError::Machine {
            distro: distro.to_owned(),
            machine: machine.to_owned(),
        });
    }
    if state != "present" {
        let size = bytes.len().to_string();
        run(distro, &["sh", "-c", WRITE, "sh", path, &size], &bytes)?;
        tracing::info!(distro, path, "installed in WSL");
    }
    // The program must start, also when it was already there.
    run(distro, &[path, "--version"], &[])?;
    Ok(path.to_owned())
}

/// A program with the files it needs, installed as a directory: `program` is the file name of
/// the executable inside `source`, `tag` names the version.
#[derive(Debug, Clone, Copy)]
pub struct Bundle<'a> {
    /// The folder below `phpr/` (also names the program's cache directory).
    pub folder: &'a str,
    /// The version; an update installs next to the old one, which is removed.
    pub tag: &'a str,
    /// The file name of the executable.
    pub program: &'a str,
}

/// Archives the files of a flat directory; the program is executable.
fn archive(source: &Path, program: &str) -> Result<Vec<u8>, InstallError> {
    let failed = |err: std::io::Error| InstallError::Binary {
        path: source.display().to_string(),
        source: err,
    };
    let mut builder = tar::Builder::new(Vec::new());
    let mut names: Vec<_> = std::fs::read_dir(source)
        .map_err(failed)?
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.file_name())
        .collect();
    names.sort();
    for name in names {
        let bytes = std::fs::read(source.join(&name)).map_err(failed)?;
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(if name == program { 0o755 } else { 0o644 });
        header.set_cksum();
        builder
            .append_data(&mut header, &name, bytes.as_slice())
            .map_err(failed)?;
    }
    builder.into_inner().map_err(failed)
}

/// Like [`install`] for a program that comes with files (a directory), for example the native
/// TypeScript server. Returns the path of the executable in `distro`; it must answer
/// `--version`.
///
/// # Errors
/// As [`install`]; also if `source` cannot be read.
pub fn install_bundle(
    distro: &str,
    bundle: &Bundle<'_>,
    source: &Path,
    cache: Option<&str>,
) -> Result<String, InstallError> {
    let found = run(
        distro,
        &[
            "sh",
            "-c",
            LOCATE,
            "sh",
            bundle.tag,
            cache_argument(cache),
            bundle.folder,
            bundle.program,
        ],
        &[],
    )?;
    let mut lines = found.lines();
    let (Some(machine), Some(state), Some(path)) = (lines.next(), lines.next(), lines.next())
    else {
        return Err(InstallError::Command {
            distro: distro.to_owned(),
            message: format!("unexpected answer: {found}"),
        });
    };
    if machine != "x86_64" {
        return Err(InstallError::Machine {
            distro: distro.to_owned(),
            machine: machine.to_owned(),
        });
    }
    if state != "present" {
        let bytes = archive(source, bundle.program)?;
        run(
            distro,
            &["sh", "-c", UNPACK, "sh", path, bundle.program],
            &bytes,
        )?;
        tracing::info!(distro, path, "installed in WSL");
    }
    run(distro, &[path, "--version"], &[])?;
    Ok(path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tag_follows_the_content() {
        assert_eq!(tag(b""), "cbf29ce484222325-0");
        assert_ne!(tag(b"ab"), tag(b"ba"));
        assert!(tag(b"ab").ends_with("-2"));
    }

    #[test]
    fn archives_a_flat_directory_with_an_executable_program() {
        let dir = std::env::temp_dir().join(format!("phpr-archive-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tsc"), b"program").unwrap();
        std::fs::write(dir.join("lib.d.ts"), b"declare").unwrap();
        let bytes = archive(&dir, "tsc").unwrap();
        let mut found = Vec::new();
        for entry in tar::Archive::new(bytes.as_slice()).entries().unwrap() {
            let entry = entry.unwrap();
            found.push((
                entry.path().unwrap().to_string_lossy().into_owned(),
                entry.header().mode().unwrap(),
            ));
        }
        assert_eq!(
            found,
            [("lib.d.ts".to_owned(), 0o644), ("tsc".to_owned(), 0o755)]
        );
        assert!(matches!(
            archive(&dir.join("missing"), "tsc"),
            Err(InstallError::Binary { .. })
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_argument_for_wsl_is_empty() {
        // Regression test for #407: `wsl.exe` may reject an empty argument with E_INVALIDARG.
        assert_eq!(cache_argument(None), "-");
        assert_eq!(cache_argument(Some("")), "-");
        assert_eq!(cache_argument(Some("/tmp/cache")), "/tmp/cache");
    }

    #[test]
    fn locate_reads_the_placeholder_as_no_cache() {
        let run = |cache: &str| {
            let output = std::process::Command::new("sh")
                .args(["-c", LOCATE, "sh", "tag", cache, "backend", "prog"])
                .env("XDG_CACHE_HOME", "/xdg")
                .output();
            output.map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        };
        // `sh` is not there on every development system; the script is checked where it is.
        if let (Ok(none), Ok(some)) = (run("-"), run("/own"))
            && !none.is_empty()
        {
            assert!(
                none.ends_with(
                    "/xdg/phpr/backend/tag/prog
"
                ),
                "{none}"
            );
            assert!(
                some.ends_with(
                    "/own/phpr/backend/tag/prog
"
                ),
                "{some}"
            );
        }
    }

    #[test]
    fn messages_of_wsl_are_utf16() {
        let utf16: Vec<u8> = "Fehler".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(text(&utf16), "Fehler");
        assert_eq!(text(b"plain"), "plain");
        assert_eq!(text(b""), "");
    }
}
