//! The interaction state of the menu bar: which menu is open, which item is highlighted and how
//! keyboard and mouse move through submenus. UI-independent, so it is fully unit-testable.

use crate::action::{ActionId, ActionRegistry, Context};
use crate::menu::{MainMenu, MenuItem};

/// What the navigator needs to know about actions.
pub trait MenuHost {
    /// Whether the action can be performed now (enabled and implemented).
    fn is_available(&self, action: &ActionId) -> bool;
    /// The mnemonic character of the action's menu text.
    fn mnemonic(&self, action: &ActionId) -> Option<char>;
}

/// A [`MenuHost`] backed by an action registry and a context.
pub struct RegistryHost<'a> {
    /// The registry with the action metadata and handlers.
    pub registry: &'a ActionRegistry,
    /// The UI state used for enabled checks.
    pub context: Context,
}

impl MenuHost for RegistryHost<'_> {
    fn is_available(&self, action: &ActionId) -> bool {
        self.registry.is_available(action, &self.context)
    }

    fn mnemonic(&self, action: &ActionId) -> Option<char> {
        self.registry.get(action).and_then(|a| a.mnemonic)
    }
}

/// The state of the menu bar. All methods that need menu content take the [`MainMenu`] and a
/// [`MenuHost`], so the state itself stays small and `Clone`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuNavigator {
    /// The highlighted top-level menu while the bar is active (after Alt) or a popup is open.
    bar_focus: Option<usize>,
    /// The top-level menu whose popup is open.
    open: Option<usize>,
    /// The highlighted item at each popup level.
    path: Vec<usize>,
    /// Whether the submenu of the last highlighted item is showing without a highlighted entry.
    expanded: bool,
}

impl MenuNavigator {
    /// A navigator with everything closed.
    pub fn new() -> MenuNavigator {
        MenuNavigator::default()
    }

    /// The highlighted top-level menu (open popup or Alt mode).
    pub fn bar_focus(&self) -> Option<usize> {
        self.bar_focus
    }

    /// The top-level menu whose popup is open.
    pub fn open_menu(&self) -> Option<usize> {
        self.open
    }

    /// Whether a popup is showing.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether the bar reacts to keys (Alt mode or open popup).
    pub fn is_active(&self) -> bool {
        self.bar_focus.is_some()
    }

    /// The number of popup levels that are visible (0 when closed).
    pub fn visible_levels(&self) -> usize {
        if self.open.is_none() {
            0
        } else {
            (self.path.len() + usize::from(self.expanded)).max(1)
        }
    }

    /// The highlighted item index at popup `level`.
    pub fn highlighted(&self, level: usize) -> Option<usize> {
        self.path.get(level).copied()
    }

    /// Closes everything and leaves Alt mode.
    pub fn close_all(&mut self) {
        *self = MenuNavigator::default();
    }

    /// Alt pressed and released alone: toggles the menu bar mode.
    pub fn alt_pressed(&mut self) {
        if self.is_active() {
            self.close_all();
        } else {
            self.bar_focus = Some(0);
        }
    }

    /// Alt+mnemonic (e.g. Alt+F): opens that top-level menu. Returns whether one matched.
    pub fn open_by_mnemonic(
        &mut self,
        menus: &MainMenu,
        host: &dyn MenuHost,
        mnemonic: char,
    ) -> bool {
        match menus.menu_with_mnemonic(mnemonic) {
            Some(index) => {
                self.open_top(index, true, menus, host);
                true
            }
            None => false,
        }
    }

    /// A click on a top-level menu: opens it, or closes it if it is already open.
    pub fn click_menu(&mut self, index: usize, menus: &MainMenu) {
        if self.open == Some(index) {
            self.close_all();
        } else {
            self.open_top(index, false, menus, &AlwaysAvailable);
        }
    }

    /// The mouse moved over a top-level menu: switches the open popup (or the Alt highlight).
    pub fn hover_menu(&mut self, index: usize, menus: &MainMenu) {
        if self.open.is_some() && self.open != Some(index) {
            self.open_top(index, false, menus, &AlwaysAvailable);
        } else if self.bar_focus.is_some() && self.open.is_none() {
            self.bar_focus = Some(index);
        }
    }

