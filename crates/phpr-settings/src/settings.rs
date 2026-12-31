//! The settings data model with defaults, and the recent projects list.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::composer::ComposerSettings;
use crate::quality::QualityTools;

/// The current settings format version. Bump it together with a migration in the store.
pub const CURRENT_VERSION: u32 = 1;

/// The most recent projects kept in the list.
pub const MAX_RECENT_PROJECTS: usize = 50;

/// Smallest window size that is restored; anything smaller is treated as corrupt.
pub const MIN_WINDOW_SIZE: (f32, f32) = (400.0, 300.0);

/// Position and size of the main window in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
    /// Whether the window was maximized (the bounds are then the restore bounds).
    #[serde(default)]
    pub maximized: bool,
}

/// A rectangle on a display, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl WindowState {
    /// Whether the numbers describe a usable window (finite, not tiny, not absurdly large).
    pub fn is_sane(&self) -> bool {
        let finite = [self.x, self.y, self.width, self.height]
            .iter()
            .all(|v| v.is_finite());
        finite
            && self.width >= MIN_WINDOW_SIZE.0
            && self.height >= MIN_WINDOW_SIZE.1
            && self.width <= 20_000.0
            && self.height <= 20_000.0
            && self.x.abs() <= 100_000.0
            && self.y.abs() <= 100_000.0
    }

    /// Whether enough of the window (its title bar area) is on one of the displays that the user
    /// can grab it. Protects against a window restored onto a monitor that is no longer there.
    pub fn is_reachable(&self, displays: &[DisplayRect]) -> bool {
        const GRAB_WIDTH: f32 = 100.0;
        const GRAB_HEIGHT: f32 = 40.0;
        displays.iter().any(|d| {
            let overlap_w = (self.x + self.width).min(d.x + d.width) - self.x.max(d.x);
            let overlap_h = (self.y + GRAB_HEIGHT).min(d.y + d.height) - self.y.max(d.y);
            overlap_w >= GRAB_WIDTH && overlap_h >= GRAB_HEIGHT.min(d.height)
        })
    }
}

/// The saved state of one tool window.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ToolWindowState {
    /// Whether the tool window is shown.
    pub visible: bool,
    /// The width (left/right) or height (bottom) in logical pixels; `None` means the default.
    pub size: Option<f32>,
}

/// Which parts of the window layout are visible and how large the tool windows are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutState {
    /// Tool windows by id (`Project`, `Terminal`, ...). Ids that are not listed use the defaults
    /// of the tool window.
    pub tool_windows: BTreeMap<String, ToolWindowState>,
    /// The status bar.
    pub status_bar: bool,
}

impl Default for LayoutState {
    fn default() -> LayoutState {
        LayoutState {
            tool_windows: BTreeMap::new(),
            status_bar: true,
        }
    }
}

/// An entry of the recent projects list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProject {
    /// The project directory.
    pub path: String,
    /// When the project was last opened (seconds since the Unix epoch).
    pub last_opened: u64,
}

/// The default size above which a file gets no syntax tree (2.5 MB, PhpStorm's file size limit for
/// code insight).
pub const DEFAULT_HIGHLIGHT_LIMIT_BYTES: u64 = 2_500_000;

/// Editor settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    /// Files larger than this many bytes are shown without syntax highlighting.
    pub highlight_limit_bytes: u64,
    /// Save modified files when the window loses the focus (PhpStorm's default).
    pub save_on_frame_deactivation: bool,
    /// Size of the editor font in pixels.
    pub font_size: u8,
    /// Distance of the lines in percent of the normal one.
    pub line_spacing_percent: u16,
    /// Break long lines instead of scrolling sideways.
    pub soft_wrap: bool,
    /// Draw font ligatures.
    pub ligatures: bool,
    /// Mark spaces and tabs.
    pub show_whitespaces: bool,
    /// Draw indent guides.
    pub show_indent_guides: bool,
    /// Show line numbers.
    pub show_line_numbers: bool,
    /// The column of the right margin line; 0 draws none.
    pub right_margin: u16,
}

impl Default for EditorSettings {
    fn default() -> EditorSettings {
        EditorSettings {
            highlight_limit_bytes: DEFAULT_HIGHLIGHT_LIMIT_BYTES,
            save_on_frame_deactivation: true,
            font_size: 13,
            line_spacing_percent: 100,
            soft_wrap: false,
            ligatures: false,
            show_whitespaces: false,
            show_indent_guides: true,
            show_line_numbers: true,
            right_margin: 120,
        }
    }
}

/// A bookmarked line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    /// The file.
    pub path: String,
    /// The line, from 0.
    pub line: usize,
    /// The digit or letter to jump to it with.
    #[serde(default)]
    pub mnemonic: Option<char>,
}

/// A line breakpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breakpoint {
    /// The file.
    pub path: String,
    /// The line, from 0.
    pub line: usize,
}

/// A directory (or file) of the server and the project directory (or file) it is the same as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathMapping {
    /// The path on the server, with `/`.
    pub server: String,
    /// The path in the project.
    pub local: String,
}

