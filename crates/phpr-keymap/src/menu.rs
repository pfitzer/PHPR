//! The main menu as data: menus, submenus and separators that reference action ids.

use serde::Deserialize;

use crate::action::{ActionId, ActionRegistry};
use crate::error::LoadError;

/// An entry of a menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuItem {
    /// An action; text, mnemonic and shortcut come from the action registry and the keymap.
    Action(ActionId),
    /// A horizontal separator line.
    Separator,
    /// A nested menu.
    Submenu(Menu),
}

impl MenuItem {
    /// Whether the entry can be highlighted (everything except separators).
    pub fn is_selectable(&self) -> bool {
        !matches!(self, MenuItem::Separator)
    }
}

/// A menu (top-level or nested) with its items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    /// The PhpStorm group id (`FileMenu`, `PasteGroup`, ...).
    pub id: String,
    /// The text without the mnemonic marker.
    pub text: String,
    /// The mnemonic character, e.g. `F` for `_File`.
    pub mnemonic: Option<char>,
    /// The entries in display order.
    pub items: Vec<MenuItem>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawItem {
    /// `"-"` is a separator, anything else an action id.
    Name(String),
    Submenu(RawMenu),
}

#[derive(Deserialize)]
struct RawMenu {
    id: String,
    text: String,
    items: Vec<RawItem>,
}

#[derive(Deserialize)]
struct RawMenuFile {
    menus: Vec<RawMenu>,
}

impl RawMenu {
    fn into_menu(self) -> Menu {
        let (text, mnemonic) = crate::action::split_mnemonic(&self.text);
        Menu {
            id: self.id,
            text,
            mnemonic,
            items: self
                .items
                .into_iter()
                .map(|item| match item {
                    RawItem::Name(name) if name == "-" => MenuItem::Separator,
                    RawItem::Name(name) => MenuItem::Action(ActionId::new(&name)),
                    RawItem::Submenu(menu) => MenuItem::Submenu(menu.into_menu()),
                })
                .collect(),
        }
    }
}

impl Menu {
    /// Removes `id` from this menu and its submenus, then the separators left at the start, at the
    /// end or twice in a row.
    fn remove_action(&mut self, id: &ActionId) {
        self.items.retain_mut(|item| match item {
            MenuItem::Action(action) => action != id,
            MenuItem::Submenu(menu) => {
                menu.remove_action(id);
                true
            }
            MenuItem::Separator => true,
        });
        let mut tidy: Vec<MenuItem> = Vec::with_capacity(self.items.len());
        for item in self.items.drain(..) {
            let redundant = item == MenuItem::Separator
                && matches!(tidy.last(), None | Some(MenuItem::Separator));
            if !redundant {
                tidy.push(item);
            }
        }
        if tidy.last() == Some(&MenuItem::Separator) {
            tidy.pop();
        }
        self.items = tidy;
    }

    /// All action ids in this menu, including submenus.
    pub fn actions(&self) -> Vec<&ActionId> {
        let mut out = Vec::new();
        for item in &self.items {
            match item {
                MenuItem::Action(id) => out.push(id),
                MenuItem::Submenu(menu) => out.extend(menu.actions()),
                MenuItem::Separator => {}
            }
        }
        out
    }
}

/// The menu bar: the top-level menus in display order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainMenu {
    /// The top-level menus.
    pub menus: Vec<Menu>,
}

impl MainMenu {
    /// PhpStorm's main menu (embedded data file).
    ///
    /// # Errors
    /// Returns an error if the embedded data is malformed (guarded by a unit test).
    pub fn builtin() -> Result<MainMenu, LoadError> {
        MainMenu::from_json(include_str!("../data/main-menu.json"))
    }

    /// Parses a menu file: `{"menus": [{"id", "text", "items": ["ActionId", "-", {submenu}]}]}`.
    ///
    /// # Errors
    /// Returns an error for invalid JSON.
    pub fn from_json(json: &str) -> Result<MainMenu, LoadError> {
        let file: RawMenuFile = serde_json::from_str(json)?;
        Ok(MainMenu {
            menus: file.menus.into_iter().map(RawMenu::into_menu).collect(),
        })
    }