    /// The mouse moved over an item of popup `level`: highlights it and shows its submenu.
    pub fn hover_item(
        &mut self,
        level: usize,
        index: usize,
        menus: &MainMenu,
        host: &dyn MenuHost,
    ) {
        let Some(item) = self
            .items_at(menus, level)
            .and_then(|items| items.get(index))
        else {
            return;
        };
        self.path.truncate(level);
        self.expanded = false;
        if item_is_selectable(item, host) {
            self.path.push(index);
            self.expanded = matches!(item, MenuItem::Submenu(_));
        } else {
            // Over a greyed out entry of a submenu the submenu stays, with nothing highlighted.
            self.expanded = level > 0 && self.path.len() == level;
        }
    }

    /// A click on an item: runs an available action (closing the menus) or shows a submenu.
    pub fn click_item(
        &mut self,
        level: usize,
        index: usize,
        menus: &MainMenu,
        host: &dyn MenuHost,
    ) -> Option<ActionId> {
        let item = self.items_at(menus, level)?.get(index)?.clone();
        match item {
            MenuItem::Action(id) if host.is_available(&id) => {
                self.close_all();
                Some(id)
            }
            MenuItem::Submenu(_) => {
                self.hover_item(level, index, menus, host);
                None
            }
            _ => None,
        }
    }

    /// Arrow down.
    pub fn key_down(&mut self, menus: &MainMenu, host: &dyn MenuHost) {
        self.step(menus, host, true);
    }

    /// Arrow up.
    pub fn key_up(&mut self, menus: &MainMenu, host: &dyn MenuHost) {
        self.step(menus, host, false);
    }

    /// Arrow right: enters a submenu, otherwise moves to the next top-level menu.
    pub fn key_right(&mut self, menus: &MainMenu, host: &dyn MenuHost) {
        if self.enter_submenu(menus, host) {
            return;
        }
        self.move_top(1, menus, host);
    }

    /// Arrow left: leaves a submenu, otherwise moves to the previous top-level menu.
    pub fn key_left(&mut self, menus: &MainMenu, host: &dyn MenuHost) {
        if self.expanded {
            self.expanded = false;
        } else if self.path.len() > 1 {
            self.path.pop();
        } else {
            self.move_top(-1, menus, host);
        }
    }

    /// Enter: opens the highlighted menu or submenu, or runs the highlighted action.
    pub fn enter(&mut self, menus: &MainMenu, host: &dyn MenuHost) -> Option<ActionId> {
        if self.open.is_none() {
            if let Some(index) = self.bar_focus {
                self.open_top(index, true, menus, host);
            }
            return None;
        }
        let level = self.current_level();
        let index = self.path.get(level).copied()?;
        match self.items_at(menus, level)?.get(index)?.clone() {
            MenuItem::Action(id) if host.is_available(&id) => {
                self.close_all();
                Some(id)
            }
            MenuItem::Submenu(_) => {
                self.enter_submenu(menus, host);
                None
            }
            _ => None,
        }
    }

    /// Escape: closes one submenu level, otherwise everything.
    pub fn escape(&mut self) {
        if self.expanded {
            self.expanded = false;
        } else if self.path.len() > 1 {
            self.path.pop();
        } else {
            self.close_all();
        }
    }

    /// A mnemonic key while the menu is active: picks the item (or top-level menu) that has it.
    pub fn press_mnemonic(
        &mut self,
        mnemonic: char,
        menus: &MainMenu,
        host: &dyn MenuHost,
    ) -> Option<ActionId> {
        if self.open.is_none() {
            if self.bar_focus.is_some() {
                self.open_by_mnemonic(menus, host, mnemonic);
            }
            return None;
        }
        let level = self.current_level();
        let items = self.items_at(menus, level)?;
        let start = self.path.get(level).map_or(0, |i| i + 1);
        let found = (0..items.len())
            .map(|offset| (start + offset) % items.len())
            .find(|&i| match &items[i] {
                MenuItem::Action(id) => {
                    host.is_available(id)
                        && host
                            .mnemonic(id)
                            .is_some_and(|m| m.eq_ignore_ascii_case(&mnemonic))
                }
                MenuItem::Submenu(menu) => menu
                    .mnemonic
                    .is_some_and(|m| m.eq_ignore_ascii_case(&mnemonic)),
                MenuItem::Separator => false,
            })?;
        self.hover_item(level, found, menus, host);
        self.enter(menus, host)
    }

    // --- internals ---

    /// The popup level that keyboard navigation currently acts on.
    fn current_level(&self) -> usize {
        if self.expanded {
            self.path.len()
        } else {
            self.path.len().saturating_sub(1)
        }
    }

