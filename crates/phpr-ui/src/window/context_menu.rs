//! Context menus. They are drawn and driven like the menus of the menu bar (separators,
//! submenus, shortcuts, mnemonics, arrow keys), for something under the mouse or the selection.

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{
    AnyElement, Context, IntoElement, ParentElement, Pixels, Point, Styled, Window, anchored,
    deferred,
};
use phpr_keymap::{ActionId, MainMenu, Menu, MenuHost, MenuItem, MenuNavigator};

use super::MainWindow;
use super::new_element::TEMPLATE_ACTIONS;
use crate::find_dialog::FindMode;

/// The actions of the Project view's menu. Every one of them has behavior.
const PROJECT_ACTIONS: [&str; 8] = [
    "Vcs.ShowTabbedFileHistory",
    "$Delete",
    "FindInPath",
    "ReplaceInPath",
    "ShowBookmarks",
    "Terminal.OpenInTerminal",
    "RevealIn",
    "SynchronizeCurrentFile",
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

/// What a context menu was opened for.
enum ContextTarget {
    /// A file or folder of the Project view.
    Path(PathBuf),
    /// The shown Terminal tab.
    Terminal,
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
}

/// Everything listed in a context menu can be chosen.
pub(super) struct ContextHost<'a>(pub(super) &'a dyn MenuHost, pub(super) &'a [ActionId]);

impl MenuHost for ContextHost<'_> {
    fn is_available(&self, action: &ActionId) -> bool {
        let listed = PROJECT_ACTIONS.contains(&action.as_str())
            || TERMINAL_ACTIONS.contains(&action.as_str())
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
                action("FindInPath"),
                action("ReplaceInPath"),
                MenuItem::Separator,
                submenu(
                    "GitGroup",
                    "Git",
                    'G',
                    vec![action("Vcs.ShowTabbedFileHistory")],
                ),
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

/// A glob that matches exactly this name.
fn escape_glob(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '*' | '?' | '[' | ']' | '{' | '}' => format!("[{c}]"),
            other => other.to_string(),
        })
        .collect()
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
        self.context_menu = Some(ContextMenu {
            menu,
            navigator,
            position,
            target: ContextTarget::Path(path),
            unavailable: Vec::new(),
        });
        cx.notify();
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
