//! Context menus. They are drawn and driven like the menus of the menu bar (separators,
//! submenus, shortcuts, mnemonics, arrow keys), for something under the mouse or the selection.

use std::path::{Path, PathBuf};

use super::running::RunMode;
use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClipboardItem, Context, Entity, Focusable as _, IntoElement,
    ParentElement, Pixels, Point, Styled, Window, anchored, deferred,
};
use phpr_keymap::{ActionId, MainMenu, Menu, MenuHost, MenuItem, MenuNavigator};
use phpr_project::WslPath;
use phpr_project::testing::Selection;
use phpr_settings::{ProjectSort, ProjectViewSettings};
use phpr_vcs::Worktree;

use super::detected_databases::detected_label;
use super::new_element::TEMPLATE_ACTIONS;
use super::{FileStatus, MainWindow};
use crate::commit_view::Change;
use crate::editor_view::EditorView;
use crate::find_dialog::FindMode;
use crate::tabs::CloseSet;

/// The actions of the Project view's menu. Every one of them has behavior.
const PROJECT_ACTIONS: [&str; 16] = [
    "Vcs.ShowTabbedFileHistory",
    "$Cut",
    "$Copy",
    "$Paste",
    "CopyAbsolutePath",
    "CopyFileName",
    "CopyContentRootPath",
    "PHPR.CopyWslPath",
    "RenameElement",
    "$Delete",
    "FindInPath",
    "ReplaceInPath",
    "ShowBookmarks",
    "Terminal.OpenInTerminal",
    "RevealIn",
    "SynchronizeCurrentFile",
];

/// The actions of the menu of the Commit window's Changes tree. `Check In Files`, `Move to
/// Another Changelist`, the changelists, `Create Patch`, `Shelve Changes` and the group of the
/// version control systems are left out (see `docs/parity/git.md`).
const CHANGES_ACTIONS: [&str; 10] = [
    "ChangesView.Revert",
    "Diff.ShowDiff",
    "EditSource",
    "CopyAbsolutePath",
    "CopyFileName",
    "CopyContentRootPath",
    "PHPR.CopyWslPath",
    "$Delete",
    "ChangesView.AddUnversioned",
    "Vcs.ShowTabbedFileHistory",
];

/// The actions of the menu of a worktree. `Open Review` is left out: PHPR has no reviews.
const WORKTREE_ACTIONS: [&str; 3] = [
    "Git.WorkingTrees.Open",
    "Git.WorkingTrees.ToggleLock",
    "$Delete",
];

/// The ids of the entries for databases that were found: this and a number (at most
/// [`DETECTED_ENTRIES`]).
const DETECTED_PREFIX: &str = "PHPR.DataSource.Detected";

/// How many found databases the `+` menu lists.
pub(super) const DETECTED_ENTRIES: usize = 10;

/// The actions of the menus of the Database tool window.
const DATABASE_ACTIONS: [&str; 28] = [
    "PHPR.DataSource.Diagram",
    "PHPR.DataSource.Compare",
    "PHPR.DataSource.Dump",
    "PHPR.DataSource.Restore",
    "PHPR.DataSource.Level1",
    "PHPR.DataSource.Level2",
    "PHPR.DataSource.Level3",
    "PHPR.DataSource.Statistics",
    "PHPR.DataSource.Errors",
    "PHPR.DataSource.Export",
    "PHPR.DataSource.Import",
    "PHPR.DataSource.CopyTable",
    "PHPR.DataSource.NewTable",
    "PHPR.DataSource.NewColumn",
    "PHPR.DataSource.NewIndex",
    "PHPR.DataSource.Truncate",
    "RenameElement",
    "PHPR.DataSource.ShowDdl",
    "PHPR.DataSource.CopyDdl",
    "PHPR.DataSource.OpenConsole",
    "PHPR.DataSource.OpenTable",
    "PHPR.DataSource.Refresh",
    "$Copy",
    "PHPR.DataSource.MariaDb",
    "PHPR.DataSource.MySql",
    "PHPR.DataSource.Sqlite",
    "PHPR.DataSource.Properties",
    "$Delete",
];

/// The actions of the Terminal's menu (`Terminal.ReworkedTerminalContextMenu`). `Find` and
/// `Paste from History...` are left out: the terminal has no search and no clipboard history yet.
const TERMINAL_ACTIONS: [&str; 10] = [
    "Terminal.NewTab",
    "Terminal.CloseTab",
    "Terminal.CopySelectedText",
    "Terminal.Paste",
    "Terminal.SelectAll",
    "Terminal.ClearBuffer",
    "Terminal.PageUp",
    "Terminal.PageDown",
    "Terminal.LineUp",
    "Terminal.LineDown",
];

/// The actions of the menu of the run icon of a test: `Run 'name'` and `Debug 'name'`.
const TEST_ACTIONS: [&str; 2] = ["RunClass", "DebugClass"];

/// The actions of the menu of an editor tab. Entries of PhpStorm's menu that PHPR cannot do yet are
/// left out (see `docs/parity/editor-tabs.md`).
const TAB_ACTIONS: [&str; 14] = [
    "CloseContent",
    "CloseAllEditorsButActive",
    "CloseAllEditors",
    "CloseAllUnmodifiedEditors",
    "CopyAbsolutePath",
    "CopyFileName",
    "CopyContentRootPath",
    "PHPR.CopyWslPath",
    "PinActiveEditorTab",
    "KeepTabOpen",
    "ShowBookmarks",
    "RevealIn",
    "Terminal.OpenInTerminal",
    "RenameFile",
];

/// The actions of the options menu of the Project view (`⋮`).
const OPTION_ACTIONS: [&str; 11] = [
    "ProjectView.OpenInPreviewTab",
    "ProjectView.AutoscrollToSource",
    "ProjectView.OpenDirectoriesWithSingleClick",
    "ProjectView.AutoscrollFromSource",
    "ViewInplaceComments",
    "ProjectView.SortByName",
    "ProjectView.SortByType",
    "ProjectView.SortByTimeDescending",
    "ProjectView.SortByTimeAscending",
    "ProjectView.FoldersAlwaysOnTop",
    "SpeedSearch",
];

/// What a context menu was opened for.
enum ContextTarget {
    /// The `⋮` menu of the Project view.
    ProjectOptions,
    /// A file or folder of the Project view.
    Path(PathBuf),
    /// The shown Terminal tab.
    Terminal,
    /// The editor tab at this index.
    Tab(usize),
    /// The run icon of a test: what `Run` and `Debug` start.
    TestMark(phpr_project::testing::Selection),
    /// A recent project of the Welcome screen.
    RecentProject(String),
    /// A file of the Commit window's Changes tree.
    Change(Change),
    /// A worktree of the `Worktrees` tab.
    Worktree(Worktree),
    /// The `+` of the Database tool window, with the databases found in the project.
    DataSourceNew(Vec<phpr_project::DatabaseCandidate>),
    /// The data source with this id.
    DataSource(String),
    /// A row below the data source with this id: its name is what `Copy` takes.
    DataSourceNode {
        /// The id of the data source.
        id: String,
        /// The name of the row.
        name: String,
        /// The object the row is, if it is a table, a view, a column or an index.
        object: Option<phpr_db::Object>,
        /// The schema, for a schema or its `tables` folder.
        schema: Option<String>,
    },
}