/// A data source of the Database tool window. The password is not here: it is in the system
/// keychain, under `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedDataSource {
    /// Tells the data source apart; it names the password in the keychain.
    pub id: String,
    /// The name in the tree.
    pub name: String,
    /// The kind of database (`mariadb`, `mysql` or `sqlite`).
    pub kind: String,
    /// The host of a server.
    pub host: String,
    /// The port of a server.
    pub port: u16,
    /// The user of a server.
    pub user: String,
    /// The database of a server, or the path of an SQLite file.
    pub database: String,
    /// The WSL distribution the server runs in (a data source of a project in WSL).
    #[serde(default)]
    pub wsl_distribution: Option<String>,
    /// `All schemas` of the `Schemas` tab.
    #[serde(default)]
    pub schemas_all: bool,
    /// `Default schema` of the `Schemas` tab (on unless saved otherwise).
    #[serde(default = "schemas_default_on")]
    pub schemas_default: bool,
    /// The schemas chosen by name.
    #[serde(default)]
    pub schemas: Vec<String>,
    /// How much the tree reads of a data source: 1 names, 2 columns, 3 everything.
    #[serde(default = "introspection_everything")]
    pub introspection_level: u8,
}

fn introspection_everything() -> u8 {
    3
}

fn schemas_default_on() -> bool {
    true
}

/// An environment variable of a run configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentVariable {
    /// The name.
    pub name: String,
    /// The value.
    pub value: String,
}

/// The type of a run configuration (`Run | Edit Configurations...`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunKind {
    /// `PHP Script`.
    #[default]
    Script,
    /// `PHPUnit`: tests run by `vendor/bin/phpunit`.
    PhpUnit,
    /// `Pest`: tests run by `vendor/bin/pest`.
    Pest,
}

/// A way to run a PHP script or tests (`Run | Edit Configurations...`, types `PHP Script`,
/// `PHPUnit` and `Pest`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RunConfiguration {
    /// The name shown in the Run window and in the list of configurations.
    pub name: String,
    /// What kind of configuration it is; one from before the types is a `PHP Script`.
    #[serde(skip_serializing_if = "is_script")]
    pub kind: RunKind,
    /// The script, absolute or relative to the working folder; empty to run the arguments alone
    /// (`-r 'echo 1;'`). For the test types the folder or file of the tests; empty runs all of
    /// them.
    pub script: String,
    /// The arguments for the script, separated by spaces (quotes keep spaces together). For the
    /// test types the options of the runner.
    pub arguments: String,
    /// The folder the script runs in; empty for the project folder.
    pub working_directory: String,
    /// Variables added to the environment of the script.
    pub environment: Vec<EnvironmentVariable>,
    /// The test types: a `--filter` for the tests to run.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub filter: String,
    /// The test types: the configuration file of the runner (`--configuration`); empty lets the
    /// runner find `phpunit.xml`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub config_file: String,
}

fn is_script(kind: &RunKind) -> bool {
    *kind == RunKind::Script
}

/// The run configurations of one project and the one that `Run` starts.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RunConfigurations {
    /// The configurations, in the order they were made.
    pub configurations: Vec<RunConfiguration>,
    /// The name of the one that `Run` (`Shift+F10`) starts.
    pub selected: Option<String>,
}

/// How code is indented. The defaults follow PSR-12.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CodeStyleSettings {
    /// Columns a tab character takes.
    pub tab_size: u8,
    /// Columns of one indentation level.
    pub indent_size: u8,
    /// Indent with tab characters instead of spaces.
    pub use_tab_character: bool,
}

impl Default for CodeStyleSettings {
    fn default() -> CodeStyleSettings {
        CodeStyleSettings {
            tab_size: 4,
            indent_size: 4,
            use_tab_character: false,
        }
    }
}

/// The Terminal tool window (`Settings | Tools | Terminal`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalSettings {
    /// The program to run; `None` means the shell of the system.
    pub shell_path: Option<String>,
}

/// The `Behavior` options of the Project view (`⋮ | Behavior`). All four are off by default, as in
/// the IntelliJ IDEs (PyCharm's menu shows them unchecked; PhpStorm 2026.3 stores only
/// `autoscrollToSource` and `autoscrollFromSource`, as `true`, because it stores what differs from
/// the default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectViewSettings {
    /// `Enable Preview Tab`: a file opened by a single click replaces the preview tab, until it is
    /// edited or the tab is kept.
    pub preview_tab: bool,
    /// `Open Files with Single Click`.
    pub open_files_with_single_click: bool,
    /// `Open Directories with Single Click`.
    pub open_directories_with_single_click: bool,
    /// `Always Select Opened File`: the Project view selects the file of the active tab.
    pub always_select_opened_file: bool,
    /// `Sort By`: the order of the entries of a folder.
    pub sort_by: ProjectSort,
    /// `Sort By | Folders Always on Top`.
    pub folders_always_on_top: bool,
    /// `Appearance | File Details`: size and date after the name of an entry.
    pub show_file_details: bool,
}

impl Default for ProjectViewSettings {
    fn default() -> ProjectViewSettings {
        ProjectViewSettings {
            preview_tab: false,
            open_files_with_single_click: false,
            open_directories_with_single_click: false,
            always_select_opened_file: false,
            sort_by: ProjectSort::Name,
            folders_always_on_top: true,
            show_file_details: false,
        }
    }
}

/// `Sort By` of the Project view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSort {
    /// By name.
    #[default]
    Name,
    /// By file type, then by name.
    Type,
    /// The most recently changed first.
    ModifiedNewestFirst,
    /// The longest unchanged first.
    ModifiedOldestFirst,
}

/// Git (`Settings | Version Control | Git`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GitSettings {
    /// `Path to Git executable` on the system PHPR runs on; `None` means `git` from the `PATH`.
    pub path: Option<String>,
    /// The same per WSL distribution.
    pub wsl_paths: BTreeMap<String, String>,
    /// The same per project, by the key of the project (`phpr_project::project_key`); it comes
    /// before the other two.
    pub projects: BTreeMap<String, String>,
}

