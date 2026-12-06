//! Which language server PHPR starts, from the settings.

use std::path::{Path, PathBuf};

use phpr_settings::{Backend, IntelligenceSettings};

use crate::error::LspError;
use crate::process::ServerCommand;

/// The file name of the bundled default backend.
#[must_use]
pub fn bundled_binary_name() -> &'static str {
    if cfg!(windows) {
        "phpantom_lsp.exe"
    } else {
        "phpantom_lsp"
    }
}

/// The file name of the Linux build of the default backend, shipped for WSL projects.
pub const LINUX_BINARY_NAME: &str = "phpantom_lsp-linux-x86_64";

/// The directory of the running executable, where the bundled backend is installed.
#[must_use]
pub fn install_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_owned))
}

/// The command for the configured backend. The bundled backend is expected in `install_dir`
/// (the directory of the `phpr` executable).
///
/// # Errors
/// [`LspError::BackendNotFound`] if the bundled binary is missing, [`LspError::EmptyCommand`] for
/// a custom backend without a command.
pub fn resolve(
    settings: &IntelligenceSettings,
    install_dir: &Path,
) -> Result<ServerCommand, LspError> {
    match settings.backend {
        Backend::Phpantom => {
            let program: PathBuf = install_dir.join(bundled_binary_name());
            if program.is_file() {
                Ok(ServerCommand::new(program))
            } else {
                Err(LspError::BackendNotFound(program))
            }
        }
        Backend::Custom => {
            let (program, args) = settings
                .command
                .split_first()
                .ok_or(LspError::EmptyCommand)?;
            let mut command = ServerCommand::new(program);
            command.args = args.to_vec();
            Ok(command)
        }
    }
}

/// Where the server for JavaScript and TypeScript comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeScriptSource {
    /// The `typescript_command` of the settings.
    Custom,
    /// The native TypeScript 7 of the project's `node_modules`.
    Project,
    /// The copy shipped next to the `phpr` executable.
    Bundled,
}

/// The server for JavaScript and TypeScript files and where it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeScriptBackend {
    /// Where the command comes from.
    pub source: TypeScriptSource,
    /// The command. For a project in WSL the program is a path of the distribution, or, with
    /// `install`, a placeholder that is replaced by the installed program.
    pub command: ServerCommand,
    /// For a project in WSL: the directory with the Linux build that is installed into the
    /// distribution first (on the server's thread).
    pub install: Option<PathBuf>,
}

/// The directory (next to the executable) with the Linux build of the bundled TypeScript.
pub const TYPESCRIPT_LINUX_DIR: &str = "typescript-linux-x64";

/// The directory (next to the executable) with the bundled native TypeScript.
pub const TYPESCRIPT_DIR: &str = "typescript";

/// The npm package with the native TypeScript for this platform, `None` if there is none.
#[must_use]
pub fn typescript_package() -> Option<&'static str> {
    native_package(cfg!(windows), cfg!(target_os = "macos"))
}

fn native_package(windows: bool, mac: bool) -> Option<&'static str> {
    let arch = if cfg!(target_arch = "x86_64") {
        "x64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        return None;
    };
    Some(match (windows, mac, arch) {
        (true, _, "x64") => "typescript-win32-x64",
        (true, _, _) => "typescript-win32-arm64",
        (_, true, "x64") => "typescript-darwin-x64",
        (_, true, _) => "typescript-darwin-arm64",
        (_, _, "x64") => "typescript-linux-x64",
        _ => "typescript-linux-arm64",
    })
}

/// The file name of the native TypeScript program.
fn tsc_name(windows: bool) -> &'static str {
    if windows { "tsc.exe" } else { "tsc" }
}

