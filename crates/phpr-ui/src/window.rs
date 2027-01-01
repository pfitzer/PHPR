//! The main window: menu bar, tool window stripes, project panel, editor tabs, status bar.
//!
//! The editor area shows one
//! [`EditorView`] per open file, the Project tool window shows the file tree of the open project.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, ClipboardItem, Context, Entity, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px, rgba,
};
use phpr_keymap::{ActionId, MainMenu, MenuNavigator};
use phpr_lsp::{Location, ServerSet};
use phpr_project::{
    FileIndex, LoadedFile, Pattern, Project, SearchEvent, SearchFile, SearchHandle, SearchQuery,
    replace_in_file, start_search,
};
use phpr_settings::LayoutState;

/// How often the file index is asked whether the platform could not watch every directory.
const WATCH_LIMIT_CHECK: Duration = Duration::from_secs(3);

/// What the status bar says when it could not (on Linux: the inotify watch limit).
const WATCH_LIMIT_MESSAGE: &str = "Not every folder can be watched for changes: the limit of file watches is reached. Raise fs.inotify.max_user_watches and reopen the project";

mod branch_menu;
mod clone_dialog;
mod compare_dialog;
mod composer_bar;
mod composer_dialog;
mod context_menu;
mod create_dialog;
mod data_source_dialog;
mod ddl_dialog;
mod debugging;
mod delete_dialog;
mod detected_databases;
mod diagram;
mod export_dialog;
mod file_paste;
mod git_status;
mod git_tabs;
mod groups;
mod import_dialog;
mod intelligence;
mod intentions;
mod menu_bar;
mod merge_dialog;
mod new_element;
mod new_project_dialog;
mod paste_history;
mod places;
mod problems;
mod push_dialog;
mod quality_tools;
mod query_console;
mod quick_doc;
mod recent_menu;
mod reformat;
mod remote_dialog;
mod rename_dialog;
mod rollback_dialog;
mod run_config_dialog;
mod run_widget;
mod running;
mod structure_dialog;
mod table_editor;
mod tool_dialog;
use running::composer_command;
mod scratch;
mod search;
mod search_everywhere;
mod settings_dialog;
mod stash_dialog;
mod symbol_rename;
mod sync_dialog;
mod tab_bar;
mod terminal_tabs;
mod trust_dialog;
mod welcome;
pub(crate) use welcome::shorten_home;
mod worktree_dialog;

pub(crate) use clone_dialog::KEY_CONTEXT as CLONE_CONTEXT;
pub(crate) use composer_dialog::KEY_CONTEXT as COMPOSER_CONTEXT;
pub(crate) use data_source_dialog::KEY_CONTEXT as DATA_SOURCE_CONTEXT;
pub(crate) use git_status::{FileStatus, FileStatuses};
pub(crate) use new_project_dialog::KEY_CONTEXT as NEW_PROJECT_CONTEXT;
pub(crate) use push_dialog::KEY_CONTEXT as PUSH_CONTEXT;
pub(crate) use settings_dialog::KEY_CONTEXT as SETTINGS_CONTEXT;
pub(crate) use stash_dialog::KEY_CONTEXT as STASH_CONTEXT;
pub(crate) use trust_dialog::KEY_CONTEXT as TRUST_CONTEXT;
pub(crate) use worktree_dialog::KEY_CONTEXT as WORKTREE_CONTEXT;
#[cfg(test)]
mod ui_tests;
mod window_header;

use crate::commit_view::{CommitView, CommitViewEvent};
use crate::console_view::ConsoleView;
use crate::database_view::{DatabaseEvent, DatabaseView};
use crate::debug_view::DebugView;
use crate::diagram_view::DiagramView;
use crate::diff_view::{Blocks, DiffView, DiffViewEvent};
use crate::editor_groups::{EditorGroups, GroupId, Layout};
use crate::editor_view::{EDITOR_ACTIONS, EditorView, EditorViewEvent};
use crate::evaluate_dialog::EvaluateDialog;
use crate::find_dialog::{FindDialog, FindDialogEvent, FindMode, FindRequest};
use crate::find_view::{FindView, FindViewEvent};
use crate::icons::{SMALL_ICON_SIZE, icon};
use crate::incoming_dialog::IncomingDialog;
use crate::mappings_dialog::MappingsDialog;
use crate::metrics;
use crate::popup_list::{PopupEvent, PopupItem, PopupList};
use crate::problems_view::{ProblemsEvent, ProblemsTab, ProblemsView};
use crate::project_view::{ProjectView, ProjectViewEvent};
use crate::query_console::QueryConsole;
use crate::run_view::{RunView, RunViewEvent};
use crate::search_bar::SearchBar;
use crate::session::Session;
use crate::shortcuts::{Focus, Shortcuts};
use crate::table_view::TableView;
use crate::tabs::CloseSet;
use crate::theme::{Color, Theme, ThemeKind};
use crate::tool_window::{self, Anchor, ToolWindowViews, ToolWindows};
pub(crate) use create_dialog::NewTarget;

/// A running drag of a tool window edge.
struct ResizeDrag {
    id: String,
    anchor: Anchor,
    /// The pointer position when the drag started.
    start: (f32, f32),
    /// The size of the tool window when the drag started.
    start_size: f32,
}

/// What the window shows at start.
#[derive(Debug, Clone, Default)]
pub(crate) enum StartTarget {
    /// No project and no file.
    #[default]
    Empty,
    /// Open this directory as the project.
    Project(PathBuf),
    /// Open this file.
    File(PathBuf),
}

/// Font family of the editor and code samples.
pub const EDITOR_FONT: &str = "JetBrains Mono";

/// The main window view.
pub struct MainWindow {
    /// The header was pressed; the next motion moves the window.
    move_pending: bool,
    /// Draws the window controls although the test platform decorates on the server side.
    #[cfg(test)]
    client_decorations_for_test: bool,
    theme: Theme,
    kind: ThemeKind,
    /// The open files, one editor each.
    tabs: EditorGroups<Entity<EditorView>>,
    /// The Welcome screen: the search text and the selected row.
    welcome: welcome::WelcomeState,
    /// The scroll position of the tab bar of every editor group.
    tab_scrolls: HashMap<GroupId, ScrollHandle>,
    switcher: Option<tab_bar::Switcher>,
    /// The navigation history.
    places: crate::places::History,
    /// The open `Search Everywhere` popup.
    everywhere: Option<search_everywhere::Everywhere>,
    /// What the open popup chooses, if it is about a place.
    place_popup: Option<places::PlacePopup>,
    /// The `Find` / `Replace` bar of one editor.
    search_bar: Option<Entity<SearchBar>>,
    /// The bar was just opened and gets the focus.
    focus_search_bar: bool,
    /// Texts searched for in files, newest first.
    search_history: Vec<String>,
    /// The selected row of the open `Paste from History` chooser.
    paste_history: Option<usize>,
    /// Whether Shift was held at the last key press (`Ctrl+Shift+Tab` goes backwards).
    shift_held: bool,
    project_view: Entity<ProjectView>,
    shortcuts: Shortcuts,
    focus: FocusHandle,
    main_menu: MainMenu,
    navigator: MenuNavigator,
    /// Where the popups of the shown menu were drawn, for the side its submenus open on.
    menu_sides: std::rc::Rc<std::cell::RefCell<menu_bar::MenuSides>>,
    /// The open branch popup.
    branch_menu: Option<branch_menu::BranchMenu>,
    /// The open `Pull` dialog.
    pull_dialog: Option<sync_dialog::PullDialog>,
    /// The open question of `Rollback`.
    rollback_dialog: Option<rollback_dialog::RollbackDialog>,
    /// The open merge dialog of a file in conflict.
    merge_dialog: Option<merge_dialog::MergeDialog>,
    /// A fetch or pull is running.
    syncing: bool,
    /// The open question of `Delete`.
    delete_dialog: Option<delete_dialog::DeleteDialog>,
    /// The open `Rename...` or `Move...` dialog, if any.
    file_op_dialog: Option<rename_dialog::FileOpDialog>,
    /// `Clone Repository`.
    clone_dialog: Option<clone_dialog::CloneDialog>,
    /// Blocks of files that are left out of the next commit: the file name (path from the root
    /// of the repository) to the included blocks and the text of the file they were chosen in.
    partial_commits: HashMap<String, (Vec<bool>, String)>,
    /// `Stash Changes...`.
    stash_dialog: Option<stash_dialog::StashDialog>,
    /// `Init Composer...` or `Manage Dependencies...`.
    composer_dialog: Option<composer_dialog::ComposerDialog>,
    /// `Settings`.
    settings_dialog: Option<settings_dialog::SettingsDialog>,
    /// Another program in place of `docker`; tests use a stand-in.
    #[cfg(test)]
    docker_program: Option<String>,
    /// `Run | Edit Configurations...`.
    run_dialog: Option<run_config_dialog::RunConfigDialog>,
    /// `New Worktree`, `Delete Worktree` and `Prune Worktrees`.
    worktree_dialog: Option<worktree_dialog::WorktreeDialog>,
    data_source_dialog: Option<data_source_dialog::DataSourceDialog>,
    /// The Database tool window.
    database: Entity<DatabaseView>,
    /// Where the passwords of data sources are kept (the system keychain).
    passwords: Arc<dyn phpr_db::PasswordStore>,
    /// `New Project`.
    new_project_dialog: Option<new_project_dialog::NewProjectDialog>,
    /// What was cut or copied in the Project view.
    file_clipboard: Option<crate::file_clipboard::Copied>,
    /// A paste of files that is not finished (it waits for a new name, or for the work).
    paste_job: Option<file_paste::PasteJob>,
    /// The tabs of the Git tool window.
    git_tabs: git_tabs::GitTabs,
    /// The open `New` popup.
    new_element: Option<new_element::NewElement>,
    /// The open context menu.
    context_menu: Option<context_menu::ContextMenu>,
    /// Identifies the latest hovered menu row.
    menu_hover_seq: u64,
    /// Alt went down and nothing else happened since: releasing it activates the menu bar.
    alt_pending: bool,
    alt_held: bool,
    tool_windows: ToolWindows,
    drag: Option<ResizeDrag>,
    /// Files that are being read.
    opening: std::collections::HashSet<PathBuf>,
    /// The files of the open project, for Go to File.
    file_index: Option<Arc<FileIndex>>,
    /// The open popup (Go to File), if any.
    popup: Option<Entity<PopupList>>,
    /// The files shown in the popup, in list order.
    popup_files: Vec<PathBuf>,
    /// Line and column typed after the name in the popup.
    popup_position: (Option<usize>, Option<usize>),
    /// Identifies the latest search, so that answers to older queries are dropped.
    search_seq: u64,
    /// Files in the order they were last shown, most recent first.
    recent_files: Vec<PathBuf>,
    /// The commands git ran, shown in the Git tool window.
    console: phpr_vcs::Console,
    console_view: Entity<ConsoleView>,
    /// The Commit tool window.
    commit: Entity<CommitView>,
    /// The open diff; it takes the place of the editor.
    diff: Option<Entity<DiffView>>,
    /// The table editor of the Database tool window; it stands in for the editor area.
    table: Option<Entity<TableView>>,
    /// The SQL console of the Database tool window; it stands in for the editor area.
    sql_console: Option<Entity<QueryConsole>>,
    /// The diagram of a schema; it stands in for the editor area.
    diagram: Option<Entity<DiagramView>>,
    /// Databases found in the project files and in Docker, offered by the `+` of the Database
    /// tool window.
    detected_databases: Vec<phpr_project::DatabaseCandidate>,
    /// The DDL of a table or view.
    ddl_dialog: Option<ddl_dialog::DdlDialog>,
    ddl_generation: u64,
    /// `Drop...`, `Truncate...` or `Rename...` of an object of the Database tool window.
    structure_dialog: Option<structure_dialog::StructureDialog>,
    /// `New | Table...`, `Column...` or `Index...` of the Database tool window.
    create_dialog: Option<create_dialog::CreateDialog>,
    /// `Import Data from File...` of a table.
    import_dialog: Option<import_dialog::ImportDialog>,
    export_dialog: Option<export_dialog::ExportDialog>,
    /// `Tools | Dump...` or `Restore...` of a data source.
    tool_dialog: Option<tool_dialog::ToolDialog>,
    /// The path chooser for a container, over the settings.
    remote_dialog: Option<remote_dialog::RemoteDialog>,
    /// `Compare Schema Structure` of a schema.
    compare_dialog: Option<compare_dialog::CompareDialog>,
    /// The results of the last project-wide search.
    find_view: Entity<FindView>,
    debug_view: Entity<DebugView>,
    /// The problems of the language server.
    problems_view: Entity<ProblemsView>,
    /// What the last test run covered, for `Rerun`.
    last_test_run: Option<running::TestRun>,
    /// The bar above `composer.json`.
    composer_bar: composer_bar::ComposerBar,
    /// The runs of PHPStan and PHP_CodeSniffer.
    quality: quality_tools::QualityState,
    /// The output of the script that runs or ran last.
    run_view: Entity<RunView>,
    /// The message of the problem under the mouse.
    problem_tooltip: Option<problems::ProblemTooltip>,
    /// The documentation of the symbol at the caret or under the mouse.
    quick_doc: Option<quick_doc::DocPopup>,
    /// The parameters of the call at the caret.
    param_hint: Option<quick_doc::ParamHint>,
    /// Identifies the latest request for a documentation or a parameter hint.
    doc_seq: u64,
    /// Whether the latest request for a documentation came from the mouse.
    doc_request_from_mouse: bool,
    /// Identifies the latest wait before the problems are asked for.
    problems_seq: u64,
    /// The sessions of the Terminal tool window.
    terminals: terminal_tabs::TerminalTabs,
    /// Breakpoints, listening and the debug session.
    debugging: debugging::Debugging,
    /// The question whether a folder to open is trusted.
    trust_dialog: Option<trust_dialog::TrustDialog>,
    /// The branch and the changed files of the project.
    git: git_status::GitState,
    /// The repository of the project, once it was read.
    repository: Option<phpr_vcs::Repository>,
    /// The open `Push Commits` window.
    push_dialog: Option<push_dialog::PushDialog>,
    push_seq: u64,
    /// A dialog closed itself; the next render gives the focus back.
    focus_after_dialog: bool,
    /// The window is being closed: its handle is gone soon, so it is not asked anything.
    closing: bool,
    /// The saved tabs and groups stay as they are: they are being restored or closed on purpose.
    keep_editor_state: bool,
    /// Grows with every opened project, which ends the reading for the previous one.
    git_generation: u64,
    /// The open Find in Files dialog, if any.
    find_dialog: Option<Entity<FindDialog>>,
    /// The `Evaluate` dialog of the debugger.
    evaluate_dialog: Option<Entity<EvaluateDialog>>,
    /// `Incoming Connection From Xdebug`.
    incoming_dialog: Option<Entity<IncomingDialog>>,
    /// `Debug Path Mappings`.
    mappings_dialog: Option<Entity<MappingsDialog>>,
    /// The options and text of the last search, offered again by the next dialog.
    last_find: SearchQuery,
    last_replacement: String,
    /// The running search; dropping it cancels it.
    search: Option<SearchHandle>,
    /// A line to go to once the file is open.
    pending_goto: Option<(PathBuf, usize, Option<usize>)>,
    /// A language server position to go to once the file is open (line, UTF-16 column).
    pending_goto_lsp: Option<(PathBuf, u32, u32)>,
    /// The language server of the open project.
    intelligence: ServerSet,
    /// Identifies the latest Go to Declaration request.
    nav_seq: u64,
    /// The request that the language server has not answered yet.
    waiting_nav: Option<u64>,
    /// The number of the status bar message that says the window waits for the server.
    busy_message: Option<u64>,
    /// The declarations offered by the open chooser popup; empty for other popups.
    declaration_targets: Vec<Location>,
    /// The open `Alt+Enter` list of context actions.
    intentions: Option<intentions::IntentionList>,
    /// The declarations shown in the chooser, in list order.
    popup_choices: Vec<Location>,
    /// A message in the status bar and the number that identifies it.
    message: Option<(u64, String)>,
    message_seq: u64,
    show_status_bar: bool,
    session: Session,
}

