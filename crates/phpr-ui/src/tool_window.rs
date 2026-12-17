//! The tool window framework: registered tool windows, their visibility and sizes.
//!
//! A tool window is docked at one of three anchors and shown by a stripe button. At most one tool
//! window per anchor is visible at a time. The stripes follow the "New UI" arrangement the window
//! skeleton uses: left-anchored windows on the upper part of the left stripe, bottom-anchored
//! windows on its lower part, right-anchored windows on the right stripe.
//!
//! [`ToolWindows`] holds the pure state (no GPUI), so everything here is unit-testable. The window
//! view renders it.

use std::collections::BTreeMap;

use gpui_kit::gpui::{AnyElement, AnyView, IntoElement, ParentElement, Styled, div};
use phpr_settings::{LayoutState, ToolWindowState};

use crate::metrics;
use crate::theme::Theme;
use crate::window::color;

/// Smallest size of a docked tool window in logical pixels.
pub(crate) const MIN_SIZE: f32 = 120.0;

/// What a docked tool window always leaves of the space it grows into, so that the editor and
/// the resize handle stay reachable.
pub(crate) const MIN_REMAINING: f32 = 100.0;

/// The edge of the window a tool window is docked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    /// Left edge, between the left stripe and the editor.
    Left,
    /// Bottom edge, below the editor.
    Bottom,
    /// Right edge, between the editor and the right stripe.
    Right,
}

impl Anchor {
    /// All anchors in stripe order.
    pub const ALL: [Anchor; 3] = [Anchor::Left, Anchor::Bottom, Anchor::Right];
}

/// A tool window: what the stripe button and the panel show.
pub trait ToolWindow {
    /// The stable id used in the layout file and to find the window (`Project`, `Terminal`, ...).
    fn id(&self) -> &str;
    /// The title in the panel header and the tooltip.
    fn title(&self) -> &str;
    /// Where the tool window is docked.
    fn anchor(&self) -> Anchor;
    /// The size (width or height) before the user resized it.
    fn default_size(&self) -> f32;
    /// Whether the tool window is shown the first time the IDE starts.
    fn default_visible(&self) -> bool {
        false
    }
    /// The PhpStorm action that toggles this window (`ActivateProjectToolWindow`), if any.
    fn activate_action(&self) -> Option<&str> {
        None
    }
    /// The panel content below the header.
    fn content(&self, theme: &Theme) -> AnyElement;
    /// Replaces the view shown as content; windows that cannot change ignore it.
    fn set_view(&mut self, _view: Option<AnyView>) {}
}

/// A tool window that has no content yet: it shows its title in the middle.
#[derive(Debug, Clone)]
pub struct PlaceholderToolWindow {
    /// The content; without one the window shows its title.
    pub view: Option<AnyView>,
    /// See [`ToolWindow::id`].
    pub id: &'static str,
    /// See [`ToolWindow::title`].
    pub title: &'static str,
    /// See [`ToolWindow::anchor`].
    pub anchor: Anchor,
    /// See [`ToolWindow::default_size`].
    pub default_size: f32,
    /// See [`ToolWindow::activate_action`].
    pub action: Option<&'static str>,
}

impl ToolWindow for PlaceholderToolWindow {
    fn id(&self) -> &str {
        self.id
    }
    fn title(&self) -> &str {
        self.title
    }
    fn anchor(&self) -> Anchor {
        self.anchor
    }
    fn default_size(&self) -> f32 {
        self.default_size
    }
    fn activate_action(&self) -> Option<&str> {
        self.action
    }
    fn set_view(&mut self, view: Option<AnyView>) {
        self.view = view;
    }
    fn content(&self, theme: &Theme) -> AnyElement {
        if let Some(view) = &self.view {
            return view.clone().into_any_element();
        }
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(color(theme.ui.tree_background))
            .text_color(color(theme.ui.menu_disabled_foreground))
            .child(self.title)
            .into_any_element()
    }
}

/// The Project tool window. It shows `view` (the file tree) or, without one, its title.
#[derive(Clone)]
pub struct ProjectToolWindow {
    view: Option<AnyView>,
}

