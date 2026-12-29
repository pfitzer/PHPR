//! Versioned settings storage: theme, window state, layout and recent projects.
//!
//! PHPR uses its own JSON format in the per-user configuration directory; it never reads or writes
//! JetBrains files. Loading never fails (problems fall back to defaults and keep the broken file),
//! saving is atomic. The crate is UI-independent.

mod composer;
mod error;
mod quality;
mod settings;
mod store;

pub use composer::{ComposerExecution, ComposerSettings};
pub use error::SettingsError;
pub use quality::{
    PHPSTAN_MAX_LEVEL, PhpCsFixerSettings, PhpCsSettings, PhpStanSettings, QualityRun,
    QualityRunMode, QualityTools, WarningSeverity,
};
pub use settings::{
    Backend, Bookmark, Breakpoint, CURRENT_VERSION, CodeStyleSettings,
    DEFAULT_HIGHLIGHT_LIMIT_BYTES, DisplayRect, DockerKind, DockerOptions, DockerTarget,
    EditorSettings, EnvironmentVariable, GIT_LOG_DETAILS_SHARES, GIT_LOG_TREE_WIDTHS,
    GitLogSettings, IntelligenceSettings, LayoutState, Lifecycle, MAX_RECENT_PROJECTS,
    MIN_WINDOW_SIZE, PathMapping, PhpInterpreterEntry, PhpInterpreterKind, PhpSettings,
    ProjectSort, ProjectViewSettings, RecentProject, RunConfiguration, RunConfigurations, RunKind,
    SavedDataSource, SavedEditors, SavedExport, SavedGroup, SavedLayout, SavedTab, Settings,
    ToolWindowState, WindowState,
};
pub use store::{
    CONFIG_DIR_ENV, LoadNotice, LoadOutcome, MIGRATIONS, Migration, Os, SETTINGS_FILE,
    SettingsStore, config_dir,
};