/// The open context menu.
pub(super) struct ContextMenu {
    /// The menu as the only one of a menu bar, which the navigator understands.
    pub(super) menu: MainMenu,
    pub(super) navigator: MenuNavigator,
    position: Point<Pixels>,
    target: ContextTarget,
    /// Entries shown greyed out, for example `Copy` without a selection.
    pub(super) unavailable: Vec<ActionId>,
    /// Entries this menu words differently than the action's own text.
    texts: Vec<(ActionId, &'static str)>,
    /// Entries worded with a name, such as `Run 'testAdd()'`.
    named: Vec<(ActionId, String)>,
}

impl ContextMenu {
    /// The text this menu gives the entry, if it differs from the action's.
    pub(super) fn text_of(&self, action: &ActionId) -> Option<String> {
        self.texts
            .iter()
            .find(|(id, _)| id == action)
            .map(|(_, text)| (*text).to_owned())
            .or_else(|| {
                self.named
                    .iter()
                    .find(|(id, _)| id == action)
                    .map(|(_, text)| text.clone())
            })
    }
}

/// Everything listed in a context menu can be chosen.
pub(super) struct ContextHost<'a>(pub(super) &'a dyn MenuHost, pub(super) &'a [ActionId]);

impl MenuHost for ContextHost<'_> {
    fn is_available(&self, action: &ActionId) -> bool {
        let listed = PROJECT_ACTIONS.contains(&action.as_str())
            || crate::shortcuts::WELCOME_ACTIONS.contains(&action.as_str())
            || TERMINAL_ACTIONS.contains(&action.as_str())
            || TAB_ACTIONS.contains(&action.as_str())
            || TEST_ACTIONS.contains(&action.as_str())
            || CHANGES_ACTIONS.contains(&action.as_str())
            || WORKTREE_ACTIONS.contains(&action.as_str())
            || DATABASE_ACTIONS.contains(&action.as_str())
            || action.as_str().starts_with(DETECTED_PREFIX)
            || OPTION_ACTIONS.contains(&action.as_str())
            || TEMPLATE_ACTIONS
                .iter()
                .any(|(id, _)| *id == action.as_str());
        listed && !self.1.contains(action)
    }

    fn mnemonic(&self, action: &ActionId) -> Option<char> {
        self.0.mnemonic(action)
    }
}

fn action(id: &str) -> MenuItem {
    MenuItem::Action(ActionId::new(id))
}

fn submenu(id: &str, text: &str, mnemonic: char, items: Vec<MenuItem>) -> MenuItem {
    MenuItem::Submenu(Menu {
        id: id.to_owned(),
        text: text.to_owned(),
        mnemonic: Some(mnemonic),
        items,
    })
}

/// `Copy Path/Reference...`: the absolute path, the file name, the path from the project root and,
/// in a WSL distribution, the Linux path.
fn copy_reference_menu() -> MenuItem {
    MenuItem::Submenu(Menu {
        id: "CopyReferencePopupGroup".to_owned(),
        text: "Copy Path/Reference\u{2026}".to_owned(),
        mnemonic: None,
        items: vec![
            action("CopyAbsolutePath"),
            action("CopyFileName"),
            MenuItem::Separator,
            action("CopyContentRootPath"),
            action("PHPR.CopyWslPath"),
        ],
    })
}

/// A submenu without a mnemonic, as the options menu of the Project view has none.
fn plain_submenu(id: &str, text: &str, items: Vec<MenuItem>) -> MenuItem {
    MenuItem::Submenu(Menu {
        id: id.to_owned(),
        text: text.to_owned(),
        mnemonic: None,
        items,
    })
}

/// The `⋮` menu of the Project view: `Behavior`, `Appearance`, `Sort By` and `Speed Search`. What
/// PHPR cannot do (`Edit Scopes`, view modes, `Group Tabs`, moving and resizing the tool window,
/// `Help`) is left out.
fn project_options_menu() -> MainMenu {
    MainMenu {
        menus: vec![Menu {
            id: "ProjectView.ToolWindow.SecondaryActions".to_owned(),
            text: String::new(),
            mnemonic: None,
            items: vec![
                plain_submenu(
                    "ProjectView.ToolWindow.Behavior.Actions",
                    "Behavior",
                    vec![
                        action("ProjectView.OpenInPreviewTab"),
                        action("ProjectView.AutoscrollToSource"),
                        action("ProjectView.OpenDirectoriesWithSingleClick"),
                        action("ProjectView.AutoscrollFromSource"),
                    ],
                ),
                plain_submenu(
                    "ProjectView.ToolWindow.Appearance.Actions",
                    "Appearance",
                    vec![action("ViewInplaceComments")],
                ),
                plain_submenu(
                    "ProjectView.ToolWindow.Sort.Actions",
                    "Sort By",
                    vec![
                        action("ProjectView.SortByName"),
                        action("ProjectView.SortByType"),
                        action("ProjectView.SortByTimeDescending"),
                        action("ProjectView.SortByTimeAscending"),
                        MenuItem::Separator,
                        action("ProjectView.FoldersAlwaysOnTop"),
                    ],
                ),
                MenuItem::Separator,
                action("SpeedSearch"),
            ],
        }],
    }
}