/// The program that the project's `node_modules` holds, if it is TypeScript 7 or later (earlier
/// versions have no native language server). `linux` selects the Linux package for projects
/// inside a WSL distribution.
fn project_typescript(root: &Path, linux: bool) -> Option<PathBuf> {
    let modules = root.join("node_modules");
    let manifest = std::fs::read_to_string(modules.join("typescript").join("package.json")).ok()?;
    let version: serde_json::Value = serde_json::from_str(&manifest).ok()?;
    let major: u32 = version
        .get("version")?
        .as_str()?
        .split('.')
        .next()?
        .parse()
        .ok()?;
    if major < 7 {
        return None;
    }
    let package = if linux {
        if cfg!(target_arch = "aarch64") {
            "typescript-linux-arm64"
        } else {
            "typescript-linux-x64"
        }
    } else {
        typescript_package()?
    };
    let program = modules
        .join("@typescript")
        .join(package)
        .join("lib")
        .join(tsc_name(!linux && cfg!(windows)));
    program.is_file().then_some(program)
}

/// The arguments that make `tsc` a language server.
const TYPESCRIPT_ARGS: [&str; 2] = ["--lsp", "--stdio"];

fn typescript_command(program: impl Into<PathBuf>) -> ServerCommand {
    let mut command = ServerCommand::new(program);
    command.args = TYPESCRIPT_ARGS.map(str::to_owned).to_vec();
    command
}

