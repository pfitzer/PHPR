//! Composer: reading `composer.json`, telling whether the packages are installed, and the
//! commands of `Tools | Composer`. The commands run through [`PhpInterpreter`], so a project in
//! WSL or in a container uses the Composer of its own place.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::interpreter::PhpInterpreter;
use crate::location::Location;

/// The name of the file.
pub(crate) const MANIFEST: &str = "composer.json";

/// The name of the lock file.
pub(crate) const LOCK: &str = "composer.lock";

/// Why `composer.json` could not be used.
#[derive(Debug, thiserror::Error)]
pub enum ComposerError {
    /// The file cannot be read.
    #[error("cannot read {path}: {source}")]
    Read {
        /// The file.
        path: PathBuf,
        /// What the system said.
        source: std::io::Error,
    },
    /// The file is not JSON, or not an object.
    #[error("composer.json is not valid: {0}")]
    Invalid(String),
}

/// What PHPR knows of a `composer.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComposerManifest {
    /// `name`.
    pub name: Option<String>,
    /// `require`: package and constraint.
    pub require: BTreeMap<String, String>,
    /// `require-dev`.
    pub require_dev: BTreeMap<String, String>,
    /// The names of `scripts`.
    pub scripts: Vec<String>,
    /// `autoload` and `autoload-dev`, `psr-4`: namespace (with the trailing `\`) and folders.
    pub psr4: Vec<(String, Vec<String>)>,
    /// The same for `psr-0`.
    pub psr0: Vec<(String, Vec<String>)>,
    /// `classmap` entries.
    pub classmap: Vec<String>,
    /// `config.vendor-dir`, `vendor` unless set.
    pub vendor_dir: String,
}