impl ProjectToolWindow {
    /// Creates the tool window around the view of the file tree.
    pub fn new(view: Option<AnyView>) -> ProjectToolWindow {
        ProjectToolWindow { view }
    }
}

impl ToolWindow for ProjectToolWindow {
    fn id(&self) -> &str {
        "Project"
    }
    fn title(&self) -> &str {
        "Project"
    }
    fn anchor(&self) -> Anchor {
        Anchor::Left
    }
    fn default_size(&self) -> f32 {
        metrics::PROJECT_PANEL_WIDTH
    }
    fn default_visible(&self) -> bool {
        true
    }
    fn activate_action(&self) -> Option<&str> {
        Some("ActivateProjectToolWindow")
    }
    fn content(&self, theme: &Theme) -> AnyElement {
        match &self.view {
            Some(view) => view.clone().into_any_element(),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(color(theme.ui.tree_background))
                .text_color(color(theme.ui.menu_disabled_foreground))
                .child("Project")
                .into_any_element(),
        }
    }
}

/// The ids of the actions that toggle the built-in tool windows.
pub(crate) const ACTIVATE_ACTIONS: [&str; 9] = [
    "ActivateRunToolWindow",
    "ActivateDebugToolWindow",
    "ActivateProjectToolWindow",
    "ActivateCommitToolWindow",
    "ActivateStructureToolWindow",
    "ActivateTerminalToolWindow",
    "ActivateFindToolWindow",
    "ActivateProblemsViewToolWindow",
    "ActivateVersionControlToolWindow",
];

/// The views of the tool windows that have content.
#[derive(Clone, Default)]
pub struct ToolWindowViews {
    /// The Project window.
    pub project: Option<AnyView>,
    /// The Commit window.
    pub commit: Option<AnyView>,
    /// The Git window.
    pub git: Option<AnyView>,
    /// The Find window.
    pub find: Option<AnyView>,
    /// The Terminal window.
    pub terminal: Option<AnyView>,
    /// The Debug window.
    pub debug: Option<AnyView>,
    /// The Problems window.
    pub problems: Option<AnyView>,
    /// The Run window.
    pub run: Option<AnyView>,
    /// The Database window.
    pub database: Option<AnyView>,
}

/// PhpStorm's default tool windows. The windows without a view show their title.
pub fn builtin(views: ToolWindowViews) -> Vec<Box<dyn ToolWindow>> {
    let ToolWindowViews {
        project,
        commit,
        git,
        find,
        terminal,
        debug,
        problems,
        run,
        database,
    } = views;
    let placeholder = |id, title, anchor, default_size, action| {
        Box::new(PlaceholderToolWindow {
            view: None,
            id,
            title,
            anchor,
            default_size,
            action,
        }) as Box<dyn ToolWindow>
    };
    vec![
        Box::new(ProjectToolWindow::new(project)),
        Box::new(PlaceholderToolWindow {
            view: commit,
            id: "Commit",
            title: "Commit",
            anchor: Anchor::Left,
            default_size: metrics::PROJECT_PANEL_WIDTH,
            action: Some("ActivateCommitToolWindow"),
        }),
        placeholder(
            "Structure",
            "Structure",
            Anchor::Left,
            metrics::PROJECT_PANEL_WIDTH,
            Some("ActivateStructureToolWindow"),
        ),
        Box::new(PlaceholderToolWindow {
            view: terminal,
            id: "Terminal",
            title: "Terminal",
            anchor: Anchor::Bottom,
            default_size: metrics::BOTTOM_PANEL_HEIGHT,
            action: Some("ActivateTerminalToolWindow"),
        }),
        Box::new(PlaceholderToolWindow {
            view: run,
            id: "Run",
            title: "Run",
            anchor: Anchor::Bottom,
            default_size: metrics::BOTTOM_PANEL_HEIGHT,
            action: Some("ActivateRunToolWindow"),
        }),
        Box::new(PlaceholderToolWindow {
            view: debug,
            id: "Debug",
            title: "Debug",
            anchor: Anchor::Bottom,
            default_size: metrics::BOTTOM_PANEL_HEIGHT,
            action: Some("ActivateDebugToolWindow"),
        }),
        Box::new(PlaceholderToolWindow {
            view: find,
            id: "Find",
            title: "Find",
            anchor: Anchor::Bottom,
            default_size: metrics::BOTTOM_PANEL_HEIGHT,
            action: Some("ActivateFindToolWindow"),
        }),
        Box::new(PlaceholderToolWindow {
            view: problems,
            id: "Problems",
            title: "Problems",
            anchor: Anchor::Bottom,
            default_size: metrics::BOTTOM_PANEL_HEIGHT,
            action: Some("ActivateProblemsViewToolWindow"),
        }),
        Box::new(PlaceholderToolWindow {
            view: git,
            id: "Git",
            title: "Git",
            anchor: Anchor::Bottom,
            default_size: metrics::BOTTOM_PANEL_HEIGHT,
            action: Some("ActivateVersionControlToolWindow"),
        }),
        Box::new(PlaceholderToolWindow {
            view: database,
            id: "Database",
            title: "Database",
            anchor: Anchor::Right,
            default_size: metrics::PROJECT_PANEL_WIDTH,
            action: None,
        }),
        placeholder(
            "Notifications",
            "Notifications",
            Anchor::Right,
            metrics::PROJECT_PANEL_WIDTH,
            None,
        ),
    ]
}