/// Which entries of the options menu are checked for these options.
fn option_checks(options: &ProjectViewSettings) -> [(&'static str, bool); 10] {
    [
        ("ProjectView.OpenInPreviewTab", options.preview_tab),
        (
            "ProjectView.AutoscrollToSource",
            options.open_files_with_single_click,
        ),
        (
            "ProjectView.OpenDirectoriesWithSingleClick",
            options.open_directories_with_single_click,
        ),
        (
            "ProjectView.AutoscrollFromSource",
            options.always_select_opened_file,
        ),
        ("ViewInplaceComments", options.show_file_details),
        (
            "ProjectView.SortByName",
            options.sort_by == ProjectSort::Name,
        ),
        (
            "ProjectView.SortByType",
            options.sort_by == ProjectSort::Type,
        ),
        (
            "ProjectView.SortByTimeDescending",
            options.sort_by == ProjectSort::ModifiedNewestFirst,
        ),
        (
            "ProjectView.SortByTimeAscending",
            options.sort_by == ProjectSort::ModifiedOldestFirst,
        ),
        (
            "ProjectView.FoldersAlwaysOnTop",
            options.folders_always_on_top,
        ),
    ]
}

/// What choosing an entry of the options menu does to the options. `None`: not an option.
fn changed_option(action: &str, mut options: ProjectViewSettings) -> Option<ProjectViewSettings> {
    match action {
        "ProjectView.OpenInPreviewTab" => options.preview_tab = !options.preview_tab,
        "ProjectView.AutoscrollToSource" => {
            options.open_files_with_single_click = !options.open_files_with_single_click;
        }
        "ProjectView.OpenDirectoriesWithSingleClick" => {
            options.open_directories_with_single_click =
                !options.open_directories_with_single_click;
        }
        "ProjectView.AutoscrollFromSource" => {
            options.always_select_opened_file = !options.always_select_opened_file;
        }
        "ViewInplaceComments" => options.show_file_details = !options.show_file_details,
        "ProjectView.SortByName" => options.sort_by = ProjectSort::Name,
        "ProjectView.SortByType" => options.sort_by = ProjectSort::Type,
        "ProjectView.SortByTimeDescending" => options.sort_by = ProjectSort::ModifiedNewestFirst,
        "ProjectView.SortByTimeAscending" => options.sort_by = ProjectSort::ModifiedOldestFirst,
        "ProjectView.FoldersAlwaysOnTop" => {
            options.folders_always_on_top = !options.folders_always_on_top;
        }
        _ => return None,
    }
    Some(options)
}

/// PhpStorm's menu of the Project view, with the entries PHPR can perform, in its order.
/// The entries of the Project view's menu that need exactly one item.
const SINGLE_ITEM_ACTIONS: [&str; 6] = [
    "RenameElement",
    "FindInPath",
    "ReplaceInPath",
    "Vcs.ShowTabbedFileHistory",
    "Terminal.OpenInTerminal",
    "RevealIn",
];

fn project_menu() -> MainMenu {
    MainMenu {
        menus: vec![Menu {
            id: "ProjectViewPopupMenu".to_owned(),
            text: String::new(),
            mnemonic: None,
            items: vec![
                submenu(
                    "NewGroup",
                    "New",
                    'N',
                    TEMPLATE_ACTIONS.iter().map(|(id, _)| action(id)).collect(),
                ),
                MenuItem::Separator,
                action("$Cut"),
                action("$Copy"),
                copy_reference_menu(),
                action("$Paste"),
                MenuItem::Separator,
                action("FindInPath"),
                action("ReplaceInPath"),
                MenuItem::Separator,
                submenu(
                    "GitGroup",
                    "Git",
                    'G',
                    vec![action("Vcs.ShowTabbedFileHistory")],
                ),
                action("RenameElement"),
                action("$Delete"),
                MenuItem::Separator,
                submenu("Bookmarks", "Bookmarks", 'B', vec![action("ShowBookmarks")]),
                MenuItem::Separator,
                action("RunClass"),
                action("DebugClass"),
                MenuItem::Separator,
                submenu(
                    "RevealGroup",
                    "Open In",
                    'O',
                    vec![action("RevealIn"), action("Terminal.OpenInTerminal")],
                ),
                MenuItem::Separator,
                action("SynchronizeCurrentFile"),
            ],
        }],
    }
}

/// PhpStorm's menu of the Changes tree (`ChangesViewPopupMenu`), with the entries PHPR can
/// perform, in its order.
fn changes_menu() -> MainMenu {
    MainMenu {
        menus: vec![Menu {
            id: "ChangesViewPopupMenu".to_owned(),
            text: String::new(),
            mnemonic: None,
            items: vec![
                action("ChangesView.Revert"),
                action("Diff.ShowDiff"),
                action("EditSource"),
                copy_reference_menu(),
                MenuItem::Separator,
                action("$Delete"),
                action("ChangesView.AddUnversioned"),
                MenuItem::Separator,
                submenu(
                    "GitGroup",
                    "Git",
                    'G',
                    vec![action("Vcs.ShowTabbedFileHistory")],
                ),
            ],
        }],
    }
}

/// PhpStorm's menu of a worktree (`Git.WorkingTrees.ToolwindowGroup.Popup`), in its order.
fn worktree_menu() -> MainMenu {
    MainMenu {
        menus: vec![Menu {
            id: "Git.WorkingTrees.ToolwindowGroup.Popup".to_owned(),
            text: String::new(),
            mnemonic: None,
            items: vec![
                action("Git.WorkingTrees.Open"),
                action("Git.WorkingTrees.ToggleLock"),
                MenuItem::Separator,
                action("$Delete"),
            ],
        }],
    }
}

/// The entries of a worktree's menu that do not apply to it.
fn worktree_unavailable(tree: &Worktree) -> Vec<ActionId> {
    let mut off = Vec::new();
    if tree.current || tree.prunable.is_some() {
        off.push(ActionId::new("Git.WorkingTrees.Open"));
    }
    // The open one and the one with the repository can be neither locked nor deleted.
    if tree.main || tree.current {
        off.push(ActionId::new("Git.WorkingTrees.ToggleLock"));
        off.push(ActionId::new("$Delete"));
    }
    off
}

/// The entries of the Changes tree's menu that do not apply to a file with this status.
/// `in_project` is whether the file is below the project root, `in_wsl` whether it is in a WSL
/// distribution.
fn changes_unavailable(status: FileStatus, in_project: bool, in_wsl: bool) -> Vec<ActionId> {
    let mut off = Vec::new();
    let mut add = |id: &str, condition: bool| {
        if condition {
            off.push(ActionId::new(id));
        }
    };
    // A conflict is resolved, not rolled back or compared; its own buttons do that.
    add("ChangesView.Revert", status == FileStatus::Conflict);
    add("Diff.ShowDiff", status == FileStatus::Conflict);
    // A deleted file is not there to open or delete.
    add("EditSource", status == FileStatus::Deleted);
    add("$Delete", status == FileStatus::Deleted);
    add(
        "ChangesView.AddUnversioned",
        status != FileStatus::Untracked,
    );
    add("CopyContentRootPath", !in_project);
    add("PHPR.CopyWslPath", !in_wsl);
    off
}

/// The `+` menu of the Database tool window: `Data Source` with the kinds PHPR can connect to.
fn data_source_new_menu(detected: usize) -> MainMenu {
    let mut items = vec![submenu(
        "DataSourceGroup",
        "Data Source",
        'D',
        vec![
            action("PHPR.DataSource.MariaDb"),
            action("PHPR.DataSource.MySql"),
            action("PHPR.DataSource.Sqlite"),
        ],
    )];
    // The databases of the project: its `.env`, its Compose file and the running containers.
    if detected > 0 {
        items.push(submenu(
            "DataSourceDetectedGroup",
            "From Project and Docker",
            'P',
            (0..detected.min(DETECTED_ENTRIES))
                .map(|index| action(&format!("{DETECTED_PREFIX}{index}")))
                .collect(),
        ));
    }
    MainMenu {
        menus: vec![Menu {
            id: "DatabaseView.NewActions".to_owned(),
            text: String::new(),
            mnemonic: None,
            items,
        }],
    }
}

/// `Diagrams >`: the structure as boxes and lines.
fn diagrams_menu() -> MenuItem {
    submenu(
        "DataSourceDiagrams",
        "Diagrams",
        'D',
        vec![action("PHPR.DataSource.Diagram")],
    )
}

/// `Tools >`: dump and restore with the program of the database.
fn tools_menu() -> MenuItem {
    submenu(
        "DataSourceTools",
        "Tools",
        'T',
        vec![
            action("PHPR.DataSource.Dump"),
            action("PHPR.DataSource.Restore"),
        ],
    )
}

/// The entries of `Tools` worded after the program of the kind of database.
fn tool_texts(kind: phpr_db::Kind) -> Vec<(ActionId, &'static str)> {
    let (dump, restore) = if kind == phpr_db::Kind::Sqlite {
        ("Dump with 'sqlite3'...", "Restore with 'sqlite3'...")
    } else {
        ("Dump with 'mysqldump'...", "Restore with 'mysql'...")
    };
    vec![
        (ActionId::new("PHPR.DataSource.Dump"), dump),
        (ActionId::new("PHPR.DataSource.Restore"), restore),
    ]
}

/// `Introspection Level >`: how much of the schemas the tree reads.
fn introspection_menu() -> MenuItem {
    submenu(
        "DataSourceIntrospection",
        "Introspection Level",
        'I',
        vec![
            action("PHPR.DataSource.Level1"),
            action("PHPR.DataSource.Level2"),
            action("PHPR.DataSource.Level3"),
        ],
    )
}

/// The entries of `Introspection Level` worded after the levels, the current one marked.
fn level_texts(current: phpr_db::IntrospectionLevel) -> Vec<(ActionId, String)> {
    [
        (1, "Level 1: names"),
        (2, "Level 2: columns"),
        (3, "Level 3: everything"),
    ]
    .into_iter()
    .map(|(number, text)| {
        let mark = if current.number() == number {
            "\u{2713} "
        } else {
            "   "
        };
        (
            ActionId::new(&format!("PHPR.DataSource.Level{number}")),
            format!("{mark}{text}"),
        )
    })
    .collect()
}

/// The menu of a data source.
fn data_source_menu() -> MainMenu {
    MainMenu {
        menus: vec![Menu {
            id: "DatabaseViewPopupMenu".to_owned(),
            text: String::new(),
            mnemonic: None,
            items: vec![
                action("PHPR.DataSource.OpenConsole"),
                MenuItem::Separator,
                action("PHPR.DataSource.Refresh"),
                action("PHPR.DataSource.Properties"),
                introspection_menu(),
                tools_menu(),
                submenu(
                    "DataSourceDiagnostics",
                    "Diagnostics",
                    'D',
                    vec![
                        action("PHPR.DataSource.Statistics"),
                        action("PHPR.DataSource.Errors"),
                    ],
                ),
                MenuItem::Separator,
                action("$Delete"),
            ],
        }],
    }
}

/// The menu of a schema, table, column, key or index.
fn data_source_node_menu(
    object: Option<&phpr_db::Object>,
    schema: bool,
    can_rename: bool,
) -> MainMenu {
    use phpr_db::Object;
    let table = matches!(object, Some(Object::Table { .. } | Object::View { .. }));
    let mut items = Vec::new();
    // `New`: a table in a schema, a column or an index of a table.
    let mut new = Vec::new();
    if schema {
        new.push(action("PHPR.DataSource.NewTable"));
    }
    if matches!(object, Some(Object::Table { .. })) {
        new.push(action("PHPR.DataSource.NewColumn"));
        new.push(action("PHPR.DataSource.NewIndex"));
    }
    if !new.is_empty() {
        items.push(submenu("DataSourceNew", "New", 'N', new));
        items.push(MenuItem::Separator);
    }
    if table {
        items.push(action("PHPR.DataSource.OpenTable"));
        items.push(MenuItem::Separator);
        items.push(submenu(
            "DataSourceSqlScripts",
            "SQL Scripts",
            'S',
            vec![
                action("PHPR.DataSource.ShowDdl"),
                action("PHPR.DataSource.CopyDdl"),
            ],
        ));
        items.push(MenuItem::Separator);
    }
    if matches!(object, Some(Object::Table { .. } | Object::View { .. })) {
        let mut transfer = vec![action("PHPR.DataSource.Export")];
        if matches!(object, Some(Object::Table { .. })) {
            transfer.push(action("PHPR.DataSource.Import"));
        }
        items.push(submenu(
            "DataSourceImportExport",
            "Import/Export",
            'I',
            transfer,
        ));
    }
    if matches!(object, Some(Object::Table { .. })) {
        items.push(submenu(
            "DataSourceCopyPaste",
            "Copy/Paste",
            'C',
            vec![action("PHPR.DataSource.CopyTable")],
        ));
    }
    items.push(action("PHPR.DataSource.Refresh"));
    if schema || matches!(object, Some(Object::Table { .. } | Object::View { .. })) {
        items.push(diagrams_menu());
    }
    if schema {
        items.push(action("PHPR.DataSource.Compare"));
        items.push(introspection_menu());
        items.push(tools_menu());
    }
    if object.is_some() && can_rename {
        items.push(action("RenameElement"));
    }
    if matches!(object, Some(Object::Table { .. })) {
        items.push(MenuItem::Separator);
        items.push(submenu(
            "DataSourceObjectActions",
            "Object Actions",
            'O',
            vec![action("PHPR.DataSource.Truncate")],
        ));
    }
    items.push(MenuItem::Separator);
    items.push(action("$Copy"));
    if object.is_some() {
        items.push(MenuItem::Separator);
        items.push(action("$Delete"));
    }
    MainMenu {
        menus: vec![Menu {
            id: "DatabaseViewPopupMenu.Node".to_owned(),
            text: String::new(),
            mnemonic: None,
            items,
        }],
    }
}

/// PhpStorm's context menu of the Terminal, with the entries PHPR can perform, in its order.
fn terminal_menu() -> MainMenu {
    MainMenu {
        menus: vec![Menu {
            id: "Terminal.ReworkedTerminalContextMenu".to_owned(),
            text: String::new(),
            mnemonic: None,
            items: vec![
                action("Terminal.NewTab"),
                action("Terminal.CloseTab"),
                MenuItem::Separator,
                action("Terminal.CopySelectedText"),
                action("Terminal.Paste"),
                action("Terminal.SelectAll"),
                MenuItem::Separator,
                action("Terminal.ClearBuffer"),
                action("Terminal.PageUp"),
                action("Terminal.PageDown"),
                MenuItem::Separator,
                action("Terminal.LineUp"),
                action("Terminal.LineDown"),
            ],
        }],
    }
}

/// PhpStorm's menu of an editor tab, with the entries PHPR can perform, in its order.
/// The menu of the run icon of a test.
fn test_mark_menu() -> MainMenu {
    MainMenu {
        menus: vec![Menu {
            id: "RunContextGroup".to_owned(),
            text: String::new(),
            mnemonic: None,
            items: vec![action("RunClass"), action("DebugClass")],
        }],
    }
}

fn tab_menu() -> MainMenu {
    MainMenu {
        menus: vec![Menu {
            id: "EditorTabPopupMenu".to_owned(),
            text: String::new(),
            mnemonic: None,
            items: vec![
                action("CloseContent"),
                action("CloseAllEditorsButActive"),
                action("CloseAllEditors"),
                action("CloseAllUnmodifiedEditors"),
                MenuItem::Separator,
                copy_reference_menu(),
                MenuItem::Separator,
                action("SplitVertically"),
                action("MoveTabRight"),
                action("SplitHorizontally"),
                action("MoveTabDown"),
                action("ChangeSplitOrientation"),
                action("Unsplit"),
                action("UnsplitAll"),
                MenuItem::Separator,
                action("PinActiveEditorTab"),
                action("KeepTabOpen"),
                MenuItem::Separator,
                submenu("Bookmarks", "Bookmarks", 'B', vec![action("ShowBookmarks")]),
                MenuItem::Separator,
                submenu(
                    "RevealGroup",
                    "Open In",
                    'O',
                    vec![action("RevealIn"), action("Terminal.OpenInTerminal")],
                ),
                MenuItem::Separator,
                action("RenameFile"),
            ],
        }],
    }
}

/// How the entry that shows a folder in the file manager is worded on this system.
fn file_manager_text() -> &'static str {
    if cfg!(target_os = "windows") {
        "Show in Explorer"
    } else if cfg!(target_os = "macos") {
        "Reveal in Finder"
    } else {
        "Show in Files"
    }
}