    fn open_top(
        &mut self,
        index: usize,
        highlight_first: bool,
        menus: &MainMenu,
        host: &dyn MenuHost,
    ) {
        if index >= menus.menus.len() {
            return;
        }
        self.bar_focus = Some(index);
        self.open = Some(index);
        self.path.clear();
        self.expanded = false;
        if highlight_first && let Some(first) = first_selectable(&menus.menus[index].items, host) {
            self.path.push(first);
        }
    }

    fn move_top(&mut self, delta: isize, menus: &MainMenu, host: &dyn MenuHost) {
        let count = menus.menus.len().cast_signed();
        let Some(current) = self.bar_focus else {
            return;
        };
        if count == 0 {
            return;
        }
        let next = (current.cast_signed() + delta)
            .rem_euclid(count)
            .cast_unsigned();
        if self.open.is_some() {
            self.open_top(next, true, menus, host);
        } else {
            self.bar_focus = Some(next);
        }
    }

    /// Shows the submenu of the highlighted item and highlights its first entry.
    fn enter_submenu(&mut self, menus: &MainMenu, host: &dyn MenuHost) -> bool {
        if self.open.is_none() {
            return false;
        }
        let level = self.current_level();
        let Some(&index) = self.path.get(level) else {
            return false;
        };
        let Some(MenuItem::Submenu(submenu)) = self
            .items_at(menus, level)
            .and_then(|items| items.get(index))
        else {
            return false;
        };
        self.expanded = false;
        self.path.truncate(level + 1);
        if let Some(first) = first_selectable(&submenu.items, host) {
            self.path.push(first);
        } else {
            self.expanded = true;
        }
        true
    }

    fn step(&mut self, menus: &MainMenu, host: &dyn MenuHost, forward: bool) {
        if self.open.is_none() {
            if let Some(index) = self.bar_focus {
                self.open_top(index, true, menus, host);
            }
            return;
        }
        let level = self.current_level();
        let Some(items) = self.items_at(menus, level) else {
            return;
        };
        let count = items.len();
        let current = if level < self.path.len() {
            Some(self.path[level])
        } else {
            None
        };
        let mut candidate = match (current, forward) {
            (Some(i), true) => i + 1,
            (Some(i), false) => i + count - 1,
            (None, true) => 0,
            (None, false) => count.saturating_sub(1),
        };
        for _ in 0..count {
            let index = candidate % count;
            if item_is_selectable(&items[index], host) {
                self.path.truncate(level);
                self.path.push(index);
                self.expanded = false;
                return;
            }
            candidate = if forward {
                index + 1
            } else {
                index + count - 1
            };
        }
    }

    fn items_at<'a>(&self, menus: &'a MainMenu, level: usize) -> Option<&'a [MenuItem]> {
        let mut items: &[MenuItem] = &menus.menus.get(self.open?)?.items;
        for depth in 0..level {
            match items.get(*self.path.get(depth)?)? {
                MenuItem::Submenu(menu) => items = &menu.items,
                _ => return None,
            }
        }
        Some(items)
    }
}

struct AlwaysAvailable;

impl MenuHost for AlwaysAvailable {
    fn is_available(&self, _action: &ActionId) -> bool {
        true
    }

    fn mnemonic(&self, _action: &ActionId) -> Option<char> {
        None
    }
}

/// Whether an entry can be highlighted and chosen: an available action, or a submenu that has at
/// least one available entry. Menus draw everything else greyed out.
pub fn is_item_available(item: &MenuItem, host: &dyn MenuHost) -> bool {
    match item {
        MenuItem::Action(id) => host.is_available(id),
        MenuItem::Submenu(menu) => menu
            .items
            .iter()
            .any(|entry| is_item_available(entry, host)),
        MenuItem::Separator => false,
    }
}

fn item_is_selectable(item: &MenuItem, host: &dyn MenuHost) -> bool {
    is_item_available(item, host)
}