fn strings(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn pairs(value: &Value) -> BTreeMap<String, String> {
    value
        .as_object()
        .map(|map| {
            map.iter()
                .map(|(name, constraint)| {
                    (
                        name.clone(),
                        constraint.as_str().unwrap_or_default().to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn mapping(value: &Value) -> Vec<(String, Vec<String>)> {
    value
        .as_object()
        .map(|map| {
            map.iter()
                .map(|(namespace, folders)| (namespace.clone(), strings(folders)))
                .collect()
        })
        .unwrap_or_default()
}

impl ComposerManifest {
    /// Parses the text of a `composer.json`.
    ///
    /// # Errors
    /// [`ComposerError::Invalid`] if it is not a JSON object.
    pub fn parse(text: &str) -> Result<ComposerManifest, ComposerError> {
        let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|err| ComposerError::Invalid(err.to_string()))?;
        if !value.is_object() {
            return Err(ComposerError::Invalid("not a JSON object".to_owned()));
        }
        let mut manifest = ComposerManifest {
            name: value["name"].as_str().map(str::to_owned),
            require: pairs(&value["require"]),
            require_dev: pairs(&value["require-dev"]),
            scripts: value["scripts"]
                .as_object()
                .map(|map| map.keys().cloned().collect())
                .unwrap_or_default(),
            vendor_dir: value["config"]["vendor-dir"].as_str().map_or_else(
                || "vendor".to_owned(),
                |dir| dir.trim_end_matches('/').to_owned(),
            ),
            ..ComposerManifest::default()
        };
        // JSON objects keep their order with some feature sets of serde_json: sort for a stable answer.
        manifest.scripts.sort();
        for section in ["autoload", "autoload-dev"] {
            manifest.psr4.extend(mapping(&value[section]["psr-4"]));
            manifest.psr0.extend(mapping(&value[section]["psr-0"]));
            manifest
                .classmap
                .extend(strings(&value[section]["classmap"]));
        }
        Ok(manifest)
    }

    /// Reads `composer.json` of the project `root`; `Ok(None)` if there is none.
    ///
    /// # Errors
    /// [`ComposerError::Read`] if it exists and cannot be read, [`ComposerError::Invalid`] if it
    /// cannot be parsed.
    pub fn read(root: &Path) -> Result<Option<ComposerManifest>, ComposerError> {
        let path = root.join(MANIFEST);
        match fs::read_to_string(&path) {
            Ok(text) => ComposerManifest::parse(&text).map(Some),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(ComposerError::Read { path, source }),
        }
    }
}

/// The Composer packages installed in `vendor`: the folders `<vendor>/<package>` (two levels), as
/// `vendor/package` names in alphabetical order. `composer` and `bin` are no packages.
///
/// This reads the directory tree of `vendor`, so call it off the UI thread.
pub fn installed_packages(vendor: &Path) -> Vec<String> {
    let mut packages = Vec::new();
    for vendor_entry in directories(vendor) {
        let vendor_name = vendor_entry.file_name().to_string_lossy().into_owned();
        if vendor_name == "composer" || vendor_name == "bin" {
            continue;
        }
        for package in directories(&vendor_entry.path()) {
            packages.push(format!(
                "{vendor_name}/{}",
                package.file_name().to_string_lossy()
            ));
        }
    }
    packages.sort_by_key(|name| name.to_lowercase());
    packages
}

/// The sub-folders of `dir`; nothing if it cannot be read.
fn directories(dir: &Path) -> Vec<fs::DirEntry> {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .collect()
        })
        .unwrap_or_default()
}

/// What the bar above `composer.json` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageState {
    /// The packages match the files.
    UpToDate,
    /// There is no vendor folder (or no list of installed packages in it): `Install`.
    NotInstalled,
    /// `composer.lock` is newer than what is installed: `Install`.
    LockChanged,
    /// `composer.json` is newer than `composer.lock`: `Update`.
    ManifestChanged,
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

/// How the installed packages of `root` relate to its `composer.json` and `composer.lock`.
/// `None` if the project has no `composer.json`.
#[must_use]
pub fn package_state(root: &Path, manifest: &ComposerManifest) -> Option<PackageState> {
    let json = modified(&root.join(MANIFEST))?;
    let installed = modified(
        &root
            .join(&manifest.vendor_dir)
            .join("composer")
            .join("installed.json"),
    );
    let Some(installed) = installed else {
        // A project without any package has nothing to install.
        let nothing_required = manifest.require.is_empty() && manifest.require_dev.is_empty();
        return Some(if nothing_required && !root.join(LOCK).exists() {
            PackageState::UpToDate
        } else {
            PackageState::NotInstalled
        });
    };
    match modified(&root.join(LOCK)) {
        Some(lock) if lock > installed => Some(PackageState::LockChanged),
        Some(lock) if json > lock => Some(PackageState::ManifestChanged),
        None if !manifest.require.is_empty() || !manifest.require_dev.is_empty() => {
            Some(PackageState::ManifestChanged)
        }
        _ => Some(PackageState::UpToDate),
    }
}

/// A command of `Tools | Composer`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposerCommand {
    /// `composer install`.
    Install,
    /// `composer update`.
    Update,
    /// `composer update --dry-run`: `Simulate Update`.
    SimulateUpdate,
    /// `composer require` (or `--dev`) with the packages.
    Require {
        /// `vendor/package` or `vendor/package:constraint`.
        packages: Vec<String>,
        /// Add to `require-dev`.
        dev: bool,
    },
    /// `composer remove` (or `--dev`) with the packages.
    Remove {
        /// `vendor/package`.
        packages: Vec<String>,
        /// Remove from `require-dev`.
        dev: bool,
    },
    /// `composer init --name=<name>`: `Init Composer...` creates a `composer.json`.
    Init {
        /// `vendor/package`.
        name: String,
    },
    /// `composer validate`.
    Validate,
    /// `composer dump-autoload`.
    DumpAutoload,
    /// `composer status`: `Check for Changes in Dependencies`.
    Status,
    /// `composer licenses`.
    Licenses,
    /// `composer diagnose`.
    Diagnose,
    /// `composer self-update`.
    SelfUpdate,
    /// `composer clear-cache`.
    ClearCache,
    /// `composer run-script <name>`.
    RunScript(String),
}

impl ComposerCommand {
    /// The arguments after `composer`. Nothing is asked of the user (`--no-interaction`) and the
    /// output has no color codes (`--no-ansi`): the Run window shows them as text.
    #[must_use]
    pub fn arguments(&self) -> Vec<String> {
        self.arguments_with(false)
    }

    /// The arguments; with `ignore_platform_reqs` the commands that resolve packages (`install`,
    /// `update`, `require`) get `--ignore-platform-reqs`
    /// (`Run install/update with --ignore-platform-reqs`).
    #[must_use]
    pub fn arguments_with(&self, ignore_platform_reqs: bool) -> Vec<String> {
        let resolves = matches!(
            self,
            ComposerCommand::Install
                | ComposerCommand::Update
                | ComposerCommand::SimulateUpdate
                | ComposerCommand::Require { .. }
        );
        let mut args: Vec<String> = match self {
            ComposerCommand::Install => vec!["install".to_owned()],
            ComposerCommand::Update => vec!["update".to_owned()],
            ComposerCommand::SimulateUpdate => vec!["update".to_owned(), "--dry-run".to_owned()],
            ComposerCommand::Require { packages, dev } => {
                let mut args = vec!["require".to_owned()];
                if *dev {
                    args.push("--dev".to_owned());
                }
                args.extend(packages.iter().cloned());
                args
            }
            ComposerCommand::Remove { packages, dev } => {
                let mut args = vec!["remove".to_owned()];
                if *dev {
                    args.push("--dev".to_owned());
                }
                args.extend(packages.iter().cloned());
                args
            }
            ComposerCommand::Init { name } => vec!["init".to_owned(), format!("--name={name}")],
            ComposerCommand::Validate => vec!["validate".to_owned()],
            ComposerCommand::DumpAutoload => vec!["dump-autoload".to_owned()],
            ComposerCommand::Status => vec!["status".to_owned()],
            ComposerCommand::Licenses => vec!["licenses".to_owned()],
            ComposerCommand::Diagnose => vec!["diagnose".to_owned()],
            ComposerCommand::SelfUpdate => vec!["self-update".to_owned()],
            ComposerCommand::ClearCache => vec!["clear-cache".to_owned()],
            ComposerCommand::RunScript(name) => vec!["run-script".to_owned(), name.clone()],
        };
        if ignore_platform_reqs && resolves {
            args.push("--ignore-platform-reqs".to_owned());
        }
        args.push("--no-interaction".to_owned());
        args.push("--no-ansi".to_owned());
        args
    }

    /// The title of the Run window.
    #[must_use]
    pub fn title(&self) -> String {
        format!(
            "composer {}",
            self.arguments().first().cloned().unwrap_or_default()
        )
    }
}

/// How Composer is started for a project: the interpreter to use and the arguments in front of
/// those of the command.
#[derive(Debug, Clone)]
pub struct ComposerLaunch {
    /// Runs `composer` itself, or `php` for a `composer.phar` of the project.
    pub interpreter: PhpInterpreter,
    /// `composer.phar` for the second form, else empty.
    pub prefix: Vec<String>,
}

/// What starts Composer (`Settings | PHP | Composer | Execution`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ComposerProgram {
    /// Not set up: a `composer.phar` of the project, else `composer` as the terminal finds it.
    #[default]
    Auto,
    /// `'composer' executable`: this program.
    Executable(String),
    /// `composer.phar`: this file, run with the PHP of the project.
    Phar(String),
}

/// Finds Composer for the project `root`: its own `composer.phar` run with the PHP of the
/// project, else `composer` as the terminal of that place finds it.
#[must_use]
pub fn launch(interpreter: &PhpInterpreter, root: &Path) -> ComposerLaunch {
    launch_with(interpreter, root, &ComposerProgram::Auto)
}

/// The folder Composer runs in: the folder of the `composer.json` that the settings name (a path
/// relative to the project, or absolute), the project itself if none is named.
#[must_use]
pub fn composer_root(project: &Path, configured: &str) -> PathBuf {
    let configured = configured.trim();
    if configured.is_empty() {
        return project.to_owned();
    }
    let path = project.join(configured);
    let folder = if path.is_dir() {
        Some(path.as_path())
    } else {
        path.parent()
    };
    folder.map_or_else(|| project.to_owned(), Path::to_owned)
}

/// Finds Composer as `program` says; [`ComposerProgram::Auto`] looks as [`launch`] does.
#[must_use]
pub fn launch_with(
    interpreter: &PhpInterpreter,
    root: &Path,
    program: &ComposerProgram,
) -> ComposerLaunch {
    match program {
        ComposerProgram::Executable(path) if !path.trim().is_empty() => {
            return ComposerLaunch {
                interpreter: interpreter.with_program(path.trim()),
                prefix: Vec::new(),
            };
        }
        ComposerProgram::Phar(path) if !path.trim().is_empty() => {
            return ComposerLaunch {
                interpreter: interpreter.clone(),
                prefix: vec![path.trim().to_owned()],
            };
        }
        _ => {}
    }
    if root.join("composer.phar").is_file() {
        return ComposerLaunch {
            interpreter: interpreter.clone(),
            prefix: vec!["composer.phar".to_owned()],
        };
    }
    // Windows starts a program by its extension; Composer's installer writes `composer.bat`.
    let program = if cfg!(windows) && matches!(interpreter.location(), Location::Local) {
        "composer.bat"
    } else {
        "composer"
    };
    ComposerLaunch {
        interpreter: interpreter.with_program(program),
        prefix: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("phpr-composer-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_default();
        dir
    }

    #[test]
    fn installed_packages_are_the_two_level_folders_of_vendor() {
        let vendor = temp("vendor");
        for dir in [
            "psr/log",
            "symfony/console",
            "Acme/tool",
            "composer/semver",
            "bin/x",
        ] {
            fs::create_dir_all(vendor.join(dir)).unwrap_or_default();
        }
        fs::write(vendor.join("autoload.php"), "<?php").unwrap_or_default();
        assert_eq!(
            installed_packages(&vendor),
            ["Acme/tool", "psr/log", "symfony/console"]
        );
        assert!(installed_packages(&vendor.join("missing")).is_empty());
    }

    #[test]
    fn the_manifest_is_read() {
        let manifest = ComposerManifest::parse(
            r#"{"name":"acme/app","require":{"php":"^8.2","monolog/monolog":"^3"},
            "require-dev":{"phpunit/phpunit":"^11"},
            "scripts":{"test":"phpunit","post-install-cmd":[]},
            "autoload":{"psr-4":{"App\\":"src/","Lib\\":["lib","lib2"]},"psr-0":{"Old_":"old/"},"classmap":["legacy"]},
            "autoload-dev":{"psr-4":{"Tests\\":"tests/"}},
            "config":{"vendor-dir":"libs/"}}"#,
        )
        .unwrap_or_default();
        assert_eq!(manifest.name.as_deref(), Some("acme/app"));
        assert_eq!(manifest.require.len(), 2);
        assert_eq!(manifest.require_dev["phpunit/phpunit"], "^11");
        assert_eq!(manifest.scripts, ["post-install-cmd", "test"]);
        assert_eq!(manifest.psr4.len(), 3);
        assert!(manifest.psr4.contains(&(
            "Lib\\".to_owned(),
            vec!["lib".to_owned(), "lib2".to_owned()]
        )));
        assert_eq!(
            manifest.psr0,
            [("Old_".to_owned(), vec!["old/".to_owned()])]
        );
        assert_eq!(manifest.classmap, ["legacy"]);
        assert_eq!(manifest.vendor_dir, "libs");
    }

    #[test]
    fn a_manifest_without_settings_has_the_default_vendor_folder() {
        let manifest = ComposerManifest::parse("{}").unwrap_or_default();
        assert_eq!(manifest.vendor_dir, "vendor");
        assert!(manifest.require.is_empty());
    }

    #[test]
    fn a_broken_manifest_is_an_error_and_a_missing_one_is_none() {
        assert!(matches!(
            ComposerManifest::parse("{"),
            Err(ComposerError::Invalid(_))
        ));
        assert!(matches!(
            ComposerManifest::parse("[1]"),
            Err(ComposerError::Invalid(_))
        ));
        let dir = temp("missing");
        assert!(matches!(ComposerManifest::read(&dir), Ok(None)));
        fs::write(dir.join(MANIFEST), "{").unwrap_or_default();
        assert!(ComposerManifest::read(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_state_follows_vendor_lock_and_manifest() {
        let dir = temp("state");
        let write = |name: &str| {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap_or(&dir)).unwrap_or_default();
            fs::write(path, "{}").unwrap_or_default();
            // File times have a coarse resolution on some systems.
            std::thread::sleep(std::time::Duration::from_millis(30));
        };
        let manifest = ComposerManifest {
            require: BTreeMap::from([("a/b".to_owned(), "^1".to_owned())]),
            vendor_dir: "vendor".to_owned(),
            ..ComposerManifest::default()
        };
        assert_eq!(package_state(&dir, &manifest), None);
        write(MANIFEST);
        assert_eq!(
            package_state(&dir, &manifest),
            Some(PackageState::NotInstalled)
        );
        write(LOCK);
        write("vendor/composer/installed.json");
        assert_eq!(package_state(&dir, &manifest), Some(PackageState::UpToDate));
        write(LOCK);
        assert_eq!(
            package_state(&dir, &manifest),
            Some(PackageState::LockChanged)
        );
        write("vendor/composer/installed.json");
        write(MANIFEST);
        assert_eq!(
            package_state(&dir, &manifest),
            Some(PackageState::ManifestChanged)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_project_that_requires_nothing_has_nothing_to_install() {
        let dir = temp("empty");
        fs::write(dir.join(MANIFEST), "{}").unwrap_or_default();
        let manifest = ComposerManifest::parse("{}").unwrap_or_default();
        assert_eq!(package_state(&dir, &manifest), Some(PackageState::UpToDate));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn platform_requirements_are_ignored_on_request() {
        assert_eq!(
            ComposerCommand::Install.arguments_with(true),
            [
                "install",
                "--ignore-platform-reqs",
                "--no-interaction",
                "--no-ansi"
            ]
        );
        // Commands that resolve nothing do not take the flag.
        assert_eq!(
            ComposerCommand::Validate.arguments_with(true),
            ComposerCommand::Validate.arguments()
        );
        assert_eq!(
            ComposerCommand::Install.arguments_with(false),
            ComposerCommand::Install.arguments()
        );
    }

    #[test]
    fn init_and_remove_have_their_arguments() {
        let init = ComposerCommand::Init {
            name: "acme/app".to_owned(),
        };
        assert_eq!(init.arguments()[..2], ["init", "--name=acme/app"]);
        assert_eq!(init.title(), "composer init");
        let remove = ComposerCommand::Remove {
            packages: vec!["a/b".to_owned()],
            dev: true,
        };
        assert_eq!(remove.arguments()[..3], ["remove", "--dev", "a/b"]);
    }

    #[test]
    fn the_program_of_the_settings_wins() {
        let dir = temp("program");
        fs::write(dir.join("composer.phar"), "").unwrap_or_default();
        let php = PhpInterpreter::for_directory(&dir, &crate::PhpPaths::default());
        let auto = launch_with(&php, &dir, &ComposerProgram::Auto);
        assert_eq!(auto.prefix, ["composer.phar"]);
        let phar = launch_with(
            &php,
            &dir,
            &ComposerProgram::Phar("tools/c.phar".to_owned()),
        );
        assert_eq!(phar.prefix, ["tools/c.phar"]);
        let exe = launch_with(
            &php,
            &dir,
            &ComposerProgram::Executable("/x/composer".to_owned()),
        );
        assert!(exe.prefix.is_empty());
        // An empty path is not set up.
        let empty = launch_with(&php, &dir, &ComposerProgram::Executable(" ".to_owned()));
        assert_eq!(empty.prefix, ["composer.phar"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn composer_runs_in_the_folder_of_the_named_file() {
        let dir = temp("root");
        fs::create_dir_all(dir.join("app")).unwrap_or_default();
        assert_eq!(composer_root(&dir, ""), dir);
        assert_eq!(composer_root(&dir, "app/composer.json"), dir.join("app"));
        assert_eq!(composer_root(&dir, "app"), dir.join("app"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_commands_do_not_ask_and_do_not_color() {
        let args = ComposerCommand::Install.arguments();
        assert_eq!(args, ["install", "--no-interaction", "--no-ansi"]);
        assert_eq!(
            ComposerCommand::SimulateUpdate.arguments()[..2],
            ["update", "--dry-run"]
        );
        let require = ComposerCommand::Require {
            packages: vec!["a/b:^1".to_owned()],
            dev: true,
        };
        assert_eq!(require.arguments()[..3], ["require", "--dev", "a/b:^1"]);
        assert_eq!(
            ComposerCommand::RunScript("test".to_owned()).arguments()[..2],
            ["run-script", "test"]
        );
        assert_eq!(
            ComposerCommand::DumpAutoload.title(),
            "composer dump-autoload"
        );
    }
}
