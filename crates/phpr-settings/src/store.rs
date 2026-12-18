//! Loading and saving the settings file: location, migration, corrupt-file recovery, atomic writes.

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::error::SettingsError;
use crate::settings::{CURRENT_VERSION, Settings};

/// File name of the settings file inside the configuration directory.
pub const SETTINGS_FILE: &str = "settings.json";

/// Environment variable that overrides the configuration directory.
pub const CONFIG_DIR_ENV: &str = "PHPR_CONFIG_DIR";

/// Upgrades the JSON document of format version `n + 1` to version `n + 2`, where `n` is the index
/// in [`MIGRATIONS`]. Returns a message if the document cannot be upgraded.
pub type Migration = fn(&mut Value) -> Result<(), String>;

/// Migrations from older formats, in order. Empty while the format is at version 1; add an entry
/// and bump [`CURRENT_VERSION`] together when the format changes.
pub const MIGRATIONS: &[Migration] = &[];

/// The operating system family, which decides where the configuration directory is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// Windows: `%APPDATA%\PHPR`.
    Windows,
    /// macOS: `~/Library/Application Support/PHPR`.
    MacOs,
    /// Linux and other Unix: `$XDG_CONFIG_HOME/phpr` or `~/.config/phpr`.
    Unix,
}

impl Os {
    /// The operating system PHPR was compiled for.
    pub const fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Unix
        }
    }
}

/// How often a failed read of the settings file is tried again, and the pause between the tries.
const READ_RETRIES: u32 = 3;
const READ_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(50);

/// How loading went. Loading itself never fails; problems fall back to defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadNotice {
    /// The file was read as is.
    Loaded,
    /// There is no settings file yet (first start): defaults are used.
    Missing,
    /// The file used an older format and was upgraded in memory (saved with the next save).
    Migrated {
        /// The version found in the file.
        from: u32,
    },
    /// The file was unusable; defaults are used. The broken file was moved to `backup` so that it
    /// is neither lost nor overwritten (`None` if even that failed).
    Recovered {
        /// Why the file was rejected.
        reason: String,
        /// Where the broken file was moved.
        backup: Option<PathBuf>,
    },
    /// The file exists but could not be read, even after retries (for example locked by a virus
    /// scanner). Defaults are used for this run. The file was left alone and must not be saved
    /// over: the caller should not save the settings.
    Unreadable {
        /// Why the file could not be read.
        reason: String,
    },
}

/// The settings together with how they were obtained.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadOutcome {
    /// The settings to use (defaults if the file was missing or unusable).
    pub settings: Settings,
    /// What happened while loading.
    pub notice: LoadNotice,
}

