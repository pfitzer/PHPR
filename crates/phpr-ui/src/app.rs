//! Application start-up: fonts, theme and the main window.

use std::borrow::Cow;
use std::path::PathBuf;

use gpui_kit::gpui::{
    AppContext as _, Bounds, KeyBinding, NoAction, TitlebarOptions, WindowBounds, WindowOptions,
    px, size,
};

use phpr_settings::{Settings, SettingsStore};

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
    session
        .recent_projects()
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.is_dir())
        .map_or(StartTarget::Empty, StartTarget::Project)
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
        // The widget library binds Tab and Ctrl+C at the window root. The editor handles keys
        // itself through the PhpStorm keymap, so those bindings must not apply inside it.
        cx.bind_keys([
            KeyBinding::new("tab", NoAction, Some(crate::editor_view::KEY_CONTEXT)),
            KeyBinding::new("shift-tab", NoAction, Some(crate::editor_view::KEY_CONTEXT)),
            KeyBinding::new("ctrl-c", NoAction, Some(crate::editor_view::KEY_CONTEXT)),
            KeyBinding::new("cmd-c", NoAction, Some(crate::editor_view::KEY_CONTEXT)),
            KeyBinding::new("tab", NoAction, Some(crate::find_dialog::KEY_CONTEXT)),
            KeyBinding::new("shift-tab", NoAction, Some(crate::find_dialog::KEY_CONTEXT)),
            KeyBinding::new("ctrl-c", NoAction, Some(crate::find_dialog::KEY_CONTEXT)),
            KeyBinding::new("cmd-c", NoAction, Some(crate::find_dialog::KEY_CONTEXT)),
        ]);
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
            titlebar: Some(TitlebarOptions {
                title: Some("PHPR".into()),
                ..TitlebarOptions::default()
            }),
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_fonts_are_truetype_data() {
        for data in FONTS {
            // TrueType scaler type: 0x00010000.
            assert_eq!(data.get(..4), Some(&[0, 1, 0, 0][..]));
        }
    }
}