/// The smallest and the largest width of the tree of branches in the Git log, in logical pixels.
pub const GIT_LOG_TREE_WIDTHS: (f32, f32) = (120.0, 600.0);

/// The smallest and the largest share of the width that the details of the Git log take.
pub const GIT_LOG_DETAILS_SHARES: (f32, f32) = (0.2, 0.8);

/// The sizes of the `Log` tab of the Git tool window.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitLogSettings {
    /// Whether the tree of branches and tags is shown.
    pub tree_visible: bool,
    /// The width of the tree, in logical pixels.
    pub tree_width: f32,
    /// The share of the width beside the tree that the details of the commit take.
    pub details_share: f32,
}

impl Default for GitLogSettings {
    fn default() -> GitLogSettings {
        GitLogSettings {
            tree_visible: true,
            tree_width: 230.0,
            details_share: 0.5,
        }
    }
}

impl GitLogSettings {
    /// Brings the sizes into their ranges.
    fn sanitize(&mut self) {
        let (min, max) = GIT_LOG_TREE_WIDTHS;
        self.tree_width = self.tree_width.clamp(min, max);
        let (min, max) = GIT_LOG_DETAILS_SHARES;
        self.details_share = self.details_share.clamp(min, max);
    }
}

/// A file open in an editor group, as it is restored.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTab {
    /// The file.
    pub path: String,
    /// The tab is pinned.
    pub pinned: bool,
    /// The line of the caret, from 0.
    pub line: usize,
    /// The column of the caret in chars, from 0.
    pub column: usize,
    /// How far the editor is scrolled, in pixels.
    pub scroll: f32,
}

/// The tabs of one editor group.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedGroup {
    /// The tabs from left to right.
    pub tabs: Vec<SavedTab>,
    /// The index of the active tab.
    pub active: usize,
}

/// How the editor groups are arranged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedLayout {
    /// One group, by its index in [`SavedEditors::groups`].
    Group {
        /// The index.
        index: usize,
    },
    /// Two parts, side by side (`vertical`) or one above the other.
    Split {
        /// The parts are side by side.
        vertical: bool,
        /// The left or upper part.
        first: Box<SavedLayout>,
        /// The right or lower part.
        second: Box<SavedLayout>,
    },
}

impl Default for SavedLayout {
    fn default() -> Self {
        SavedLayout::Group { index: 0 }
    }
}

/// The open tabs of a project and how its editor groups are arranged.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedEditors {
    /// The groups, left to right and top to bottom.
    pub groups: Vec<SavedGroup>,
    /// How they are arranged.
    pub layout: SavedLayout,
    /// The index of the group that had the focus.
    pub active_group: usize,
}

/// PHP (`Settings | PHP`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PhpSettings {
    /// `CLI Interpreter` on the system PHPR runs on; `None` means `php` from the `PATH`.
    pub path: Option<String>,
    /// The same per WSL distribution; without one `php` is what the login shell of the
    /// distribution finds (ADR 0003).
    pub wsl_paths: BTreeMap<String, String>,
    /// The same per project, by the key of the project (`phpr_project::project_key`); it comes
    /// before the other two.
    pub projects: BTreeMap<String, String>,
    /// The named interpreters of `Settings | PHP | CLI Interpreter | ...` (#467).
    pub interpreters: Vec<PhpInterpreterEntry>,
    /// The interpreter a project chose, by the key of the project and the name of the interpreter.
    /// A project without an entry uses the paths above (`Project Default`). Choosing writes the
    /// container to `Settings::docker` or the path to `projects`, which is what Run, tests and
    /// Debug read.
    pub chosen: BTreeMap<String, String>,
}

/// A named PHP interpreter of the `CLI Interpreters` dialog (#467).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhpInterpreterEntry {
    /// The name in the list; unique among the interpreters that one project can see.
    pub name: String,
    /// `Visible only for this project`: the key of that project; `None` for all projects.
    #[serde(default)]
    pub project: Option<String>,
    /// Where PHP runs.
    pub kind: PhpInterpreterKind,
}

/// Where the PHP of a [`PhpInterpreterEntry`] runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum PhpInterpreterKind {
    /// A `php` on the system of the project; an empty path means `php` as it is found.
    Local {
        /// The executable.
        #[serde(default)]
        path: String,
    },
    /// A Compose service, a container or an image (PhpStorm's `Docker Compose` and `Docker`).
    Docker {
        /// What `name` is.
        kind: DockerKind,
        /// The service, container or image.
        name: String,
        /// Compose files, environment and the PHP in the container.
        #[serde(flatten)]
        options: DockerOptions,
    },
}

/// How a command goes into a Compose service (`Lifecycle` of PhpStorm's Docker Compose interpreter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lifecycle {
    /// `docker compose exec` if the service runs, else a new container.
    #[default]
    Automatic,
    /// Always a new container (`docker compose run --rm`).
    Run,
    /// Always the container that runs (`docker compose exec`).
    Exec,
}

impl Lifecycle {
    fn is_automatic(&self) -> bool {
        *self == Lifecycle::Automatic
    }
}

