//! The settings of the quality tools (`Settings | PHP | Quality Tools`): PHPStan and
//! PHP_CodeSniffer, per project. Defaults are those of PhpStorm 2026.3.

use serde::{Deserialize, Serialize};

/// When a tool runs on the file in the editor (PhpStorm: `Run mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityRunMode {
    /// `On the fly`: after every change.
    OnTheFly,
    /// `On idle`: after the idle threshold, at most once per minimum interval.
    #[default]
    OnIdle,
    /// `On save`.
    OnSave,
}

impl QualityRunMode {
    /// All modes in the order of the drop-down.
    pub const ALL: [QualityRunMode; 3] = [
        QualityRunMode::OnTheFly,
        QualityRunMode::OnIdle,
        QualityRunMode::OnSave,
    ];

    /// The text of the drop-down.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            QualityRunMode::OnTheFly => "On the fly",
            QualityRunMode::OnIdle => "On idle",
            QualityRunMode::OnSave => "On save",
        }
    }
}

/// How often a tool runs; shared by all tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QualityRun {
    /// `Run mode`.
    pub mode: QualityRunMode,
    /// `Idle threshold (ms)`: how long to wait after the last edit.
    pub idle_threshold_ms: u32,
    /// `Minimum interval (ms)` between two runs.
    pub minimum_interval_ms: u32,
}

impl Default for QualityRun {
    fn default() -> QualityRun {
        QualityRun {
            mode: QualityRunMode::OnIdle,
            idle_threshold_ms: 1500,
            minimum_interval_ms: 5000,
        }
    }
}

/// `Settings | PHP | Quality Tools | PHPStan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhpStanSettings {
    /// `PHPStan inspection`.
    pub inspection: bool,
    /// The executable; empty means `vendor/bin/phpstan` of the project.
    pub path: String,
    /// `Full project run (batch mode only)`.
    pub full_project_run: bool,
    /// `Editor mode`.
    pub editor_mode: bool,
    /// `Level`, 0 to 10.
    pub level: u8,
    /// `Configuration file`.
    pub configuration_file: String,
    /// `Autoload file`.
    pub autoload_file: String,
    /// `Memory limit`.
    pub memory_limit: String,
    /// When it runs.
    pub run: QualityRun,
}

/// The highest level of PHPStan.
pub const PHPSTAN_MAX_LEVEL: u8 = 10;

impl Default for PhpStanSettings {
    fn default() -> PhpStanSettings {
        PhpStanSettings {
            inspection: false,
            path: String::new(),
            full_project_run: false,
            editor_mode: true,
            level: 4,
            configuration_file: String::new(),
            autoload_file: String::new(),
            memory_limit: "2G".to_owned(),
            run: QualityRun::default(),
        }
    }
}

/// How PHP_CodeSniffer warnings are shown (`Show warning as`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarningSeverity {
    /// An error.
    Error,
    /// A warning.
    #[default]
    Warning,
    /// A weak warning.
    WeakWarning,
    /// An information.
    Information,
}

impl WarningSeverity {
    /// All values in the order of the drop-down.
    pub const ALL: [WarningSeverity; 4] = [
        WarningSeverity::Error,
        WarningSeverity::Warning,
        WarningSeverity::WeakWarning,
        WarningSeverity::Information,
    ];

    /// The text of the drop-down.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            WarningSeverity::Error => "Error",
            WarningSeverity::Warning => "Warning",
            WarningSeverity::WeakWarning => "Weak Warning",
            WarningSeverity::Information => "Information",
        }
    }
}

/// `Settings | PHP | Quality Tools | PHP_CodeSniffer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhpCsSettings {
    /// `PHP_CodeSniffer inspection`.
    pub inspection: bool,
    /// The executable; empty means `vendor/bin/phpcs` of the project.
    pub path: String,
    /// `Check files with extensions`.
    pub extensions: String,
    /// `Show warning as`; `None` when the check box is off (warnings are not shown).
    pub show_warning_as: Option<WarningSeverity>,
    /// `Show sniff name`.
    pub show_sniff_name: bool,
    /// `Installed standards path`, when its check box is on.
    pub installed_standards_path: Option<String>,
    /// `Coding standard`.
    pub standard: String,
    /// When it runs.
    pub run: QualityRun,
}

impl Default for PhpCsSettings {
    fn default() -> PhpCsSettings {
        PhpCsSettings {
            inspection: false,
            path: String::new(),
            extensions: "php,js,css,inc".to_owned(),
            show_warning_as: Some(WarningSeverity::Warning),
            show_sniff_name: false,
            installed_standards_path: None,
            standard: "PSR2".to_owned(),
            run: QualityRun::default(),
        }
    }
}

/// `Settings | PHP | Quality Tools | PHP CS Fixer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhpCsFixerSettings {
    /// `PHP CS Fixer inspection`.
    pub inspection: bool,
    /// The executable; empty means `vendor/bin/php-cs-fixer` of the project.
    pub path: String,
    /// `Allow risky rules for built-in rulesets`.
    pub allow_risky: bool,
    /// `Ruleset`: a built-in one (`PSR2`) or a configuration file.
    pub ruleset: String,
    /// When it runs.
    pub run: QualityRun,
}

impl Default for PhpCsFixerSettings {
    fn default() -> PhpCsFixerSettings {
        PhpCsFixerSettings {
            inspection: false,
            path: String::new(),
            allow_risky: false,
            ruleset: "PSR2".to_owned(),
            run: QualityRun::default(),
        }
    }
}

/// The quality tools of one project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QualityTools {
    /// PHPStan.
    pub phpstan: PhpStanSettings,
    /// PHP_CodeSniffer.
    pub phpcs: PhpCsSettings,
    /// PHP CS Fixer.
    pub php_cs_fixer: PhpCsFixerSettings,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_those_of_phpstorm() {
        let tools = QualityTools::default();
        assert!(!tools.phpstan.inspection && tools.phpstan.editor_mode);
        assert_eq!(tools.phpstan.level, 4);
        assert_eq!(tools.phpstan.memory_limit, "2G");
        assert_eq!(tools.phpstan.run.idle_threshold_ms, 1500);
        assert_eq!(tools.phpstan.run.minimum_interval_ms, 5000);
        assert_eq!(tools.phpcs.extensions, "php,js,css,inc");
        assert_eq!(tools.phpcs.standard, "PSR2");
        assert_eq!(tools.phpcs.show_warning_as, Some(WarningSeverity::Warning));
        assert_eq!(tools.phpcs.run.mode, QualityRunMode::OnIdle);
        assert!(!tools.php_cs_fixer.inspection && !tools.php_cs_fixer.allow_risky);
        assert_eq!(tools.php_cs_fixer.ruleset, "PSR2");
    }

    #[test]
    fn missing_fields_take_their_defaults_and_values_round_trip() {
        let tools: QualityTools =
            serde_json::from_str(r#"{"phpstan":{"level":8,"inspection":true}}"#)
                .unwrap_or_default();
        assert_eq!(tools.phpstan.level, 8);
        assert!(tools.phpstan.inspection);
        assert_eq!(tools.phpstan.memory_limit, "2G");
        assert_eq!(tools.phpcs, PhpCsSettings::default());
        let mut changed = QualityTools::default();
        changed.phpcs.show_warning_as = None;
        changed.phpcs.run.mode = QualityRunMode::OnSave;
        let text = serde_json::to_string(&changed).unwrap_or_default();
        assert_eq!(
            serde_json::from_str::<QualityTools>(&text).ok(),
            Some(changed)
        );
    }
}