/// The size a drag produces: the panel grows when the edge moves away from the editor.
///
/// `dx` and `dy` are the pointer movement since the drag started.
pub(crate) fn dragged_size(anchor: Anchor, start_size: f32, dx: f32, dy: f32) -> f32 {
    match anchor {
        Anchor::Left => start_size + dx,
        Anchor::Right => start_size - dx,
        Anchor::Bottom => start_size - dy,
    }
}

/// Clamps a size to [`MIN_SIZE`] and to `available` (the space the window can grow into) less
/// [`MIN_REMAINING`]. A space smaller than the minimum still gives the minimum.
pub(crate) fn clamp_size(size: f32, available: f32) -> f32 {
    let size = if size.is_finite() { size } else { MIN_SIZE };
    let max = (available - MIN_REMAINING).max(MIN_SIZE);
    size.clamp(MIN_SIZE, max)
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    visible: bool,
    size: Option<f32>,
}

/// The registered tool windows and their state.
pub struct ToolWindows {
    windows: Vec<Box<dyn ToolWindow>>,
    state: Vec<Entry>,
    /// The tool window that has the focus, if any.
    active: Option<usize>,
    /// The windows `HideAllWindows` hid, to bring them back on the next call.
    hidden_by_hide_all: Vec<usize>,
}

impl ToolWindows {
    /// Registers `windows` and applies the saved layout; windows missing from it use their
    /// defaults. When the layout shows several windows at one anchor, the first one wins.
    pub fn new(windows: Vec<Box<dyn ToolWindow>>, saved: &LayoutState) -> ToolWindows {
        let state: Vec<Entry> = windows
            .iter()
            .map(|window| match saved.tool_windows.get(window.id()) {
                Some(saved) => Entry {
                    visible: saved.visible,
                    size: saved.size.filter(|size| size.is_finite()),
                },
                None => Entry {
                    visible: window.default_visible(),
                    size: None,
                },
            })
            .collect();
        let mut tool_windows = ToolWindows {
            windows,
            state,
            active: None,
            hidden_by_hide_all: Vec::new(),
        };
        for anchor in Anchor::ALL {
            let mut shown = false;
            for index in tool_windows.indices_at(anchor) {
                if tool_windows.state[index].visible && shown {
                    tool_windows.state[index].visible = false;
                }
                shown |= tool_windows.state[index].visible;
            }
        }
        tool_windows
    }