/// How PHP is started in a container besides which one: the fields of `Configure Remote PHP
/// Interpreter` after the service, container or image (#478).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DockerOptions {
    /// The Compose files of a service (`docker compose -f ...`), relative to the project folder
    /// or absolute; none means the files Compose finds itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config_files: Vec<String>,
    /// Variables that every command in the container gets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub environment: Vec<EnvironmentVariable>,
    /// The PHP in the container; empty means `php`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub php_path: String,
    /// For a Compose service: `exec` in the container that runs or a new one (#494).
    #[serde(default, skip_serializing_if = "Lifecycle::is_automatic")]
    pub lifecycle: Lifecycle,
}

/// Which kind of thing runs the tools of a Docker project (ADR 0010).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DockerKind {
    /// A service of the Compose file in the project folder.
    Service,
    /// A container by name or id.
    Container,
    /// An image, started per command with the project folder mounted.
    Image,
}

/// The container that runs the tools (PHP, Composer, PHPUnit) of a project. The project folder
/// stays on this system; only commands run in the container (ADR 0010).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DockerTarget {
    /// What `name` is.
    pub kind: DockerKind,
    /// The service, container or image.
    pub name: String,
    /// The folder of the project inside the container; empty until the mount is known.
    #[serde(default)]
    pub workdir: String,
    /// Compose files, environment and the PHP in the container (#478).
    #[serde(flatten)]
    pub options: DockerOptions,
}

/// The language server that provides PHP intelligence (ADR 0002).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// The bundled `phpantom_lsp`.
    #[default]
    Phpantom,
    /// A server started from [`IntelligenceSettings::command`].
    Custom,
}

/// Settings of the language intelligence.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IntelligenceSettings {
    /// Which backend to start.
    pub backend: Backend,
    /// Program and arguments of a custom backend (speaking LSP over stdio).
    pub command: Vec<String>,
    /// Program and arguments of the server for JavaScript, TypeScript and TSX files (speaking
    /// LSP over stdio). Empty: no server for these files. It runs project code, so it is
    /// started only in trusted projects (ADR 0006).
    pub typescript_command: Vec<String>,
}

/// The last choices of the `Export Data` dialog for a data source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedExport {
    /// The format: `csv`, `tsv`, `json` or `sql` (the extension of its files).
    pub format: String,
    /// SQL: `INSERT` statements.
    pub sql_inserts: bool,
    /// SQL: the `CREATE TABLE` statement.
    pub sql_create_table: bool,
    /// SQL: `DROP TABLE IF EXISTS` before it.
    pub sql_drop_table: bool,
    /// SQL: the columns are named in the `INSERT`.
    pub sql_column_list: bool,
    /// SQL: one `INSERT` for many rows.
    pub sql_multi_row: bool,
    /// SQL: the table name carries its schema.
    pub sql_qualified_name: bool,
    /// JSON: rows are arrays instead of objects.
    pub json_rows_as_arrays: bool,
    /// JSON: numbers and booleans are written as such.
    pub json_typed_values: bool,
    /// JSON: one row per line.
    pub json_pretty: bool,
}

impl Default for SavedExport {
    fn default() -> SavedExport {
        SavedExport {
            format: "csv".to_owned(),
            sql_inserts: true,
            sql_create_table: false,
            sql_drop_table: false,
            sql_column_list: true,
            sql_multi_row: false,
            sql_qualified_name: false,
            json_rows_as_arrays: false,
            json_typed_values: true,
            json_pretty: true,
        }
    }
}

