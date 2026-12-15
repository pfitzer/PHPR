//! Persisted UI state: the window rectangle and the layout, saved through `phpr-settings`.

use phpr_editor::IndentStyle;
use phpr_settings::{Bookmark, Breakpoint, EditorSettings, PathMapping};
use std::time::{Duration, Instant};

use gpui_kit::gpui::{Bounds, Pixels, WindowBounds, point, px, size};
use phpr_settings::{
    DisplayRect, IntelligenceSettings, LayoutState, ProjectViewSettings, Settings, SettingsStore,
    WindowState,
};

/// Minimum time between two saves triggered by window moves and resizes.
const SAVE_INTERVAL: Duration = Duration::from_secs(1);

/// The settings of the running session and where they are saved.
#[derive(Debug)]
pub(crate) struct Session {
    settings: Settings,
    store: Option<SettingsStore>,
    last_saved: Option<Instant>,
    log_dir: Option<std::path::PathBuf>,
}

impl Session {
    pub(crate) fn new(settings: Settings, store: Option<SettingsStore>) -> Session {
        Session {
            settings,
            store,
            last_saved: None,
            log_dir: None,
        }
    }

    /// The size above which files get no syntax highlighting.
    pub(crate) fn highlight_limit(&self) -> usize {
        usize::try_from(self.settings.editor.highlight_limit_bytes).unwrap_or(usize::MAX)
    }

    /// The tab width and how to indent; sizes outside 1 to 16 are brought into that range.
    pub(crate) fn code_style(&self) -> (usize, IndentStyle) {
        let style = self.settings.code_style;
        let size = |columns: u8| usize::from(columns.clamp(1, 16));
        let indent = IndentStyle {
            indent_size: size(style.indent_size),
            use_tab: style.use_tab_character,
        };
        (size(style.tab_size), indent)
    }

    /// Whether modified files are saved when the window loses the focus.
    pub(crate) fn save_on_frame_deactivation(&self) -> bool {
        self.settings.editor.save_on_frame_deactivation
    }

    /// The language intelligence settings.
    pub(crate) fn intelligence(&self) -> IntelligenceSettings {
        self.settings.intelligence.clone()
    }

    /// The `Behavior` options of the Project view.
    pub(crate) fn project_view(&self) -> ProjectViewSettings {
        self.settings.project_view
    }

    /// Remembers the options of the Project view.
    pub(crate) fn set_project_view(&mut self, options: ProjectViewSettings) {
        self.settings.project_view = options;
    }

    /// The configured shell of the Terminal tool window.
    pub(crate) fn terminal_shell(&self) -> Option<String> {
        self.settings.terminal.shell_path.clone()
    }

    /// The editor settings, with sizes brought into a usable range.
    pub(crate) fn editor_settings(&self) -> EditorSettings {
        let mut settings = self.settings.editor;
        settings.font_size = settings.font_size.clamp(8, 72);
        settings.line_spacing_percent = settings.line_spacing_percent.clamp(80, 300);
        settings
    }

    /// Changes what the View menu toggles.
    pub(crate) fn set_editor_settings(&mut self, settings: EditorSettings) {
        self.settings.editor = settings;
    }

    /// The folded header lines of a file.
    pub(crate) fn folds(&self, path: &str) -> Vec<usize> {
        self.settings.folds.get(path).cloned().unwrap_or_default()
    }

    pub(crate) fn set_folds(&mut self, path: String, headers: Vec<usize>) {
        if headers.is_empty() {
            self.settings.folds.remove(&path);
        } else {
            self.settings.folds.insert(path, headers);
        }
    }

    pub(crate) fn bookmarks(&self) -> &[Bookmark] {
        &self.settings.bookmarks
    }

    pub(crate) fn set_bookmarks(&mut self, bookmarks: Vec<Bookmark>) {
        self.settings.bookmarks = bookmarks;
    }

    pub(crate) fn breakpoints(&self) -> &[Breakpoint] {
        &self.settings.breakpoints
    }

    pub(crate) fn set_breakpoints(&mut self, breakpoints: Vec<Breakpoint>) {
        self.settings.breakpoints = breakpoints;
    }