/// A glob that matches exactly this name.
fn escape_glob(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '*' | '?' | '[' | ']' | '{' | '}' => format!("[{c}]"),
            other => other.to_string(),
        })
        .collect()
}

/// What `Copy Path/Reference...` puts on the clipboard for `path`: the absolute path, the file
/// name, or the path from the project root with `/` (None outside of it).
fn copied_text(action: &str, path: &Path, root: Option<&Path>) -> Option<String> {
    match action {
        "CopyAbsolutePath" => Some(path.display().to_string()),
        "CopyFileName" => path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
        "PHPR.CopyWslPath" => WslPath::parse(path).map(|wsl| wsl.linux_path().to_owned()),
        "CopyContentRootPath" => {
            let relative = path.strip_prefix(root?).ok()?;
            let parts: Vec<_> = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            Some(parts.join("/"))
        }
        _ => None,
    }
}

/// The file mask that limits a search to `path`: nothing for the project root itself.
fn mask_of(root: &Path, path: &Path, directory: bool) -> String {
    let Ok(relative) = path.strip_prefix(root) else {
        return String::new();
    };
    let parts: Vec<String> = relative
        .components()
        .map(|part| escape_glob(&part.as_os_str().to_string_lossy()))
        .collect();
    match (parts.is_empty(), directory) {
        (true, _) => String::new(),
        (false, true) => format!("{}/**", parts.join("/")),
        (false, false) => parts.join("/"),
    }
}

