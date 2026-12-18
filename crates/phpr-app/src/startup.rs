//! Start-up wiring: combines the command line with the saved settings.

use phpr_settings::{LoadNotice, Settings, SettingsStore};
use phpr_ui::{AppOptions, ThemeKind};

use crate::cli::CliOptions;

/// Loads the settings and decides the theme. The command line wins over the saved theme; an
/// explicit choice is saved, so it sticks for the next start.
pub(crate) fn prepare(cli: CliOptions) -> AppOptions {
    let store = match SettingsStore::at_default_location() {
        Ok(store) => Some(store),
        Err(err) => {
            tracing::warn!(%err, "settings will not be saved");
            None
        }
    };
    let loaded = store.as_ref().map(SettingsStore::load);
    let mut store = store;
    let settings = match loaded {
        Some(outcome) => {
            log_notice(&outcome.notice);
            if matches!(outcome.notice, LoadNotice::Unreadable { .. }) {
                // The file is still there; saving the defaults would replace the user's settings.
                tracing::warn!("settings will not be saved in this run");
                store = None;
            }
            outcome.settings
        }
        None => Settings::default(),
    };
    log_backend(&settings);
    resolve(cli, settings, store)
}

/// Reports which language server backend is configured and whether it can be found, so that a
/// missing bundled binary shows up in the log at start-up (`scripts/backend.sh install`).
fn log_backend(settings: &Settings) {
    let Some(dir) = phpr_lsp::backend::install_dir() else {
        tracing::warn!("cannot locate the executable directory; no language server backend");
        return;
    };
    match phpr_lsp::backend::resolve(&settings.intelligence, &dir) {
        Ok(command) => {
            tracing::info!(backend = %command.program.display(), "language server backend found")
        }
        Err(err) => {
            tracing::warn!(%err, "PHP intelligence is unavailable (build the backend with scripts/backend.sh)")
        }
    }
}

/// Pure part of [`prepare`]: picks the theme and records an explicit choice in the settings.
fn resolve(cli: CliOptions, mut settings: Settings, store: Option<SettingsStore>) -> AppOptions {
    let saved = settings
        .theme
        .as_deref()
        .and_then(|name| match name.parse::<ThemeKind>() {
            Ok(kind) => Some(kind),
            Err(err) => {
                tracing::warn!(%err, "ignoring the saved theme");
                None
            }
        });
    let theme = cli.theme.or(saved).unwrap_or_default();
    if cli.theme.is_some() {
        settings.theme = Some(theme.name().to_owned());
    }
    AppOptions {
        theme,
        settings,
        store,
        open_path: cli.file,
        log_dir: None,
    }
}

fn log_notice(notice: &LoadNotice) {
    match notice {
        LoadNotice::Loaded | LoadNotice::Missing => {}
        LoadNotice::Migrated { from } => {
            tracing::info!(from, "settings upgraded from an older format")
        }
        LoadNotice::Unreadable { reason } => {
            tracing::warn!(%reason, "settings were unreadable; started with defaults");
        }
        LoadNotice::Recovered { reason, backup } => {
            tracing::warn!(%reason, backup = ?backup, "settings were unusable; started with defaults");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_with_theme(name: &str) -> Settings {
        Settings {
            theme: Some(name.to_owned()),
            ..Settings::default()
        }
    }

    #[test]
    fn saved_theme_is_used_without_a_command_line_choice() {
        let options = resolve(CliOptions::default(), settings_with_theme("light"), None);
        assert_eq!(options.theme, ThemeKind::Light);
        assert_eq!(options.settings.theme.as_deref(), Some("light"));
    }

    #[test]
    fn command_line_wins_and_is_remembered() {
        let cli = CliOptions {
            theme: Some(ThemeKind::Darcula),
            file: None,
        };
        let options = resolve(cli, settings_with_theme("light"), None);
        assert_eq!(options.theme, ThemeKind::Darcula);
        assert_eq!(options.settings.theme.as_deref(), Some("darcula"));
    }

    #[test]
    fn default_theme_without_any_choice_is_not_written() {
        let options = resolve(CliOptions::default(), Settings::default(), None);
        assert_eq!(options.theme, ThemeKind::Darcula);
        assert_eq!(options.settings.theme, None);
    }

    #[test]
    fn unknown_saved_theme_falls_back_to_the_default() {
        let options = resolve(
            CliOptions::default(),
            settings_with_theme("solarized"),
            None,
        );
        assert_eq!(options.theme, ThemeKind::Darcula);
    }
}
