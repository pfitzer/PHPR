//! Persisted UI state: the window rectangle and the layout, saved through `phpr-settings`.

use phpr_editor::IndentStyle;
use phpr_settings::{Bookmark, Breakpoint, EditorSettings, PathMapping};
use std::time::{Duration, Instant};

use gpui_kit::gpui::{Bounds, Pixels, WindowBounds, point, px, size};
use phpr_settings::{
    DisplayRect, GitLogSettings, IntelligenceSettings, LayoutState, ProjectViewSettings, Settings,
    SettingsStore, WindowState,
};

/// Minimum time between two saves triggered by window moves and resizes.
const SAVE_INTERVAL: Duration = Duration::from_secs(1);

/// The name of the folder (next to the settings file) that holds the scratch files and consoles.
pub(crate) const SCRATCH_DIR: &str = "scratches-and-consoles";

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

    /// The sizes of the `Log` tab.
    pub(crate) fn git_log(&self) -> GitLogSettings {
        self.settings.git_log
    }

    /// Remembers the sizes of the `Log` tab.
    pub(crate) fn set_git_log(&mut self, sizes: GitLogSettings) {
        self.settings.git_log = sizes;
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

    /// The data sources of a project (without passwords, which are in the keychain).
    pub(crate) fn data_sources(&self, project: &str) -> Vec<phpr_db::DataSource> {
        self.settings
            .data_sources
            .get(project)
            .map(|saved| saved.iter().filter_map(data_source_of).collect())
            .unwrap_or_default()
    }

    /// The statements run in the SQL console of a data source, newest first.
    pub(crate) fn query_history(&self, source: &str) -> Vec<String> {
        self.settings
            .query_history
            .get(source)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn set_query_history(&mut self, source: String, history: Vec<String>) {
        if history.is_empty() {
            self.settings.query_history.remove(&source);
        } else {
            self.settings.query_history.insert(source, history);
        }
    }

    /// The last choices of the export dialog for a data source, defaults for a new one.
    pub(crate) fn export_options(&self, source: &str) -> (phpr_db::Format, phpr_db::ExportOptions) {
        let saved = self
            .settings
            .export_options
            .get(source)
            .cloned()
            .unwrap_or_default();
        let format = phpr_db::Format::ALL
            .into_iter()
            .find(|format| format.extension() == saved.format)
            .unwrap_or(phpr_db::Format::Csv);
        let options = phpr_db::ExportOptions {
            sql: phpr_db::SqlOptions {
                inserts: saved.sql_inserts,
                create_table: saved.sql_create_table,
                drop_table: saved.sql_drop_table,
                column_list: saved.sql_column_list,
                multi_row: saved.sql_multi_row,
                qualified_name: saved.sql_qualified_name,
            },
            json: phpr_db::JsonOptions {
                rows_as_arrays: saved.json_rows_as_arrays,
                typed_values: saved.json_typed_values,
                pretty: saved.json_pretty,
            },
        };
        (format, options)
    }

    pub(crate) fn set_export_options(
        &mut self,
        source: String,
        format: phpr_db::Format,
        options: &phpr_db::ExportOptions,
    ) {
        self.settings.export_options.insert(
            source,
            phpr_settings::SavedExport {
                format: format.extension().to_owned(),
                sql_inserts: options.sql.inserts,
                sql_create_table: options.sql.create_table,
                sql_drop_table: options.sql.drop_table,
                sql_column_list: options.sql.column_list,
                sql_multi_row: options.sql.multi_row,
                sql_qualified_name: options.sql.qualified_name,
                json_rows_as_arrays: options.json.rows_as_arrays,
                json_typed_values: options.json.typed_values,
                json_pretty: options.json.pretty,
            },
        );
    }

    pub(crate) fn set_data_sources(&mut self, project: String, sources: &[phpr_db::DataSource]) {
        if sources.is_empty() {
            self.settings.data_sources.remove(&project);
        } else {
            let saved = sources.iter().map(saved_data_source).collect();
            self.settings.data_sources.insert(project, saved);
        }
    }

    /// The container that runs the tools of a project (ADR 0010), by the key of the project.
    pub(crate) fn docker_target(&self, project: &str) -> Option<phpr_project::DockerTarget> {
        let saved = self.settings.docker.get(project)?;
        Some(phpr_project::DockerTarget {
            kind: match saved.kind {
                phpr_settings::DockerKind::Service => phpr_project::DockerKind::Service,
                phpr_settings::DockerKind::Container => phpr_project::DockerKind::Container,
                phpr_settings::DockerKind::Image => phpr_project::DockerKind::Image,
            },
            name: saved.name.clone(),
            workdir: saved.workdir.clone(),
            config_files: saved.options.config_files.clone(),
            environment: saved
                .options
                .environment
                .iter()
                .map(|variable| (variable.name.clone(), variable.value.clone()))
                .collect(),
            php_path: saved.options.php_path.clone(),
            lifecycle: match saved.options.lifecycle {
                phpr_settings::Lifecycle::Automatic => phpr_project::Lifecycle::Automatic,
                phpr_settings::Lifecycle::Run => phpr_project::Lifecycle::Run,
                phpr_settings::Lifecycle::Exec => phpr_project::Lifecycle::Exec,
            },
        })
    }

    /// Sets or removes the container of a project.
    pub(crate) fn set_docker_target(
        &mut self,
        project: String,
        target: Option<phpr_project::DockerTarget>,
    ) {
        match target {
            Some(target) => {
                let kind = match target.kind {
                    phpr_project::DockerKind::Service => phpr_settings::DockerKind::Service,
                    phpr_project::DockerKind::Container => phpr_settings::DockerKind::Container,
                    phpr_project::DockerKind::Image => phpr_settings::DockerKind::Image,
                };
                self.settings.docker.insert(
                    project,
                    phpr_settings::DockerTarget {
                        kind,
                        name: target.name,
                        workdir: target.workdir,
                        options: phpr_settings::DockerOptions {
                            config_files: target.config_files,
                            environment: target
                                .environment
                                .into_iter()
                                .map(|(name, value)| phpr_settings::EnvironmentVariable {
                                    name,
                                    value,
                                })
                                .collect(),
                            php_path: target.php_path,
                            lifecycle: match target.lifecycle {
                                phpr_project::Lifecycle::Automatic => {
                                    phpr_settings::Lifecycle::Automatic
                                }
                                phpr_project::Lifecycle::Run => phpr_settings::Lifecycle::Run,
                                phpr_project::Lifecycle::Exec => phpr_settings::Lifecycle::Exec,
                            },
                        },
                    },
                );
            }
            None => {
                self.settings.docker.remove(&project);
            }
        }
    }

    /// The named PHP interpreters of all projects (#467).
    pub(crate) fn php_interpreters(&self) -> Vec<phpr_settings::PhpInterpreterEntry> {
        self.settings.php.interpreters.clone()
    }

    /// Replaces the named PHP interpreters.
    pub(crate) fn set_php_interpreters(
        &mut self,
        interpreters: Vec<phpr_settings::PhpInterpreterEntry>,
    ) {
        self.settings.php.interpreters = interpreters;
    }

    /// The name of the interpreter a project chose; `None` is `Project Default`.
    pub(crate) fn chosen_interpreter(&self, project: &str) -> Option<String> {
        self.settings.php.chosen.get(project).cloned()
    }

    /// Sets or clears the interpreter a project chose.
    pub(crate) fn set_chosen_interpreter(&mut self, project: String, name: Option<String>) {
        match name {
            Some(name) => {
                self.settings.php.chosen.insert(project, name);
            }
            None => {
                self.settings.php.chosen.remove(&project);
            }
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

    /// The branches of a project marked as favorite.
    pub(crate) fn favorite_branches(&self, project: &str) -> Vec<String> {
        self.settings
            .favorite_branches
            .get(project)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn set_favorite_branches(&mut self, project: String, branches: Vec<String>) {
        if branches.is_empty() {
            self.settings.favorite_branches.remove(&project);
        } else {
            self.settings.favorite_branches.insert(project, branches);
        }
    }

    /// The folder of the scratch files and consoles, next to the settings file. `None` without a
    /// settings file.
    pub(crate) fn scratch_dir(&self) -> Option<std::path::PathBuf> {
        let store = self.store.as_ref()?;
        Some(store.path().parent()?.join(SCRATCH_DIR))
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
            projects: self.settings.git.projects.clone(),
        }
    }

    /// The run configurations of a project.
    pub(crate) fn run_configurations(&self, project: &str) -> phpr_settings::RunConfigurations {
        self.settings
            .run_configurations
            .get(project)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn set_run_configurations(
        &mut self,
        project: String,
        configurations: phpr_settings::RunConfigurations,
    ) {
        if configurations.configurations.is_empty() {
            self.settings.run_configurations.remove(&project);
        } else {
            self.settings
                .run_configurations
                .insert(project, configurations);
        }
    }

    /// The quality tools of a project, by its key.
    pub(crate) fn quality_tools(&self, project: &str) -> phpr_settings::QualityTools {
        self.settings
            .quality_tools
            .get(project)
            .cloned()
            .unwrap_or_default()
    }

    /// Remembers the quality tools of a project; the defaults are not stored.
    pub(crate) fn set_quality_tools(
        &mut self,
        project: String,
        tools: phpr_settings::QualityTools,
    ) {
        if tools == phpr_settings::QualityTools::default() {
            self.settings.quality_tools.remove(&project);
        } else {
            self.settings.quality_tools.insert(project, tools);
        }
    }

    /// The Composer settings of a project, by its key.
    pub(crate) fn composer_settings(&self, project: &str) -> phpr_settings::ComposerSettings {
        self.settings
            .composer
            .get(project)
            .cloned()
            .unwrap_or_default()
    }

    /// Remembers the Composer settings of a project; the defaults are not stored.
    pub(crate) fn set_composer_settings(
        &mut self,
        project: String,
        settings: phpr_settings::ComposerSettings,
    ) {
        if settings == phpr_settings::ComposerSettings::default() {
            self.settings.composer.remove(&project);
        } else {
            self.settings.composer.insert(project, settings);
        }
    }

    /// The configured PHP interpreters.
    pub(crate) fn php_paths(&self) -> phpr_project::PhpPaths {
        phpr_project::PhpPaths {
            local: self.settings.php.path.clone(),
            wsl: self.settings.php.wsl_paths.clone(),
            projects: self.settings.php.projects.clone(),
        }
    }

    /// The configured executables of a tool.
    pub(crate) fn executables(&self, tool: Tool) -> phpr_project::ExecutablePaths {
        match tool {
            Tool::Git => self.git_paths(),
            Tool::Php => self.php_paths(),
        }
    }

    /// The open tabs and groups of a project, as they were saved.
    pub(crate) fn editors(&self, project: &str) -> Option<phpr_settings::SavedEditors> {
        self.settings.editors.get(project).cloned()
    }

    /// Remembers the open tabs and groups of a project; `None` forgets them.
    pub(crate) fn set_editors(
        &mut self,
        project: String,
        editors: Option<phpr_settings::SavedEditors>,
    ) {
        match editors {
            Some(editors) => {
                self.settings.editors.insert(project, editors);
            }
            None => {
                self.settings.editors.remove(&project);
            }
        }
    }

    /// The paths that are set for a project and for everything it belongs to with it: the
    /// distribution of a WSL project, else all local projects. Empty where none is set.
    pub(crate) fn executable_values(
        &self,
        tool: Tool,
        project: Option<&std::path::Path>,
    ) -> (String, String) {
        let paths = self.executables(tool);
        let in_project = project
            .and_then(|project| paths.projects.get(&phpr_project::project_key(project)))
            .cloned()
            .unwrap_or_default();
        let wide = match project.map(phpr_project::Location::of) {
            Some(phpr_project::Location::Wsl(wsl)) => paths
                .wsl
                .iter()
                .find(|(distro, _)| distro.eq_ignore_ascii_case(wsl.distro()))
                .map(|(_, path)| path.clone()),
            _ => paths.local,
        };
        (in_project, wide.unwrap_or_default())
    }

    /// Stores the paths of a tool: `in_project` for the project (when there is one) and `wide` for
    /// its distribution or, without a WSL project, for all local projects. An empty path removes
    /// the setting.
    pub(crate) fn set_executables(
        &mut self,
        tool: Tool,
        project: Option<&std::path::Path>,
        in_project: &str,
        wide: &str,
    ) {
        let (local, wsl, projects) = match tool {
            Tool::Git => (
                &mut self.settings.git.path,
                &mut self.settings.git.wsl_paths,
                &mut self.settings.git.projects,
            ),
            Tool::Php => (
                &mut self.settings.php.path,
                &mut self.settings.php.wsl_paths,
                &mut self.settings.php.projects,
            ),
        };
        let (in_project, wide) = (in_project.trim(), wide.trim());
        if let Some(project) = project {
            let key = phpr_project::project_key(project);
            if in_project.is_empty() {
                projects.remove(&key);
            } else {
                projects.insert(key, in_project.to_owned());
            }
        }
        match project.map(phpr_project::Location::of) {
            Some(phpr_project::Location::Wsl(wsl_path)) => {
                // The name of the distribution as it is written there already.
                let name = wsl
                    .keys()
                    .find(|distro| distro.eq_ignore_ascii_case(wsl_path.distro()))
                    .cloned()
                    .unwrap_or_else(|| wsl_path.distro().to_owned());
                if wide.is_empty() {
                    wsl.remove(&name);
                } else {
                    wsl.insert(name, wide.to_owned());
                }
            }
            _ => *local = (!wide.is_empty()).then(|| wide.to_owned()),
        }
    }

    /// `Reopen projects on startup`.
    pub(crate) fn set_reopen_last_project(&mut self, reopen: bool) {
        self.settings.reopen_last_project = reopen;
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

/// The tools whose executable can be set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    /// `git`.
    Git,
    /// `php`.
    Php,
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

/// A saved data source; `None` for a kind this version does not know (from a newer PHPR).
fn data_source_of(saved: &phpr_settings::SavedDataSource) -> Option<phpr_db::DataSource> {
    Some(phpr_db::DataSource {
        id: saved.id.clone(),
        name: saved.name.clone(),
        kind: phpr_db::Kind::from_id(&saved.kind)?,
        host: saved.host.clone(),
        port: saved.port,
        user: saved.user.clone(),
        database: saved.database.clone(),
        wsl_distribution: saved.wsl_distribution.clone(),
        schemas: phpr_db::SchemaSelection {
            all: saved.schemas_all,
            default: saved.schemas_default,
            names: saved.schemas.clone(),
        },
        introspection: phpr_db::IntrospectionLevel::from_number(saved.introspection_level),
    })
}

fn saved_data_source(source: &phpr_db::DataSource) -> phpr_settings::SavedDataSource {
    phpr_settings::SavedDataSource {
        id: source.id.clone(),
        name: source.name.clone(),
        kind: source.kind.id().to_owned(),
        host: source.host.clone(),
        port: source.port,
        user: source.user.clone(),
        database: source.database.clone(),
        wsl_distribution: source.wsl_distribution.clone(),
        schemas_all: source.schemas.all,
        schemas_default: source.schemas.default,
        schemas: source.schemas.names.clone(),
        introspection_level: source.introspection.number(),
    }
}

#[cfg(test)]
mod data_source_tests {
    use super::*;

    #[test]
    fn data_sources_are_kept_per_project_and_unknown_kinds_are_skipped() {
        let mut session = Session::new(Settings::default(), None);
        let mut source = phpr_db::DataSource::server(phpr_db::Kind::MySql, "Local");
        source.wsl_distribution = Some("Ubuntu".to_owned());
        source.schemas = phpr_db::SchemaSelection {
            all: false,
            default: false,
            names: vec!["app_db".to_owned()],
        };
        source.introspection = phpr_db::IntrospectionLevel::Columns;
        session.set_data_sources("p".to_owned(), std::slice::from_ref(&source));
        assert_eq!(session.data_sources("p"), vec![source]);
        assert!(session.data_sources("other").is_empty());
        session.settings.data_sources.get_mut("p").unwrap()[0].kind = "oracle".to_owned();
        assert!(session.data_sources("p").is_empty());
        session.set_data_sources("p".to_owned(), &[]);
        assert!(session.settings.data_sources.is_empty());
    }
}
