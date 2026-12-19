//! The settings of Composer (`Settings | PHP | Composer`), per project. Defaults are those of
//! PhpStorm 2026.3.

use serde::{Deserialize, Serialize};

/// What starts Composer (PhpStorm: `Execution`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComposerExecution {
    /// `'composer' executable`.
    #[default]
    Executable,
    /// `composer.phar`.
    Phar,
}

/// `Settings | PHP | Composer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComposerSettings {
    /// `Path to composer.json`: empty means the one in the project folder.
    pub composer_json: String,
    /// `Add packages as libraries`.
    pub add_as_libraries: bool,
    /// `Synchronize IDE Settings with composer.json`.
    pub synchronize: bool,
    /// `Check for available package updates`.
    pub check_updates: bool,
    /// `Show composer.json top panel with quick actions`.
    pub top_panel: bool,
    /// `Notify about missing 'vendor' directory`.
    pub notify_vendor: bool,
    /// `Run install/update with --ignore-platform-reqs`.
    pub ignore_platform_reqs: bool,
    /// Which of the two paths below starts Composer.
    pub execution: ComposerExecution,
    /// `'composer' executable`: empty means `composer` as the terminal finds it.
    pub executable: String,
    /// `composer.phar`: empty means the one in the project folder.
    pub phar: String,
}

impl Default for ComposerSettings {
    fn default() -> ComposerSettings {
        ComposerSettings {
            composer_json: String::new(),
            add_as_libraries: true,
            synchronize: true,
            check_updates: true,
            top_panel: true,
            notify_vendor: true,
            ignore_platform_reqs: false,
            execution: ComposerExecution::Executable,
            executable: String::new(),
            phar: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_those_of_phpstorm() {
        let settings = ComposerSettings::default();
        assert!(settings.top_panel && settings.notify_vendor && settings.synchronize);
        assert!(settings.add_as_libraries && settings.check_updates);
        assert!(!settings.ignore_platform_reqs);
        assert_eq!(settings.execution, ComposerExecution::Executable);
    }

    #[test]
    fn missing_keys_fall_back_to_the_defaults() {
        let parsed: ComposerSettings =
            serde_json::from_str(r#"{"ignore_platform_reqs":true}"#).unwrap_or_default();
        assert!(parsed.ignore_platform_reqs);
        assert!(parsed.top_panel);
    }
}