/// The user's home directory.
pub(crate) fn home_directory() -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(name).map(PathBuf::from)
}

impl MainWindow {
    /// Creates the window view for `theme`.
    pub(crate) fn new(
        theme: Theme,
        kind: ThemeKind,
        session: Session,
        start: StartTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let project_theme = theme.clone();
        let project_view = cx.new(|cx| ProjectView::new(project_theme, cx));
        project_view.update(cx, |view, _| view.set_behavior(session.project_view()));
        cx.subscribe_in(
            &project_view,
            window,
            |this, _view, event, window, cx| match event {
                ProjectViewEvent::OpenFile(path) => this.open_file(path, window, cx),
                ProjectViewEvent::OpenPreview(path) => {
                    // Without a preview tab a single click opens a regular one.
                    let preview = this.session.project_view().preview_tab;
                    this.open_file_as(path, preview, window, cx);
                }
                ProjectViewEvent::Delete(paths) => this.ask_delete_many(paths.clone(), window, cx),
                ProjectViewEvent::Rename(path) => this.ask_rename(path.clone(), window, cx),
                ProjectViewEvent::Cut(paths) => this.copy_files(paths.clone(), true, cx),
                ProjectViewEvent::Copy(paths) => this.copy_files(paths.clone(), false, cx),
                ProjectViewEvent::Paste(path) => this.paste_files(path, window, cx),
                ProjectViewEvent::CopyPath(paths) => {
                    let lines: Vec<String> = paths
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect();
                    cx.write_to_clipboard(ClipboardItem::new_string(lines.join(
                        "
",
                    )));
                }
                ProjectViewEvent::Move(paths) => {
                    this.ask_move_many(paths.clone(), None, window, cx)
                }
                ProjectViewEvent::MoveInto { paths, folder } => {
                    this.ask_move_many(paths.clone(), Some(folder.clone()), window, cx);
                }
                ProjectViewEvent::ContextMenu(path, position) => {
                    this.open_project_menu(path.clone(), *position, cx);
                }
            },
        )
        .detach();
        window.focus(&focus, cx);
        let mut shortcuts = Shortcuts::new().unwrap_or_else(|err| {
            // The data is embedded and covered by tests, so this is not expected to happen.
            tracing::error!(%err, "failed to load the action catalog or keymap; shortcuts are disabled");
            Shortcuts::empty()
        });
        let mut main_menu = MainMenu::builtin().unwrap_or_else(|err| {
            tracing::error!(%err, "failed to load the main menu; the menu bar is empty");
            MainMenu { menus: Vec::new() }
        });
        if !crate::desktop_entry::SUPPORTED {
            main_menu.remove_action(&ActionId::new(crate::desktop_entry::ACTION));
        }
        let layout = session.layout();
        if let Err(err) = shortcuts
            .registry_mut()
            .set_toggled(&ActionId::new("ViewStatusBar"), Some(layout.status_bar))
        {
            tracing::debug!(%err, "no Status Bar action to initialize");
        }
        let appearance = session.editor_settings();
        for (id, on) in [
            ("EditorToggleUseSoftWraps", appearance.soft_wrap),
            ("EditorToggleShowWhitespaces", appearance.show_whitespaces),
            ("EditorToggleShowIndentLines", appearance.show_indent_guides),
            ("EditorToggleShowLineNumbers", appearance.show_line_numbers),
        ] {
            if let Err(err) = shortcuts
                .registry_mut()
                .set_toggled(&ActionId::new(id), Some(on))
            {
                tracing::debug!(%err, "no View toggle to initialize");
            }
        }
        // Persist the window rectangle when it changes (throttled) and when it closes.
        cx.observe_window_bounds(window, |this, window, _cx| {
            // Closing moves and resizes the window once more, when its handle is already invalid.
            if this.closing {
                return;
            }
            this.session.set_window(&window.window_bounds());
            this.session.save_throttled();
        })
        .detach();
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            view.update(cx, |this, cx| {
                this.shut_down(window, cx);
            })
            .ok();
            true
        });
        let find_theme = theme.clone();
        let find_view = cx.new(|cx| FindView::new(find_theme, cx));
        cx.subscribe_in(
            &find_view,
            window,
            |this, _view, event, window, cx| match event {
                FindViewEvent::Open { path, line, column } => {
                    this.pending_goto = Some((path.clone(), *line, Some(*column)));
                    this.open_file(path, window, cx);
                }
                FindViewEvent::ReplaceAll => this.replace_all_matches(cx),
            },
        )
        .detach();
        let problems_view = cx.new(|cx| ProblemsView::new(theme.clone(), cx));
        cx.subscribe_in(
            &problems_view,
            window,
            |this, _view, event, window, cx| match event {
                ProblemsEvent::Open { path, line, column } => {
                    this.pending_goto = Some((path.clone(), *line, Some(*column)));
                    this.open_file(path, window, cx);
                }
                ProblemsEvent::TabChanged(ProblemsTab::Project) => {
                    this.refresh_project_problems(cx);
                }
                ProblemsEvent::TabChanged(ProblemsTab::CurrentFile) => {}
            },
        )
        .detach();
        let run_view = cx.new(|cx| RunView::new(theme.clone(), cx));
        cx.subscribe_in(
            &run_view,
            window,
            |this, _view, event, window, cx| match event {
                RunViewEvent::Open { path, line, column } => {
                    this.pending_goto = Some((path.clone(), *line, *column));
                    this.open_file(path, window, cx);
                }
                RunViewEvent::Rerun => this.rerun(window, cx),
                RunViewEvent::RerunFailed => this.rerun_failed_tests(window, cx),
                RunViewEvent::OpenTest { path, method } => {
                    this.open_test_method(path, method, window, cx);
                }
            },
        )
        .detach();
        let debug_view = cx.new(|cx| DebugView::new(theme.clone(), kind, cx));
        cx.subscribe_in(&debug_view, window, |this, _view, event, window, cx| {
            this.on_debug_view(event.clone(), window, cx);
        })
        .detach();
        let commit_theme = theme.clone();
        let commit = cx.new(|cx| CommitView::new(commit_theme, window, cx));
        cx.subscribe_in(
            &commit,
            window,
            |this, _view, event, window, cx| match event {
                CommitViewEvent::Commit {
                    files,
                    message,
                    amend,
                    push,
                } => {
                    let (files, message) = (files.clone(), message.clone());
                    this.run_commit(files, message, *amend, *push, window, cx);
                }
                CommitViewEvent::LastMessage => this.load_last_message(window, cx),
                CommitViewEvent::RecentMessages => this.load_recent_messages(window, cx),
                CommitViewEvent::Open(path) => this.open_file(path, window, cx),
                CommitViewEvent::ShowDiff(path) => this.show_diff(path, window, cx),
                CommitViewEvent::Checked => this.sync_partial_commits(cx),
                CommitViewEvent::AcceptConflict { path, side } => {
                    this.accept_conflict(path.clone(), *side, cx);
                }
                CommitViewEvent::Merge(path) => this.show_merge(path, window, cx),
                CommitViewEvent::ContextMenu { path, position } => {
                    this.open_changes_menu(path, *position, cx);
                }
            },
        )
        .detach();
        let console = phpr_vcs::Console::default();
        let console_theme = theme.clone();
        let console_log = console.clone();
        let console_view = cx.new(|cx| ConsoleView::new(console_theme, console_log, cx));
        let database = cx.new(|cx| DatabaseView::new(theme.clone(), cx));
        cx.subscribe_in(
            &database,
            window,
            |this, _view, event, window, cx| match event {
                DatabaseEvent::Add(position) => {
                    // What is found now is in the menu the next time.
                    this.open_data_source_menu(*position, cx);
                    this.detect_databases(cx);
                }
                DatabaseEvent::Edit(id) => this.edit_data_source(id, window, cx),
                DatabaseEvent::Remove(id) => this.remove_data_source(id, cx),
                DatabaseEvent::Menu {
                    id,
                    name,
                    object,
                    schema,
                    position,
                } => {
                    this.open_data_source_row_menu(
                        id,
                        name.clone(),
                        object.clone(),
                        schema.clone(),
                        *position,
                        cx,
                    );
                }
                DatabaseEvent::Load(request) => this.load_schema(request.clone(), cx),
                DatabaseEvent::OpenConsole(source) => this.open_console(source, window, cx),
                DatabaseEvent::Compare { source, schema } => {
                    this.open_compare_dialog(source, schema, cx);
                }
                DatabaseEvent::New {
                    source,
                    schema,
                    target,
                } => this.open_create_dialog(source, schema, target.clone(), cx),
                DatabaseEvent::Structure {
                    source,
                    action,
                    object,
                } => this.open_structure_dialog(source, *action, object.clone(), cx),
                DatabaseEvent::Ddl {
                    source,
                    schema,
                    table,
                    is_view,
                    copy,
                } => this.show_ddl(source, schema, table, *is_view, *copy, cx),
                DatabaseEvent::OpenTable {
                    source,
                    schema,
                    table,
                    is_view,
                } => this.open_table(source, schema, table, *is_view, window, cx),
            },
        )
        .detach();
        #[cfg(test)]
        let passwords: Arc<dyn phpr_db::PasswordStore> = Arc::new(phpr_db::MemoryStore::default());
        #[cfg(not(test))]
        let passwords: Arc<dyn phpr_db::PasswordStore> = Arc::new(phpr_db::Keychain);
        let views = ToolWindowViews {
            database: Some(database.clone().into()),
            git: Some(console_view.clone().into()),
            commit: Some(commit.clone().into()),
            terminal: None,
            project: Some(project_view.clone().into()),
            find: Some(find_view.clone().into()),
            debug: Some(debug_view.clone().into()),
            problems: Some(problems_view.clone().into()),
            run: Some(run_view.clone().into()),
        };
        let mut this = Self {
            move_pending: false,
            #[cfg(test)]
            client_decorations_for_test: false,
            theme,
            kind,
            tabs: EditorGroups::new(),
            tab_scrolls: HashMap::new(),
            switcher: None,
            paste_history: None,
            places: crate::places::History::default(),
            everywhere: None,
            place_popup: None,
            search_bar: None,
            focus_search_bar: false,
            search_history: Vec::new(),
            shift_held: false,
            project_view,
            shortcuts,
            session,
            focus,
            main_menu,
            navigator: MenuNavigator::new(),
            menu_sides: std::rc::Rc::default(),
            context_menu: None,
            new_element: None,
            git_tabs: git_tabs::GitTabs::default(),
            delete_dialog: None,
            file_op_dialog: None,
            clone_dialog: None,
            partial_commits: HashMap::new(),
            stash_dialog: None,
            composer_dialog: None,
            settings_dialog: None,
            #[cfg(test)]
            docker_program: None,
            run_dialog: None,
            worktree_dialog: None,
            data_source_dialog: None,
            database,
            passwords,
            new_project_dialog: None,
            file_clipboard: None,
            paste_job: None,
            branch_menu: None,
            pull_dialog: None,
            rollback_dialog: None,
            merge_dialog: None,
            syncing: false,
            menu_hover_seq: 0,
            alt_pending: false,
            alt_held: false,
            tool_windows: ToolWindows::new(tool_window::builtin(views), &layout),
            welcome: welcome::WelcomeState::default(),
            drag: None,
            opening: std::collections::HashSet::new(),
            file_index: None,
            popup: None,
            popup_files: Vec::new(),
            popup_position: (None, None),
            search_seq: 0,
            recent_files: Vec::new(),
            find_view,
            problems_view,
            run_view,
            last_test_run: None,
            composer_bar: composer_bar::ComposerBar::default(),
            quality: quality_tools::QualityState::default(),
            problem_tooltip: None,
            quick_doc: None,
            param_hint: None,
            doc_seq: 0,
            doc_request_from_mouse: false,
            problems_seq: 0,
            debug_view,
            commit,
            diff: None,
            table: None,
            sql_console: None,
            diagram: None,
            detected_databases: Vec::new(),
            ddl_dialog: None,
            ddl_generation: 0,
            structure_dialog: None,
            create_dialog: None,
            import_dialog: None,
            export_dialog: None,
            tool_dialog: None,
            remote_dialog: None,
            compare_dialog: None,
            console,
            console_view,
            terminals: terminal_tabs::TerminalTabs::default(),
            debugging: debugging::Debugging::default(),
            trust_dialog: None,
            git: git_status::GitState::default(),
            repository: None,
            push_dialog: None,
            push_seq: 0,
            focus_after_dialog: false,
            closing: false,
            keep_editor_state: false,
            git_generation: 0,
            find_dialog: None,
            evaluate_dialog: None,
            incoming_dialog: None,
            mappings_dialog: None,
            last_find: SearchQuery::default(),
            last_replacement: String::new(),
            search: None,
            pending_goto: None,
            pending_goto_lsp: None,
            intelligence: ServerSet::new(),
            nav_seq: 0,
            waiting_nav: None,
            busy_message: None,
            declaration_targets: Vec::new(),
            intentions: None,
            popup_choices: Vec::new(),
            message: None,
            message_seq: 0,
            show_status_bar: layout.status_bar,
        };
        // PhpStorm saves when the application loses the focus.
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() && this.session.save_on_frame_deactivation() {
                this.autosave_all(cx);
            }
        })
        .detach();
        this.refresh_recent_menu();
        this.check_recent_projects(cx);
        this.watch_composer(cx);
        match start {
            StartTarget::Empty => {}
            StartTarget::Project(path) => this.open_project(&path, window, cx),
            StartTarget::File(path) => this.open_file(&path, window, cx),
        }
        // The layout may show the terminal already.
        this.sync_terminal(window, cx);
        this
    }

    /// `Edit | Find in Files...` and `Replace in Files...`.
    fn open_find_dialog(&mut self, mode: FindMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_dialog.is_some() || self.popup.is_some() {
            return;
        }
        // Like PhpStorm, the dialog starts with the selected text.
        let selected = self
            .active_editor()
            .and_then(|editor| editor.read(cx).selected_text());
        let text = selected.unwrap_or_else(|| self.last_find.text.clone());
        let theme = self.theme.clone();
        let last = self.last_find.clone();
        let replacement = self.last_replacement.clone();
        let dialog = cx.new(|cx| FindDialog::new(theme, mode, &last, &text, &replacement, cx));
        cx.subscribe_in(
            &dialog,
            window,
            |this, _dialog, event, window, cx| match event {
                FindDialogEvent::Submit(request) => {
                    this.close_find_dialog(window, cx);
                    this.run_search(request.clone(), window, cx);
                }
                FindDialogEvent::Dismissed => this.close_find_dialog(window, cx),
            },
        )
        .detach();
        self.find_dialog = Some(dialog);
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn close_find_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_dialog = None;
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// Searches the project's files on background threads and shows the results as they arrive.
    fn run_search(&mut self, request: FindRequest, window: &mut Window, cx: &mut Context<Self>) {
        self.last_find = request.query.clone();
        if let Some(replacement) = &request.replacement {
            self.last_replacement.clone_from(replacement);
        }
        self.search = None;
        self.change_tool_windows(window, cx, |tool_windows| tool_windows.show("Find"));
        let find_view = self.find_view.clone();
        let (Some(root), Some(index)) = (
            self.project_view.read(cx).project_root(),
            self.file_index.clone(),
        ) else {
            find_view.update(cx, |view, cx| view.fail("No project open".to_owned(), cx));
            return;
        };
        if !index.is_ready() {
            find_view.update(cx, |view, cx| {
                view.fail(
                    "The project is still being indexed. Try again in a moment.".to_owned(),
                    cx,
                );
            });
            return;
        }
        let files: Vec<SearchFile> = index
            .files()
            .into_iter()
            .map(|file| SearchFile {
                display: if file.directory.is_empty() {
                    file.name.clone()
                } else {
                    format!("{}/{}", file.directory, file.name)
                },
                path: file.path,
            })
            .collect();
        match start_search(&root, files, &request.query) {
            Ok(handle) => {
                find_view.update(cx, |view, cx| view.begin(request, cx));
                self.search = Some(handle);
                self.drain_search_later(cx);
            }
            Err(err) => {
                find_view.update(cx, |view, cx| view.fail(err.to_string(), cx));
            }
        }
    }

    /// Moves the results of the running search into the view until the search is done.
    fn drain_search_later(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let running = this
                    .update(cx, |this, cx| this.drain_search(cx))
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        })
        .detach();
    }

    /// Returns whether the search is still running.
    fn drain_search(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(handle) = &self.search else {
            return false;
        };
        let mut done = false;
        let mut batch = Vec::new();
        while let Ok(event) = handle.events.try_recv() {
            match event {
                SearchEvent::Matches(found) => batch.push(found),
                SearchEvent::Done {
                    files,
                    truncated,
                    cancelled,
                } => {
                    self.find_view.update(cx, |view, cx| {
                        for found in batch.drain(..) {
                            view.push(found, cx);
                        }
                        view.finish(files, truncated, cancelled, cx);
                    });
                    done = true;
                    break;
                }
            }
        }
        if done {
            self.search = None;
            return false;
        }
        if !batch.is_empty() {
            self.find_view.update(cx, |view, cx| {
                for found in batch {
                    view.push(found, cx);
                }
            });
        }
        true
    }

    /// `Replace all` in the results: open files change as one undo step, the others are rewritten
    /// on disk on a background thread.
    fn replace_all_matches(&mut self, cx: &mut Context<Self>) {
        let (request, paths) = {
            let view = self.find_view.read(cx);
            let Some(request) = view.request().cloned() else {
                return;
            };
            let paths: Vec<PathBuf> = view.files().iter().map(|file| file.path.clone()).collect();
            (request, paths)
        };
        let Some(replacement) = request.replacement.clone() else {
            return;
        };
        let Some(root) = self.project_view.read(cx).project_root() else {
            return;
        };
        let compiled = match request.query.compile(&root) {
            Ok(compiled) => Arc::new(compiled),
            Err(err) => {
                self.find_view
                    .update(cx, |view, cx| view.fail(err.to_string(), cx));
                return;
            }
        };
        let mut replaced = 0usize;
        let mut changed_files = 0usize;
        let mut on_disk = Vec::new();
        for path in paths {
            let open = self
                .tabs
                .iter()
                .find(|editor| editor.read(cx).path() == Some(path.as_path()))
                .cloned();
            match open {
                Some(editor) => {
                    let count = editor.update(cx, |editor, cx| {
                        editor.replace_matches(&compiled, &replacement, cx)
                    });
                    replaced += count;
                    changed_files += usize::from(count > 0);
                }
                None => on_disk.push(path),
            }
        }
        let find_view = self.find_view.clone();
        cx.spawn(async move |_this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    let mut replaced = 0usize;
                    let mut files = 0usize;
                    let mut failed = 0usize;
                    for path in on_disk {
                        match replace_in_file(&path, &compiled, &replacement) {
                            Ok(count) => {
                                replaced += count;
                                files += usize::from(count > 0);
                            }
                            Err(err) => {
                                tracing::error!(%err, "replacing failed");
                                failed += 1;
                            }
                        }
                    }
                    (replaced, files, failed)
                })
                .await;
            find_view.update(cx, |view, cx| {
                let total = replaced + outcome.0;
                let files = changed_files + outcome.1;
                let mut message = format!("Replaced {total} occurrences in {files} files");
                if outcome.2 > 0 {
                    message.push_str(&format!(", {} files could not be written", outcome.2));
                }
                view.finished_with(message, cx);
            });
        })
        .detach();
    }

    /// `Navigate | Go to File...`: a popup that finds project files by name.
    fn open_go_to_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            return;
        }
        self.show_popup("Go to File", window, cx);
    }

    /// Opens the popup list with `title`; its content comes from `refresh_popup`.
    fn show_popup(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        let theme = self.theme.clone();
        let popup = cx.new(|cx| PopupList::new(theme, title, cx));
        cx.subscribe_in(
            &popup,
            window,
            |this, _popup, event, window, cx| match event {
                PopupEvent::QueryChanged(_) => this.refresh_popup(cx),
                PopupEvent::Confirmed(index) => this.confirm_popup(*index, window, cx),
                PopupEvent::Dismissed => this.close_popup(window, cx),
                PopupEvent::TabChanged(index) => this.select_search_tab(*index, cx),
            },
        )
        .detach();
        self.popup = Some(popup);
        self.refresh_popup(cx);
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn close_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.popup = None;
        self.everywhere = None;
        self.place_popup = None;
        self.declaration_targets.clear();
        self.intentions = None;
        self.popup_choices.clear();
        self.search_seq += 1;
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn confirm_popup(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.everywhere.is_some() {
            self.confirm_search_everywhere(index, window, cx);
            return;
        }
        if self.place_popup.is_some() {
            self.confirm_place_popup(index, window, cx);
            return;
        }
        if self.intentions.is_some() {
            self.confirm_intention(index, window, cx);
            return;
        }
        if !self.declaration_targets.is_empty() {
            let Some(target) = self.popup_choices.get(index).cloned() else {
                return;
            };
            self.close_popup(window, cx);
            self.navigate_to(&target, window, cx);
            return;
        }
        let Some(path) = self.popup_files.get(index).cloned() else {
            return;
        };
        let (line, column) = self.popup_position;
        self.close_popup(window, cx);
        self.pending_goto = line.map(|line| (path.clone(), line, column));
        self.open_file(&path, window, cx);
    }

    /// How much a file gains for having been shown recently.
    fn recency_boost(recent: &[PathBuf], path: &Path) -> i32 {
        recent
            .iter()
            .position(|recent| recent == path)
            .map_or(0, |position| {
                60 - 5 * i32::try_from(position.min(10)).unwrap_or(10)
            })
    }

    /// The text for a file in the list: its name, and its directory for context.
    fn popup_item(name: &str, directory: &str, highlights: Vec<usize>) -> PopupItem {
        PopupItem {
            title: name.to_owned(),
            detail: directory.to_owned(),
            highlights,
            badge: None,
        }
    }

    /// Fills the popup for its current query: the recent files for an empty one, else the best
    /// matches from the index, computed on a background thread.
    fn refresh_popup(&mut self, cx: &mut Context<Self>) {
        if self.everywhere.is_some() {
            self.refresh_search_everywhere(cx);
            return;
        }
        if self.place_popup.is_some() {
            self.refresh_place_popup(cx);
            return;
        }
        if self.intentions.is_some() {
            self.refresh_intention_popup(cx);
            return;
        }
        if !self.declaration_targets.is_empty() {
            self.refresh_declaration_popup(cx);
            return;
        }
        let Some(popup) = self.popup.clone() else {
            return;
        };
        let query = popup.read(cx).query();
        let pattern = Pattern::parse(&query);
        self.popup_position = (pattern.line, pattern.column);
        self.search_seq += 1;
        let seq = self.search_seq;
        let root = self.project_view.read(cx).project_root();
        let relative = move |path: &Path| -> (String, String) {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let directory = root
                .as_deref()
                .and_then(|root| path.parent()?.strip_prefix(root).ok())
                .map(|dir| dir.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            (name, directory)
        };
        if pattern.is_empty() {
            let files: Vec<PathBuf> = self.recent_files.clone();
            let items = files
                .iter()
                .map(|path| {
                    let (name, directory) = relative(path);
                    Self::popup_item(&name, &directory, Vec::new())
                })
                .collect();
            self.popup_files = files;
            popup.update(cx, |popup, cx| {
                popup.set_status(Some("No recent files".to_owned()), cx);
                popup.set_items(items, cx);
            });
            return;
        }
        let Some(index) = self.file_index.clone() else {
            popup.update(cx, |popup, cx| {
                popup.set_status(Some("No project open".to_owned()), cx);
                popup.set_items(Vec::new(), cx);
            });
            self.popup_files.clear();
            return;
        };
        if !index.is_ready() {
            popup.update(cx, |popup, cx| {
                popup.set_status(Some("Indexing the project...".to_owned()), cx);
                popup.set_items(Vec::new(), cx);
            });
            self.popup_files.clear();
            return;
        }
        let recent = self.recent_files.clone();
        cx.spawn(async move |this, cx| {
            let hits = cx
                .background_spawn(async move {
                    index.search(&query, 100, |path| Self::recency_boost(&recent, path))
                })
                .await;
            this.update(cx, |this, cx| {
                if this.search_seq != seq {
                    return;
                }
                let Some(popup) = this.popup.clone() else {
                    return;
                };
                this.popup_files = hits.iter().map(|hit| hit.file.path.clone()).collect();
                let items = hits
                    .iter()
                    .map(|hit| {
                        Self::popup_item(
                            &hit.file.name,
                            &hit.file.directory,
                            hit.matched.positions.clone(),
                        )
                    })
                    .collect();
                popup.update(cx, |popup, cx| {
                    popup.set_status(Some("No matching files".to_owned()), cx);
                    popup.set_items(items, cx);
                });
            })
            .ok();
        })
        .detach();
    }

    /// Saves every file with unsaved changes before the application ends.
    fn save_all_now(&mut self, cx: &mut Context<Self>) {
        for editor in self.tabs.all().cloned().collect::<Vec<_>>() {
            if editor
                .read(cx)
                .path()
                .is_some_and(|p| self.is_being_deleted(p))
            {
                continue;
            }
            editor.update(cx, |editor, _cx| editor.save_now());
        }
    }

    /// Saves every file with unsaved changes (`Save All`).
    fn save_all(&mut self, cx: &mut Context<Self>) {
        for editor in self.tabs.all().cloned().collect::<Vec<_>>() {
            if editor
                .read(cx)
                .path()
                .is_some_and(|p| self.is_being_deleted(p))
            {
                continue;
            }
            editor.update(cx, |editor, cx| editor.save(cx));
        }
    }

    /// Saves like PhpStorm's automatic save: files that changed on disk are left alone.
    fn autosave_all(&mut self, cx: &mut Context<Self>) {
        for editor in self.tabs.all().cloned().collect::<Vec<_>>() {
            if editor
                .read(cx)
                .path()
                .is_some_and(|p| self.is_being_deleted(p))
            {
                continue;
            }
            editor.update(cx, |editor, cx| editor.autosave(cx));
        }
    }

    fn active_editor(&self) -> Option<&Entity<EditorView>> {
        self.tabs.active()
    }

    /// Opens a directory as the project; the project becomes the most recent one.
    /// Opens a folder as the project; a folder that is not trusted is asked about first.
    fn open_project(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let root = match Project::open(path) {
            Ok(project) => project.root().to_owned(),
            Err(err) => {
                tracing::error!(%err, "failed to open the project");
                return;
            }
        };
        if self.session.is_trusted(&root) {
            self.load_project(&root, window, cx);
        } else {
            self.popup = None;
            self.find_dialog = None;
            self.trust_dialog = Some(trust_dialog::TrustDialog::new(root));
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    fn load_project(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let project = match Project::open(path) {
            Ok(project) => project,
            Err(err) => {
                tracing::error!(%err, "failed to open the project");
                return;
            }
        };
        let root = project.root().to_string_lossy().into_owned();
        // The tabs of another project go with it, and come back when it is opened again.
        let other = self
            .project_view
            .read(cx)
            .project_root()
            .is_some_and(|old| old != project.root());
        if other {
            self.write_editor_state(cx);
            self.keep_editor_state = true;
            self.close_all_groups(window, cx);
            self.keep_editor_state = false;
        }
        self.project_view
            .update(cx, |view, cx| view.set_project(project, cx));
        if let Some(scratches) = self.session.scratch_dir() {
            self.project_view
                .update(cx, |view, cx| view.set_scratch_root(&scratches, cx));
        }
        self.start_libraries(PathBuf::from(&root), cx);
        self.start_file_index(PathBuf::from(&root), cx);
        self.start_intelligence(Path::new(&root), cx);
        self.start_git(Path::new(&root), cx);
        self.refresh_data_sources(cx);
        self.detected_databases.clear();
        self.detect_databases(cx);
        // A shell of the previous project ends; a visible terminal starts again in the new one.
        self.diff = None;
        self.table = None;
        self.sql_console = None;
        self.diagram = None;
        self.close_all_terminals(cx);
        self.sync_terminal(window, cx);
        self.session.add_recent_project(&root);
        self.session.set_project_closed(false);
        self.session.save();
        self.refresh_recent_menu();
        self.update_window_title(window, cx);
        self.restore_editors(Path::new(&root), window, cx);
        cx.notify();
    }

    /// Reads `composer.json` and the folder `vendor` in the background and shows them as
    /// `External Libraries` in the Project view.
    fn start_libraries(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let scanned = root.clone();
            let libraries = cx
                .background_executor()
                .spawn(async move { crate::project_view::libraries_of(&scanned) })
                .await;
            this.update(cx, |this, cx| {
                // A project that was opened in the meantime has its own scan.
                if this.project_view.read(cx).project_root().as_deref() == Some(root.as_path()) {
                    this.project_view
                        .update(cx, |view, cx| view.set_libraries(libraries, cx));
                }
            })
            .ok();
        })
        .detach();
    }

    /// Starts indexing the project's files in the background; an open Go to File popup refreshes
    /// when the first scan is done.
    fn start_file_index(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let index = Arc::new(FileIndex::spawn(root));
        self.file_index = Some(Arc::clone(&index));
        cx.spawn(async move |this, cx| {
            while !index.is_ready() {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
            this.update(cx, |this, cx| this.refresh_popup(cx)).ok();
            // The platform may not watch all directories (on Linux, `fs.inotify.max_user_watches`
            // is reached while directories appear). The window is the one other holder of the
            // index; when it has another one, this project is closed.
            while Arc::strong_count(&index) > 1 {
                if index.watch_limit_reached() {
                    this.update(cx, |this, cx| {
                        this.show_message(WATCH_LIMIT_MESSAGE.to_owned(), cx);
                    })
                    .ok();
                    break;
                }
                cx.background_executor().timer(WATCH_LIMIT_CHECK).await;
            }
        })
        .detach();
    }

    /// Opens a file or directory chosen by the user or given on the command line.
    fn open_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if path.is_dir() {
            self.open_project(path, window, cx);
        } else {
            self.open_file(path, window, cx);
        }
    }

    /// Opens a file in a tab; an already open file is activated instead.
    fn open_file(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.open_file_as(path, false, window, cx);
    }

    /// The same, as a preview tab if `preview`: it takes the place of the preview tab there is, and
    /// is kept when the file is edited or opened for good. A file that is open stays as it is.
    fn open_file_as(
        &mut self,
        path: &Path,
        preview: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.diff = None;
        let existing = self
            .tabs
            .find(|editor| editor.read(cx).path() == Some(path));
        match existing {
            Some((group, index)) => {
                // A file that is open in another group is shown there.
                self.tabs.set_active(group);
                // Opening a preview for good keeps it.
                if !preview {
                    self.tabs.set_preview(index, false);
                }
                self.activate_tab(index, window, cx);
                self.apply_pending_goto(cx);
            }
            None => {
                if !self.opening.insert(path.to_owned()) {
                    return;
                }
                let target = path.to_owned();
                // Reading (and decoding) runs off the UI thread; the tab appears when it is done.
                cx.spawn_in(window, async move |this, cx| {
                    let source = target.clone();
                    let result = cx
                        .background_spawn(async move { crate::media::read_for_editor(&source) })
                        .await;
                    this.update_in(cx, |this, window, cx| {
                        this.opening.remove(&target);
                        match result {
                            Ok(file) => this.add_editor(target, file, preview, window, cx),
                            Err(err) => tracing::error!(%err, "failed to open the file"),
                        }
                    })
                    .ok();
                })
                .detach();
            }
        }
    }

    fn add_editor(
        &mut self,
        path: PathBuf,
        file: LoadedFile,
        preview: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme.clone();
        let kind = self.kind;
        let highlight_limit = self.session.highlight_limit();
        let (tab_width, indent) = self.session.code_style();
        let appearance = self.session.editor_settings();
        let folded = self.session.folds(&path.to_string_lossy());
        let editor = cx.new(|cx| {
            let mut editor = EditorView::new(theme, kind, file, path, highlight_limit, cx);
            editor.set_code_style(tab_width, indent);
            editor.set_appearance(appearance, cx);
            editor.restore_folds(folded);
            editor
        });
        cx.observe(&editor, |this, editor, cx| {
            cx.notify();
            this.sync_changes(&editor, cx);
            this.track_place(&editor, cx);
            if this.is_active_editor(&editor) {
                this.sync_problems_view(cx);
            }
        })
        .detach();
        cx.subscribe_in(
            &editor,
            window,
            |this, editor, event, window, cx| match event {
                EditorViewEvent::GotoDeclarationAt(position) => {
                    this.go_to_declaration(editor, Some(*position), window, cx);
                }
                EditorViewEvent::FoldsChanged => {
                    let editor = editor.read(cx);
                    if let Some(path) = editor.path() {
                        let path = path.to_string_lossy().into_owned();
                        this.session.set_folds(path, editor.folded_headers());
                        this.session.save_throttled();
                    }
                }
                EditorViewEvent::CompletionRequested { explicit } => {
                    this.complete(editor, *explicit, cx);
                }
                EditorViewEvent::CommitClicked(id) => {
                    let id = id.clone();
                    this.show_commit_in_log(&id, window, cx);
                }
                EditorViewEvent::ToggleBreakpoint(line) => {
                    this.toggle_breakpoint_on(editor, *line, cx);
                }
                EditorViewEvent::TestMarkClicked { line, at } => {
                    this.open_test_mark_menu(editor, *line, *at, cx);
                }
                EditorViewEvent::ValueHover { expression, at } => {
                    this.show_value_of(expression.clone(), *at);
                }
                EditorViewEvent::ProblemHover { message, at } => {
                    this.problem_tooltip =
                        Some(problems::ProblemTooltip::new(message.clone(), *at));
                    cx.notify();
                }
                EditorViewEvent::ProblemHoverEnded => {
                    if this.problem_tooltip.take().is_some() {
                        cx.notify();
                    }
                }
                EditorViewEvent::DocHover {
                    line,
                    character,
                    at,
                } => {
                    this.show_documentation_on_hover(editor, *line, *character, *at, cx);
                }
                EditorViewEvent::DocHoverEnded => this.end_documentation_hover(cx),
                EditorViewEvent::Saved => {
                    if let Some(path) = editor.read(cx).path().map(Path::to_owned) {
                        this.schedule_quality(&path, quality_tools::Trigger::Save, cx);
                    }
                }
                EditorViewEvent::TextEdited => {
                    if let Some(path) = editor.read(cx).path().map(Path::to_owned) {
                        this.schedule_quality(&path, quality_tools::Trigger::Edit, cx);
                    }
                    this.follow_parameter_info(editor, true, cx);
                }
                EditorViewEvent::CaretMoved => this.follow_parameter_info(editor, false, cx),
                EditorViewEvent::DocDismissed => this.hide_doc_popups(cx),
                EditorViewEvent::ValueHoverEnded => {
                    this.debugging.hovering = None;
                    if this.debugging.value_popup.take().is_some() {
                        cx.notify();
                    }
                }
            },
        )
        .detach();
        self.sync_open(&editor, cx);
        if let Some(path) = editor.read(cx).path().map(Path::to_owned) {
            self.schedule_quality(&path, quality_tools::Trigger::Open, cx);
        }
        let replaced = if preview {
            self.tabs.preview_index()
        } else {
            None
        };
        let mut index = self.tabs.push(editor);
        if preview {
            self.tabs.set_preview(index, true);
            // The new preview takes the place of the one before, which was never edited.
            if let Some(old) = replaced {
                self.close_tab(old, window, cx);
                index = self.tabs.move_to(index - 1, old).unwrap_or(index - 1);
            }
        }
        self.activate_tab(index, window, cx);
        self.apply_pending_goto(cx);
    }

    fn apply_pending_goto(&mut self, cx: &mut Context<Self>) {
        if self.apply_pending_lsp_goto(cx) {
            return;
        }
        let Some((path, line, column)) = self.pending_goto.take() else {
            return;
        };
        if let Some(editor) = self
            .tabs
            .all()
            .find(|editor| editor.read(cx).path() == Some(path.as_path()))
        {
            editor.update(cx, |editor, cx| editor.goto(line, column, cx));
        }
    }

    /// Shows the tab and moves the focus into its editor.
    fn activate_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs.activate(index) {
            return;
        }
        self.scroll_to_active_tab();
        if let Some(path) = self
            .tabs
            .get(index)
            .and_then(|editor| editor.read(cx).path().map(Path::to_owned))
        {
            self.recent_files.retain(|recent| *recent != path);
            self.recent_files.insert(0, path.clone());
            self.recent_files.truncate(50);
            // `Always Select Opened File`: the tree follows the tab.
            if self.session.project_view().always_select_opened_file {
                self.project_view
                    .update(cx, |view, cx| view.reveal(&path, cx));
            }
        }
        self.tool_windows.deactivate();
        self.sync_problems_view(cx);
        self.sync_focus(window, cx);
        self.update_window_title(window, cx);
        self.save_editor_state(cx);
        cx.notify();
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.tabs.get(index) else {
            return;
        };
        // Like PhpStorm, closing a tab does not ask: the changes are written to the file. A tab
        // whose file changed on disk stays open, so nothing is lost silently.
        if editor.read(cx).has_conflict() {
            return;
        }
        let Some(closing) = self.tabs.remove(index) else {
            return;
        };
        closing.update(cx, |editor, cx| editor.save(cx));
        if let Some(path) = closing.read(cx).path() {
            self.sync_close(path, cx);
        }
        // The last tab of a group takes the group with it.
        self.drop_group_if_empty();
        self.scroll_to_active_tab();
        self.sync_focus(window, cx);
        self.update_window_title(window, cx);
        self.save_editor_state(cx);
        cx.notify();
    }

    /// `Project – file`, like PhpStorm's title.
    fn window_title(&self, cx: &Context<Self>) -> String {
        let project = self.project_view.read(cx).project_name();
        let file = self
            .active_editor()
            .map(|editor| editor.read(cx).file_name());
        window_header::title_text(project, file.as_deref())
    }

    fn update_window_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.set_window_title(&self.window_title(cx));
    }

    /// The `View | Active Editor` toggles; they apply to all editors and are saved.
    fn toggle_appearance(&mut self, action: &ActionId, cx: &mut Context<Self>) {
        let mut settings = self.session.editor_settings();
        let value = match action.as_str() {
            "EditorToggleUseSoftWraps" => &mut settings.soft_wrap,
            "EditorToggleShowWhitespaces" => &mut settings.show_whitespaces,
            "EditorToggleShowIndentLines" => &mut settings.show_indent_guides,
            _ => &mut settings.show_line_numbers,
        };
        *value = !*value;
        let state = Some(*value);
        if let Err(err) = self.shortcuts.registry_mut().set_toggled(action, state) {
            tracing::warn!(%err, "failed to update a View toggle");
        }
        self.session.set_editor_settings(settings);
        for editor in self.tabs.all().cloned().collect::<Vec<_>>() {
            editor.update(cx, |editor, cx| editor.set_appearance(settings, cx));
        }
    }

    /// `File | Open...`: asks for a directory or file and opens it.
    pub(super) fn open_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A folder is what is opened as a project; the dialog starts in the current project.
        let start = crate::file_dialog::start_folder(
            "",
            self.project_view.read(cx).project_root().as_deref(),
        );
        let chosen =
            crate::file_dialog::choose(window, cx, crate::file_dialog::Pick::Folder, start);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |this, window, cx| {
                if let Some(path) = this.chosen_path(chosen, cx) {
                    this.open_path(&path, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// The path of a chooser, if there is one; says so if the chooser could not be shown.
    pub(super) fn chosen_path(
        &mut self,
        chosen: crate::file_dialog::Chosen,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        chosen.unwrap_or_else(|err| {
            tracing::warn!(%err, "no file chooser");
            self.show_message(err.to_string(), cx);
            None
        })
    }

    /// Everything to do before the window goes away.
    fn shut_down(&mut self, window: &Window, cx: &mut Context<Self>) {
        // What is open now is what comes back: written before the tabs are let go.
        if !self.keep_editor_state {
            self.write_editor_state(cx);
        }
        self.closing = true;
        crate::shutdown::begin_closing();
        self.save_all_now(cx);
        self.stop_intelligence();
        self.close_all_terminals(cx);
        self.persist(window);
    }

    /// Saves the window rectangle and the layout.
    fn persist(&mut self, window: &Window) {
        self.session.set_window(&window.window_bounds());
        self.session.set_layout(LayoutState {
            tool_windows: self.tool_windows.to_state(),
            status_bar: self.show_status_bar,
        });
        self.session.save();
    }

    /// Tells the shortcut handler where the focus is after the tool windows changed, and moves the
    /// keyboard focus between the editor and the window root (which stands in for tool windows).
    fn sync_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_terminal(window, cx);
        if let Some(editor) = self.merge_editor(cx) {
            // The editor of the merge dialog's result: it takes typing, the window the shortcuts.
            self.shortcuts.set_focus(Focus::Editor);
            let target = editor.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| window.focus(&target, cx));
            return;
        }
        if self.trust_dialog.is_some()
            || self.push_dialog.is_some()
            || self.clone_dialog.is_some()
            || self.stash_dialog.is_some()
            || self.composer_dialog.is_some()
            || self.settings_dialog.is_some()
            || self.run_dialog.is_some()
            || self.worktree_dialog.is_some()
            || self.data_source_dialog.is_some()
            || self.ddl_dialog.is_some()
            || self.structure_dialog.is_some()
            || self.create_dialog.is_some()
            || self.import_dialog.is_some()
            || self.export_dialog.is_some()
            || self.tool_dialog.is_some()
            || self.compare_dialog.is_some()
            || self.new_project_dialog.is_some()
            || self.new_element.is_some()
            || self.delete_dialog.is_some()
            || self.file_op_dialog.is_some()
            || self.branch_menu.is_some()
            || self.pull_dialog.is_some()
            || self.rollback_dialog.is_some()
            || self.merge_dialog.is_some()
        {
            // The window itself takes the keys of the modal dialog.
            self.shortcuts.set_focus(Focus::Popup);
            let target = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&target, cx));
            return;
        }
        let overlay = self
            .popup
            .as_ref()
            .map(|popup| popup.read(cx).focus_handle(cx))
            .or_else(|| {
                self.find_dialog
                    .as_ref()
                    .map(|d| d.read(cx).focus_handle(cx))
            })
            .or_else(|| {
                self.evaluate_dialog
                    .as_ref()
                    .map(|d| d.read(cx).focus_handle(cx))
            })
            .or_else(|| {
                self.incoming_dialog
                    .as_ref()
                    .map(|d| d.read(cx).focus_handle(cx))
            })
            .or_else(|| {
                self.mappings_dialog
                    .as_ref()
                    .map(|d| d.read(cx).focus_handle(cx))
            });
        if let Some(target) = overlay {
            self.shortcuts.set_focus(Focus::Popup);
            window.defer(cx, move |window, cx| window.focus(&target, cx));
            return;
        }
        if std::mem::take(&mut self.focus_search_bar)
            && let Some(bar) = &self.search_bar
        {
            self.shortcuts.set_focus(Focus::Editor);
            let target = bar.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| window.focus(&target, cx));
            return;
        }
        // The diagram, the console, the table editor and the diff stand in for the editor.
        if self.tool_windows.active().is_none()
            && let Some(diagram) = &self.diagram
        {
            self.shortcuts.set_focus(Focus::ToolWindow);
            let target = diagram.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| window.focus(&target, cx));
            return;
        }
        if self.tool_windows.active().is_none()
            && let Some(console) = self.console_editor(cx)
        {
            self.shortcuts.set_focus(Focus::Editor);
            let target = console.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| window.focus(&target, cx));
            return;
        }
        if self.tool_windows.active().is_none()
            && let Some(table) = &self.table
        {
            self.shortcuts.set_focus(Focus::ToolWindow);
            let target = table.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| window.focus(&target, cx));
            return;
        }
        if self.tool_windows.active().is_none()
            && let Some(diff) = &self.diff
        {
            self.shortcuts.set_focus(Focus::ToolWindow);
            let target = diff.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| window.focus(&target, cx));
            return;
        }
        let focus = match self.tool_windows.active() {
            None => Focus::Editor,
            Some("Project") => Focus::ProjectView,
            Some(_) => Focus::ToolWindow,
        };
        self.shortcuts.set_focus(focus);
        let target = match focus {
            Focus::Editor => self.active_editor().map_or_else(
                || self.focus.clone(),
                |editor| editor.read(cx).focus_handle(cx),
            ),
            Focus::ProjectView => self.project_view.read(cx).focus_handle(cx),
            Focus::ToolWindow if self.tool_windows.active() == Some("Commit") => {
                self.commit.read(cx).focus_handle(cx)
            }
            Focus::ToolWindow if self.tool_windows.active() == Some("Git") => {
                match self.git_tabs.active_focus(cx) {
                    Some(handle) => handle,
                    None => self.console_view.read(cx).focus_handle(cx),
                }
            }
            Focus::ToolWindow if self.tool_windows.active() == Some("Find") => {
                self.find_view.read(cx).focus_handle(cx)
            }
            Focus::ToolWindow if self.tool_windows.active() == Some("Run") => {
                self.run_view.read(cx).focus_handle(cx)
            }
            Focus::ToolWindow if self.tool_windows.active() == Some("Problems") => {
                self.problems_view.read(cx).focus_handle(cx)
            }
            Focus::ToolWindow if self.tool_windows.active() == Some("Debug") => {
                self.debug_view.read(cx).focus_handle(cx)
            }
            // While a tab is renamed the window takes the keys.
            Focus::ToolWindow
                if self.tool_windows.active() == Some("Terminal")
                    && !self.terminals.is_renaming() =>
            {
                self.terminals.active().map_or_else(
                    || self.focus.clone(),
                    |tab| tab.view.read(cx).focus_handle(cx),
                )
            }
            Focus::ToolWindow | Focus::Popup => self.focus.clone(),
        };
        // The focus stays in the search bar of the editor.
        let in_search_bar = focus == Focus::Editor
            && self
                .active_search_bar(cx)
                .is_some_and(|bar| bar.read(cx).focus_handle(cx).is_focused(window));
        if !target.is_focused(window) && !in_search_bar {
            // Move the focus after the current event is dispatched: the target may not be in the
            // element tree yet (a tab that was just opened).
            window.defer(cx, move |window, cx| window.focus(&target, cx));
        }
        if focus == Focus::Editor
            && let Some(editor) = self.active_editor().cloned()
        {
            // Repaint so that the editor registers its text input handler for the new focus.
            editor.update(cx, |_editor, cx| cx.notify());
        }
    }

    /// Runs `change` on the tool windows, then updates the focus context and saves the layout.
    fn change_tool_windows(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut ToolWindows),
    ) {
        change(&mut self.tool_windows);
        self.sync_focus(window, cx);
        self.persist(window);
        cx.notify();
    }

    /// The window size in logical pixels.
    fn viewport(window: &Window) -> (f32, f32) {
        let size = window.viewport_size();
        (f32::from(size.width), f32::from(size.height))
    }

    /// The space a tool window at `anchor` can grow into: between the menu bar and the status
    /// bar, or between the stripes and beside the window on the other side.
    fn tool_window_space(&self, anchor: Anchor, window: &Window) -> f32 {
        let (width, height) = Self::viewport(window);
        let between_stripes = width - 2.0 * metrics::STRIPE_WIDTH;
        let shown = |anchor: Anchor| self.tool_windows.visible_at(anchor).map(|w| w.id());
        match anchor {
            Anchor::Bottom => {
                let status = if self.show_status_bar {
                    metrics::STATUS_BAR_HEIGHT
                } else {
                    0.0
                };
                height - metrics::MENU_BAR_HEIGHT - status
            }
            // The left window comes first; it leaves the right one its smallest size.
            Anchor::Left => {
                between_stripes - shown(Anchor::Right).map_or(0.0, |_| tool_window::MIN_SIZE)
            }
            Anchor::Right => {
                between_stripes
                    - shown(Anchor::Left).map_or(0.0, |id| {
                        self.tool_windows
                            .size(id, self.tool_window_space(Anchor::Left, window))
                    })
            }
        }
    }

    /// Gives a tool window a size; it is limited to what fits.
    fn resize_tool_window(&mut self, id: &str, size: f32, window: &Window) {
        let anchor = self
            .tool_windows
            .windows()
            .iter()
            .find(|w| w.id() == id)
            .map(|w| w.anchor());
        if let Some(anchor) = anchor {
            let space = self.tool_window_space(anchor, window);
            self.tool_windows.set_size(id, size, space);
        }
    }

    /// Resizes the dragged tool window to the pointer position.
    fn drag_to(&mut self, position: (f32, f32), window: &Window) {
        let Some(drag) = &self.drag else {
            return;
        };
        let size = tool_window::dragged_size(
            drag.anchor,
            drag.start_size,
            position.0 - drag.start.0,
            position.1 - drag.start.1,
        );
        let id = drag.id.clone();
        self.resize_tool_window(&id, size, window);
    }

    /// Runs an action chosen from a menu or typed as a shortcut, then applies the window actions
    /// it queued.
    fn perform(&mut self, action: &ActionId, window: &mut Window, cx: &mut Context<Self>) {
        self.shortcuts.perform(action);
        self.apply_performed(window, cx);
    }

    /// Applies the actions whose handlers ran since the last call.
    /// `Tools | Create Desktop Entry`: writes the entry and the icon off the UI thread and reports
    /// the outcome.
    fn create_desktop_entry(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let installed = cx
                .background_spawn(async move { crate::desktop_entry::install_for_current_user() })
                .await;
            this.update(cx, |this, cx| {
                let text = match installed {
                    Ok(installed) => {
                        tracing::info!(entry = %installed.entry.display(), "desktop entry created");
                        crate::desktop_entry::SUCCESS_MESSAGE.to_owned()
                    }
                    Err(err) => {
                        tracing::warn!(%err, "desktop entry creation failed");
                        format!("Desktop entry creation failed: {err}")
                    }
                };
                this.show_message(text, cx);
            })
            .ok();
        })
        .detach();
    }

    fn apply_performed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let performed = self.shortcuts.take_performed();
        if performed.is_empty() {
            return;
        }
        for action in performed {
            // The console's editor takes the editing actions.
            if self.console_focused(window, cx)
                && EDITOR_ACTIONS.contains(&action.as_str())
                && let Some(editor) = self.console_editor(cx)
            {
                editor.update(cx, |editor, cx| editor.perform(action.as_str(), cx));
                continue;
            }
            // The merge dialog's result is an editor; the rest of the window waits.
            if self.merge_dialog.is_some() && action.as_str() != "Exit" {
                if EDITOR_ACTIONS.contains(&action.as_str())
                    && let Some(editor) = self.merge_editor(cx)
                {
                    editor.update(cx, |editor, cx| editor.perform(action.as_str(), cx));
                }
                continue;
            }
            // The menu bar stays usable for closing the window only.
            if (self.trust_dialog.is_some()
                || self.push_dialog.is_some()
                || self.clone_dialog.is_some()
                || self.stash_dialog.is_some()
                || self.composer_dialog.is_some()
                || self.settings_dialog.is_some()
                || self.run_dialog.is_some()
                || self.worktree_dialog.is_some()
                || self.data_source_dialog.is_some()
                || self.ddl_dialog.is_some()
                || self.structure_dialog.is_some()
                || self.create_dialog.is_some()
                || self.import_dialog.is_some()
                || self.export_dialog.is_some()
                || self.tool_dialog.is_some()
                || self.compare_dialog.is_some()
                || self.new_project_dialog.is_some()
                || self.delete_dialog.is_some()
                || self.file_op_dialog.is_some()
                || self.branch_menu.is_some()
                || self.pull_dialog.is_some()
                || self.rollback_dialog.is_some()
                || self.merge_dialog.is_some())
                && action.as_str() != "Exit"
            {
                continue;
            }
            if self.perform_recent(action.as_str(), window, cx) {
                continue;
            }
            match action.as_str() {
                "Exit" => {
                    self.shut_down(window, cx);
                    cx.quit();
                }
                "SearchEverywhere" => {
                    self.open_search_everywhere(crate::search_everywhere::Tab::All, window, cx);
                }
                "GotoAction" => {
                    self.open_search_everywhere(crate::search_everywhere::Tab::Actions, window, cx);
                }
                "ShowLog" => match self.session.log_dir() {
                    Some(dir) => cx.open_with_system(dir),
                    None => self.show_message("No log files are written".to_owned(), cx),
                },
                "ShowSettings" => self.open_settings_dialog(window, cx),
                "editRunConfigurations" => self.open_run_config_dialog(window, cx),
                crate::desktop_entry::ACTION => self.create_desktop_entry(cx),
                "HideAllWindows" => self.tool_windows.toggle_hide_all(),
                "HideActiveWindow" => self.tool_windows.hide_active(),
                "EditorToggleUseSoftWraps"
                | "EditorToggleShowWhitespaces"
                | "EditorToggleShowIndentLines"
                | "EditorToggleShowLineNumbers" => self.toggle_appearance(&action, cx),
                "ViewStatusBar" => {
                    self.show_status_bar = !self.show_status_bar;
                    let state = Some(self.show_status_bar);
                    if let Err(err) = self.shortcuts.registry_mut().set_toggled(&action, state) {
                        tracing::warn!(%err, "failed to update the Status Bar toggle");
                    }
                }
                "OpenFile" => self.open_dialog(window, cx),
                "CloseProject" => self.close_project(window, cx),
                "Vcs.Push" => self.open_push_dialog(window, cx),
                "Git.Branches" => self.open_branch_menu(window, cx),
                "SplitVertically" => self.split_editor(true, window, cx),
                "SplitHorizontally" => self.split_editor(false, window, cx),
                "MoveTabRight" => self.move_tab_to_split(true, window, cx),
                "MoveTabDown" => self.move_tab_to_split(false, window, cx),
                "NextSplitter" => self.step_group(true, window, cx),
                "Unsplit" => self.unsplit(window, cx),
                "UnsplitAll" => self.unsplit_all(window, cx),
                "ChangeSplitOrientation" => self.change_split_orientation(cx),
                "PrevSplitter" => self.step_group(false, window, cx),
                "Git.Stash" => self.open_stash_dialog(window, cx),
                "com.jetbrains.php.composer.ComposerInitSupportAction" => {
                    self.open_composer_init(window, cx);
                }
                "ComposerAddDependencyAction" => self.open_composer_dependencies(window, cx),
                "ComposerShowLogAction" => self.show_composer_log(window, cx),
                "Git.Show.Stash" => self.show_stash(window, cx),
                "Git.Show.WorkingTrees" => self.show_worktrees(window, cx),
                "Git.CreateNewWorkingTree" => self.open_new_worktree(window, cx),
                "ChangesView.Revert" => self.open_rollback_dialog(window, cx),
                "Git.Fetch" => self.fetch(cx),
                "Git.Pull" => self.open_pull_dialog(window, cx),
                "Vcs.UpdateProject" => self.update_project(cx),
                "Vcs.ShowTabbedFileHistory" => self.show_history_of_active_file(window, cx),
                "Annotate" => self.toggle_annotation(cx),
                "NewScratchFile" => self.open_new_scratch(window, cx),
                "NewElement" => {
                    if let Some(folder) = self.new_element_folder(cx) {
                        self.open_new_element(folder, window, cx);
                    }
                }
                "CheckinProject" => {
                    // What is committed is what the editors show.
                    self.save_all_now(cx);
                    self.tool_windows.show("Commit");
                    self.tool_windows.activate("Commit");
                }
                "GotoFile" => self.open_go_to_file(window, cx),
                "RenameElement" => self.ask_rename_symbol(window, cx),
                "ReformatCode" => self.reformat_code(window, cx),
                "QuickJavaDoc" => self.show_quick_documentation(cx),
                "ParameterInfo" => self.show_parameter_info(cx),
                "OptimizeImports" => self.optimize_imports(window, cx),
                "ShowIntentionActions" => self.show_context_actions(window, cx),
                "ExtractMethod" => self.extract_method(window, cx),
                "IntroduceVariable" => self.introduce_variable(window, cx),
                "GotoNextError" => self.go_to_problem(true, cx),
                "GotoPreviousError" => self.go_to_problem(false, cx),
                "GotoClass" => {
                    self.open_search_everywhere(crate::search_everywhere::Tab::Classes, window, cx);
                }
                "GotoSymbol" => {
                    self.open_search_everywhere(crate::search_everywhere::Tab::Symbols, window, cx);
                }
                "GotoDeclaration" => {
                    if let Some(editor) = self.active_editor().cloned() {
                        self.go_to_declaration(&editor, None, window, cx);
                    }
                }
                "ShowUsages" => {
                    if let Some(editor) = self.active_editor().cloned() {
                        self.show_usages(&editor, window, cx);
                    }
                }
                "HighlightUsagesInFile" => {
                    if let Some(editor) = self.active_editor().cloned() {
                        self.highlight_usages(&editor, cx);
                    }
                }
                "FindUsages" => {
                    if let Some(editor) = self.active_editor().cloned() {
                        self.find_usages(&editor, window, cx);
                    }
                }
                "PasteMultiple" => self.open_paste_history(cx),
                "GotoLine" => self.open_go_to_line(window, cx),
                "Back" => self.navigate_history(false, window, cx),
                "Forward" => self.navigate_history(true, window, cx),
                "RecentLocations" => self.open_recent_locations(window, cx),
                "JumpToLastChange" => self.go_to_last_edit(window, cx),
                "ToggleLineBreakpoint" => self.toggle_breakpoint_here(cx),
                "Resume" => self.resume_debugging(cx),
                "Stop" => {
                    if !self.stop_run(cx) {
                        self.stop_debugging(cx);
                    }
                }
                "Run" => self.run_selected(running::RunMode::Run, window, cx),
                "PhprRunAllTests" => self.run_all_tests(window, cx),
                "Debug" => self.run_selected(running::RunMode::Debug, window, cx),
                "ChooseRunConfiguration" => {
                    self.open_run_chooser(running::RunChoice::Run, window, cx);
                }
                "ChooseDebugConfiguration" => {
                    self.open_run_chooser(running::RunChoice::Debug, window, cx);
                }
                "RunClass" => self.run_current_file(running::RunMode::Run, window, cx),
                "DebugClass" => self.run_current_file(running::RunMode::Debug, window, cx),
                "Rerun" => self.rerun(window, cx),
                "PhprCsFixerFixFile" => self.fix_with_cs_fixer(cx),
                id if composer_command(id).is_some() => {
                    if let Some(command) = composer_command(id) {
                        self.run_composer(&command, window, cx);
                    }
                }
                "PhprDebugPathMappings" => self.open_mappings_dialog(window, cx),
                "EvaluateExpression" => self.open_evaluate_dialog(
                    crate::evaluate_dialog::EvaluateMode::Evaluate,
                    window,
                    cx,
                ),
                "StepOver" => self.continue_debugging(phpr_debug::Control::StepOver, cx),
                "StepInto" => self.continue_debugging(phpr_debug::Control::StepInto, cx),
                "StepOut" => self.continue_debugging(phpr_debug::Control::StepOut, cx),
                "RunToCursor" => self.run_to_cursor(cx),
                "ShowExecutionPoint" => self.show_execution_point(window, cx),
                "PhpListenDebugAction" => self.toggle_listening(window, cx),
                "ToggleBookmark" => self.toggle_bookmark_here(None, cx),
                "ToggleBookmarkWithMnemonic" => self.choose_mnemonic(window, cx),
                "ShowBookmarks" => self.open_bookmarks(window, cx),
                other if other.starts_with("GotoBookmark") => {
                    if let Some(digit) = other.chars().last() {
                        self.go_to_mnemonic(digit, window, cx);
                    }
                }
                "Find" => self.open_search_bar(false, window, cx),
                "Replace" => self.open_search_bar(true, window, cx),
                "FindNext" => self.find_again(true, window, cx),
                "FindPrevious" => self.find_again(false, window, cx),
                "FindInPath" => self.open_find_dialog(FindMode::Find, window, cx),
                "ReplaceInPath" => self.open_find_dialog(FindMode::Replace, window, cx),
                "SaveAll" => self.save_all(cx),
                "NextTab" => self.select_neighbor_tab(true, window, cx),
                "PreviousTab" => self.select_neighbor_tab(false, window, cx),
                "PinActiveEditorTab" => self.toggle_pin_active_tab(cx),
                "Switcher" => {
                    let backwards = self.shift_held;
                    self.step_switcher(backwards, cx);
                }
                "CloseAllEditorsButActive" => self.close_tabs(CloseSet::Others, window, cx),
                "CloseAllEditors" => self.close_tabs(CloseSet::All, window, cx),
                "CloseAllUnpinnedEditors" => self.close_tabs(CloseSet::Unpinned, window, cx),
                "CloseAllToTheLeft" => self.close_tabs(CloseSet::ToTheLeft, window, cx),
                "CloseAllToTheRight" => self.close_tabs(CloseSet::ToTheRight, window, cx),
                "CloseContent" | "CloseActiveTab" => {
                    if let Some(index) = self.tabs.active_index() {
                        self.close_tab(index, window, cx);
                    }
                }
                other if EDITOR_ACTIONS.contains(&other) => {
                    if let Some(editor) = self.active_editor().cloned() {
                        editor.update(cx, |editor, cx| editor.perform(other, cx));
                    }
                }
                other => match self.tool_windows.id_for_action(other).map(str::to_owned) {
                    Some(id) => self.tool_windows.toggle(&id),
                    None => tracing::debug!(action = other, "window action without behavior"),
                },
            }
        }
        self.sync_focus(window, cx);
        // The layout may have changed; keep the file current without waiting for the window to close.
        self.persist(window);
        cx.notify();
    }

    /// The focus handle of the window root; it receives the keyboard shortcuts.
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    fn stripe_button(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let Some(tool_window) = self.tool_windows.windows().iter().find(|w| w.id() == id) else {
            return div().into_any_element();
        };
        let hover = color(ui.stripe_button_hover_background);
        let target = id.to_owned();
        let mut button = div()
            .id(SharedString::from(format!("stripe-{id}")))
            .w(px(metrics::STRIPE_BUTTON_SIZE))
            .h(px(metrics::STRIPE_BUTTON_SIZE))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.0))
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |this, _event: &ClickEvent, window, cx| {
                let id = target.clone();
                this.change_tool_windows(window, cx, |tool_windows| tool_windows.toggle(&id));
            }))
            .child(crate::icons::icon(
                crate::icons::tool_window_icon(tool_window.id()),
                crate::icons::STRIPE_ICON_SIZE,
                color(ui.foreground),
            ));
        if self.tool_windows.is_visible(id) {
            button = button.bg(color(ui.stripe_button_selected_background));
        }
        button.into_any_element()
    }

    /// A stripe with the buttons of the left-anchored windows on top and those of the bottom-anchored
    /// windows below, or the buttons of the right-anchored windows.
    fn stripe(
        &self,
        top: Option<Anchor>,
        bottom: Option<Anchor>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ui = &self.theme.ui;
        let mut group = |anchor: Option<Anchor>| {
            let ids: Vec<String> = anchor
                .map(|anchor| {
                    self.tool_windows
                        .windows()
                        .iter()
                        .filter(|w| w.anchor() == anchor)
                        .map(|w| w.id().to_owned())
                        .collect()
                })
                .unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(ids.iter().map(|id| self.stripe_button(id, cx)))
        };
        // The left stripe has the buttons of the left windows on top; the right one has none there.
        let is_left = top.is_some();
        let top = group(top);
        let bottom = group(bottom);
        let stripe = div()
            .flex()
            .flex_col()
            .flex_none()
            .justify_between()
            .items_center()
            .w(px(metrics::STRIPE_WIDTH))
            .py(px(4.0))
            .gap(px(2.0))
            .bg(color(ui.stripe_background))
            .border_color(color(ui.border))
            .child(top)
            .child(bottom);
        // A line at the inner edge shows where the stripe ends and a tool window begins: the stripe
        // and the body of a window have the same color, so the narrower header looked cut off.
        if is_left {
            stripe.border_r_1()
        } else {
            stripe.border_l_1()
        }
    }

    /// The panel of the visible tool window at `anchor` with its header and resize handle.
    fn tool_window_panel(
        &self,
        anchor: Anchor,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tool_window = self.tool_windows.visible_at(anchor)?;
        let ui = &self.theme.ui;
        let id = tool_window.id().to_owned();
        let size = self
            .tool_windows
            .size(&id, self.tool_window_space(anchor, window));
        let focused = self.tool_windows.active() == Some(id.as_str());
        let header_background = if focused {
            ui.tool_window_header_background
        } else {
            ui.tool_window_header_inactive_background
        };
        let hide_target = id.clone();
        let focus_target = id.clone();
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .flex_none()
            .h(px(metrics::TOOL_WINDOW_HEADER_HEIGHT))
            .px(px(12.0))
            .bg(color(header_background))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(tool_window.title().to_owned())
                    .children(
                        (id == "Terminal")
                            .then(|| self.terminal_header(cx))
                            .or_else(|| {
                                // The only tab so far; `Log` and `Worktrees` have their tickets.
                                (id == "Git").then(|| self.git_header(cx))
                            }),
                    ),
            )
            .children((id == "Project").then(|| self.project_buttons(cx)))
            .child(
                div()
                    .id(SharedString::from(format!("hide-{id}")))
                    .px(px(6.0))
                    .rounded(px(4.0))
                    .hover({
                        let hover = color(ui.hover_background);
                        move |style| style.bg(hover)
                    })
                    .on_click(cx.listener(move |this, _event: &ClickEvent, window, cx| {
                        let id = hide_target.clone();
                        this.change_tool_windows(window, cx, |tool_windows| tool_windows.hide(&id));
                    }))
                    .child("\u{2013}"),
            );
        let body = div()
            .flex_1()
            .min_h(px(0.0))
            .child(tool_window.content(&self.theme));
        let selector = format!("panel-{id}");
        let mut panel = div()
            .debug_selector(move || selector)
            .id(SharedString::from(format!("panel-{id}")))
            .flex()
            .flex_col()
            .flex_none()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                    let id = focus_target.clone();
                    this.change_tool_windows(window, cx, |tool_windows| tool_windows.activate(&id));
                }),
            )
            .child(header)
            .child(body);
        let border = color(ui.border);
        panel = match anchor {
            Anchor::Left => panel.w(px(size)).h_full().border_r_1().border_color(border),
            Anchor::Right => panel.w(px(size)).h_full().border_l_1().border_color(border),
            Anchor::Bottom => panel.h(px(size)).w_full().border_t_1().border_color(border),
        };
        let handle = self.resize_handle(&id, anchor, size, cx);
        let element = match anchor {
            Anchor::Left => div()
                .flex()
                .flex_row()
                .flex_none()
                .h_full()
                .child(panel)
                .child(handle),
            Anchor::Right => div()
                .flex()
                .flex_row()
                .flex_none()
                .h_full()
                .child(handle)
                .child(panel),
            Anchor::Bottom => div()
                .flex()
                .flex_col()
                .flex_none()
                .w_full()
                .child(handle)
                .child(panel),
        };
        Some(element.into_any_element())
    }

    /// The buttons of the Project view in the header of its tool window: `New`, `Expand Selected`,
    /// `Collapse All` and the menu of the options.
    fn project_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let icon_of = |name: IconName| icon(name, SMALL_ICON_SIZE, color(ui.foreground));
        let button = |id: &'static str| {
            div()
                .id(id)
                .px(px(5.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .hover(move |style| style.bg(hover))
        };
        div()
            .ml_auto()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .child(
                button("project-new")
                    .px(px(8.0))
                    .on_click(cx.listener(|this, _event: &ClickEvent, window, cx| {
                        if let Some(folder) = this.new_element_folder(cx) {
                            this.open_new_element(folder, window, cx);
                        }
                    }))
                    .child("+"),
            )
            .child(
                button("project-expand")
                    .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        this.project_view
                            .update(cx, |view, cx| view.expand_selected(cx));
                    }))
                    .child(icon_of(IconName::ChevronsUpDown)),
            )
            .child(
                button("project-collapse")
                    .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        this.project_view
                            .update(cx, |view, cx| view.collapse_all(cx));
                    }))
                    .child(icon_of(IconName::ChevronsDownUp)),
            )
            .child(
                button("project-options")
                    .on_click(cx.listener(|this, event: &ClickEvent, _window, cx| {
                        this.open_project_options(event.position(), cx);
                    }))
                    .child(icon_of(IconName::EllipsisVertical)),
            )
            .into_any_element()
    }

    /// The draggable edge between a tool window and the editor.
    fn resize_handle(
        &self,
        id: &str,
        anchor: Anchor,
        size: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = id.to_owned();
        let handle = div()
            .id(SharedString::from(format!("resize-{id}")))
            .flex_none()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                    this.drag = Some(ResizeDrag {
                        id: id.clone(),
                        anchor,
                        start: (f32::from(event.position.x), f32::from(event.position.y)),
                        start_size: size,
                    });
                    cx.stop_propagation();
                }),
            );
        let thickness = px(metrics::RESIZE_HANDLE_SIZE);
        match anchor {
            Anchor::Bottom => handle.h(thickness).w_full().cursor_row_resize(),
            Anchor::Left | Anchor::Right => handle.w(thickness).h_full().cursor_col_resize(),
        }
    }

    /// Opens the diff of a changed file; the others of the list can be stepped through.
    fn show_diff(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let files = self.commit.read(cx).diff_files();
        let (Some(repository), Some(index)) = (
            self.repository.clone(),
            files.iter().position(|file| file.name == path),
        ) else {
            return;
        };
        if !self.release_table(cx) {
            return;
        }
        // What is compared is what the editors show.
        self.save_all_now(cx);
        let theme = self.theme.clone();
        let syntax = self.kind.syntax_theme();
        let diff = cx.new(|cx| DiffView::new(theme, syntax, repository, files, index, cx));
        cx.subscribe_in(
            &diff,
            window,
            |this, _view, event, window, cx| match event {
                DiffViewEvent::Close => this.close_diff(window, cx),
                DiffViewEvent::Edit(path, line) => {
                    this.pending_goto = Some((path.clone(), *line, None));
                    this.open_file(path, window, cx);
                }
                DiffViewEvent::Blocks(name, blocks) => {
                    match blocks {
                        Blocks::Some(included, text) => this
                            .partial_commits
                            .insert(name.clone(), (included.clone(), text.clone())),
                        Blocks::All | Blocks::None => this.partial_commits.remove(name),
                    };
                    let on = !matches!(blocks, Blocks::None);
                    this.commit
                        .update(cx, |view, cx| view.set_checked(name, on, cx));
                    this.sync_partial_commits(cx);
                }
            },
        )
        .detach();
        self.diff = Some(diff);
        self.sync_partial_commits(cx);
        self.table = None;
        self.sql_console = None;
        self.diagram = None;
        self.change_tool_windows(window, cx, ToolWindows::deactivate);
    }

    fn close_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.diff = None;
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn editor_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = self.tabs.layout().clone();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .child(self.layout_view(&layout, cx))
    }

    /// The groups of the editor area as the layout arranges them.
    fn layout_view(&self, layout: &Layout, cx: &mut Context<Self>) -> AnyElement {
        match layout {
            Layout::Group(id) => self.group_view(*id, cx),
            Layout::Split {
                vertical,
                first,
                second,
            } => {
                let divider = div().flex_none().bg(color(self.theme.ui.border));
                let divider = if *vertical {
                    divider.w(px(1.0)).h_full()
                } else {
                    divider.h(px(1.0)).w_full()
                };
                let part = |layout: &Layout, cx: &mut Context<Self>| {
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(0.0))
                        .min_h(px(0.0))
                        .child(self.layout_view(layout, cx))
                };
                let split = div().flex().flex_1().min_w(px(0.0)).min_h(px(0.0));
                let split = if *vertical {
                    split.flex_row()
                } else {
                    split.flex_col()
                };
                split
                    .child(part(first, cx))
                    .child(divider)
                    .child(part(second, cx))
                    .into_any_element()
            }
        }
    }

    /// One group: its tab bar and the editor of its active tab.
    fn group_view(&self, id: GroupId, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let editor = &self.theme.editor;
        let body = div()
            .flex_1()
            .min_h(px(0.0))
            .bg(color(editor.background))
            .text_color(color(editor.foreground))
            .font_family(EDITOR_FONT)
            .text_size(px(f32::from(self.session.editor_settings().font_size)));
        let active = self.tabs.group(id).and_then(crate::tabs::Tabs::active);
        let body = match active {
            Some(active) => body.child(active.clone()),
            None => body
                .flex()
                .items_center()
                .justify_center()
                .text_color(color(ui.menu_disabled_foreground))
                .child("Open a file from the Project tool window"),
        };
        let composer_bar = active
            .and_then(|editor| editor.read(cx).path().map(Path::to_owned))
            .and_then(|path| self.composer_bar_view(Some(&path), cx));
        // The search bar belongs to the group that has the focus.
        let search = (self.tabs.active_id() == id)
            .then(|| self.active_search_bar(cx).cloned())
            .flatten();
        div()
            .id(SharedString::from(format!("editor-group-{id}")))
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            // A click anywhere in the group makes it the active one.
            .capture_any_mouse_down(cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                this.focus_group(id, window, cx);
            }))
            .child(self.tab_bar(id, cx))
            .children(composer_bar)
            .children(search)
            .child(body)
            .into_any_element()
    }

    fn status_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let ui = &self.theme.ui;
        let (caret, line_ending, encoding, title, notice) =
            match self.active_editor().map(|e| e.read(cx)) {
                Some(editor) => {
                    let position = editor.caret_position();
                    (
                        format!("{}:{}", position.line + 1, position.column + 1),
                        editor.line_ending_label().to_owned(),
                        editor.encoding_label(),
                        editor.file_name(),
                        editor.status_notice(),
                    )
                }
                None => (
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    None,
                ),
            };
        let notice = self
            .message
            .as_ref()
            .map(|(_, text)| text.clone())
            .or(notice);
        let project = self
            .project_view
            .read(cx)
            .project_name()
            .unwrap_or("PHPR")
            .to_owned();
        let breadcrumb = if title.is_empty() {
            project
        } else {
            format!("{project}  >  {title}")
        };
        let hover = color(ui.status_bar_hover_background);
        let widget = move |text: String| {
            div()
                .id(SharedString::from(format!("status-{text}")))
                .h_full()
                .flex()
                .items_center()
                .px(px(8.0))
                .hover(move |style| style.bg(hover))
                .child(text)
        };
        div()
            .debug_selector(|| "status-bar".to_owned())
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .flex_none()
            .h(px(metrics::STATUS_BAR_HEIGHT))
            .px(px(4.0))
            .bg(color(ui.status_bar_background))
            .text_color(color(ui.status_bar_foreground))
            .border_t_1()
            .border_color(color(ui.status_bar_border))
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .px(px(8.0))
                    .child(breadcrumb),
            )
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .children(notice.map(widget))
                    .children(self.debugging.status().map(widget))
                    .children(self.problem_summary(cx).map(|text| {
                        widget(text).on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.change_tool_windows(window, cx, |tool_windows| {
                                tool_windows.show("Problems");
                            });
                        }))
                    }))
                    .children(self.git.branch.clone().map(|branch| {
                        let counts = match (self.git.ahead, self.git.behind) {
                            (0, 0) => String::new(),
                            (ahead, 0) => format!(" \u{2191}{ahead}"),
                            (0, behind) => format!(" \u{2193}{behind}"),
                            (ahead, behind) => format!(" \u{2191}{ahead} \u{2193}{behind}"),
                        };
                        widget(format!("{branch}{counts}")).on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| {
                                this.open_branch_menu(window, cx);
                            },
                        ))
                    }))
                    .child(widget(caret))
                    .child(widget(line_ending))
                    .child(widget(encoding))
                    .child(widget("4 spaces".to_owned())),
            )
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.focus_after_dialog) {
            self.sync_focus(window, cx);
        }
        let ui = &self.theme.ui;
        let header = self.window_header(window, cx);
        let editor = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                    if this.tool_windows.has_focus() {
                        this.change_tool_windows(window, cx, ToolWindows::deactivate);
                    }
                }),
            )
            .child(match (&self.sql_console, &self.table, &self.diff) {
                _ if self.diagram.is_some() => div()
                    .flex_1()
                    .min_h(px(0.0))
                    .children(self.diagram.clone())
                    .into_any_element(),
                (Some(console), _, _) => div()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(console.clone())
                    .into_any_element(),
                (None, Some(table), _) => div()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(table.clone())
                    .into_any_element(),
                (None, None, Some(diff)) => div()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(diff.clone())
                    .into_any_element(),
                (None, None, None) => self.editor_area(cx).into_any_element(),
            });
        let mut upper = div().flex().flex_row().flex_1().min_h(px(0.0));
        if let Some(panel) = self.tool_window_panel(Anchor::Left, window, cx) {
            upper = upper.child(panel);
        }
        upper = upper.child(editor);
        if let Some(panel) = self.tool_window_panel(Anchor::Right, window, cx) {
            upper = upper.child(panel);
        }
        // As in PhpStorm without the widescreen layout: the bottom window spans the whole width,
        // the windows at the sides end above it.
        let mut center = div().flex().flex_col().flex_1().min_w(px(0.0)).child(upper);
        if let Some(panel) = self.tool_window_panel(Anchor::Bottom, window, cx) {
            center = center.child(panel);
        }
        let mut body = div().flex().flex_row().flex_1().min_h(px(0.0));
        body = body.child(self.stripe(Some(Anchor::Left), Some(Anchor::Bottom), cx));
        body = body.child(center);
        body = body.child(self.stripe(None, Some(Anchor::Right), cx));
        // Without a project and a file the Welcome screen takes the place of the tool windows.
        let welcome = self.welcome_visible(cx);
        if welcome {
            body = div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h(px(0.0))
                .child(self.welcome_view(cx));
        }
        let mut root = div()
            .track_focus(&self.focus)
            .capture_any_mouse_down(cx.listener(|this, _event: &MouseDownEvent, _window, _cx| {
                this.alt_pending = false;
                this.shortcuts.mouse_pressed();
                // A click anywhere settles the menus; no waiting switch may follow it.
                this.menu_hover_seq += 1;
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                // Also for keys a child consumes: Alt+key must not open the menu bar.
                this.alt_pending = false;
                // An open context menu takes the keys before the view under it.
                if this.context_menu.is_some() {
                    this.menu_key_down(event, window, cx);
                    cx.stop_propagation();
                    return;
                }
                if this.rollback_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.merge_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.pull_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.branch_menu_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.delete_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.clone_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.composer_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.stash_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.remote_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.settings_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.run_dialog_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.worktree_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.data_source_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.ddl_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.structure_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.create_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.import_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.export_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.tool_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.compare_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.new_project_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.file_op_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.new_element_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                // The modal question comes before everything else.
                if this.trust_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.push_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                // Before the shell and the IDE shortcuts see them.
                if this.terminal_tab_key_down(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.alt_pending = false;
                this.shift_held = event.keystroke.modifiers.shift;
                if this.console_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.paste_history_key_down(event, window, cx)
                    || this.switcher_key_down(event, window, cx)
                    || this.welcome_key_down(event, window, cx)
                {
                    cx.stop_propagation();
                    return;
                }
                if this.menu_key_down(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                // The shell gets its keys; AltGr combinations must not run actions.
                if this
                    .terminals
                    .active()
                    .is_some_and(|tab| tab.view.read(cx).focus_handle(cx).is_focused(window))
                    && !crate::terminal_view::keeps_ide_shortcut(&event.keystroke)
                {
                    return;
                }
                if this.shortcuts.on_key_down(&event.keystroke).is_some() {
                    // A used Ctrl shortcut must not type a character as well (Ctrl+Space would
                    // insert a space). With Alt it is left alone: AltGr is Ctrl+Alt on Windows.
                    let modifiers = event.keystroke.modifiers;
                    if modifiers.control && !modifiers.alt {
                        cx.stop_propagation();
                    }
                    this.apply_performed(window, cx);
                }
            }))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    let alt = event.modifiers.alt;
                    let only_alt = alt
                        && !event.modifiers.control
                        && !event.modifiers.shift
                        && !event.modifiers.platform;
                    if alt && !this.alt_held {
                        this.alt_pending = only_alt;
                    } else if !alt && this.alt_held && this.alt_pending {
                        this.navigator.alt_pressed();
                        this.alt_pending = false;
                        cx.notify();
                    }
                    this.alt_held = alt;
                    // Releasing Ctrl chooses the file in the switcher.
                    if !event.modifiers.control && this.switcher.is_some() {
                        this.finish_switcher(true, window, cx);
                    }
                    if this
                        .shortcuts
                        .on_modifiers_changed(&event.modifiers)
                        .is_some()
                    {
                        this.apply_performed(window, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, _window, cx| {
                    this.close_context_menu(cx);
                    if this.navigator.is_active() {
                        this.navigator.close_all();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if this.drag.is_none() {
                    return;
                }
                if event.pressed_button == Some(MouseButton::Left) {
                    let position = (f32::from(event.position.x), f32::from(event.position.y));
                    this.drag_to(position, window);
                    cx.notify();
                } else {
                    // The button was released outside the window.
                    this.drag = None;
                    this.persist(window);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, window, _cx| {
                    if this.drag.take().is_some() {
                        this.persist(window);
                    }
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(color(ui.background))
            .text_color(color(ui.foreground))
            .text_size(px(metrics::UI_FONT_SIZE))
            .child(header)
            .child(body);
        // The Welcome screen has no status bar, but its messages have to be seen.
        let status_bar = if welcome {
            self.message.is_some()
        } else {
            self.show_status_bar
        };
        if status_bar {
            root = root.child(self.status_bar(cx));
        }
        let overlay: Option<AnyElement> = self
            .popup
            .as_ref()
            .map(|popup| popup.clone().into_any_element())
            .or_else(|| {
                self.find_dialog
                    .as_ref()
                    .map(|dialog| dialog.clone().into_any_element())
            })
            .or_else(|| {
                self.evaluate_dialog
                    .as_ref()
                    .map(|dialog| dialog.clone().into_any_element())
            })
            .or_else(|| {
                self.incoming_dialog
                    .as_ref()
                    .map(|dialog| dialog.clone().into_any_element())
            })
            .or_else(|| {
                self.mappings_dialog
                    .as_ref()
                    .map(|dialog| dialog.clone().into_any_element())
            });
        if let Some(popup) = self.paste_history_popup(cx) {
            root = root.child(popup);
        }
        if let Some(switcher) = self.switcher_popup(cx) {
            root = root.child(switcher);
        }
        if let Some(popup) = overlay {
            // The backdrop closes the popup when it is clicked; the popup stops the click itself.
            root = root.child(
                div()
                    .id("popup-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .justify_center()
                    .items_start()
                    .pt(px(96.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                            if this.popup.is_some() {
                                this.close_popup(window, cx);
                            } else if this.find_dialog.is_some() {
                                this.close_find_dialog(window, cx);
                            } else if this.mappings_dialog.is_some() {
                                this.close_mappings_dialog(window, cx);
                            } else if this.evaluate_dialog.is_some() {
                                this.close_evaluate_dialog(window, cx);
                            }
                            // The question about a connection is answered with its buttons.
                        }),
                    )
                    .child(popup),
            );
        }
        // The widget library must not take Tab away from the modal dialog.
        if self.trust_dialog.is_some() {
            root = root.key_context(TRUST_CONTEXT);
        }
        if self.push_dialog.is_some() {
            root = root.key_context(PUSH_CONTEXT);
        }
        if self.clone_dialog.is_some() {
            root = root.key_context(CLONE_CONTEXT);
        }
        if self.composer_dialog.is_some() {
            root = root.key_context(COMPOSER_CONTEXT);
        }
        if self.stash_dialog.is_some() {
            root = root.key_context(STASH_CONTEXT);
        }
        if self.settings_dialog.is_some() || self.run_dialog.is_some() {
            root = root.key_context(SETTINGS_CONTEXT);
        }
        if self.worktree_dialog.is_some() {
            root = root.key_context(WORKTREE_CONTEXT);
        }
        if self.data_source_dialog.is_some()
            || self.ddl_dialog.is_some()
            || self.structure_dialog.is_some()
            || self.create_dialog.is_some()
            || self.import_dialog.is_some()
            || self.export_dialog.is_some()
            || self.tool_dialog.is_some()
            || self.compare_dialog.is_some()
            || self.remote_dialog.is_some()
        {
            root = root.key_context(DATA_SOURCE_CONTEXT);
        }
        if self.new_project_dialog.is_some() {
            root = root.key_context(NEW_PROJECT_CONTEXT);
        }
        root.children(self.value_popup_overlay())
            .children(self.problem_tooltip_overlay())
            .children(self.quick_doc_overlay())
            .children(self.param_hint_overlay())
            .children(self.rollback_overlay(cx))
            .children(self.merge_overlay())
            .children(self.pull_overlay(cx))
            .children(self.branch_menu_overlay(cx))
            .children(self.delete_overlay(cx))
            .children(self.file_op_overlay(cx))
            .children(self.clone_overlay(cx))
            .children(self.stash_overlay(cx))
            .children(self.composer_overlay(cx))
            .children(self.settings_overlay(cx))
            .children(self.remote_overlay(cx))
            .children(self.run_dialog_overlay(cx))
            .children(self.worktree_overlay(cx))
            .children(self.data_source_overlay(cx))
            .children(self.ddl_overlay(cx))
            .children(self.structure_overlay(cx))
            .children(self.create_overlay(cx))
            .children(self.import_overlay(cx))
            .children(self.export_overlay(cx))
            .children(self.tool_overlay(cx))
            .children(self.compare_overlay(cx))
            .children(self.new_project_overlay(cx))
            .children(self.new_element_overlay(cx))
            .children(self.context_menu_overlay(cx))
            .children(self.push_overlay(cx))
            .children(self.trust_overlay(cx))
    }
}

/// Converts a theme color to a GPUI color.
pub(crate) fn color(color: Color) -> gpui_kit::gpui::Rgba {
    rgba(color.to_rgba_u32())
}