    /// Replaces the content of the window with `id`.
    pub fn set_view(&mut self, id: &str, view: Option<AnyView>) {
        if let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) {
            window.set_view(view);
        }
    }

    /// The registered tool windows in registration (= stripe) order.
    pub fn windows(&self) -> &[Box<dyn ToolWindow>] {
        &self.windows
    }

    fn indices_at(&self, anchor: Anchor) -> Vec<usize> {
        (0..self.windows.len())
            .filter(|&index| self.windows[index].anchor() == anchor)
            .collect()
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.windows.iter().position(|window| window.id() == id)
    }

    /// The tool window toggled by `action`, if any.
    pub fn id_for_action(&self, action: &str) -> Option<&str> {
        self.windows
            .iter()
            .find(|window| window.activate_action() == Some(action))
            .map(|window| window.id())
    }

    /// Whether the window with this id is shown.
    pub fn is_visible(&self, id: &str) -> bool {
        self.index_of(id)
            .is_some_and(|index| self.state[index].visible)
    }

    /// The visible window at `anchor`.
    pub fn visible_at(&self, anchor: Anchor) -> Option<&dyn ToolWindow> {
        self.indices_at(anchor)
            .into_iter()
            .find(|&index| self.state[index].visible)
            .map(|index| self.windows[index].as_ref())
    }

    /// The id of the focused tool window.
    pub fn active(&self) -> Option<&str> {
        self.active.map(|index| self.windows[index].id())
    }

    /// Whether a tool window (rather than the editor) has the focus.
    pub fn has_focus(&self) -> bool {
        self.active.is_some()
    }

    /// The size of the window with this id: the saved size or the default, within the limits for a
    /// window of `available` pixels in that direction.
    pub fn size(&self, id: &str, available: f32) -> f32 {
        self.index_of(id).map_or(MIN_SIZE, |index| {
            let size = self.state[index]
                .size
                .unwrap_or_else(|| self.windows[index].default_size());
            clamp_size(size, available)
        })
    }

    /// Stores a new size (clamped).
    pub fn set_size(&mut self, id: &str, size: f32, available: f32) {
        if let Some(index) = self.index_of(id) {
            self.state[index].size = Some(clamp_size(size, available));
        }
    }

    /// Shows the window, hides the other window at its anchor and moves the focus to it.
    pub fn show(&mut self, id: &str) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let anchor = self.windows[index].anchor();
        for other in self.indices_at(anchor) {
            self.state[other].visible = other == index;
        }
        self.active = Some(index);
        self.hidden_by_hide_all.clear();
    }

    /// Hides the window; the focus returns to the editor if it was in this window.
    pub fn hide(&mut self, id: &str) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        self.state[index].visible = false;
        if self.active == Some(index) {
            self.active = None;
        }
    }

    /// What a stripe button, `Alt+<n>` and the menu items do: a hidden window is shown and
    /// focused, a visible window without focus gets the focus, a focused window is hidden.
    pub fn toggle(&mut self, id: &str) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        if self.state[index].visible && self.active == Some(index) {
            self.hide(id);
        } else if self.state[index].visible {
            self.active = Some(index);
        } else {
            self.show(id);
        }
    }

    /// Moves the focus to a visible tool window (a click into its panel).
    pub fn activate(&mut self, id: &str) {
        if let Some(index) = self.index_of(id)
            && self.state[index].visible
        {
            self.active = Some(index);
        }
    }

    /// Moves the focus back to the editor (a click into it).
    pub fn deactivate(&mut self) {
        self.active = None;
    }

    /// `Hide Active Tool Window` (`Shift+Escape`).
    pub fn hide_active(&mut self) {
        if let Some(index) = self.active {
            let id = self.windows[index].id().to_owned();
            self.hide(&id);
        }
    }

    /// `Hide All Tool Windows` (`Ctrl+Shift+F12`): hides everything; calling it again brings the
    /// windows back.
    pub fn toggle_hide_all(&mut self) {
        let visible: Vec<usize> = (0..self.windows.len())
            .filter(|&index| self.state[index].visible)
            .collect();
        if visible.is_empty() {
            for index in std::mem::take(&mut self.hidden_by_hide_all) {
                self.state[index].visible = true;
            }
        } else {
            for &index in &visible {
                self.state[index].visible = false;
            }
            self.active = None;
            self.hidden_by_hide_all = visible;
        }
    }

    /// The state to save in the layout file.
    pub fn to_state(&self) -> BTreeMap<String, ToolWindowState> {
        self.windows
            .iter()
            .zip(&self.state)
            .map(|(window, entry)| {
                (
                    window.id().to_owned(),
                    ToolWindowState {
                        visible: entry.visible,
                        size: entry.size,
                    },
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows() -> ToolWindows {
        ToolWindows::new(builtin(ToolWindowViews::default()), &LayoutState::default())
    }

    #[test]
    fn project_is_the_only_window_shown_by_default() {
        let tool_windows = windows();
        let visible: Vec<&str> = tool_windows
            .windows()
            .iter()
            .map(|window| window.id())
            .filter(|id| tool_windows.is_visible(id))
            .collect();
        assert_eq!(visible, ["Project"]);
        assert_eq!(tool_windows.active(), None);
    }

    #[test]
    fn builtin_ids_and_actions_are_unique_and_registered() {
        let tool_windows = windows();
        let mut ids: Vec<&str> = tool_windows.windows().iter().map(|w| w.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), tool_windows.windows().len());
        let actions: Vec<&str> = tool_windows
            .windows()
            .iter()
            .filter_map(|w| w.activate_action())
            .collect();
        assert_eq!(actions.len(), ACTIVATE_ACTIONS.len());
        for action in actions {
            assert!(ACTIVATE_ACTIONS.contains(&action), "{action}");
        }
    }

    #[test]
    fn showing_a_window_replaces_the_one_at_the_same_anchor() {
        let mut tool_windows = windows();
        tool_windows.show("Structure");
        assert!(tool_windows.is_visible("Structure"));
        assert!(!tool_windows.is_visible("Project"));
        tool_windows.show("Terminal");
        assert!(tool_windows.is_visible("Structure"));
        assert!(tool_windows.is_visible("Terminal"));
        assert_eq!(tool_windows.active(), Some("Terminal"));
    }

    #[test]
    fn toggle_shows_focuses_then_hides() {
        let mut tool_windows = windows();
        // Visible but not focused: the first toggle focuses it.
        tool_windows.toggle("Project");
        assert!(tool_windows.is_visible("Project"));
        assert_eq!(tool_windows.active(), Some("Project"));
        tool_windows.toggle("Project");
        assert!(!tool_windows.is_visible("Project"));
        assert_eq!(tool_windows.active(), None);
        tool_windows.toggle("Project");
        assert!(tool_windows.is_visible("Project"));
        assert!(tool_windows.has_focus());
    }

    #[test]
    fn clicking_into_the_editor_removes_the_focus() {
        let mut tool_windows = windows();
        tool_windows.show("Terminal");
        tool_windows.deactivate();
        assert!(!tool_windows.has_focus());
        assert!(tool_windows.is_visible("Terminal"));
        tool_windows.activate("Terminal");
        assert_eq!(tool_windows.active(), Some("Terminal"));
        tool_windows.activate("Structure"); // hidden: stays unfocused
        assert_eq!(tool_windows.active(), Some("Terminal"));
    }

    #[test]
    fn hide_active_hides_only_the_focused_window() {
        let mut tool_windows = windows();
        tool_windows.show("Terminal");
        tool_windows.hide_active();
        assert!(!tool_windows.is_visible("Terminal"));
        assert!(tool_windows.is_visible("Project"));
        tool_windows.hide_active(); // nothing focused: no-op
        assert!(tool_windows.is_visible("Project"));
    }

    #[test]
    fn hide_all_brings_the_windows_back_on_the_second_call() {
        let mut tool_windows = windows();
        tool_windows.show("Terminal");
        tool_windows.toggle_hide_all();
        assert!(!tool_windows.is_visible("Project"));
        assert!(!tool_windows.is_visible("Terminal"));
        tool_windows.toggle_hide_all();
        assert!(tool_windows.is_visible("Project"));
        assert!(tool_windows.is_visible("Terminal"));
    }

    #[test]
    fn unknown_ids_are_ignored() {
        let mut tool_windows = windows();
        tool_windows.show("Nope");
        tool_windows.toggle("Nope");
        tool_windows.hide("Nope");
        tool_windows.set_size("Nope", 300.0, 1000.0);
        assert_eq!(tool_windows.active(), None);
        assert_eq!(
            tool_windows.id_for_action("ActivateTerminalToolWindow"),
            Some("Terminal")
        );
        assert_eq!(tool_windows.id_for_action("Exit"), None);
    }

    #[test]
    fn sizes_are_clamped_and_remembered() {
        let mut tool_windows = windows();
        assert_eq!(
            tool_windows.size("Project", 1000.0),
            metrics::PROJECT_PANEL_WIDTH
        );
        tool_windows.set_size("Project", 10.0, 1000.0);
        assert_eq!(tool_windows.size("Project", 1000.0), MIN_SIZE);
        tool_windows.set_size("Project", 950.0, 1000.0);
        assert_eq!(tool_windows.size("Project", 1000.0), 1000.0 - MIN_REMAINING);
        tool_windows.set_size("Project", 300.0, 1000.0);
        assert_eq!(tool_windows.size("Project", 1000.0), 300.0);
        // A smaller window shrinks the panel with it.
        assert_eq!(tool_windows.size("Project", 400.0), 400.0 - MIN_REMAINING);
        assert_eq!(tool_windows.size("Project", 100.0), MIN_SIZE);
    }

    #[test]
    fn dragging_moves_the_edge_with_the_pointer() {
        assert_eq!(dragged_size(Anchor::Left, 200.0, 30.0, 99.0), 230.0);
        assert_eq!(dragged_size(Anchor::Right, 200.0, 30.0, 99.0), 170.0);
        assert_eq!(dragged_size(Anchor::Bottom, 200.0, 99.0, -40.0), 240.0);
    }

    #[test]
    fn layout_round_trips() {
        let mut tool_windows = windows();
        tool_windows.show("Terminal");
        tool_windows.set_size("Terminal", 333.0, 1000.0);
        tool_windows.hide("Project");
        let layout = LayoutState {
            tool_windows: tool_windows.to_state(),
            status_bar: true,
        };
        let restored = ToolWindows::new(builtin(ToolWindowViews::default()), &layout);
        assert!(restored.is_visible("Terminal"));
        assert!(!restored.is_visible("Project"));
        assert_eq!(restored.size("Terminal", 1000.0), 333.0);
        assert_eq!(restored.to_state(), layout.tool_windows);
    }

    #[test]
    fn a_layout_with_two_windows_at_one_anchor_keeps_the_first() {
        let mut layout = LayoutState::default();
        layout.tool_windows.insert(
            "Project".to_owned(),
            ToolWindowState {
                visible: false,
                size: None,
            },
        );
        for id in ["Commit", "Structure"] {
            layout.tool_windows.insert(
                id.to_owned(),
                ToolWindowState {
                    visible: true,
                    size: Some(f32::NAN),
                },
            );
        }
        let tool_windows = ToolWindows::new(builtin(ToolWindowViews::default()), &layout);
        assert!(tool_windows.is_visible("Commit"));
        assert!(!tool_windows.is_visible("Structure"));
        assert_eq!(
            tool_windows.size("Commit", 1000.0),
            metrics::PROJECT_PANEL_WIDTH
        );
    }

    #[test]
    fn a_tool_window_can_take_nearly_the_whole_space() {
        assert_eq!(clamp_size(850.0, 1000.0), 850.0);
        // Something of the editor stays reachable.
        assert_eq!(clamp_size(5000.0, 1000.0), 1000.0 - MIN_REMAINING);
    }

    #[test]
    fn clamp_handles_non_finite_sizes() {
        assert_eq!(clamp_size(f32::INFINITY, 1000.0), MIN_SIZE);
        assert_eq!(clamp_size(f32::NAN, 1000.0), MIN_SIZE);
    }
}