    /// Removes every entry of the action `id`, e.g. one that this platform does not offer.
    pub fn remove_action(&mut self, id: &ActionId) {
        for menu in &mut self.menus {
            menu.remove_action(id);
        }
    }

    /// The index of the top-level menu with this mnemonic (case-insensitive).
    pub fn menu_with_mnemonic(&self, mnemonic: char) -> Option<usize> {
        self.menus.iter().position(|menu| {
            menu.mnemonic
                .is_some_and(|m| m.eq_ignore_ascii_case(&mnemonic))
        })
    }

    /// Action ids used by the menus that are not registered.
    pub fn unknown_actions(&self, registry: &ActionRegistry) -> Vec<ActionId> {
        let mut unknown: Vec<ActionId> = Vec::new();
        for menu in &self.menus {
            for id in menu.actions() {
                if registry.get(id).is_none() && !unknown.contains(id) {
                    unknown.push(id.clone());
                }
            }
        }
        unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_menu_has_the_phpstorm_top_level_menus() {
        let menu = MainMenu::builtin().expect("menu");
        let titles: Vec<&str> = menu.menus.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(
            titles,
            [
                "File", "Edit", "View", "Navigate", "Code", "Refactor", "Run", "Tools", "Git",
                "Window", "Help"
            ]
        );
        assert_eq!(menu.menu_with_mnemonic('f'), Some(0));
        assert_eq!(menu.menu_with_mnemonic('N'), Some(3));
        assert_eq!(menu.menu_with_mnemonic('x'), None);
    }

    #[test]
    fn every_menu_action_is_in_the_catalog() {
        let menu = MainMenu::builtin().expect("menu");
        let registry = ActionRegistry::builtin().expect("catalog");
        assert_eq!(menu.unknown_actions(&registry), Vec::new());
    }

    #[test]
    fn parses_separators_and_submenus() {
        let menu = MainMenu::from_json(
            r#"{"menus":[{"id":"M","text":"_Menu","items":["A","-",{"id":"S","text":"S_ub","items":["B"]}]}]}"#,
        )
        .expect("menu");
        let top = &menu.menus[0];
        assert_eq!(top.mnemonic, Some('M'));
        assert_eq!(top.items[1], MenuItem::Separator);
        assert!(matches!(&top.items[2], MenuItem::Submenu(sub) if sub.mnemonic == Some('u')));
        assert_eq!(top.actions().len(), 2);
    }

    #[test]
    fn removing_an_action_leaves_no_stray_separators() {
        let mut menu = MainMenu::from_json(
            r#"{"menus":[{"id":"M","text":"_Menu","items":["X","-","A","-","X","-","B","-","X"]},
                         {"id":"N","text":"_Next","items":[{"id":"S","text":"Sub","items":["X"]},"C"]}]}"#,
        )
        .expect("menu");
        menu.remove_action(&ActionId::new("X"));
        let a = MenuItem::Action(ActionId::new("A"));
        let b = MenuItem::Action(ActionId::new("B"));
        assert_eq!(menu.menus[0].items, [a, MenuItem::Separator, b]);
        assert!(matches!(&menu.menus[1].items[0], MenuItem::Submenu(sub) if sub.items.is_empty()));
    }

    #[test]
    fn menus_are_well_formed() {
        fn check(items: &[MenuItem]) {
            assert!(
                !matches!(items.first(), Some(MenuItem::Separator)),
                "leading separator"
            );
            assert!(
                !matches!(items.last(), Some(MenuItem::Separator)),
                "trailing separator"
            );
            for pair in items.windows(2) {
                assert!(
                    !(pair[0] == MenuItem::Separator && pair[1] == MenuItem::Separator),
                    "double separator"
                );
            }
            for item in items {
                if let MenuItem::Submenu(menu) = item {
                    assert!(!menu.items.is_empty(), "empty submenu {}", menu.id);
                    check(&menu.items);
                }
            }
        }
        let menu = MainMenu::builtin().expect("menu");
        for top in &menu.menus {
            // The Git menu has no content yet.
            if !top.items.is_empty() {
                check(&top.items);
            }
        }
    }
}