/// A settings file on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    /// A store for the file at `path`.
    pub fn new(path: impl Into<PathBuf>) -> SettingsStore {
        SettingsStore { path: path.into() }
    }

    /// The store at the default per-user location (see [`config_dir`]).
    ///
    /// # Errors
    /// Returns [`SettingsError::NoConfigDir`] if the location cannot be determined.
    pub fn at_default_location() -> Result<SettingsStore, SettingsError> {
        let dir = config_dir(Os::current(), |name| std::env::var_os(name))
            .ok_or(SettingsError::NoConfigDir)?;
        Ok(SettingsStore::new(dir.join(SETTINGS_FILE)))
    }

    /// The path of the settings file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the settings. A missing file gives defaults; a corrupt, unreadable or too-new file is
    /// moved aside and gives defaults; a file that cannot be read stays where it is. This never fails and never panics.
    pub fn load(&self) -> LoadOutcome {
        let bytes = match self.read_with_retries() {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return LoadOutcome {
                    settings: Settings::default(),
                    notice: LoadNotice::Missing,
                };
            }
            Err(err) => {
                let reason = format!("cannot read the file: {err}");
                tracing::warn!(path = %self.path.display(), %reason, "settings file unreadable; using defaults without touching it");
                return LoadOutcome {
                    settings: Settings::default(),
                    notice: LoadNotice::Unreadable { reason },
                };
            }
        };
        match parse(&bytes, MIGRATIONS, CURRENT_VERSION) {
            Ok((settings, None)) => LoadOutcome {
                settings,
                notice: LoadNotice::Loaded,
            },
            Ok((settings, Some(from))) => LoadOutcome {
                settings,
                notice: LoadNotice::Migrated { from },
            },
            Err(reason) => self.recover(reason),
        }
    }

    /// Reads the file; an error other than "not found" is tried again a few times, because it is
    /// often a short lock by another program.
    fn read_with_retries(&self) -> std::io::Result<Vec<u8>> {
        let mut result = fs::read(&self.path);
        for _ in 0..READ_RETRIES {
            match &result {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                    std::thread::sleep(READ_RETRY_DELAY);
                    result = fs::read(&self.path);
                }
                _ => break,
            }
        }
        result
    }

    /// Writes the settings atomically: the data goes to a temporary file in the same directory
    /// which then replaces the settings file, so a crash never leaves a half-written file.
    ///
    /// # Errors
    /// Returns an error if the directory or file cannot be written.
    pub fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        let io = |action: &'static str, path: &Path| {
            let path = path.to_path_buf();
            move |source| SettingsError::Io {
                action,
                path,
                source,
            }
        };
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(io("create directory", dir))?;
        }
        let mut json = serde_json::to_string_pretty(settings)?;
        json.push('\n');
        let temp = self.sibling(&format!(".tmp-{}", std::process::id()));
        let mut file = fs::File::create(&temp).map_err(io("create", &temp))?;
        file.write_all(json.as_bytes())
            .map_err(io("write", &temp))?;
        file.sync_all().map_err(io("sync", &temp))?;
        drop(file);
        fs::rename(&temp, &self.path).map_err(io("replace", &self.path))?;
        Ok(())
    }

    fn recover(&self, reason: String) -> LoadOutcome {
        let backup = self.move_aside();
        tracing::warn!(path = %self.path.display(), %reason, backup = ?backup, "settings file rejected; using defaults");
        LoadOutcome {
            settings: Settings::default(),
            notice: LoadNotice::Recovered { reason, backup },
        }
    }

    /// Renames the settings file to `settings.json.corrupt-<unix time>` (with a counter if needed).
    fn move_aside(&self) -> Option<PathBuf> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        for attempt in 0..100u32 {
            let suffix = if attempt == 0 {
                format!(".corrupt-{stamp}")
            } else {
                format!(".corrupt-{stamp}-{attempt}")
            };
            let target = self.sibling(&suffix);
            if target.exists() {
                continue;
            }
            return fs::rename(&self.path, &target).ok().map(|()| target);
        }
        None
    }

    fn sibling(&self, suffix: &str) -> PathBuf {
        let mut name = self
            .path
            .file_name()
            .map(OsString::from)
            .unwrap_or_else(|| OsString::from(SETTINGS_FILE));
        name.push(suffix);
        self.path.with_file_name(name)
    }
}

/// Parses and migrates a settings document. Returns the settings and, if the file was upgraded,
/// the version found in it.
fn parse(
    bytes: &[u8],
    migrations: &[Migration],
    current: u32,
) -> Result<(Settings, Option<u32>), String> {
    let mut value: Value =
        serde_json::from_slice(bytes).map_err(|err| format!("invalid JSON: {err}"))?;
    let object = value.as_object().ok_or("the top level is not an object")?;
    let found = match object.get("version") {
        None => 1,
        Some(version) => version
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| *v >= 1)
            .ok_or("the version is not a positive integer")?,
    };
    if found > current {
        return Err(format!(
            "written by a newer PHPR (format version {found}, this build reads {current})"
        ));
    }
    for version in found..current {
        let migration = migrations
            .get((version - 1) as usize)
            .ok_or_else(|| format!("no migration from format version {version}"))?;
        migration(&mut value)
            .map_err(|err| format!("migration from version {version} failed: {err}"))?;
        if let Some(object) = value.as_object_mut() {
            object.insert("version".to_owned(), Value::from(version + 1));
        }
    }
    let mut settings: Settings =
        serde_json::from_value(value).map_err(|err| format!("invalid settings: {err}"))?;
    settings.version = current;
    settings.sanitize();
    Ok((settings, (found < current).then_some(found)))
}