fn first_selectable(items: &[MenuItem], host: &dyn MenuHost) -> Option<usize> {
    items.iter().position(|item| item_is_selectable(item, host))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Host;

    impl MenuHost for Host {
        fn is_available(&self, action: &ActionId) -> bool {
            action.as_str() != "Off"
        }

        fn mnemonic(&self, action: &ActionId) -> Option<char> {
            action.as_str().chars().next()
        }
    }

    fn menus() -> MainMenu {
        MainMenu::from_json(
            r#"{"menus":[
              {"id":"F","text":"_File","items":["Open","-","Off",{"id":"R","text":"_Recent","items":["One","Two"]},"-","Exit"]},
              {"id":"E","text":"_Edit","items":["Undo","Redo"]},
              {"id":"H","text":"_Help","items":["About"]}]}"#,
        )
        .expect("menus")
    }

    #[test]
    fn opening_with_the_keyboard_highlights_the_first_available_item() {
        let m = MainMenu::from_json(
            r#"{"menus":[{"id":"M","text":"_Menu","items":["Off","-","Open"]}]}"#,
        )
        .expect("menus");
        let mut nav = MenuNavigator::new();
        assert!(nav.open_by_mnemonic(&m, &Host, 'm'));
        assert_eq!(nav.highlighted(0), Some(2));
        // Entering the menu bar with Alt and arrow down behaves the same.
        nav.close_all();
        nav.alt_pressed();
        nav.key_down(&m, &Host);
        assert_eq!(nav.highlighted(0), Some(2));
    }

    #[test]
    fn submenus_without_available_entries_are_unavailable() {
        let m = MainMenu::from_json(
            r#"{"menus":[{"id":"M","text":"_Menu","items":[
                {"id":"S","text":"S","items":["Off"]},
                {"id":"T","text":"T","items":["Off",{"id":"U","text":"U","items":["Open"]}]}]}]}"#,
        )
        .expect("menus");
        let items = &m.menus[0].items;
        assert!(!is_item_available(&items[0], &Host));
        assert!(is_item_available(&items[1], &Host));
        let mut nav = MenuNavigator::new();
        nav.open_by_mnemonic(&m, &Host, 'm');
        assert_eq!(nav.highlighted(0), Some(1));
    }

    #[test]
    fn click_opens_toggles_and_hover_switches() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        nav.click_menu(0, &m);
        assert_eq!(nav.open_menu(), Some(0));
        assert_eq!(nav.visible_levels(), 1);
        nav.hover_menu(1, &m);
        assert_eq!(nav.open_menu(), Some(1));
        nav.click_menu(1, &m);
        assert!(!nav.is_active());
    }

    #[test]
    fn hover_does_not_open_when_closed() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        nav.hover_menu(1, &m);
        assert!(!nav.is_active());
        nav.alt_pressed();
        nav.hover_menu(2, &m);
        assert_eq!(nav.bar_focus(), Some(2));
        assert!(!nav.is_open());
    }

    #[test]
    fn alt_toggles_bar_mode_and_mnemonics_open_menus() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        nav.alt_pressed();
        assert_eq!(nav.bar_focus(), Some(0));
        assert_eq!(nav.press_mnemonic('e', &m, &Host), None);
        assert_eq!(nav.open_menu(), Some(1));
        assert_eq!(nav.highlighted(0), Some(0));
        nav.alt_pressed();
        assert!(!nav.is_active());
        assert!(nav.open_by_mnemonic(&m, &Host, 'H'));
        assert_eq!(nav.open_menu(), Some(2));
        assert!(!nav.open_by_mnemonic(&m, &Host, 'x'));
    }

    #[test]
    fn arrows_skip_separators_and_unavailable_items_and_wrap() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        assert!(nav.open_by_mnemonic(&m, &Host, 'f'));
        assert_eq!(nav.highlighted(0), Some(0)); // Open
        nav.key_down(&m, &Host);
        assert_eq!(nav.highlighted(0), Some(3)); // skips "-" and unavailable "Off"
        nav.key_down(&m, &Host);
        assert_eq!(nav.highlighted(0), Some(5)); // Exit
        nav.key_down(&m, &Host);
        assert_eq!(nav.highlighted(0), Some(0)); // wraps
        nav.key_up(&m, &Host);
        assert_eq!(nav.highlighted(0), Some(5));
    }

    #[test]
    fn right_enters_submenu_left_leaves_it() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        nav.open_by_mnemonic(&m, &Host, 'f');
        nav.key_down(&m, &Host);
        nav.key_right(&m, &Host);
        assert_eq!(nav.visible_levels(), 2);
        assert_eq!(nav.highlighted(1), Some(0));
        nav.key_down(&m, &Host);
        assert_eq!(nav.highlighted(1), Some(1));
        nav.key_left(&m, &Host);
        assert_eq!(nav.visible_levels(), 1);
        assert_eq!(nav.highlighted(0), Some(3));
    }

    #[test]
    fn left_and_right_switch_top_level_menus_with_wrap() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        nav.open_by_mnemonic(&m, &Host, 'f');
        nav.key_left(&m, &Host);
        assert_eq!(nav.open_menu(), Some(2));
        nav.key_right(&m, &Host);
        assert_eq!(nav.open_menu(), Some(0));
        assert_eq!(nav.highlighted(0), Some(0));
    }

    #[test]
    fn enter_runs_available_action_and_closes() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        nav.open_by_mnemonic(&m, &Host, 'f');
        assert_eq!(nav.enter(&m, &Host), Some(ActionId::new("Open")));
        assert!(!nav.is_active());
    }

    #[test]
    fn enter_on_submenu_opens_it_instead_of_running() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        nav.open_by_mnemonic(&m, &Host, 'f');
        nav.key_down(&m, &Host);
        assert_eq!(nav.enter(&m, &Host), None);
        assert_eq!(nav.visible_levels(), 2);
        assert_eq!(nav.enter(&m, &Host), Some(ActionId::new("One")));
    }

    #[test]
    fn escape_closes_one_level_then_everything() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        nav.open_by_mnemonic(&m, &Host, 'f');
        nav.key_down(&m, &Host);
        nav.key_right(&m, &Host);
        nav.escape();
        assert_eq!(nav.visible_levels(), 1);
        nav.escape();
        assert!(!nav.is_active());
    }

    #[test]
    fn item_mnemonics_pick_actions_and_submenus() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        nav.open_by_mnemonic(&m, &Host, 'f');
        assert_eq!(
            nav.press_mnemonic('e', &m, &Host),
            Some(ActionId::new("Exit"))
        );
        nav.open_by_mnemonic(&m, &Host, 'f');
        assert_eq!(nav.press_mnemonic('r', &m, &Host), None);
        assert_eq!(nav.visible_levels(), 2);
        // "Off" is unavailable, so its mnemonic does nothing.
        nav.close_all();
        nav.open_by_mnemonic(&m, &Host, 'f');
        assert_eq!(nav.press_mnemonic('z', &m, &Host), None);
    }

    #[test]
    fn mouse_hover_and_click_on_items() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        nav.click_menu(0, &m);
        nav.hover_item(0, 3, &m, &Host);
        assert_eq!(nav.visible_levels(), 2);
        assert_eq!(nav.highlighted(1), None);
        nav.hover_item(0, 0, &m, &Host);
        assert_eq!(nav.visible_levels(), 1);
        // Unavailable items and separators are not highlighted or run.
        nav.hover_item(0, 2, &m, &Host);
        assert_eq!(nav.highlighted(0), None);
        assert_eq!(nav.click_item(0, 2, &m, &Host), None);
        assert_eq!(nav.click_item(0, 5, &m, &Host), Some(ActionId::new("Exit")));
        assert!(!nav.is_active());
    }

    #[test]
    fn click_on_submenu_item_then_action_inside() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        nav.click_menu(0, &m);
        assert_eq!(nav.click_item(0, 3, &m, &Host), None);
        assert_eq!(nav.click_item(1, 1, &m, &Host), Some(ActionId::new("Two")));
    }

    #[test]
    fn a_submenu_stays_open_over_unavailable_entries() {
        let menus = MainMenu::from_json(
            r#"{"menus":[{"id":"M","text":"_Menu","items":[
              {"id":"S","text":"_Sub","items":["One","Off","Two"]},"Off"]}]}"#,
        )
        .expect("menus");
        let mut nav = MenuNavigator::new();
        nav.click_menu(0, &menus);
        nav.hover_item(0, 0, &menus, &Host);
        nav.hover_item(1, 0, &menus, &Host);
        assert_eq!(nav.visible_levels(), 2);
        // The greyed out entry in the middle: nothing is highlighted, the submenu stays.
        nav.hover_item(1, 1, &menus, &Host);
        assert_eq!((nav.visible_levels(), nav.highlighted(1)), (2, None));
        assert_eq!(nav.highlighted(0), Some(0));
        nav.hover_item(1, 2, &menus, &Host);
        assert_eq!(nav.highlighted(1), Some(2));
        // An unavailable entry of the parent menu still closes it.
        nav.hover_item(0, 1, &menus, &Host);
        assert_eq!((nav.visible_levels(), nav.highlighted(0)), (1, None));
    }

    #[test]
    fn invalid_indices_are_ignored() {
        let m = menus();
        let mut nav = MenuNavigator::new();
        nav.click_menu(99, &m);
        assert!(!nav.is_active());
        nav.click_menu(0, &m);
        nav.hover_item(0, 99, &m, &Host);
        nav.hover_item(7, 0, &m, &Host);
        assert_eq!(nav.click_item(0, 99, &m, &Host), None);
    }
}