/// All persisted user settings. Unknown fields are ignored and missing fields fall back to their
/// defaults, so older and slightly newer files stay readable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The settings format version.
    pub version: u32,
    /// The selected theme (`darcula` or `light`); `None` means the default.
    pub theme: Option<String>,
    /// The last window position and size.
    pub window: Option<WindowState>,
    /// Visibility of tool windows and bars.
    pub layout: LayoutState,
    /// Editor behavior.
    pub editor: EditorSettings,
    /// Indentation.
    pub code_style: CodeStyleSettings,
    /// Language intelligence.
    pub intelligence: IntelligenceSettings,
    /// The Terminal tool window.
    pub terminal: TerminalSettings,
    /// The Project view.
    pub project_view: ProjectViewSettings,
    /// Git.
    pub git: GitSettings,
    /// The `Log` tab of the Git tool window.
    pub git_log: GitLogSettings,
    /// PHP.
    pub php: PhpSettings,
    /// The container of the projects that run their tools in Docker, by the key of the project
    /// (`phpr_project::project_key`). Not in a file of the project: a repository must not choose
    /// what PHPR starts.
    pub docker: BTreeMap<String, DockerTarget>,
    /// The quality tools (PHPStan, PHP_CodeSniffer) per project, by the key of the project. Not
    /// in a file of the project: a repository must not choose what PHPR starts.
    pub quality_tools: BTreeMap<String, QualityTools>,
    /// Composer per project, by the key of the project. Not in a file of the project: a
    /// repository must not choose what PHPR starts.
    pub composer: BTreeMap<String, ComposerSettings>,
    /// Folders whose projects may run git; their subfolders included.
    pub trusted_projects: Vec<String>,
    /// The folded header lines per file.
    pub folds: BTreeMap<String, Vec<usize>>,
    /// The open tabs and editor groups per project (by `phpr_project::project_key`).
    pub editors: BTreeMap<String, SavedEditors>,
    /// Bookmarks of all projects.
    pub bookmarks: Vec<Bookmark>,
    /// Line breakpoints of all projects.
    pub breakpoints: Vec<Breakpoint>,
    /// The watched expressions of the debugger, per project folder.
    pub watches: BTreeMap<String, Vec<String>>,
    /// The branches marked as favorite in the branch popup, per project folder.
    pub favorite_branches: BTreeMap<String, Vec<String>>,
    /// The path mappings of the debugger, per project folder.
    pub path_mappings: BTreeMap<String, Vec<PathMapping>>,
    /// The run configurations, per project folder. They are the user's: a project cannot choose
    /// what PHPR starts.
    pub run_configurations: BTreeMap<String, RunConfigurations>,
    /// The data sources of the Database tool window, by the key of the project. Not in a file of
    /// the project: a repository must not choose where PHPR connects.
    pub data_sources: BTreeMap<String, Vec<SavedDataSource>>,
    /// The statements run in the SQL console of a data source (by its id), newest first.
    pub query_history: BTreeMap<String, Vec<String>>,
    /// The last choices of the `Export Data` dialog per data source (by its id).
    pub export_options: BTreeMap<String, SavedExport>,
    /// Recently opened projects, newest first.
    pub recent_projects: Vec<RecentProject>,
    /// The last project was closed (`File | Close Project`): the next start shows the Welcome
    /// screen instead of reopening it.
    pub project_closed: bool,
    /// Reopen the last project at start (PhpStorm: `Reopen projects on startup`).
    pub reopen_last_project: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            version: CURRENT_VERSION,
            theme: None,
            window: None,
            layout: LayoutState::default(),
            editor: EditorSettings::default(),
            code_style: CodeStyleSettings::default(),
            intelligence: IntelligenceSettings::default(),
            terminal: TerminalSettings::default(),
            project_view: ProjectViewSettings::default(),
            git: GitSettings::default(),
            git_log: GitLogSettings::default(),
            php: PhpSettings::default(),
            docker: BTreeMap::new(),
            quality_tools: BTreeMap::new(),
            composer: BTreeMap::new(),
            trusted_projects: Vec::new(),
            folds: BTreeMap::new(),
            editors: BTreeMap::new(),
            bookmarks: Vec::new(),
            breakpoints: Vec::new(),
            watches: BTreeMap::new(),
            favorite_branches: BTreeMap::new(),
            path_mappings: BTreeMap::new(),
            run_configurations: BTreeMap::new(),
            data_sources: BTreeMap::new(),
            query_history: BTreeMap::new(),
            export_options: BTreeMap::new(),
            recent_projects: Vec::new(),
            project_closed: false,
            reopen_last_project: true,
        }
    }
}

impl Settings {
    /// Records that `path` was opened at `now` (seconds since the epoch): moves it to the top,
    /// removing an older entry for the same path, and trims the list.
    pub fn add_recent_project(&mut self, path: &str, now: u64) {
        self.recent_projects.retain(|p| p.path != path);
        self.recent_projects.insert(
            0,
            RecentProject {
                path: path.to_owned(),
                last_opened: now,
            },
        );
        self.recent_projects.truncate(MAX_RECENT_PROJECTS);
    }

    /// Removes a project from the list (e.g. when its directory no longer exists). Returns whether
    /// it was present.
    pub fn remove_recent_project(&mut self, path: &str) -> bool {
        let before = self.recent_projects.len();
        self.recent_projects.retain(|p| p.path != path);
        self.recent_projects.len() != before
    }

    /// Empties the list of recent projects.
    pub fn clear_recent_projects(&mut self) {
        self.recent_projects.clear();
    }

    /// The recent projects, newest first.
    pub fn recent_projects(&self) -> &[RecentProject] {
        &self.recent_projects
    }