/// Finds the server for JavaScript and TypeScript files of the project at `root`, in this order:
/// the `typescript_command` of the settings, the native TypeScript 7 of the project's
/// `node_modules`, the bundled copy in `install_dir`. `None` if there is none.
///
/// A project in WSL gets its own TypeScript (the Linux package in its `node_modules`) or the
/// Linux build of the bundled copy (`typescript-linux-x64/`), which is installed into the
/// distribution.
#[must_use]
pub fn resolve_typescript(
    settings: &IntelligenceSettings,
    install_dir: &Path,
    root: &Path,
) -> Option<TypeScriptBackend> {
    if let Some((program, args)) = settings.typescript_command.split_first() {
        let mut command = ServerCommand::new(program);
        command.args = args.to_vec();
        return Some(TypeScriptBackend {
            source: TypeScriptSource::Custom,
            command,
            install: None,
        });
    }
    let wsl = matches!(
        phpr_project::Location::of(root),
        phpr_project::Location::Wsl(_)
    );
    if let Some(program) = project_typescript(root, wsl) {
        // Inside a distribution the program is named by its Linux path.
        let program = match phpr_project::Location::of(root) {
            phpr_project::Location::Wsl(project) => PathBuf::from(project.to_linux(&program)?),
            phpr_project::Location::Local => program,
        };
        return Some(TypeScriptBackend {
            source: TypeScriptSource::Project,
            command: typescript_command(program),
            install: None,
        });
    }
    if wsl {
        // The Linux build is installed into the distribution when the server starts.
        let linux = install_dir.join(TYPESCRIPT_LINUX_DIR);
        return linux
            .join(tsc_name(false))
            .is_file()
            .then(|| TypeScriptBackend {
                source: TypeScriptSource::Bundled,
                command: typescript_command(tsc_name(false)),
                install: Some(linux),
            });
    }
    let bundled = install_dir
        .join(TYPESCRIPT_DIR)
        .join(tsc_name(cfg!(windows)));
    bundled.is_file().then(|| TypeScriptBackend {
        source: TypeScriptSource::Bundled,
        command: typescript_command(bundled),
        install: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_backend_must_exist() {
        let dir = std::env::temp_dir().join("phpr-lsp-backend-test-missing");
        let settings = IntelligenceSettings::default();
        assert!(matches!(
            resolve(&settings, &dir),
            Err(LspError::BackendNotFound(path)) if path.ends_with(bundled_binary_name())
        ));
    }

    #[test]
    fn finds_the_bundled_backend() {
        let dir =
            std::env::temp_dir().join(format!("phpr-lsp-backend-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(bundled_binary_name()), b"").unwrap();
        let command = resolve(&IntelligenceSettings::default(), &dir).unwrap();
        assert_eq!(command.program, dir.join(bundled_binary_name()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_custom_backend_uses_its_command() {
        let settings = IntelligenceSettings {
            backend: Backend::Custom,
            command: vec!["node".into(), "server.js".into(), "--stdio".into()],
            ..IntelligenceSettings::default()
        };
        let command = resolve(&settings, Path::new(".")).unwrap();
        assert_eq!(command.program, Path::new("node"));
        assert_eq!(command.args, ["server.js", "--stdio"]);
        let empty = IntelligenceSettings {
            backend: Backend::Custom,
            command: Vec::new(),
            ..IntelligenceSettings::default()
        };
        assert!(matches!(
            resolve(&empty, Path::new(".")),
            Err(LspError::EmptyCommand)
        ));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("phpr-ts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A project whose `node_modules` holds TypeScript `version` and a native program.
    fn project_with_typescript(name: &str, version: &str) -> PathBuf {
        let root = scratch(name);
        let typescript = root.join("node_modules").join("typescript");
        std::fs::create_dir_all(&typescript).unwrap();
        std::fs::write(
            typescript.join("package.json"),
            format!(r#"{{"name":"typescript","version":"{version}"}}"#),
        )
        .unwrap();
        let lib = root
            .join("node_modules")
            .join("@typescript")
            .join(typescript_package().unwrap())
            .join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join(tsc_name(cfg!(windows))), b"").unwrap();
        root
    }

    #[test]
    fn there_is_no_typescript_server_without_a_source() {
        let root = scratch("none");
        let install = scratch("none-install");
        assert!(resolve_typescript(&IntelligenceSettings::default(), &install, &root).is_none());
    }

    #[test]
    fn the_settings_win_over_the_project_and_the_bundle() {
        let root = project_with_typescript("custom", "7.0.2");
        let settings = IntelligenceSettings {
            typescript_command: vec!["ts-server".into(), "--stdio".into()],
            ..IntelligenceSettings::default()
        };
        let found = resolve_typescript(&settings, &root, &root).unwrap();
        assert_eq!(found.source, TypeScriptSource::Custom);
        assert_eq!(found.command.program, Path::new("ts-server"));
        assert_eq!(found.command.args, ["--stdio"]);
    }

    #[test]
    fn the_project_provides_typescript_7_and_later() {
        let install = scratch("project-install");
        let root = project_with_typescript("seven", "7.0.2");
        let found = resolve_typescript(&IntelligenceSettings::default(), &install, &root).unwrap();
        assert_eq!(found.source, TypeScriptSource::Project);
        assert!(found.command.program.starts_with(root.join("node_modules")));
        assert_eq!(found.command.args, ["--lsp", "--stdio"]);
        // TypeScript 5 has no native language server.
        let old = project_with_typescript("five", "5.9.3");
        assert!(resolve_typescript(&IntelligenceSettings::default(), &install, &old).is_none());
    }

    #[test]
    fn the_bundled_typescript_is_the_fallback() {
        let root = scratch("bundle-root");
        let install = scratch("bundle-install");
        let dir = install.join(TYPESCRIPT_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(tsc_name(cfg!(windows))), b"").unwrap();
        let found = resolve_typescript(&IntelligenceSettings::default(), &install, &root).unwrap();
        assert_eq!(found.source, TypeScriptSource::Bundled);
        assert_eq!(found.command.program, dir.join(tsc_name(cfg!(windows))));
    }

    #[test]
    fn names_the_native_package_per_platform() {
        assert!(typescript_package().is_some_and(|name| name.starts_with("typescript-")));
        assert_eq!(tsc_name(true), "tsc.exe");
        assert_eq!(tsc_name(false), "tsc");
    }

    #[test]
    fn a_wsl_project_gets_the_linux_build_to_install() {
        let install = scratch("wsl-install");
        let root = Path::new(r"\\wsl.localhost\Ubuntu\home\u\app");
        assert!(resolve_typescript(&IntelligenceSettings::default(), &install, root).is_none());
        let linux = install.join(TYPESCRIPT_LINUX_DIR);
        std::fs::create_dir_all(&linux).unwrap();
        std::fs::write(linux.join("tsc"), b"").unwrap();
        // The Windows copy is of no use there.
        let windows = install.join(TYPESCRIPT_DIR);
        std::fs::create_dir_all(&windows).unwrap();
        std::fs::write(windows.join(tsc_name(cfg!(windows))), b"").unwrap();
        let found = resolve_typescript(&IntelligenceSettings::default(), &install, root).unwrap();
        assert_eq!(found.source, TypeScriptSource::Bundled);
        assert_eq!(found.install, Some(linux));
        assert_eq!(found.command.args, ["--lsp", "--stdio"]);
    }
}
