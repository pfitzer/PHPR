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

/// The command of the server for JavaScript and TypeScript files, `None` if none is configured.
#[must_use]
pub fn resolve_typescript(settings: &IntelligenceSettings) -> Option<ServerCommand> {
    let (program, args) = settings.typescript_command.split_first()?;
    let mut command = ServerCommand::new(program);
    command.args = args.to_vec();
    Some(command)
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
    fn the_typescript_server_is_optional() {
        assert!(resolve_typescript(&IntelligenceSettings::default()).is_none());
        let settings = IntelligenceSettings {
            typescript_command: vec!["tsc".into(), "--lsp".into(), "--stdio".into()],
            ..IntelligenceSettings::default()
        };
        let command = resolve_typescript(&settings).unwrap();
        assert_eq!(command.program, Path::new("tsc"));
        assert_eq!(command.args, ["--lsp", "--stdio"]);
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
}