    /// The path mappings of a project.
    pub(crate) fn path_mappings(&self, project: &str) -> Vec<PathMapping> {
        self.settings
            .path_mappings
            .get(project)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn set_path_mappings(&mut self, project: String, mappings: Vec<PathMapping>) {
        if mappings.is_empty() {
            self.settings.path_mappings.remove(&project);
        } else {
            self.settings.path_mappings.insert(project, mappings);
        }
    }

    /// The watched expressions of a project.
    pub(crate) fn watches(&self, project: &str) -> Vec<String> {
        self.settings
            .watches
            .get(project)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn set_watches(&mut self, project: String, watches: Vec<String>) {
        if watches.is_empty() {
            self.settings.watches.remove(&project);
        } else {
            self.settings.watches.insert(project, watches);
        }
    }

    pub(crate) fn set_log_dir(&mut self, dir: Option<std::path::PathBuf>) {
        self.log_dir = dir;
    }

    pub(crate) fn log_dir(&self) -> Option<&std::path::Path> {
        self.log_dir.as_deref()
    }

    pub(crate) fn layout(&self) -> LayoutState {
        self.settings.layout.clone()
    }

    pub(crate) fn window(&self) -> Option<WindowState> {
        self.settings.window
    }

    /// The most recently opened project directories, newest first.
    pub(crate) fn recent_projects(&self) -> Vec<String> {
        self.settings
            .recent_projects()
            .iter()
            .map(|project| project.path.clone())
            .collect()
    }

    /// Records a project as the most recently opened one.
    /// The trusted folders.
    pub(crate) fn trusted(&self) -> &[String] {
        &self.settings.trusted_projects
    }

    /// The configured git executables.
    pub(crate) fn git_paths(&self) -> phpr_vcs::GitPaths {
        phpr_vcs::GitPaths {
            local: self.settings.git.path.clone(),
            wsl: self.settings.git.wsl_paths.clone(),
        }
    }

    /// The configured PHP interpreters.
    #[allow(dead_code, reason = "used by the Run and Test features")]
    pub(crate) fn php_paths(&self) -> phpr_project::PhpPaths {
        phpr_project::PhpPaths {
            local: self.settings.php.path.clone(),
            wsl: self.settings.php.wsl_paths.clone(),
        }
    }

    /// Whether the folder is trusted, itself or through a parent.
    pub(crate) fn is_trusted(&self, folder: &std::path::Path) -> bool {
        phpr_vcs::is_trusted(folder, &self.settings.trusted_projects)
    }

    #[cfg(test)]
    pub(crate) fn trusted_folders(&self) -> usize {
        self.settings.trusted_projects.len()
    }

    /// Remembers the folder as trusted.
    pub(crate) fn trust(&mut self, folder: &std::path::Path) {
        if !self.is_trusted(folder) {
            let folder = folder.to_string_lossy().into_owned();
            self.settings.trusted_projects.push(folder);
        }
    }

    pub(crate) fn add_recent_project(&mut self, path: &str) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        self.settings.add_recent_project(path, now);
    }

    /// Whether the last project was closed, so that the next start shows the Welcome screen.
    pub(crate) fn project_closed(&self) -> bool {
        self.settings.project_closed
    }

    /// Whether the last project is reopened at start.
    pub(crate) fn reopen_last_project(&self) -> bool {
        self.settings.reopen_last_project
    }

    /// Takes a project off the list of recent projects.
    pub(crate) fn remove_recent_project(&mut self, path: &str) {
        self.settings.remove_recent_project(path);
    }

    /// Empties the list of recent projects.
    pub(crate) fn clear_recent_projects(&mut self) {
        self.settings.clear_recent_projects();
    }

    /// Remembers that the project was closed (or opened again).
    pub(crate) fn set_project_closed(&mut self, closed: bool) {
        self.settings.project_closed = closed;
    }

    pub(crate) fn set_layout(&mut self, layout: LayoutState) {
        self.settings.layout = layout;
    }

    pub(crate) fn set_window(&mut self, bounds: &WindowBounds) {
        self.settings.window = Some(window_state(bounds));
    }

    /// Saves the settings now. Failures are logged; the application keeps running.
    pub(crate) fn save(&mut self) {
        let Some(store) = &self.store else { return };
        self.last_saved = Some(Instant::now());
        if let Err(err) = store.save(&self.settings) {
            tracing::warn!(%err, "failed to save the settings");
        }
    }

    /// Saves unless a save happened very recently (window moves fire many events).
    pub(crate) fn save_throttled(&mut self) {
        if self
            .last_saved
            .is_none_or(|at| at.elapsed() >= SAVE_INTERVAL)
        {
            self.save();
        }
    }
}

/// Converts GPUI window bounds to the persisted form. Fullscreen is stored as a normal window with
/// the restore bounds.
pub(crate) fn window_state(bounds: &WindowBounds) -> WindowState {
    let (rect, maximized) = match bounds {
        WindowBounds::Windowed(rect) | WindowBounds::Fullscreen(rect) => (rect, false),
        WindowBounds::Maximized(rect) => (rect, true),
    };
    WindowState {
        x: rect.origin.x.as_f32(),
        y: rect.origin.y.as_f32(),
        width: rect.size.width.as_f32(),
        height: rect.size.height.as_f32(),
        maximized,
    }
}

/// Converts the persisted window state to GPUI window bounds.
pub(crate) fn window_bounds(state: &WindowState) -> WindowBounds {
    let rect = Bounds::new(
        point(px(state.x), px(state.y)),
        // A rectangle saved before there was a minimum size may be smaller.
        size(
            px(state.width.max(crate::metrics::WINDOW_MIN_SIZE.0)),
            px(state.height.max(crate::metrics::WINDOW_MIN_SIZE.1)),
        ),
    );
    if state.maximized {
        WindowBounds::Maximized(rect)
    } else {
        WindowBounds::Windowed(rect)
    }
}

/// A display rectangle in the form `phpr-settings` checks against.
pub(crate) fn display_rect(bounds: Bounds<Pixels>) -> DisplayRect {
    DisplayRect {
        x: bounds.origin.x.as_f32(),
        y: bounds.origin.y.as_f32(),
        width: bounds.size.width.as_f32(),
        height: bounds.size.height.as_f32(),
    }
}

#[cfg(test)]
mod tests {
    use phpr_settings::ToolWindowState;