/// The per-user configuration directory for `os`; `env` reads an environment variable.
/// `PHPR_CONFIG_DIR` overrides everything.
pub fn config_dir(os: Os, env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let non_empty = |name: &str| {
        env(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = non_empty(CONFIG_DIR_ENV) {
        return Some(dir);
    }
    match os {
        Os::Windows => non_empty("APPDATA").map(|dir| dir.join("PHPR")),
        Os::MacOs => non_empty("HOME").map(|home| {
            home.join("Library")
                .join("Application Support")
                .join("PHPR")
        }),
        Os::Unix => non_empty("XDG_CONFIG_HOME")
            .or_else(|| non_empty("HOME").map(|home| home.join(".config")))
            .map(|dir| dir.join("phpr")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::WindowState;

    fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| OsString::from(*v))
        }
    }

    #[test]
    fn config_dir_per_platform() {
        let windows = config_dir(
            Os::Windows,
            env_of(&[("APPDATA", "C:\\Users\\u\\AppData\\Roaming")]),
        );
        assert_eq!(
            windows,
            Some(PathBuf::from("C:\\Users\\u\\AppData\\Roaming").join("PHPR"))
        );
        let mac = config_dir(Os::MacOs, env_of(&[("HOME", "/Users/u")]));
        assert_eq!(
            mac,
            Some(PathBuf::from("/Users/u/Library/Application Support/PHPR"))
        );
        let xdg = config_dir(
            Os::Unix,
            env_of(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/home/u")]),
        );
        assert_eq!(xdg, Some(PathBuf::from("/x/phpr")));
        let home = config_dir(Os::Unix, env_of(&[("HOME", "/home/u")]));
        assert_eq!(home, Some(PathBuf::from("/home/u/.config/phpr")));
        assert_eq!(config_dir(Os::Unix, env_of(&[])), None);
        assert_eq!(config_dir(Os::Windows, env_of(&[("APPDATA", "")])), None);
    }

    #[test]
    fn override_wins_on_every_platform() {
        for os in [Os::Windows, Os::MacOs, Os::Unix] {
            let dir = config_dir(
                os,
                env_of(&[
                    (CONFIG_DIR_ENV, "/custom"),
                    ("HOME", "/h"),
                    ("APPDATA", "/a"),
                ]),
            );
            assert_eq!(dir, Some(PathBuf::from("/custom")));
        }
    }

    #[test]
    fn parse_current_and_defaults() {
        let (settings, migrated) = parse(b"{}", &[], 1).expect("parse");
        assert_eq!(settings, Settings::default());
        assert_eq!(migrated, None);
    }

    #[test]
    fn parse_rejects_bad_documents() {
        assert!(parse(b"not json", &[], 1).is_err());
        assert!(parse(b"[1,2]", &[], 1).is_err());
        assert!(parse(br#"{"version":"x"}"#, &[], 1).is_err());
        assert!(parse(br#"{"version":0}"#, &[], 1).is_err());
        assert!(parse(br#"{"theme":5}"#, &[], 1).is_err());
        let newer = parse(br#"{"version":2}"#, &[], 1).expect_err("newer format");
        assert!(newer.contains("newer PHPR"), "{newer}");
    }

    #[test]
    fn migrations_run_in_order() {
        fn v1_to_v2(value: &mut Value) -> Result<(), String> {
            let object = value.as_object_mut().ok_or("not an object")?;
            if let Some(old) = object.remove("colour_scheme") {
                object.insert("theme".to_owned(), old);
            }
            Ok(())
        }
        fn v2_to_v3(value: &mut Value) -> Result<(), String> {
            let object = value.as_object_mut().ok_or("not an object")?;
            if let Some(theme) = object
                .get("theme")
                .and_then(Value::as_str)
                .map(str::to_lowercase)
            {
                object.insert("theme".to_owned(), Value::from(theme));
            }
            Ok(())
        }
        let migrations: &[Migration] = &[v1_to_v2, v2_to_v3];
        let (settings, migrated) =
            parse(br#"{"version":1,"colour_scheme":"LIGHT"}"#, migrations, 3).expect("migrates");
        assert_eq!(settings.theme.as_deref(), Some("light"));
        assert_eq!(settings.version, 3);
        assert_eq!(migrated, Some(1));
        let (_, migrated) =
            parse(br#"{"version":2,"theme":"Light"}"#, migrations, 3).expect("migrates");
        assert_eq!(migrated, Some(2));
    }

    #[test]
    fn failing_or_missing_migrations_are_errors() {
        fn failing(_: &mut Value) -> Result<(), String> {
            Err("boom".to_owned())
        }
        assert!(
            parse(br#"{"version":1}"#, &[failing], 2)
                .expect_err("fails")
                .contains("boom")
        );
        assert!(
            parse(br#"{"version":1}"#, &[], 2)
                .expect_err("no migration")
                .contains("no migration")
        );
    }

    #[test]
    fn sanitizes_loaded_values() {
        let (settings, _) =
            parse(br#"{"window":{"x":0,"y":0,"width":3,"height":3}}"#, &[], 1).expect("parse");
        assert_eq!(settings.window, None);
    }

    fn temp_store(name: &str) -> (PathBuf, SettingsStore) {
        let dir = std::env::temp_dir().join(format!("phpr-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = SettingsStore::new(dir.join("nested").join(SETTINGS_FILE));
        (dir, store)
    }

    #[test]
    fn save_and_load_round_trip() {
        let (dir, store) = temp_store("roundtrip");
        assert_eq!(store.load().notice, LoadNotice::Missing);
        let mut settings = Settings {
            theme: Some("light".to_owned()),
            window: Some(WindowState {
                x: 10.0,
                y: 20.0,
                width: 1000.0,
                height: 700.0,
                maximized: true,
            }),
            ..Settings::default()
        };
        settings.add_recent_project("/work/app", 42);
        store.save(&settings).expect("save");
        let outcome = store.load();
        assert_eq!(outcome.notice, LoadNotice::Loaded);
        assert_eq!(outcome.settings, settings);
        // No temporary file is left behind.
        let leftovers: Vec<_> = fs::read_dir(dir.join("nested"))
            .expect("dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, [SETTINGS_FILE]);
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn save_replaces_an_existing_file() {
        let (dir, store) = temp_store("replace");
        store.save(&Settings::default()).expect("first save");
        let second = Settings {
            theme: Some("darcula".to_owned()),
            ..Settings::default()
        };
        store.save(&second).expect("second save");
        assert_eq!(store.load().settings, second);
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn a_read_error_leaves_the_file_alone_and_is_reported_as_unreadable() {
        let (dir, store) = temp_store("unreadable");
        // A directory in place of the file: reading it fails with an error other than NotFound.
        fs::create_dir_all(store.path()).expect("mkdir");
        let outcome = store.load();
        assert_eq!(outcome.settings, Settings::default());
        assert!(
            matches!(outcome.notice, LoadNotice::Unreadable { .. }),
            "{:?}",
            outcome.notice
        );
        assert!(store.path().is_dir(), "the entry must not be moved aside");
        let aside = fs::read_dir(store.path().parent().expect("parent"))
            .expect("list")
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().contains("corrupt"));
        assert!(!aside, "nothing may be renamed to .corrupt-*");
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn corrupt_file_is_moved_aside_and_defaults_are_used() {
        let (dir, store) = temp_store("corrupt");
        fs::create_dir_all(store.path().parent().expect("parent")).expect("mkdir");
        fs::write(store.path(), b"{ this is not json").expect("write");
        let outcome = store.load();
        assert_eq!(outcome.settings, Settings::default());
        let LoadNotice::Recovered { reason, backup } = outcome.notice else {
            panic!("expected recovery");
        };
        assert!(reason.contains("invalid JSON"), "{reason}");
        let backup = backup.expect("backup path");
        assert_eq!(
            fs::read(&backup).expect("backup content"),
            b"{ this is not json"
        );
        assert!(
            !store.path().exists(),
            "the broken file must be gone so a save starts clean"
        );
        // A second corrupt file does not overwrite the first backup.
        fs::write(store.path(), b"also broken").expect("write");
        let LoadNotice::Recovered { backup: second, .. } = store.load().notice else {
            panic!("expected recovery");
        };
        assert_ne!(second, Some(backup));
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn newer_format_is_preserved_not_overwritten() {
        let (dir, store) = temp_store("newer");
        fs::create_dir_all(store.path().parent().expect("parent")).expect("mkdir");
        fs::write(store.path(), br#"{"version":99,"theme":"light"}"#).expect("write");
        let outcome = store.load();
        assert_eq!(outcome.settings, Settings::default());
        assert!(matches!(
            outcome.notice,
            LoadNotice::Recovered {
                backup: Some(_),
                ..
            }
        ));
        fs::remove_dir_all(dir).expect("cleanup");
    }
}
