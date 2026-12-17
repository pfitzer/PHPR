//! Context menus. They are drawn and driven like the menus of the menu bar (separators,
//! submenus, shortcuts, mnemonics, arrow keys), for something under the mouse or the selection.

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{
    AnyElement, ClipboardItem, Context, Focusable as _, IntoElement, ParentElement, Pixels, Point,
    Styled, Window, anchored, deferred,
};
use phpr_keymap::{ActionId, MainMenu, Menu, MenuHost, MenuItem, MenuNavigator};
use phpr_project::WslPath;
use phpr_settings::{ProjectSort, ProjectViewSettings};

use super::MainWindow;
use super::new_element::TEMPLATE_ACTIONS;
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

/// The actions of the menus of the Database tool window.
const DATABASE_ACTIONS: [&str; 5] = [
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
    /// A recent project of the Welcome screen.
    RecentProject(String),
    /// The `+` of the Database tool window.
    DataSourceNew,
    /// The data source with this id.
    DataSource(String),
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
}

impl ContextMenu {
    /// The text this menu gives the entry, if it differs from the action's.
    pub(super) fn text_of(&self, action: &ActionId) -> Option<String> {
        self.texts
            .iter()
            .find(|(id, _)| id == action)
            .map(|(_, text)| (*text).to_owned())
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
            || DATABASE_ACTIONS.contains(&action.as_str())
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

/// The `+` menu of the Database tool window: `Data Source` with the kinds PHPR can connect to.
fn data_source_new_menu() -> MainMenu {
    MainMenu {
        menus: vec![Menu {
            id: "DatabaseView.NewActions".to_owned(),
            text: String::new(),
            mnemonic: None,
            items: vec![submenu(
                "DataSourceGroup",
                "Data Source",
                'D',
                vec![
                    action("PHPR.DataSource.MariaDb"),
                    action("PHPR.DataSource.MySql"),
                    action("PHPR.DataSource.Sqlite"),
                ],
            )],
        }],
    }
}

/// The menu of a data source.
fn data_source_menu() -> MainMenu {
    MainMenu {
        menus: vec![Menu {
            id: "DatabaseViewPopupMenu".to_owned(),
            text: String::new(),
            mnemonic: None,
            items: vec![
                action("PHPR.DataSource.Properties"),
                MenuItem::Separator,
                action("$Delete"),
            ],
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
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target: ContextTarget::Path(path),
            unavailable,
            texts: Vec::new(),
        });
        cx.notify();
    }

    /// Opens the `+` menu of the Database tool window.
    pub(super) fn open_data_source_menu(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.navigator.close_all();
        let menu = data_source_new_menu();
        let mut navigator = MenuNavigator::new();
        navigator.click_menu(0, &menu);
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target: ContextTarget::DataSourceNew,
            unavailable: Vec::new(),
            texts: Vec::new(),
        });
        cx.notify();
    }

    /// Opens the menu of a data source of the Database tool window.
    pub(super) fn open_data_source_row_menu(
        &mut self,
        id: &str,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.navigator.close_all();
        let menu = data_source_menu();
        let mut navigator = MenuNavigator::new();
        navigator.click_menu(0, &menu);
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target: ContextTarget::DataSource(id.to_owned()),
            unavailable: Vec::new(),
            texts: vec![(ActionId::new("$Delete"), "Remove Data Source")],
        });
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
            unavailable,
            texts: vec![(ActionId::new("RevealIn"), file_manager_text())],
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
            ContextTarget::DataSourceNew => {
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
            ContextTarget::DataSource(id) => {
                match action.as_str() {
                    "PHPR.DataSource.Properties" => self.edit_data_source(&id, window, cx),
                    "$Delete" => self.remove_data_source(&id, cx),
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
            "$Delete" => self.ask_delete(path.clone(), window, cx),
            "RenameElement" => self.ask_rename(path.clone(), window, cx),
            "$Cut" => self.copy_files(path.clone(), true, cx),
            "$Copy" => self.copy_files(path.clone(), false, cx),
            "$Paste" => self.paste_files(&path, window, cx),
            "CopyAbsolutePath" | "CopyFileName" | "CopyContentRootPath" | "PHPR.CopyWslPath" => {
                if let Some(text) = copied_text(action.as_str(), &path, root.as_deref()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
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