    use super::*;

    #[test]
    fn window_state_round_trips_through_gpui_bounds() {
        let state = WindowState {
            x: -100.0,
            y: 30.0,
            width: 1280.0,
            height: 800.0,
            maximized: false,
        };
        assert_eq!(window_state(&window_bounds(&state)), state);
        let maximized = WindowState {
            maximized: true,
            ..state
        };
        assert!(matches!(
            window_bounds(&maximized),
            WindowBounds::Maximized(_)
        ));
        assert_eq!(window_state(&window_bounds(&maximized)), maximized);
    }

    #[test]
    fn fullscreen_is_stored_as_a_normal_window() {
        let rect = Bounds::new(point(px(0.0), px(0.0)), size(px(1000.0), px(700.0)));
        assert!(!window_state(&WindowBounds::Fullscreen(rect)).maximized);
    }

    fn hidden_project() -> LayoutState {
        let mut layout = LayoutState {
            status_bar: false,
            ..LayoutState::default()
        };
        layout.tool_windows.insert(
            "Project".to_owned(),
            ToolWindowState {
                visible: false,
                size: Some(310.0),
            },
        );
        layout
    }

    #[test]
    fn recent_projects_are_newest_first_without_duplicates() {
        let mut session = Session::new(Settings::default(), None);
        session.add_recent_project("/work/a");
        session.add_recent_project("/work/b");
        session.add_recent_project("/work/a");
        assert_eq!(session.recent_projects(), ["/work/a", "/work/b"]);
    }

    #[test]
    fn session_without_store_never_fails() {
        let mut session = Session::new(Settings::default(), None);
        session.set_layout(hidden_project());
        session.save();
        session.save_throttled();
        assert!(!session.layout().tool_windows["Project"].visible);
    }

    #[test]
    fn session_saves_layout_and_window() {
        let dir = std::env::temp_dir().join(format!("phpr-ui-session-{}", std::process::id()));
        let store = SettingsStore::new(dir.join("settings.json"));
        let mut session = Session::new(Settings::default(), Some(store.clone()));
        session.set_layout(hidden_project());
        let rect = Bounds::new(point(px(10.0), px(20.0)), size(px(900.0), px(600.0)));
        session.set_window(&WindowBounds::Maximized(rect));
        session.save();
        let loaded = store.load().settings;
        assert_eq!(loaded.layout, hidden_project());
        assert_eq!(
            loaded.window,
            Some(WindowState {
                x: 10.0,
                y: 20.0,
                width: 900.0,
                height: 600.0,
                maximized: true
            })
        );
        std::fs::remove_dir_all(dir).expect("cleanup");
    }
}
