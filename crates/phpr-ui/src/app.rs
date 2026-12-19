//! Application start-up: fonts, theme and the main window.

use std::borrow::Cow;
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::gpui::{
    App, AppContext as _, Bounds, KeyBinding, NoAction, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};

use gpui_kit::component::ThemeMode;
use phpr_settings::{Settings, SettingsStore};

use crate::metrics;
use crate::session::{self, Session};
use crate::theme::{Theme, ThemeError, ThemeKind};
use crate::window::{MainWindow, StartTarget};

/// JetBrains Mono (SIL Open Font License 1.1, see `assets/fonts/OFL.txt`).
static FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
];

/// How long the ending application waits for the language server to stop.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(8);

/// Width and height of a new main window in logical pixels.
const WINDOW_SIZE: (f32, f32) = (1280.0, 800.0);

/// Options for starting the application.
#[derive(Debug, Clone, Default)]
pub struct AppOptions {
    /// The theme to start with.
    pub theme: ThemeKind,
    /// The loaded settings: window rectangle and layout to restore.
    pub settings: Settings,
    /// Where to save the settings; `None` disables saving.
    pub store: Option<SettingsStore>,
    /// A directory (opened as the project) or a file (opened in the editor) to show at start.
    /// Without it the most recent project that still exists is reopened.
    pub open_path: Option<PathBuf>,
    /// The directory of the log files, for `Help | Show Log`.
    pub log_dir: Option<PathBuf>,
}

/// Decides what to open at start.
fn start_target(options: &AppOptions, session: &Session) -> StartTarget {
    if let Some(path) = &options.open_path {
        if path.is_dir() {
            return StartTarget::Project(path.clone());
        }
        return StartTarget::File(path.clone());
    }
    if session.project_closed() || !session.reopen_last_project() {
        return StartTarget::Empty;
    }
    session
        .recent_projects()
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.is_dir())
        .map_or(StartTarget::Empty, StartTarget::Project)
}

/// The widget library binds Tab and Ctrl+C at the window root. The editor and the dialogs handle
/// keys themselves through the PhpStorm keymap, so those bindings must not apply inside them.
pub(crate) fn bind_keys(cx: &mut App) {
    let contexts = [
        crate::editor_view::KEY_CONTEXT,
        crate::log_view::KEY_CONTEXT,
        crate::find_dialog::KEY_CONTEXT,
        crate::terminal_view::KEY_CONTEXT,
        crate::window::TRUST_CONTEXT,
        crate::window::PUSH_CONTEXT,
        crate::window::CLONE_CONTEXT,
        crate::window::STASH_CONTEXT,
        crate::window::COMPOSER_CONTEXT,
        crate::window::SETTINGS_CONTEXT,
        crate::window::WORKTREE_CONTEXT,
        crate::window::NEW_PROJECT_CONTEXT,
        crate::window::DATA_SOURCE_CONTEXT,
    ];
    for context in contexts {
        cx.bind_keys(
            ["tab", "shift-tab", "ctrl-c", "cmd-c"]
                .map(|keys| KeyBinding::new(keys, NoAction, Some(context))),
        );
    }
}

/// Opens the main window and runs the UI event loop until the window is closed.
///
/// # Errors
/// Returns an error if the theme cannot be loaded. Failures that happen once the event loop runs
/// (e.g. the window cannot be opened) are logged and end the application.
pub fn run(options: AppOptions) -> Result<(), ThemeError> {
    let theme = Theme::builtin(options.theme)?;
    let mut session = Session::new(options.settings.clone(), options.store.clone());
    session.set_log_dir(options.log_dir.clone());
    let start = start_target(&options, &session);
    let application = gpui_kit::application().with_assets(crate::icons::PhprAssets);
    application.run(move |cx| {
        gpui_kit::init(cx);
        // The widgets of the library (text areas) take their colors from its theme.
        let mode = if theme.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        gpui_kit::component::Theme::change(mode, None, cx);
        bind_keys(cx);
        let fonts = FONTS.iter().map(|data| Cow::Borrowed(*data)).collect();
        if let Err(err) = cx.text_system().add_fonts(fonts) {
            tracing::warn!(%err, "failed to register JetBrains Mono");
        }

        let displays: Vec<_> = cx
            .displays()
            .iter()
            .map(|d| session::display_rect(d.bounds()))
            .collect();
        let restored = session
            .window()
            .filter(|state| state.is_sane() && state.is_reachable(&displays))
            .map(|state| session::window_bounds(&state));
        let window_bounds = restored.unwrap_or_else(|| {
            WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)),
                cx,
            ))
        });
        let window_options = WindowOptions {
            window_bounds: Some(window_bounds),
            window_min_size: Some(size(
                px(metrics::WINDOW_MIN_SIZE.0),
                px(metrics::WINDOW_MIN_SIZE.1),
            )),
            titlebar: Some(TitlebarOptions {
                title: Some("PHPR".into()),
                // Windows: PHPR draws the title bar itself (see `window_header`).
                appears_transparent: cfg!(target_os = "windows"),
                ..TitlebarOptions::default()
            }),
            // The desktop finds the name and icon of the window by it (Linux).
            app_id: Some(crate::desktop_entry::APP_ID.to_owned()),
            ..WindowOptions::default()
        };
        let kind = options.theme;
        let opened = gpui_kit::open_window(window_options, cx, move |window, cx| {
            cx.new(|cx| MainWindow::new(theme, kind, session, start, window, cx))
        });
        if let Err(err) = opened {
            tracing::error!(%err, "failed to open the main window");
            cx.quit();
        }
    });
    // The window is gone; see that the language server is too.
    crate::shutdown::wait(SHUTDOWN_WAIT);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_project_is_not_reopened_at_start() {
        let dir = std::env::temp_dir();
        let mut session = Session::new(Settings::default(), None);
        session.add_recent_project(&dir.to_string_lossy());
        let options = AppOptions::default();
        assert!(matches!(
            start_target(&options, &session),
            StartTarget::Project(_)
        ));
        session.set_project_closed(true);
        assert!(matches!(
            start_target(&options, &session),
            StartTarget::Empty
        ));
    }

    #[test]
    fn the_last_project_is_not_reopened_if_the_setting_is_off() {
        let settings = Settings {
            reopen_last_project: false,
            ..Settings::default()
        };
        let mut session = Session::new(settings, None);
        session.add_recent_project(&std::env::temp_dir().to_string_lossy());
        assert!(matches!(
            start_target(&AppOptions::default(), &session),
            StartTarget::Empty
        ));
        // A path on the command line still opens.
        let options = AppOptions {
            open_path: Some(std::env::temp_dir()),
            ..AppOptions::default()
        };
        assert!(matches!(
            start_target(&options, &session),
            StartTarget::Project(_)
        ));
    }

    #[test]
    fn embedded_fonts_are_truetype_data() {
        for data in FONTS {
            // TrueType scaler type: 0x00010000.
            assert_eq!(data.get(..4), Some(&[0, 1, 0, 0][..]));
        }
    }
}