    /// Corrects values that cannot be right (a corrupt window rectangle, an over-long recent
    /// list, sizes out of range) so that they never reach the UI.
    pub fn sanitize(&mut self) {
        if self.window.is_some_and(|w| !w.is_sane()) {
            self.window = None;
        }
        self.git_log.sanitize();
        self.recent_projects.truncate(MAX_RECENT_PROJECTS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(x: f32, y: f32, width: f32, height: f32) -> WindowState {
        WindowState {
            x,
            y,
            width,
            height,
            maximized: false,
        }
    }

    #[test]
    fn favorite_branches_round_trip_and_older_files_have_none() {
        let mut settings = Settings::default();
        settings
            .favorite_branches
            .insert("/p".to_owned(), vec!["main".to_owned()]);
        let json = serde_json::to_string(&settings).expect("serialize");
        let back: Settings = serde_json::from_str(&json).expect("parse");
        assert_eq!(back.favorite_branches, settings.favorite_branches);
        let older: Settings = serde_json::from_str(r#"{"version":1}"#).expect("parse");
        assert!(older.favorite_branches.is_empty());
    }

    #[test]
    fn run_configurations_round_trip_and_older_files_have_none() {
        let mut settings = Settings::default();
        settings.run_configurations.insert(
            "/p".to_owned(),
            RunConfigurations {
                configurations: vec![RunConfiguration {
                    name: "a.php".to_owned(),
                    script: "a.php".to_owned(),
                    arguments: "--x 'a b'".to_owned(),
                    working_directory: String::new(),
                    environment: vec![EnvironmentVariable {
                        name: "APP_ENV".to_owned(),
                        value: "dev".to_owned(),
                    }],
                    ..Default::default()
                }],
                selected: Some("a.php".to_owned()),
            },
        );
        let json = serde_json::to_string(&settings).expect("serialize");
        let back: Settings = serde_json::from_str(&json).expect("parse");
        assert_eq!(back.run_configurations, settings.run_configurations);
        let older: Settings = serde_json::from_str(r#"{"version":1}"#).expect("parse");
        assert!(older.run_configurations.is_empty());
        // A configuration with only a name is readable.
        let partial: RunConfiguration = serde_json::from_str(r#"{"name":"x"}"#).expect("parse");
        assert_eq!(partial.script, "");
    }

    #[test]
    fn editor_settings_default_to_the_phpstorm_limit() {
        let settings: Settings = serde_json::from_str(r#"{"version":1}"#).expect("parse");
        assert_eq!(settings.editor.highlight_limit_bytes, 2_500_000);
        let custom: Settings =
            serde_json::from_str(r#"{"editor":{"highlight_limit_bytes":1000}}"#).expect("parse");
        assert_eq!(custom.editor.highlight_limit_bytes, 1000);
    }

    #[test]
    fn recent_projects_are_newest_first_without_duplicates() {
        let mut settings = Settings::default();
        settings.add_recent_project("/a", 1);
        settings.add_recent_project("/b", 2);
        settings.add_recent_project("/a", 3);
        let paths: Vec<&str> = settings
            .recent_projects()
            .iter()
            .map(|p| p.path.as_str())
            .collect();
        assert_eq!(paths, ["/a", "/b"]);
        assert_eq!(settings.recent_projects()[0].last_opened, 3);
    }

    #[test]
    fn recent_projects_can_be_cleared_and_startup_reopens_by_default() {
        let mut settings = Settings::default();
        assert!(settings.reopen_last_project);
        settings.add_recent_project("/a", 1);
        settings.clear_recent_projects();
        assert!(settings.recent_projects().is_empty());
    }

    #[test]
    fn recent_projects_are_capped_and_removable() {
        let mut settings = Settings::default();
        for i in 0..(MAX_RECENT_PROJECTS + 10) {
            settings.add_recent_project(&format!("/p{i}"), i as u64);
        }
        assert_eq!(settings.recent_projects().len(), MAX_RECENT_PROJECTS);
        assert_eq!(
            settings.recent_projects()[0].path,
            format!("/p{}", MAX_RECENT_PROJECTS + 9)
        );
        assert!(settings.remove_recent_project("/p59"));
        assert!(!settings.remove_recent_project("/p59"));
    }

    #[test]
    fn sane_windows() {
        assert!(window(0.0, 0.0, 1280.0, 800.0).is_sane());
        assert!(window(-1920.0, 40.0, 1280.0, 800.0).is_sane());
        assert!(!window(0.0, 0.0, 10.0, 10.0).is_sane());
        assert!(!window(f32::NAN, 0.0, 800.0, 600.0).is_sane());
        assert!(!window(0.0, 0.0, f32::INFINITY, 600.0).is_sane());
        assert!(!window(1e9, 0.0, 800.0, 600.0).is_sane());
    }

    #[test]
    fn sanitize_drops_corrupt_window() {
        let mut settings = Settings {
            window: Some(window(0.0, 0.0, 1.0, 1.0)),
            ..Settings::default()
        };
        settings.sanitize();
        assert_eq!(settings.window, None);
    }

    #[test]
    fn reachability_follows_the_displays() {
        let main = DisplayRect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        };
        let second = DisplayRect {
            x: 1920.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        };
        let on_second = window(2000.0, 100.0, 1000.0, 700.0);
        assert!(on_second.is_reachable(&[main, second]));
        assert!(
            !on_second.is_reachable(&[main]),
            "second monitor was unplugged"
        );
        assert!(
            window(1800.0, 100.0, 1000.0, 700.0).is_reachable(&[main]),
            "120 px still on screen"
        );
        assert!(
            !window(1900.0, 100.0, 1000.0, 700.0).is_reachable(&[main]),
            "only 20 px visible"
        );
        assert!(
            !window(0.0, 2000.0, 1000.0, 700.0).is_reachable(&[main]),
            "below the screen"
        );
        assert!(!window(0.0, 0.0, 1000.0, 700.0).is_reachable(&[]));
    }

    #[test]
    fn the_php_interpreter_is_looked_for_unless_a_path_is_set() {
        let settings = Settings::default();
        assert_eq!(settings.php.path, None);
        assert!(settings.php.wsl_paths.is_empty());
        let settings: Settings = serde_json::from_str(
            r#"{"php":{"path":"C:\\php\\php.exe","wsl_paths":{"Ubuntu":"/opt/php/bin/php"}}}"#,
        )
        .unwrap();
        assert_eq!(settings.php.path.as_deref(), Some(r"C:\php\php.exe"));
        assert_eq!(
            settings.php.wsl_paths.get("Ubuntu").map(String::as_str),
            Some("/opt/php/bin/php")
        );
        // A file without the section, as every settings file before it, still reads.
        let old: Settings = serde_json::from_str(r#"{"git":{"path":"git"}}"#).unwrap();
        assert_eq!(old.php, PhpSettings::default());
    }

    #[test]
    fn the_open_tabs_of_a_project_are_saved_and_an_old_file_still_reads() {
        let mut settings = Settings::default();
        assert!(settings.editors.is_empty());
        let editors = SavedEditors {
            groups: vec![
                SavedGroup {
                    tabs: vec![SavedTab {
                        path: "/p/a.php".to_owned(),
                        pinned: true,
                        line: 4,
                        column: 2,
                        scroll: 120.5,
                    }],
                    active: 0,
                },
                SavedGroup::default(),
            ],
            layout: SavedLayout::Split {
                vertical: false,
                first: Box::new(SavedLayout::Group { index: 0 }),
                second: Box::new(SavedLayout::Group { index: 1 }),
            },
            active_group: 1,
        };
        settings.editors.insert("c:/p".to_owned(), editors.clone());
        let json = serde_json::to_string(&settings).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.editors.get("c:/p"), Some(&editors));
        // Missing fields have defaults, and a file from before has no tabs.
        let partial: SavedEditors =
            serde_json::from_str(r#"{"groups":[{"tabs":[{"path":"/a"}]}]}"#).unwrap();
        assert_eq!(partial.groups[0].tabs[0].line, 0);
        assert_eq!(partial.layout, SavedLayout::Group { index: 0 });
        let old: Settings = serde_json::from_str(r#"{"git":{"path":"git"}}"#).unwrap();
        assert!(old.editors.is_empty());
    }

    #[test]
    fn the_paths_of_git_and_php_can_be_set_per_project() {
        let mut settings = Settings::default();
        assert!(settings.git.projects.is_empty() && settings.php.projects.is_empty());
        settings.php.projects.insert(
            "//wsl.localhost/ubuntu/home/me/erp".to_owned(),
            "/nix/php".to_owned(),
        );
        settings
            .git
            .projects
            .insert("c:/work/app".to_owned(), r"D:\git\git.exe".to_owned());
        let json = serde_json::to_string(&settings).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.php.projects, settings.php.projects);
        assert_eq!(back.git.projects, settings.git.projects);
        // A file from before, without the entries, still reads.
        let old: Settings = serde_json::from_str(r#"{"php":{"path":"php8"}}"#).unwrap();
        assert!(old.php.projects.is_empty() && old.git.projects.is_empty());
    }

    #[test]
    fn named_interpreters_and_the_choice_of_a_project_are_kept() {
        let older: Settings = serde_json::from_str(r#"{"php":{"path":"php8"}}"#).unwrap();
        assert!(older.php.interpreters.is_empty() && older.php.chosen.is_empty());
        let mut settings = Settings::default();
        settings.php.interpreters = vec![
            PhpInterpreterEntry {
                name: "Docker Compose: web".to_owned(),
                project: Some("c:/work/shop".to_owned()),
                kind: PhpInterpreterKind::Docker {
                    kind: DockerKind::Service,
                    name: "web".to_owned(),
                    options: DockerOptions {
                        config_files: vec!["docker-compose.yml".to_owned(), "dev.yml".to_owned()],
                        environment: vec![EnvironmentVariable {
                            name: "XDEBUG_MODE".to_owned(),
                            value: "debug".to_owned(),
                        }],
                        php_path: "/usr/local/bin/php8.3".to_owned(),
                        lifecycle: Lifecycle::Run,
                    },
                },
            },
            PhpInterpreterEntry {
                name: "PHP 8.4".to_owned(),
                project: None,
                kind: PhpInterpreterKind::Local {
                    path: "/usr/bin/php8.4".to_owned(),
                },
            },
        ];
        settings
            .php
            .chosen
            .insert("c:/work/shop".to_owned(), "Docker Compose: web".to_owned());
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains(r#""type":"docker""#), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.php, settings.php);
    }

    #[test]
    fn run_configurations_of_the_test_types_are_kept_and_old_ones_are_scripts() {
        let old: Settings = serde_json::from_str(
            r#"{"run_configurations":{"/p":{"configurations":[{"name":"a","script":"a.php"}]}}}"#,
        )
        .unwrap();
        let old = &old.run_configurations["/p"].configurations[0];
        assert_eq!(old.kind, RunKind::Script);
        assert!(old.filter.is_empty() && old.config_file.is_empty());
        let config = RunConfiguration {
            name: "Cart".to_owned(),
            kind: RunKind::Pest,
            script: "tests/Feature".to_owned(),
            filter: "it adds".to_owned(),
            config_file: "phpunit.ci.xml".to_owned(),
            ..RunConfiguration::default()
        };
        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains(r#""kind":"pest""#), "{json}");
        let back: RunConfiguration = serde_json::from_str(&json).unwrap();
        assert_eq!(back, config);
        // A script writes none of the new fields.
        let script = serde_json::to_string(&RunConfiguration::default()).unwrap();
        assert!(
            !script.contains("kind") && !script.contains("filter"),
            "{script}"
        );
    }

    #[test]
    fn docker_targets_are_kept_per_project() {
        let older: Settings = serde_json::from_str(r#"{"version":1}"#).unwrap();
        assert!(older.docker.is_empty());
        let mut settings = Settings::default();
        settings.docker.insert(
            "c:/work/shop".to_owned(),
            DockerTarget {
                kind: DockerKind::Service,
                name: "php".to_owned(),
                workdir: "/app".to_owned(),
                options: DockerOptions::default(),
            },
        );
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains(r#""kind":"service""#), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.docker, settings.docker);
        let no_workdir: Settings =
            serde_json::from_str(r#"{"docker":{"/p":{"kind":"image","name":"php:8.3-cli"}}}"#)
                .unwrap();
        assert_eq!(no_workdir.docker["/p"].workdir, "");
        // The options are not written when there are none, and a file without them still reads.
        assert!(
            !json.contains("config_files")
                && !json.contains("php_path")
                && !json.contains("lifecycle"),
            "{json}"
        );
        assert_eq!(no_workdir.docker["/p"].options, DockerOptions::default());
    }

    #[test]
    fn the_project_view_options_have_the_defaults_of_phpstorm() {
        let options = Settings::default().project_view;
        assert!(!options.preview_tab);
        assert!(!options.open_files_with_single_click);
        assert!(!options.open_directories_with_single_click);
        assert!(!options.always_select_opened_file);
        // Sorted by name with the folders on top, and no file details.
        assert_eq!(options.sort_by, ProjectSort::Name);
        assert!(options.folders_always_on_top);
        assert!(!options.show_file_details);
        // One option set in the file keeps the others at their defaults.
        let settings: Settings =
            serde_json::from_str(r#"{"project_view":{"open_files_with_single_click":true}}"#)
                .expect("parse");
        assert!(settings.project_view.open_files_with_single_click);
        assert!(!settings.project_view.preview_tab);
        let json = serde_json::to_string(&settings).expect("serialize");
        let back: Settings = serde_json::from_str(&json).expect("parse");
        assert_eq!(back.project_view, settings.project_view);
    }

    #[test]
    fn the_sizes_of_the_git_log_are_kept_and_an_old_file_has_the_defaults() {
        let settings = Settings {
            git_log: GitLogSettings {
                tree_visible: false,
                tree_width: 310.0,
                details_share: 0.35,
            },
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).expect("serialize");
        let back: Settings = serde_json::from_str(&json).expect("parse");
        assert_eq!(back.git_log, settings.git_log);
        let old: Settings = serde_json::from_str(r#"{"git":{"path":"git"}}"#).expect("parse");
        assert_eq!(old.git_log, GitLogSettings::default());
        let partial: Settings =
            serde_json::from_str(r#"{"git_log":{"tree_width":300}}"#).expect("parse");
        assert_eq!(partial.git_log.tree_width, 300.0);
        assert!(partial.git_log.tree_visible && partial.git_log.details_share == 0.5);
    }

    #[test]
    fn sizes_of_the_git_log_out_of_range_are_clamped() {
        let sizes = |json: &str| {
            let mut settings: Settings = serde_json::from_str(json).expect("parse");
            settings.sanitize();
            (settings.git_log.tree_width, settings.git_log.details_share)
        };
        assert_eq!(
            sizes(r#"{"git_log":{"tree_width":-5,"details_share":0}}"#),
            (120.0, 0.2)
        );
        assert_eq!(
            sizes(r#"{"git_log":{"tree_width":1e300,"details_share":7}}"#),
            (600.0, 0.8)
        );
    }

    #[test]
    fn the_export_choices_are_remembered_per_data_source() {
        let mut settings = Settings::default();
        assert!(settings.export_options.is_empty());
        let saved = SavedExport {
            format: "sql".to_owned(),
            sql_create_table: true,
            ..SavedExport::default()
        };
        settings
            .export_options
            .insert("db".to_owned(), saved.clone());
        let json = serde_json::to_string(&settings).expect("serialize");
        let back: Settings = serde_json::from_str(&json).expect("parse");
        assert_eq!(back.export_options.get("db"), Some(&saved));
        // An older file without the choices, or with some of them, still reads.
        let partial: SavedExport = serde_json::from_str(r#"{"format":"json"}"#).expect("parse");
        assert!(partial.json_typed_values && partial.sql_inserts);
    }

    #[test]
    fn the_sort_order_is_written_in_words() {
        let mut settings = Settings::default();
        settings.project_view.sort_by = ProjectSort::ModifiedNewestFirst;
        let json = serde_json::to_string(&settings).expect("serialize");
        assert!(
            json.contains(r#""sort_by":"modified_newest_first""#),
            "{json}"
        );
        let back: Settings = serde_json::from_str(&json).expect("parse");
        assert_eq!(back.project_view.sort_by, ProjectSort::ModifiedNewestFirst);
    }

    #[test]
    fn data_sources_round_trip_and_old_files_have_none() {
        let mut settings = Settings::default();
        settings.data_sources.insert(
            "project".to_owned(),
            vec![SavedDataSource {
                id: "a".to_owned(),
                name: "Local".to_owned(),
                kind: "mariadb".to_owned(),
                host: "localhost".to_owned(),
                port: 3306,
                user: "root".to_owned(),
                database: String::new(),
                wsl_distribution: None,
                schemas_all: false,
                schemas_default: false,
                schemas: vec!["app_db".to_owned()],
                introspection_level: 2,
            }],
        );
        let json = serde_json::to_string(&settings).expect("serialize");
        assert!(!json.contains("password"), "{json}");
        let back: Settings = serde_json::from_str(&json).expect("parse");
        assert_eq!(back.data_sources, settings.data_sources);
        let old: Settings = serde_json::from_str(r#"{"theme":"light"}"#).expect("parse");
        assert!(old.data_sources.is_empty());
        // A data source from before the `Schemas` tab shows its default schema.
        let saved: SavedDataSource = serde_json::from_str(
            r#"{"id":"a","name":"n","kind":"mysql","host":"h","port":1,"user":"u","database":"d"}"#,
        )
        .expect("parse");
        assert!(saved.schemas_default && !saved.schemas_all && saved.schemas.is_empty());
        assert_eq!(saved.introspection_level, 3);
        assert!(old.query_history.is_empty());
    }

    #[test]
    fn missing_and_unknown_fields_are_tolerated() {
        let settings: Settings =
            serde_json::from_str(r#"{"theme":"light","future_field":42}"#).expect("parse");
        assert_eq!(settings.theme.as_deref(), Some("light"));
        assert_eq!(settings.layout, LayoutState::default());
        assert_eq!(settings.version, CURRENT_VERSION);
    }
}
