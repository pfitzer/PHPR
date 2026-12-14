//! `File | Recent Projects`: the recent projects as menu entries (newest first, at most
//! [`MENU_PROJECTS`]), then `Clear List`. The entries are actions that are worded after the list,
//! so the list is built again whenever it changes.

use gpui_kit::gpui::{Context, Window};
use phpr_keymap::{ActionId, Menu, MenuItem};

use super::MainWindow;
use crate::shortcuts::{CLEAR_RECENT_PROJECTS, MENU_PROJECTS, recent_project_action};

/// The id of the menu group.
const GROUP: &str = "$LRU";

/// The entry the action `id` stands for, if it is one of `Recent Projects`.
pub(super) fn recent_index(id: &str) -> Option<usize> {
    id.strip_prefix("OpenRecentProject")?.parse().ok()
}

/// The items of the group for `count` projects: the projects, a separator and `Clear List`, then
/// what was in the group before apart from the old entries.
fn items(count: usize, rest: Vec<MenuItem>) -> Vec<MenuItem> {
    let mut items: Vec<MenuItem> = (0..count.min(MENU_PROJECTS))
        .map(|index| MenuItem::Action(ActionId::new(&recent_project_action(index))))
        .collect();
    if count > 0 {
        items.push(MenuItem::Action(ActionId::new(CLEAR_RECENT_PROJECTS)));
        items.push(MenuItem::Separator);
    }
    items.extend(rest);
    items
}

/// Whether `item` is one of the entries this module puts into the group.
fn is_generated(item: &MenuItem) -> bool {
    match item {
        MenuItem::Action(id) => {
            recent_index(id.as_str()).is_some() || id.as_str() == CLEAR_RECENT_PROJECTS
        }
        MenuItem::Separator => true,
        MenuItem::Submenu(_) => false,
    }
}

/// The group `$LRU` in `menus`, at any depth.
fn group_mut(menus: &mut [Menu]) -> Option<&mut Menu> {
    for menu in menus {
        if menu.id == GROUP {
            return Some(menu);
        }
        for item in &mut menu.items {
            if let MenuItem::Submenu(sub) = item
                && let Some(found) = group_mut(std::slice::from_mut(sub))
            {
                return Some(found);
            }
        }
    }
    None
}

impl MainWindow {
    /// Words the entries of `File | Recent Projects` after the list of recent projects.
    pub(super) fn refresh_recent_menu(&mut self) {
        let projects = self.session.recent_projects();
        for (index, path) in projects.iter().take(MENU_PROJECTS).enumerate() {
            let id = ActionId::new(&recent_project_action(index));
            if let Err(err) = self.shortcuts.registry_mut().set_text(&id, path) {
                tracing::warn!(%err, "failed to word a recent project entry");
            }
        }
        if let Some(group) = group_mut(&mut self.main_menu.menus) {
            let rest = group
                .items
                .drain(..)
                .filter(|item| !is_generated(item))
                .collect();
            group.items = items(projects.len(), rest);
        }
    }

    /// An entry of `File | Recent Projects` was chosen. Returns whether `action` is one.
    pub(super) fn perform_recent(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if action == CLEAR_RECENT_PROJECTS {
            self.session.clear_recent_projects();
            self.session.save();
            self.refresh_recent_menu();
            cx.notify();
            return true;
        }
        let Some(index) = recent_index(action) else {
            return false;
        };
        if let Some(path) = self.session.recent_projects().get(index) {
            self.open_recent(&path.clone(), window, cx);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_group_lists_the_projects_then_clear_list() {
        let rest = vec![MenuItem::Action(ActionId::new("ManageRecentProjects"))];
        let built = items(2, rest.clone());
        let ids: Vec<_> = built
            .iter()
            .map(|item| match item {
                MenuItem::Action(id) => id.as_str().to_owned(),
                MenuItem::Separator => "-".to_owned(),
                MenuItem::Submenu(_) => "submenu".to_owned(),
            })
            .collect();
        assert_eq!(
            ids,
            [
                "OpenRecentProject0",
                "OpenRecentProject1",
                "ClearRecentProjects",
                "-",
                "ManageRecentProjects"
            ]
        );
        // Without projects only what was there stays.
        assert_eq!(items(0, rest.clone()), rest);
        // No more than the menu holds.
        assert_eq!(items(99, Vec::new()).len(), MENU_PROJECTS + 2);
    }

    #[test]
    fn entries_are_recognized_by_their_ids() {
        assert_eq!(recent_index("OpenRecentProject3"), Some(3));
        assert_eq!(recent_index("OpenFile"), None);
        assert_eq!(recent_index("OpenRecentProjectX"), None);
        assert!(is_generated(&MenuItem::Separator));
        assert!(!is_generated(&MenuItem::Action(ActionId::new(
            "ManageRecentProjects"
        ))));
    }
}