impl MainWindow {
    /// Opens the menu of the Project view for a file or folder.
    pub(super) fn open_project_menu(
        &mut self,
        path: PathBuf,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.navigator.close_all();
        let menu = project_menu();
        let mut navigator = MenuNavigator::new();
        navigator.click_menu(0, &menu);
        let mut unavailable = Vec::new();
        // Nothing to paste, and no Linux path outside of a WSL distribution.
        if !self.can_paste(cx) {
            unavailable.push(ActionId::new("$Paste"));
        }
        if WslPath::parse(&path).is_none() {
            unavailable.push(ActionId::new("PHPR.CopyWslPath"));
        }
        // What needs exactly one item is not offered for several.
        if self.project_selection(&path, cx).len() > 1 {
            unavailable.extend(SINGLE_ITEM_ACTIONS.iter().map(|id| ActionId::new(id)));
            unavailable.extend(TEMPLATE_ACTIONS.iter().map(|(id, _)| ActionId::new(id)));
        }
        // `Run 'tests'` and `Debug 'tests'` run the tests of a folder or a test file.
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let testable = path.is_dir() || phpr_project::testing::is_test_file(&path);
        if !testable || self.project_selection(&path, cx).len() > 1 {
            unavailable.extend(TEST_ACTIONS.iter().map(|id| ActionId::new(id)));
        }
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target: ContextTarget::Path(path),
            named: vec![
                (ActionId::new("RunClass"), format!("Run '{name}'")),
                (ActionId::new("DebugClass"), format!("Debug '{name}'")),
            ],
            unavailable,
            texts: Vec::new(),
        });
        cx.notify();
    }

    /// The files and folders a menu of the Project view acts on: the selection if `path` is in
    /// it, else `path` alone.
    fn project_selection(&self, path: &Path, cx: &Context<Self>) -> Vec<PathBuf> {
        let view = self.project_view.read(cx);
        if view.in_selection(path) {
            view.selected_paths()
        } else {
            vec![path.to_owned()]
        }
    }

    /// Opens the menu of a file of the Commit window's Changes tree (`path` is its path in the
    /// repository).
    pub(super) fn open_changes_menu(
        &mut self,
        path: &str,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(change) = self.commit.read(cx).change(path).cloned() else {
            return;
        };
        let root = self.project_view.read(cx).project_root();
        let in_project = root
            .as_deref()
            .is_some_and(|root| change.path.starts_with(root));
        let unavailable = changes_unavailable(
            change.status,
            in_project,
            WslPath::parse(&change.path).is_some(),
        );
        self.navigator.close_all();
        let menu = changes_menu();
        let mut navigator = MenuNavigator::new();
        navigator.click_menu(0, &menu);
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target: ContextTarget::Change(change),
            named: Vec::new(),
            unavailable,
            texts: vec![
                (ActionId::new("$Delete"), "Delete\u{2026}"),
                (ActionId::new("EditSource"), "Jump to Source"),
            ],
        });
        cx.notify();
    }

    /// Opens the menu of a worktree of the `Worktrees` tab.
    pub(super) fn open_worktree_menu(
        &mut self,
        tree: Worktree,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.navigator.close_all();
        let menu = worktree_menu();
        let mut navigator = MenuNavigator::new();
        navigator.click_menu(0, &menu);
        let lock = if tree.locked.is_some() {
            "Unlock"
        } else {
            "Lock"
        };
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            unavailable: worktree_unavailable(&tree),
            target: ContextTarget::Worktree(tree),
            named: Vec::new(),
            texts: vec![
                (ActionId::new("Git.WorkingTrees.ToggleLock"), lock),
                (ActionId::new("$Delete"), "Delete\u{2026}"),
            ],
        });
        cx.notify();
    }

    /// An entry of the menu of a worktree was chosen.
    fn perform_worktree(
        &mut self,
        tree: Worktree,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            "Git.WorkingTrees.Open" => self.open_project(&tree.path, window, cx),
            "Git.WorkingTrees.ToggleLock" => {
                self.set_worktree_locked(tree.path, tree.locked.is_none(), cx);
            }
            "$Delete" => self.ask_delete_worktree(tree.path, window, cx),
            other => tracing::debug!(action = other, "worktree menu entry without behavior"),
        }
    }

    /// An entry of the menu of a file of the Changes tree was chosen.
    fn perform_change(
        &mut self,
        change: Change,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            "ChangesView.Revert" => self.open_rollback_of(vec![change], window, cx),
            "Diff.ShowDiff" => self.show_diff(&change.file.path, window, cx),
            "EditSource" => self.open_file(&change.path, window, cx),
            "$Delete" => self.ask_delete(change.path, window, cx),
            "ChangesView.AddUnversioned" => self.add_to_vcs(change.file.path, cx),
            "Vcs.ShowTabbedFileHistory" => self.show_file_history(&change.path, window, cx),
            "CopyAbsolutePath" | "CopyFileName" | "CopyContentRootPath" | "PHPR.CopyWslPath" => {
                let root = self.project_view.read(cx).project_root();
                if let Some(text) = copied_text(action, &change.path, root.as_deref()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            other => tracing::debug!(action = other, "changes menu entry without behavior"),
        }
    }

    /// `Add to VCS`: puts an unversioned file into the index, then reads the status again.
    fn add_to_vcs(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(repository) = self.repository.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let target = path.clone();
            let result = cx
                .background_spawn(async move { repository.add(&[target]) })
                .await;
            this.update(cx, |this, cx| {
                if let Err(err) = result {
                    this.show_message(format!("Cannot add {path}: {err}"), cx);
                }
                this.reread_git_status(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Opens the `+` menu of the Database tool window.
    pub(super) fn open_data_source_menu(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.navigator.close_all();
        let detected = self.detected_entries(cx);
        let named = detected
            .iter()
            .enumerate()
            .map(|(index, candidate)| {
                (
                    ActionId::new(&format!("{DETECTED_PREFIX}{index}")),
                    detected_label(candidate),
                )
            })
            .collect();
        let menu = data_source_new_menu(detected.len());
        let mut navigator = MenuNavigator::new();
        navigator.click_menu(0, &menu);
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target: ContextTarget::DataSourceNew(detected),
            named,
            unavailable: Vec::new(),
            texts: Vec::new(),
        });
        cx.notify();
    }

    /// Opens the menu of a data source of the Database tool window.
    pub(super) fn open_data_source_row_menu(
        &mut self,
        id: &str,
        name: Option<String>,
        object: Option<phpr_db::Object>,
        schema: Option<String>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.navigator.close_all();
        let delete_text = if name.is_some() {
            "Drop..."
        } else {
            "Remove Data Source"
        };
        let (menu, target) = match name {
            Some(name) => {
                let can_rename = match (&object, self.data_source_kind(id, cx)) {
                    (Some(object), Some(kind)) => phpr_db::can_rename(kind, object),
                    _ => false,
                };
                (
                    data_source_node_menu(object.as_ref(), schema.is_some(), can_rename),
                    ContextTarget::DataSourceNode {
                        id: id.to_owned(),
                        name,
                        object,
                        schema,
                    },
                )
            }
            None => (data_source_menu(), ContextTarget::DataSource(id.to_owned())),
        };
        let mut navigator = MenuNavigator::new();
        navigator.click_menu(0, &menu);
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target,
            named: Vec::new(),
            unavailable: Vec::new(),
            texts: vec![
                (ActionId::new("$Delete"), delete_text),
                (ActionId::new("RenameElement"), "Rename..."),
            ],
        });
        let level = self
            .data_source_key(cx)
            .map(|key| self.session.data_sources(&key))
            .and_then(|sources| sources.into_iter().find(|known| known.id == id))
            .map(|source| source.introspection);
        if let (Some(menu), Some(level)) = (&mut self.context_menu, level) {
            menu.named = level_texts(level);
        }
        let kind = self.data_source_kind(id, cx);
        if let (Some(menu), Some(kind)) = (&mut self.context_menu, kind) {
            menu.texts.extend(tool_texts(kind));
        }
        cx.notify();
    }

    /// Opens the menu of a recent project of the Welcome screen: `Open`, `Remove from Welcome
    /// Screen` and `Show in Explorer` (`Show in Files` / `Reveal in Finder` elsewhere).
    pub(super) fn open_recent_project_menu(
        &mut self,
        path: String,
        missing: bool,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.navigator.close_all();
        let menu = MainMenu {
            menus: vec![Menu {
                id: "WelcomeScreen.RecentProject".to_owned(),
                text: String::new(),
                mnemonic: None,
                items: vec![
                    action(crate::shortcuts::WELCOME_OPEN),
                    MenuItem::Separator,
                    action(crate::shortcuts::WELCOME_REMOVE),
                    action("RevealIn"),
                ],
            }],
        };
        let mut navigator = MenuNavigator::new();
        navigator.click_menu(0, &menu);
        // A folder that is not there can be neither opened nor shown.
        let unavailable = if missing {
            vec![
                ActionId::new(crate::shortcuts::WELCOME_OPEN),
                ActionId::new("RevealIn"),
            ]
        } else {
            Vec::new()
        };
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target: ContextTarget::RecentProject(path),
            named: Vec::new(),
            unavailable,
            texts: vec![(ActionId::new("RevealIn"), file_manager_text())],
        });
        cx.notify();
    }

    /// Opens the menu of the run icon of a test on `line`: `Run` and `Debug` for that test.
    pub(super) fn open_test_mark_menu(
        &mut self,
        editor: &Entity<EditorView>,
        line: usize,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        use phpr_project::testing::{Selection, TestMarkKind};

        let view = editor.read(cx);
        let (Some(path), Some(mark)) = (view.path().map(Path::to_owned), view.test_mark_at(line))
        else {
            return;
        };
        let (name, selection) = match &mark.kind {
            TestMarkKind::Class(name) => (name.clone(), Selection::Path(path)),
            TestMarkKind::Method(name) => (
                format!("{name}()"),
                Selection::Method {
                    file: path,
                    name: name.clone(),
                },
            ),
            TestMarkKind::Pest(description) => (
                description.clone(),
                Selection::Described {
                    file: path,
                    description: description.clone(),
                },
            ),
        };
        self.navigator.close_all();
        let menu = test_mark_menu();
        let mut navigator = MenuNavigator::new();
        navigator.click_menu(0, &menu);
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target: ContextTarget::TestMark(selection),
            named: vec![
                (ActionId::new("RunClass"), format!("Run '{name}'")),
                (ActionId::new("DebugClass"), format!("Debug '{name}'")),
            ],
            unavailable: Vec::new(),
            texts: Vec::new(),
        });
        cx.notify();
    }

    /// Opens the menu of the editor tab at `index`.
    pub(super) fn open_tab_menu(
        &mut self,
        index: usize,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.tabs.get(index) else {
            return;
        };
        let path = editor.read(cx).path().map(Path::to_owned);
        let root = self.project_view.read(cx).project_root();
        let mut unavailable = Vec::new();
        let mut off = |id: &str, condition: bool| {
            if condition {
                unavailable.push(ActionId::new(id));
            }
        };
        off("CloseAllEditorsButActive", self.tabs.len() < 2);
        off(
            "CloseAllUnmodifiedEditors",
            self.unmodified_tabs(cx).is_empty(),
        );
        off("CopyAbsolutePath", path.is_none());
        off("CopyFileName", path.is_none());
        off(
            "CopyContentRootPath",
            !path
                .as_deref()
                .zip(root.as_deref())
                .is_some_and(|(path, root)| path.starts_with(root)),
        );
        off(
            "PHPR.CopyWslPath",
            path.as_deref()
                .is_none_or(|path| WslPath::parse(path).is_none()),
        );
        off("KeepTabOpen", !self.tabs.is_preview(index));
        // Moving the only tab of a group would leave the group empty.
        off("MoveTabRight", self.tabs.len() < 2);
        off("MoveTabDown", self.tabs.len() < 2);
        off("ChangeSplitOrientation", self.tabs.group_count() < 2);
        off("Unsplit", self.tabs.group_count() < 2);
        off("UnsplitAll", self.tabs.group_count() < 2);
        off("SplitVertically", path.is_none());
        off("SplitHorizontally", path.is_none());
        off("RenameFile", path.is_none());
        off("RevealIn", path.is_none());
        off("Terminal.OpenInTerminal", path.is_none());
        let pinned = self.tabs.is_pinned(index);
        self.navigator.close_all();
        let menu = tab_menu();
        let mut navigator = MenuNavigator::new();
        navigator.click_menu(0, &menu);
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target: ContextTarget::Tab(index),
            named: Vec::new(),
            unavailable,
            texts: vec![
                (ActionId::new("CloseContent"), "Close"),
                (
                    ActionId::new("PinActiveEditorTab"),
                    if pinned { "Unpin Tab" } else { "Pin Tab" },
                ),
            ],
        });
        cx.notify();
    }

    /// An entry of the menu of the editor tab at `index` was chosen.
    fn perform_tab(
        &mut self,
        index: usize,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self
            .tabs
            .get(index)
            .and_then(|editor| editor.read(cx).path().map(Path::to_owned));
        match action {
            "CloseContent" => self.close_tab(index, window, cx),
            "CloseAllEditorsButActive" => {
                self.close_tabs_around(CloseSet::Others, index, window, cx);
            }
            "CloseAllEditors" => self.close_tabs_around(CloseSet::All, index, window, cx),
            "CloseAllUnmodifiedEditors" => {
                for unmodified in self.unmodified_tabs(cx) {
                    self.close_tab(unmodified, window, cx);
                }
            }
            "PinActiveEditorTab" => {
                self.tabs.toggle_pin(index);
                self.scroll_to_active_tab();
                self.save_editor_state(cx);
            }
            "KeepTabOpen" => self.tabs.set_preview(index, false),
            "SplitVertically" | "SplitHorizontally" | "MoveTabRight" | "MoveTabDown" => {
                // The entry is for the tab it was opened for.
                self.activate_tab(index, window, cx);
                let vertical = matches!(action, "SplitVertically" | "MoveTabRight");
                if action.starts_with("Move") {
                    self.move_tab_to_split(vertical, window, cx);
                } else {
                    self.split_editor(vertical, window, cx);
                }
            }
            "ChangeSplitOrientation" => self.change_split_orientation(cx),
            "Unsplit" => self.unsplit(window, cx),
            "UnsplitAll" => self.unsplit_all(window, cx),
            "ShowBookmarks" => self.open_bookmarks(window, cx),
            "CopyAbsolutePath" | "CopyFileName" | "CopyContentRootPath" | "PHPR.CopyWslPath" => {
                let root = self.project_view.read(cx).project_root();
                if let Some(text) =
                    path.and_then(|path| copied_text(action, &path, root.as_deref()))
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            "RenameFile" => {
                if let Some(path) = path {
                    self.ask_rename(path, window, cx);
                }
            }
            "RevealIn" => {
                if let Some(path) = path {
                    cx.reveal_path(&path);
                }
            }
            "Terminal.OpenInTerminal" => {
                if let Some(folder) = path.as_deref().and_then(Path::parent) {
                    self.open_terminal_in(folder.to_owned(), window, cx);
                }
            }
            other => tracing::debug!(action = other, "tab menu entry without behavior"),
        }
    }

    /// Opens the `⋮` menu of the Project view at the mouse. The checks follow the options.
    pub(super) fn open_project_options(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.navigator.close_all();
        let options = self.session.project_view();
        for (id, checked) in option_checks(&options) {
            if let Err(err) = self
                .shortcuts
                .registry_mut()
                .set_toggled(&ActionId::new(id), Some(checked))
            {
                tracing::debug!(%err, id, "no entry to check");
            }
        }
        let menu = project_options_menu();
        let mut navigator = MenuNavigator::new();
        navigator.click_menu(0, &menu);
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target: ContextTarget::ProjectOptions,
            named: Vec::new(),
            unavailable: Vec::new(),
            texts: Vec::new(),
        });
        cx.notify();
    }

    /// An entry of the `⋮` menu was chosen: an option changes and is kept, or the speed search
    /// starts.
    fn perform_project_option(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action == "SpeedSearch" {
            self.change_tool_windows(window, cx, |tool_windows| tool_windows.activate("Project"));
            self.project_view.update(cx, |view, cx| {
                view.start_speed_search(cx);
                let focus = view.focus_handle(cx);
                window.focus(&focus, cx);
            });
            return;
        }
        if let Some(options) = changed_option(action, self.session.project_view()) {
            self.session.set_project_view(options);
            self.session.save();
            self.project_view
                .update(cx, |view, _| view.set_behavior(options));
            cx.notify();
        }
    }

    /// Opens the menu of the Terminal at the mouse.
    pub(super) fn open_terminal_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.navigator.close_all();
        let menu = terminal_menu();
        let mut navigator = MenuNavigator::new();
        navigator.click_menu(0, &menu);
        let selected = self
            .terminals
            .active()
            .is_some_and(|tab| tab.view.read(cx).has_selection());
        let unavailable = if selected {
            Vec::new()
        } else {
            vec![ActionId::new("Terminal.CopySelectedText")]
        };
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target: ContextTarget::Terminal,
            named: Vec::new(),
            unavailable,
            texts: Vec::new(),
        });
        cx.notify();
    }

    pub(super) fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.take().is_some() {
            cx.notify();
        }
    }

    /// An entry of the context menu was chosen.
    pub(super) fn perform_context(
        &mut self,
        action: &ActionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(context) = self.context_menu.take() else {
            return;
        };
        let path = match context.target {
            ContextTarget::Path(path) => path,
            ContextTarget::Terminal => {
                self.perform_terminal(action.as_str(), window, cx);
                cx.notify();
                return;
            }
            ContextTarget::Tab(index) => {
                self.perform_tab(index, action.as_str(), window, cx);
                cx.notify();
                return;
            }
            ContextTarget::TestMark(selection) => {
                let mode = match action.as_str() {
                    "RunClass" => Some(super::running::RunMode::Run),
                    "DebugClass" => Some(super::running::RunMode::Debug),
                    _ => None,
                };
                if let Some(mode) = mode {
                    self.start_tests(selection, mode, window, cx);
                }
                cx.notify();
                return;
            }
            ContextTarget::ProjectOptions => {
                self.perform_project_option(action.as_str(), window, cx);
                cx.notify();
                return;
            }
            ContextTarget::RecentProject(path) => {
                self.perform_recent_project_entry(&path, action.as_str(), window, cx);
                cx.notify();
                return;
            }
            ContextTarget::Change(change) => {
                self.perform_change(change, action.as_str(), window, cx);
                cx.notify();
                return;
            }
            ContextTarget::Worktree(tree) => {
                self.perform_worktree(tree, action.as_str(), window, cx);
                cx.notify();
                return;
            }
            ContextTarget::DataSourceNew(detected) => {
                if let Some(index) = action
                    .as_str()
                    .strip_prefix(DETECTED_PREFIX)
                    .and_then(|number| number.parse::<usize>().ok())
                {
                    if let Some(candidate) = detected.get(index) {
                        self.new_data_source_from(candidate, window, cx);
                    }
                    cx.notify();
                    return;
                }
                let kind = match action.as_str() {
                    "PHPR.DataSource.MariaDb" => Some(phpr_db::Kind::MariaDb),
                    "PHPR.DataSource.MySql" => Some(phpr_db::Kind::MySql),
                    "PHPR.DataSource.Sqlite" => Some(phpr_db::Kind::Sqlite),
                    _ => None,
                };
                if let Some(kind) = kind {
                    self.new_data_source(kind, window, cx);
                }
                cx.notify();
                return;
            }
            ContextTarget::DataSourceNode {
                id,
                name,
                object,
                schema,
            } => {
                use crate::database_view::StructureAction;
                use crate::window::NewTarget;
                let table = match &object {
                    Some(phpr_db::Object::Table { schema, table }) => {
                        Some((schema.clone(), table.clone(), false))
                    }
                    Some(phpr_db::Object::View { schema, view }) => {
                        Some((schema.clone(), view.clone(), true))
                    }
                    _ => None,
                };
                match action.as_str() {
                    "PHPR.DataSource.OpenTable" => {
                        if let Some((schema, table, is_view)) = table {
                            self.open_table(&id, &schema, &table, is_view, window, cx);
                        }
                    }
                    "PHPR.DataSource.ShowDdl" | "PHPR.DataSource.CopyDdl" => {
                        if let Some((schema, table, is_view)) = table {
                            let copy = action.as_str() == "PHPR.DataSource.CopyDdl";
                            self.show_ddl(&id, &schema, &table, is_view, copy, cx);
                        }
                    }
                    "PHPR.DataSource.Export"
                    | "PHPR.DataSource.Import"
                    | "PHPR.DataSource.CopyTable" => match (&object, action.as_str()) {
                        (
                            Some(
                                phpr_db::Object::Table { schema, table }
                                | phpr_db::Object::View {
                                    schema,
                                    view: table,
                                },
                            ),
                            "PHPR.DataSource.Export",
                        ) => self.export_object(&id, schema, table, window, cx),
                        (
                            Some(phpr_db::Object::Table { schema, table }),
                            "PHPR.DataSource.Import",
                        ) => self.import_into_table(&id, schema, table, window, cx),
                        (Some(object @ phpr_db::Object::Table { .. }), _) => {
                            self.open_structure_dialog(
                                &id,
                                StructureAction::Copy,
                                object.clone(),
                                cx,
                            );
                        }
                        _ => {}
                    },
                    "PHPR.DataSource.Dump" | "PHPR.DataSource.Restore" => {
                        let mode = if action.as_str() == "PHPR.DataSource.Dump" {
                            phpr_db::ToolMode::Dump
                        } else {
                            phpr_db::ToolMode::Restore
                        };
                        self.open_tool_dialog(&id, mode, schema, cx);
                    }
                    "PHPR.DataSource.Diagram" => match (&object, &schema) {
                        (
                            Some(
                                phpr_db::Object::Table { schema, table }
                                | phpr_db::Object::View {
                                    schema,
                                    view: table,
                                },
                            ),
                            _,
                        ) => self.show_diagram(&id, schema, Some(table.clone()), window, cx),
                        (None, Some(schema)) => self.show_diagram(&id, schema, None, window, cx),
                        _ => {}
                    },
                    "PHPR.DataSource.Compare" => {
                        if let Some(schema) = schema {
                            self.open_compare_dialog(&id, &schema, cx);
                        }
                    }
                    "PHPR.DataSource.NewTable" => {
                        if let Some(schema) = schema {
                            self.open_create_dialog(&id, &schema, NewTarget::Table, cx);
                        }
                    }
                    "PHPR.DataSource.NewColumn" | "PHPR.DataSource.NewIndex" => {
                        if let Some(phpr_db::Object::Table { schema, table }) = &object {
                            let target = if action.as_str() == "PHPR.DataSource.NewColumn" {
                                NewTarget::Column(table.clone())
                            } else {
                                NewTarget::Index(table.clone())
                            };
                            self.open_create_dialog(&id, schema, target, cx);
                        }
                    }
                    "RenameElement" | "PHPR.DataSource.Truncate" | "$Delete" => {
                        if let Some(object) = object {
                            let structure = match action.as_str() {
                                "RenameElement" => StructureAction::Rename,
                                "PHPR.DataSource.Truncate" => StructureAction::Truncate,
                                _ => StructureAction::Drop,
                            };
                            self.open_structure_dialog(&id, structure, object, cx);
                        }
                    }
                    "PHPR.DataSource.Refresh" => {
                        self.database.update(cx, |view, cx| view.refresh(&id, cx))
                    }
                    "$Copy" => cx.write_to_clipboard(ClipboardItem::new_string(name)),
                    other if self.perform_database_setting(&id, other, cx) => {}
                    other => {
                        tracing::debug!(action = other, "data source menu entry without behavior");
                    }
                }
                cx.notify();
                return;
            }
            ContextTarget::DataSource(id) => {
                match action.as_str() {
                    "PHPR.DataSource.Properties" => self.edit_data_source(&id, window, cx),
                    "PHPR.DataSource.OpenConsole" => self.open_console(&id, window, cx),
                    "PHPR.DataSource.Dump" => {
                        self.open_tool_dialog(&id, phpr_db::ToolMode::Dump, None, cx);
                    }
                    "PHPR.DataSource.Restore" => {
                        self.open_tool_dialog(&id, phpr_db::ToolMode::Restore, None, cx);
                    }
                    "PHPR.DataSource.Refresh" => {
                        self.database.update(cx, |view, cx| view.refresh(&id, cx))
                    }
                    "$Delete" => self.remove_data_source(&id, cx),
                    other if self.perform_database_setting(&id, other, cx) => {}
                    other => {
                        tracing::debug!(action = other, "data source menu entry without behavior");
                    }
                }
                cx.notify();
                return;
            }
        };
        let root = self.project_view.read(cx).project_root();
        let directory = path.is_dir();
        let selection = self.project_selection(&path, cx);
        match action.as_str() {
            "FindInPath" | "ReplaceInPath" => {
                let mode = if action.as_str() == "FindInPath" {
                    FindMode::Find
                } else {
                    FindMode::Replace
                };
                let mask = root.map_or_else(String::new, |root| mask_of(&root, &path, directory));
                let previous = std::mem::replace(&mut self.last_find.file_mask, mask);
                self.open_find_dialog(mode, window, cx);
                self.last_find.file_mask = previous;
            }
            "ShowBookmarks" => self.open_bookmarks(window, cx),
            "$Delete" => self.ask_delete_many(selection, window, cx),
            "RenameElement" => self.ask_rename(path.clone(), window, cx),
            "$Cut" => self.copy_files(selection, true, cx),
            "$Copy" => self.copy_files(selection, false, cx),
            "$Paste" => self.paste_files(&path, window, cx),
            "CopyAbsolutePath" | "CopyFileName" | "CopyContentRootPath" | "PHPR.CopyWslPath" => {
                // One line for every item of the selection.
                let lines: Vec<String> = selection
                    .iter()
                    .filter_map(|item| copied_text(action.as_str(), item, root.as_deref()))
                    .collect();
                if !lines.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(lines.join(
                        "
",
                    )));
                }
            }
            "Vcs.ShowTabbedFileHistory" => self.show_file_history(&path, window, cx),
            "RevealIn" => cx.reveal_path(&path),
            "Terminal.OpenInTerminal" => {
                // For a file the terminal starts in its directory.
                let folder = if directory {
                    Some(path.as_path())
                } else {
                    path.parent()
                };
                if let Some(folder) = folder {
                    self.open_terminal_in(folder.to_owned(), window, cx);
                }
            }
            "SynchronizeCurrentFile" => self
                .project_view
                .update(cx, |view, cx| view.reload(&path, cx)),
            "RunClass" => {
                self.start_tests(Selection::Path(path), RunMode::Run, window, cx);
            }
            "DebugClass" => {
                self.start_tests(Selection::Path(path), RunMode::Debug, window, cx);
            }
            other => match TEMPLATE_ACTIONS.iter().find(|(id, _)| *id == other) {
                Some(&(_, template)) => {
                    let folder = if directory {
                        Some(path.clone())
                    } else {
                        path.parent().map(Path::to_owned)
                    };
                    if let Some(folder) = folder {
                        self.choose_template(folder, template, window, cx);
                    }
                }
                None => tracing::debug!(action = other, "context menu entry without behavior"),
            },
        }
        cx.notify();
    }

    pub(super) fn context_menu_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let context = self.context_menu.as_ref()?;
        let menu = context.menu.menus.first()?;
        let popup = self.popup(0, &menu.items, cx).relative();
        Some(
            deferred(
                anchored()
                    .position(context.position)
                    .snap_to_window()
                    .child(popup),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copied_paths_are_absolute_a_name_or_relative_to_the_project() {
        let root = Path::new("/p");
        let file = Path::new("/p/src/App.php");
        assert_eq!(
            copied_text("CopyAbsolutePath", file, Some(root)).as_deref(),
            Some(file.display().to_string().as_str())
        );
        assert_eq!(
            copied_text("CopyFileName", file, None).as_deref(),
            Some("App.php")
        );
        assert_eq!(
            copied_text("CopyContentRootPath", file, Some(root)).as_deref(),
            Some("src/App.php")
        );
        assert_eq!(copied_text("CopyContentRootPath", file, None), None);
        assert_eq!(
            copied_text("CopyContentRootPath", Path::new("/x/a.php"), Some(root)),
            None
        );
    }

    #[test]
    fn the_changes_menu_greys_out_what_does_not_apply() {
        let off = |status, project, wsl| -> Vec<String> {
            changes_unavailable(status, project, wsl)
                .iter()
                .map(|id| id.as_str().to_owned())
                .collect()
        };
        // A modified file: everything but `Add to VCS` and the WSL path (not in WSL).
        assert_eq!(
            off(FileStatus::Modified, true, true),
            ["ChangesView.AddUnversioned"]
        );
        assert_eq!(
            off(FileStatus::Untracked, false, false),
            ["CopyContentRootPath", "PHPR.CopyWslPath"]
        );
        let deleted = off(FileStatus::Deleted, true, true);
        assert!(deleted.contains(&"EditSource".to_owned()));
        assert!(deleted.contains(&"$Delete".to_owned()));
        let conflict = off(FileStatus::Conflict, true, true);
        assert!(conflict.contains(&"ChangesView.Revert".to_owned()));
        assert!(conflict.contains(&"Diff.ShowDiff".to_owned()));
    }

    #[test]
    fn every_entry_of_the_changes_menu_is_listed_as_available() {
        fn collect(items: &[MenuItem], out: &mut Vec<String>) {
            for item in items {
                match item {
                    MenuItem::Action(id) => out.push(id.as_str().to_owned()),
                    MenuItem::Submenu(menu) => collect(&menu.items, out),
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        collect(&changes_menu().menus[0].items, &mut found);
        for id in found {
            assert!(CHANGES_ACTIONS.contains(&id.as_str()), "{id}");
        }
    }

    #[test]
    fn the_worktree_menu_greys_out_what_does_not_apply() {
        let tree = |main, current, prunable: bool| Worktree {
            path: PathBuf::from("/p"),
            head: String::new(),
            branch: None,
            main,
            current,
            locked: None,
            prunable: prunable.then(String::new),
        };
        let off = |tree: &Worktree| -> Vec<String> {
            worktree_unavailable(tree)
                .iter()
                .map(|id| id.as_str().to_owned())
                .collect()
        };
        assert!(off(&tree(false, false, false)).is_empty());
        assert_eq!(off(&tree(false, false, true)), ["Git.WorkingTrees.Open"]);
        assert_eq!(
            off(&tree(true, false, false)),
            ["Git.WorkingTrees.ToggleLock", "$Delete"]
        );
        assert_eq!(off(&tree(false, true, false)), WORKTREE_ACTIONS);
    }

    #[test]
    fn a_search_is_limited_to_the_folder_or_file() {
        let root = Path::new("/p");
        assert_eq!(mask_of(root, Path::new("/p"), true), "");
        assert_eq!(mask_of(root, Path::new("/p/src/App"), true), "src/App/**");
        assert_eq!(
            mask_of(root, Path::new("/p/a [1].php"), false),
            "a [[]1[]].php"
        );
        assert_eq!(mask_of(root, Path::new("/elsewhere"), true), "");
    }
}
