//! The branch popup (`Git | Branches...`, the branch in the status bar): switch, create, rename and
//! delete branches.

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px, rgb,
};
use phpr_keymap::ActionId;
use phpr_vcs::Branches;

use super::{MainWindow, color};
use crate::icons::{SMALL_ICON_SIZE, icon};
use crate::metrics;
use crate::text_field::TextField;

/// What a name that is being typed is for.
#[derive(Clone)]
enum Purpose {
    New { from: Option<String> },
    Rename { old: String },
}

#[derive(Clone)]
enum Stage {
    /// All branches, filtered by what is typed.
    List { selected: usize },
    /// What to do with one branch.
    Actions {
        branch: String,
        remote: bool,
        selected: usize,
    },
    /// A name is asked for.
    Name(Purpose),
    /// A branch with commits that exist nowhere else: delete it anyway?
    Force { branch: String, delete: bool },
}

/// An action of the list that is one of the window's, with its shortcut.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ListAction {
    Update,
    Commit,
    Push,
}

impl ListAction {
    const ALL: [ListAction; 3] = [ListAction::Update, ListAction::Commit, ListAction::Push];

    /// The id of the action of the window that it runs.
    fn id(self) -> &'static str {
        match self {
            ListAction::Update => "Vcs.UpdateProject",
            ListAction::Commit => "CheckinProject",
            ListAction::Push => "Vcs.Push",
        }
    }

    fn label(self) -> &'static str {
        match self {
            ListAction::Update => "Update Project\u{2026}",
            ListAction::Commit => "Commit\u{2026}",
            ListAction::Push => "Push\u{2026}",
        }
    }
}

/// The collapsible groups of branches.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Group {
    Recent,
    Local,
    Remote,
}

impl Group {
    const ALL: [Group; 3] = [Group::Recent, Group::Local, Group::Remote];

    fn title(self) -> &'static str {
        match self {
            Group::Recent => "Recent",
            Group::Local => "Local",
            Group::Remote => "Remote",
        }
    }
}

/// An entry of the list.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Entry {
    Action(ListAction),
    New,
    /// Ends the merge or rebase that stopped.
    Continue(phpr_vcs::Operation),
    /// Gives it up.
    Abort(phpr_vcs::Operation),
    Recent(String),
    Local(String),
    Remote(String),
}

impl Entry {
    /// The group a branch row belongs to.
    fn group(&self) -> Option<Group> {
        match self {
            Entry::Recent(_) => Some(Group::Recent),
            Entry::Local(_) => Some(Group::Local),
            Entry::Remote(_) => Some(Group::Remote),
            _ => None,
        }
    }
}

/// The row that is selected when the list opens or its text changes.
const FIRST: usize = 0;

/// The open popup.
pub(super) struct BranchMenu {
    branches: Option<Branches>,
    stage: Stage,
    field: TextField,
    problem: Option<String>,
    busy: bool,
    /// The branches marked as favorite; they come first in their group.
    favorites: Vec<String>,
    /// The groups that are folded away.
    collapsed: HashSet<Group>,
}

/// `99+` for more than 99, else the number.
fn count_text(count: u32) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

/// Favorites first, otherwise in the order they come.
fn favorites_first(names: Vec<String>, favorites: &[String]) -> Vec<String> {
    let (mut first, rest): (Vec<String>, Vec<String>) = names
        .into_iter()
        .partition(|name| favorites.iter().any(|f| f == name));
    first.extend(rest);
    first
}

/// What can be done with a branch, in this order.
fn actions_of(
    branch: &str,
    remote: bool,
    current: Option<&str>,
    favorite: bool,
) -> Vec<(&'static str, String, bool)> {
    let is_current = current == Some(branch);
    let mut actions = vec![
        ("checkout", "Checkout".to_owned(), !is_current),
        ("new", format!("New Branch from '{branch}'\u{2026}"), true),
    ];
    if let Some(current) = current {
        actions.push((
            "rebase",
            format!("Rebase '{current}' onto '{branch}'"),
            !is_current,
        ));
        actions.push((
            "merge",
            format!("Merge '{branch}' into '{current}'"),
            !is_current,
        ));
    }
    if !remote {
        actions.push(("rename", "Rename\u{2026}".to_owned(), true));
        actions.push(("delete", "Delete".to_owned(), !is_current));
    }
    let star = if favorite {
        "Remove from Favorites"
    } else {
        "Mark as Favorite"
    };
    actions.push(("favorite", star.to_owned(), true));
    actions
}

impl BranchMenu {
    /// The entries the typed text leaves, in the order they are shown: what stopped, the
    /// actions, then the groups (a folded group only while nothing is typed).
    fn entries(&self) -> Vec<Entry> {
        let typed = self.field.text().to_lowercase();
        let shows = |name: &str| name.to_lowercase().contains(&typed);
        let mut entries = Vec::new();
        if let Some(operation) = self.branches.as_ref().and_then(|b| b.operation) {
            entries.push(Entry::Continue(operation));
            entries.push(Entry::Abort(operation));
        }
        entries.extend(
            ListAction::ALL
                .into_iter()
                .filter(|action| shows(action.label()))
                .map(Entry::Action),
        );
        if shows("New Branch\u{2026}") {
            entries.push(Entry::New);
        }
        let Some(branches) = &self.branches else {
            return entries;
        };
        let open = |group: Group| !typed.is_empty() || !self.collapsed.contains(&group);
        if open(Group::Recent) {
            entries.extend(
                branches
                    .recent
                    .iter()
                    .filter(|name| shows(name))
                    .cloned()
                    .map(Entry::Recent),
            );
        }
        if open(Group::Local) {
            let local = branches.local.iter().map(|b| b.name.clone()).collect();
            entries.extend(
                favorites_first(local, &self.favorites)
                    .into_iter()
                    .filter(|name| shows(name))
                    .map(Entry::Local),
            );
        }
        if open(Group::Remote) {
            entries.extend(
                favorites_first(branches.remote.clone(), &self.favorites)
                    .into_iter()
                    .filter(|name| shows(name))
                    .map(Entry::Remote),
            );
        }
        entries
    }

    /// What the list shows about a branch: the branch it tracks and how far it is from it.
    fn details(&self, name: &str) -> Option<&phpr_vcs::LocalBranch> {
        self.branches
            .as_ref()?
            .local
            .iter()
            .find(|branch| branch.name == name)
    }

    #[cfg(test)]
    pub(super) fn local_names(&self) -> Option<Vec<String>> {
        self.branches
            .as_ref()
            .map(|b| b.local.iter().map(|l| l.name.clone()).collect())
    }

    /// The rows of the list as text, for tests.
    #[cfg(test)]
    pub(super) fn rows(&self) -> Vec<String> {
        self.entries().iter().map(|e| format!("{e:?}")).collect()
    }

    #[cfg(test)]
    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// Which of the operations to run.
enum Operation {
    Checkout(String),
    Create { name: String, from: Option<String> },
    Rename { old: String, new: String },
    Delete { name: String, force: bool },
    Merge(String),
    Rebase(String),
    Finish(phpr_vcs::Operation),
    Abort(phpr_vcs::Operation),
}

/// `Merge` or `Rebase`, for texts.
fn noun(operation: phpr_vcs::Operation) -> &'static str {
    match operation {
        phpr_vcs::Operation::Merging => "Merge",
        phpr_vcs::Operation::Rebasing => "Rebase",
    }
}

impl MainWindow {
    /// Opens the popup and reads the branches.
    pub(super) fn open_branch_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.branch_menu.is_some() {
            return;
        }
        let Some(repository) = self.repository.clone() else {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        };
        self.popup = None;
        self.find_dialog = None;
        self.branch_menu = Some(BranchMenu {
            branches: None,
            stage: Stage::List { selected: FIRST },
            field: TextField::new(),
            problem: None,
            busy: false,
            favorites: self.favorite_branches(cx),
            collapsed: HashSet::new(),
        });
        self.sync_focus(window, cx);
        cx.notify();
        self.read_branches(repository, cx);
    }

    fn read_branches(&mut self, repository: phpr_vcs::Repository, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let branches = cx
                .background_spawn(async move { repository.branches() })
                .await;
            this.update(cx, |this, cx| {
                if let Some(menu) = &mut this.branch_menu {
                    match branches {
                        Ok(branches) => menu.branches = Some(branches),
                        Err(err) => menu.problem = Some(err.to_string()),
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn close_branch_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.branch_menu.as_ref().is_some_and(|m| !m.busy) {
            self.branch_menu = None;
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// Runs an operation off the UI thread; on success the popup closes.
    fn run_branch_operation(&mut self, operation: Operation, cx: &mut Context<Self>) {
        let (Some(repository), Some(menu)) = (self.repository.clone(), &mut self.branch_menu)
        else {
            return;
        };
        if menu.busy {
            return;
        }
        menu.busy = true;
        menu.problem = None;
        let message = match &operation {
            Operation::Checkout(name) => format!("Checked out {name}"),
            Operation::Create { name, .. } => format!("Created and checked out {name}"),
            Operation::Rename { new, .. } => format!("Renamed to {new}"),
            Operation::Delete { name, .. } => format!("Deleted {name}"),
            Operation::Merge(name) => format!("Merged {name}"),
            Operation::Rebase(name) => format!("Rebased onto {name}"),
            Operation::Finish(operation) => format!("{} finished", noun(*operation)),
            Operation::Abort(operation) => format!("{} aborted", noun(*operation)),
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let reader = repository.clone();
            let result = cx
                .background_spawn(async move {
                    match &operation {
                        Operation::Checkout(name) => repository.checkout(name),
                        Operation::Create { name, from } => {
                            repository.create_branch(name, from.as_deref())
                        }
                        Operation::Rename { old, new } => repository.rename_branch(old, new),
                        Operation::Delete { name, force } => repository.delete_branch(name, *force),
                        Operation::Merge(name) => repository.merge(name),
                        Operation::Rebase(name) => repository.rebase(name),
                        Operation::Finish(operation) => repository.continue_operation(*operation),
                        Operation::Abort(operation) => repository.abort(*operation),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(menu) = &mut this.branch_menu else {
                    return;
                };
                menu.busy = false;
                match result {
                    Ok(()) => {
                        this.branch_menu = None;
                        this.show_message(message, cx);
                        // The files may have changed with the branch.
                        if let Some(root) = this.project_view.read(cx).project_root() {
                            this.project_view
                                .update(cx, |view, cx| view.reload(&root, cx));
                        }
                    }
                    Err(err) => {
                        let unmerged = err.to_string().contains(UNMERGED);
                        match (&menu.stage, unmerged) {
                            (Stage::Actions { branch, .. }, true) => {
                                menu.stage = Stage::Force {
                                    branch: branch.clone(),
                                    delete: false,
                                };
                            }
                            _ => menu.problem = Some(err.to_string()),
                        }
                        this.read_branches(reader, cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The popup takes every key while it is open. Returns whether it is open.
    pub(super) fn branch_menu_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = &mut self.branch_menu else {
            return false;
        };
        if menu.busy {
            return true;
        }
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        let current = menu.branches.as_ref().and_then(|b| b.current.clone());
        match (menu.stage.clone(), key) {
            // One step back, and at the list out.
            (Stage::List { .. }, "escape") => self.close_branch_menu(window, cx),
            (_, "escape") => {
                menu.stage = Stage::List { selected: FIRST };
                menu.field = TextField::new();
                menu.problem = None;
            }
            (Stage::List { selected }, "up" | "down") => {
                let count = menu.entries().len();
                let step = if key == "down" {
                    1
                } else {
                    count.saturating_sub(1)
                };
                menu.stage = Stage::List {
                    selected: (selected + step) % count.max(1),
                };
            }
            (Stage::List { selected }, "enter") => {
                if let Some(entry) = menu.entries().get(selected).cloned() {
                    self.activate_entry(&entry, window, cx);
                }
            }
            // `Right` opens what can be done with a branch, as the arrow in its row does.
            (Stage::List { selected }, "right") if menu.field.text().is_empty() => {
                if let Some(entry) = menu.entries().get(selected).cloned() {
                    menu.open_actions(&entry);
                }
            }
            (
                Stage::Actions {
                    branch,
                    remote,
                    selected,
                },
                "up" | "down",
            ) => {
                let favorite = menu.favorites.contains(&branch);
                let count = actions_of(&branch, remote, current.as_deref(), favorite).len();
                let step = if key == "down" { 1 } else { count - 1 };
                menu.stage = Stage::Actions {
                    branch,
                    remote,
                    selected: (selected + step) % count,
                };
            }
            (
                Stage::Actions {
                    branch,
                    remote,
                    selected,
                },
                "enter",
            ) => {
                self.choose_branch_action(&branch, remote, selected, cx);
            }
            (Stage::Name(purpose), "enter") => {
                let name = menu.field.text().trim().to_owned();
                let operation = match purpose {
                    Purpose::New { from } => Operation::Create { name, from },
                    Purpose::Rename { old } => Operation::Rename { old, new: name },
                };
                self.run_branch_operation(operation, cx);
            }
            (Stage::Force { branch, delete }, "tab" | "left" | "right") => {
                menu.stage = Stage::Force {
                    branch,
                    delete: !delete,
                };
            }
            (
                Stage::Force {
                    branch,
                    delete: true,
                },
                "enter",
            ) => {
                self.run_branch_operation(
                    Operation::Delete {
                        name: branch,
                        force: true,
                    },
                    cx,
                );
            }
            (Stage::Force { .. }, "enter") => {
                menu.stage = Stage::List { selected: FIRST };
            }
            (Stage::Force { .. }, _) => {}
            (Stage::List { .. } | Stage::Name(_), _) => {
                // AltGr (Control and Alt) types characters on many layouts.
                match event
                    .keystroke
                    .key_char
                    .as_deref()
                    .filter(|_| m.control && m.alt)
                {
                    Some(text) => {
                        menu.field.insert(text);
                    }
                    None => {
                        menu.field.handle_key(event, cx);
                    }
                }
                menu.problem = None;
                if let Stage::List { selected } = &mut menu.stage {
                    *selected = FIRST;
                }
            }
            (Stage::Actions { .. }, _) => {}
        }
        cx.notify();
        true
    }

    fn choose_branch_action(
        &mut self,
        branch: &str,
        remote: bool,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = &mut self.branch_menu else {
            return;
        };
        let current = menu.branches.as_ref().and_then(|b| b.current.clone());
        let favorite = menu.favorites.contains(&branch.to_owned());
        let Some((kind, _, enabled)) = actions_of(branch, remote, current.as_deref(), favorite)
            .into_iter()
            .nth(index)
        else {
            return;
        };
        if !enabled {
            return;
        }
        match kind {
            "checkout" => self.run_branch_operation(Operation::Checkout(branch.to_owned()), cx),
            "merge" => self.run_branch_operation(Operation::Merge(branch.to_owned()), cx),
            "rebase" => self.run_branch_operation(Operation::Rebase(branch.to_owned()), cx),
            "favorite" => self.toggle_favorite(branch, cx),
            "new" => {
                menu.stage = Stage::Name(Purpose::New {
                    from: Some(branch.to_owned()),
                });
                menu.field = TextField::new();
            }
            "rename" => {
                menu.stage = Stage::Name(Purpose::Rename {
                    old: branch.to_owned(),
                });
                menu.field = TextField::with_text(branch);
            }
            _ => self.run_branch_operation(
                Operation::Delete {
                    name: branch.to_owned(),
                    force: false,
                },
                cx,
            ),
        }
    }

    pub(super) fn branch_menu_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.branch_menu.as_ref()?;
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let (select_bg, select_fg) = (
            color(ui.selection_background),
            color(ui.selection_foreground),
        );
        let current = menu.branches.as_ref().and_then(|b| b.current.clone());
        let (before, after) = menu.field.split();
        let hint = match menu.stage {
            Stage::List { .. } => "Search for branches and actions",
            _ => "Name",
        };
        let typing = matches!(menu.stage, Stage::List { .. } | Stage::Name(_));
        let mut panel = div()
            .id("branch-menu")
            .flex()
            .flex_col()
            .gap(px(4.0))
            .w(px(380.0))
            .max_h(px(520.0))
            .p(px(8.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background));
        let title = match &menu.stage {
            Stage::Name(Purpose::New { from: Some(from) }) => format!("New Branch from '{from}'"),
            Stage::Name(Purpose::New { from: None }) => "Create New Branch".to_owned(),
            Stage::Name(Purpose::Rename { old }) => format!("Rename Branch {old}"),
            Stage::Actions { branch, .. } => branch.clone(),
            Stage::Force { branch, .. } => format!("Delete {branch}"),
            Stage::List { .. } => String::new(),
        };
        if !title.is_empty() {
            panel = panel.child(div().px(px(6.0)).child(SharedString::from(title)));
        }
        if typing {
            let mut input = div()
                .flex()
                .flex_row()
                .items_center()
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.tab_selected_underline))
                .child(SharedString::from(before))
                .child(div().w(px(1.0)).h(px(15.0)).bg(color(ui.foreground)))
                .child(SharedString::from(after));
            if menu.field.text().is_empty() {
                input = input.child(div().text_color(muted).child(hint));
            }
            // The search field and, over the list, the button that folds the groups.
            let mut head = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(input.flex_1());
            if matches!(menu.stage, Stage::List { .. }) {
                let hover = color(ui.hover_background);
                head = head.child(
                    div()
                        .id("branch-collapse-all")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(24.0))
                        .rounded(px(4.0))
                        .hover(move |style| style.bg(hover))
                        .child(icon(IconName::ChevronsDownUp, SMALL_ICON_SIZE, muted))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.collapse_all_groups(cx);
                        })),
                );
            }
            panel = panel.child(head);
        }
        let row = |id: SharedString, label: String, selected: bool, enabled: bool, mark: &str| {
            let hover = color(ui.hover_background);
            let mut row = div()
                .id(id)
                .flex()
                .flex_row()
                .gap(px(8.0))
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .whitespace_nowrap()
                .hover(move |style| style.bg(hover))
                .child(div().w(px(14.0)).child(SharedString::from(mark.to_owned())))
                .child(SharedString::from(label));
            if !enabled {
                row = row.text_color(muted);
            }
            if selected {
                row = row.bg(select_bg).text_color(select_fg);
            }
            row
        };
        match &menu.stage {
            Stage::List { selected } => {
                let mut list = div()
                    .id("branch-list")
                    .flex()
                    .flex_col()
                    .overflow_y_scroll();
                if menu.branches.is_none() && menu.problem.is_none() {
                    list = list.child(div().px(px(6.0)).text_color(muted).child("Loading..."));
                }
                let typed = !menu.field.text().is_empty();
                let rows: Vec<(usize, Entry)> = menu.entries().into_iter().enumerate().collect();
                for (index, entry) in rows.iter().filter(|(_, e)| e.group().is_none()) {
                    list = list.child(self.list_row(menu, *index, entry, *index == *selected, cx));
                }
                for group in Group::ALL {
                    let total = menu.branches.as_ref().map_or(0, |b| match group {
                        Group::Recent => b.recent.len(),
                        Group::Local => b.local.len(),
                        Group::Remote => b.remote.len(),
                    });
                    let folded = menu.collapsed.contains(&group) && !typed;
                    let shown: Vec<&(usize, Entry)> = rows
                        .iter()
                        .filter(|(_, e)| e.group() == Some(group))
                        .collect();
                    if shown.is_empty() && !(folded && total > 0) {
                        continue;
                    }
                    let hover = color(ui.hover_background);
                    let arrow = if folded {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    };
                    list = list.child(
                        div()
                            .id(SharedString::from(format!(
                                "branch-group-{}",
                                group.title()
                            )))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(6.0))
                            .pt(px(6.0))
                            .pb(px(2.0))
                            .text_color(muted)
                            .hover(move |style| style.bg(hover))
                            .child(icon(arrow, SMALL_ICON_SIZE, muted))
                            .child(group.title())
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.toggle_group(group, cx);
                            })),
                    );
                    for (index, entry) in shown {
                        list =
                            list.child(self.list_row(menu, *index, entry, *index == *selected, cx));
                    }
                }
                panel = panel.child(list);
            }
            Stage::Actions {
                branch,
                remote,
                selected,
            } => {
                let favorite = menu.favorites.contains(branch);
                for (index, (_, label, enabled)) in
                    actions_of(branch, *remote, current.as_deref(), favorite)
                        .into_iter()
                        .enumerate()
                {
                    let (branch, remote) = (branch.clone(), *remote);
                    panel = panel.child(
                        row(
                            SharedString::from(format!("branch-action-{index}")),
                            label,
                            index == *selected,
                            enabled,
                            "",
                        )
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                this.choose_branch_action(&branch, remote, index, cx);
                            },
                        )),
                    );
                }
            }
            Stage::Name(_) => {}
            Stage::Force { branch, delete } => {
                let button = |id: &'static str, label: &'static str, focused: bool| {
                    let border = if focused {
                        ui.tab_selected_underline
                    } else {
                        ui.popup_border
                    };
                    div()
                        .id(id)
                        .px(px(12.0))
                        .py(px(3.0))
                        .rounded(px(4.0))
                        .border_2()
                        .border_color(color(border))
                        .child(label)
                };
                let target = branch.clone();
                panel = panel
                    .child(div().px(px(6.0)).child(SharedString::from(format!(
                        "'{branch}' has commits that are not merged anywhere else. They would be lost."
                    ))))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap(px(8.0))
                            .child(button("branch-keep", "Cancel", !*delete).on_click(
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.close_branch_menu(window, cx);
                                }),
                            ))
                            .child(button("branch-force", "Delete Anyway", *delete).on_click(
                                cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.run_branch_operation(
                                        Operation::Delete { name: target.clone(), force: true },
                                        cx,
                                    );
                                }),
                            )),
                    );
            }
        }
        if let Some(problem) = &menu.problem {
            panel = panel.child(
                div()
                    .id("branch-problem")
                    .max_h(px(120.0))
                    .overflow_y_scroll()
                    .px(px(6.0))
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        Some(
            div()
                .id("branch-menu-backdrop")
                .absolute()
                .top(px(metrics::MENU_BAR_HEIGHT))
                .left_0()
                .right_0()
                .bottom(px(metrics::STATUS_BAR_HEIGHT))
                .occlude()
                .flex()
                .flex_col()
                .justify_end()
                .items_end()
                .pr(px(120.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_branch_menu(window, cx)),
                )
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }

    /// A row of the list: an action with its shortcut, or a branch with its star, its tracked
    /// branch, how far it is from it and the arrow of its menu.
    fn list_row(
        &self,
        menu: &BranchMenu,
        index: usize,
        entry: &Entry,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let (hover, select_bg, select_fg) = (
            color(ui.hover_background),
            color(ui.selection_background),
            color(ui.selection_foreground),
        );
        let muted = if selected {
            select_fg
        } else {
            color(ui.menu_disabled_foreground)
        };
        let current = menu.branches.as_ref().and_then(|b| b.current.as_deref());
        let mut row = div()
            .id(SharedString::from(format!("branch-{index}")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .whitespace_nowrap()
            .hover(move |style| style.bg(hover));
        if selected {
            row = row.bg(select_bg).text_color(select_fg);
        }
        let glyph = |text: &'static str| div().w(px(14.0)).flex_none().child(text);
        let name = match entry {
            Entry::Action(action) => {
                let shortcut = self
                    .shortcuts
                    .shortcut_text(&ActionId::new(action.id()))
                    .unwrap_or_default();
                row = row
                    .child(div().w(px(14.0)).flex_none())
                    .child(div().flex_1().child(action.label()))
                    .child(div().text_color(muted).child(SharedString::from(shortcut)));
                None
            }
            Entry::New => {
                row = row
                    .child(icon(
                        IconName::Plus,
                        SMALL_ICON_SIZE,
                        if selected {
                            select_fg
                        } else {
                            color(ui.foreground)
                        },
                    ))
                    .child(div().flex_1().child("New Branch\u{2026}"));
                None
            }
            Entry::Continue(operation) => {
                row = row.child(glyph("\u{25b6}")).child(
                    div()
                        .flex_1()
                        .child(SharedString::from(format!("Continue {}", noun(*operation)))),
                );
                None
            }
            Entry::Abort(operation) => {
                row = row.child(glyph("\u{2715}")).child(
                    div()
                        .flex_1()
                        .child(SharedString::from(format!("Abort {}", noun(*operation)))),
                );
                None
            }
            Entry::Recent(name) | Entry::Local(name) | Entry::Remote(name) => Some(name),
        };
        if let Some(name) = name {
            let favorite = menu.favorites.contains(name);
            let star_color = if favorite { rgb(0x00F2_C55C) } else { muted };
            let star_target = name.clone();
            let star = div()
                .id(SharedString::from(format!("branch-star-{index}")))
                .flex_none()
                .child(icon(IconName::Star, SMALL_ICON_SIZE, star_color))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.toggle_favorite(&star_target, cx);
                }));
            let details = menu.details(name);
            row = row.child(star);
            row = if current == Some(name.as_str()) && !matches!(entry, Entry::Remote(_)) {
                row.child(icon(IconName::Tag, SMALL_ICON_SIZE, color(ui.foreground)))
            } else {
                row.child(div().w(px(14.0)).flex_none())
            };
            row = row.child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .child(SharedString::from(name.clone())),
            );
            if let Some(details) = details {
                if let Some(upstream) = &details.upstream {
                    row = row.child(
                        div()
                            .text_color(muted)
                            .child(SharedString::from(upstream.clone())),
                    );
                }
                if details.behind > 0 {
                    row = row.child(div().text_color(muted).child(SharedString::from(format!(
                        "\u{2199} {}",
                        count_text(details.behind)
                    ))));
                }
                if details.ahead > 0 {
                    row = row.child(div().text_color(muted).child(SharedString::from(format!(
                        "\u{2197} {}",
                        count_text(details.ahead)
                    ))));
                }
            }
            row = row.child(icon(IconName::ChevronRight, SMALL_ICON_SIZE, muted));
        }
        let target = entry.clone();
        row.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.activate_entry(&target, window, cx);
        }))
        .into_any_element()
    }

    /// Enter or a click on a row of the list.
    fn activate_entry(&mut self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) {
        match entry {
            Entry::Continue(operation) => {
                self.run_branch_operation(Operation::Finish(*operation), cx);
            }
            Entry::Abort(operation) => {
                self.run_branch_operation(Operation::Abort(*operation), cx);
            }
            Entry::Action(action) => {
                // The popup closes first: the dialogs and tool windows take the focus.
                self.close_branch_menu(window, cx);
                self.perform(&ActionId::new(action.id()), window, cx);
            }
            Entry::New => {
                if let Some(menu) = &mut self.branch_menu {
                    menu.stage = Stage::Name(Purpose::New { from: None });
                    menu.field = TextField::new();
                }
            }
            Entry::Recent(_) | Entry::Local(_) | Entry::Remote(_) => {
                if let Some(menu) = &mut self.branch_menu {
                    menu.open_actions(entry);
                }
            }
        }
        cx.notify();
    }

    /// The branches of the open project that are marked as favorite.
    fn favorite_branches(&self, cx: &Context<Self>) -> Vec<String> {
        self.project_key(cx)
            .map(|key| self.session.favorite_branches(&key))
            .unwrap_or_default()
    }

    fn project_key(&self, cx: &Context<Self>) -> Option<String> {
        self.project_view
            .read(cx)
            .project_root()
            .map(|root| root.to_string_lossy().into_owned())
    }

    /// Marks a branch as favorite or takes the mark away; it is saved with the project.
    pub(super) fn toggle_favorite(&mut self, branch: &str, cx: &mut Context<Self>) {
        let (Some(key), Some(menu)) = (self.project_key(cx), &mut self.branch_menu) else {
            return;
        };
        if let Some(index) = menu.favorites.iter().position(|f| f == branch) {
            menu.favorites.remove(index);
        } else {
            menu.favorites.push(branch.to_owned());
        }
        let favorites = menu.favorites.clone();
        self.session.set_favorite_branches(key, favorites);
        self.session.save();
        cx.notify();
    }

    /// A click on the heading of a group folds it away or brings it back.
    fn toggle_group(&mut self, group: Group, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.branch_menu
            && !menu.collapsed.remove(&group)
        {
            menu.collapsed.insert(group);
        }
        cx.notify();
    }

    /// The button next to the search field: folds all groups, or opens them if all are folded.
    fn collapse_all_groups(&mut self, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.branch_menu {
            if menu.collapsed.len() == Group::ALL.len() {
                menu.collapsed.clear();
            } else {
                menu.collapsed.extend(Group::ALL);
            }
        }
        cx.notify();
    }
}

impl BranchMenu {
    /// Shows what can be done with the branch of a row.
    fn open_actions(&mut self, entry: &Entry) {
        let (branch, remote) = match entry {
            Entry::Recent(name) | Entry::Local(name) => (name.clone(), false),
            Entry::Remote(name) => (name.clone(), true),
            _ => return,
        };
        self.stage = Stage::Actions {
            branch,
            remote,
            selected: 0,
        };
    }
}

/// What git says about a branch it will not delete.
const UNMERGED: &str = "not fully merged";

#[cfg(test)]
mod tests {
    use phpr_vcs::LocalBranch;

    use super::*;

    fn local(name: &str) -> LocalBranch {
        LocalBranch {
            name: name.to_owned(),
            upstream: None,
            ahead: 0,
            behind: 0,
        }
    }

    fn menu() -> BranchMenu {
        BranchMenu {
            branches: Some(Branches {
                current: Some("main".to_owned()),
                local: vec![local("main"), local("topic"), local("zeta")],
                remote: vec!["origin/main".to_owned(), "origin/topic".to_owned()],
                operation: None,
                recent: vec!["topic".to_owned()],
            }),
            stage: Stage::List { selected: FIRST },
            field: TextField::new(),
            problem: None,
            busy: false,
            favorites: Vec::new(),
            collapsed: HashSet::new(),
        }
    }

    #[test]
    fn the_list_has_the_actions_then_new_branch_then_the_groups() {
        assert_eq!(
            menu().entries(),
            [
                Entry::Action(ListAction::Update),
                Entry::Action(ListAction::Commit),
                Entry::Action(ListAction::Push),
                Entry::New,
                Entry::Recent("topic".to_owned()),
                Entry::Local("main".to_owned()),
                Entry::Local("topic".to_owned()),
                Entry::Local("zeta".to_owned()),
                Entry::Remote("origin/main".to_owned()),
                Entry::Remote("origin/topic".to_owned()),
            ]
        );
    }

    #[test]
    fn a_stopped_merge_comes_before_everything_else() {
        let mut menu = menu();
        if let Some(branches) = &mut menu.branches {
            branches.operation = Some(phpr_vcs::Operation::Merging);
        }
        let entries = menu.entries();
        assert_eq!(entries[0], Entry::Continue(phpr_vcs::Operation::Merging));
        assert_eq!(entries[1], Entry::Abort(phpr_vcs::Operation::Merging));
    }

    #[test]
    fn favorites_come_first_in_their_group() {
        let mut menu = menu();
        menu.favorites = vec!["zeta".to_owned()];
        let locals: Vec<_> = menu
            .entries()
            .into_iter()
            .filter(|e| matches!(e, Entry::Local(_)))
            .collect();
        assert_eq!(locals[0], Entry::Local("zeta".to_owned()));
        assert_eq!(locals.len(), 3);
    }

    #[test]
    fn typing_filters_actions_and_branches_alike() {
        let mut menu = menu();
        menu.field = TextField::with_text("pu");
        assert_eq!(menu.entries(), [Entry::Action(ListAction::Push)]);
        menu.field = TextField::with_text("topic");
        assert_eq!(
            menu.entries(),
            [
                Entry::Recent("topic".to_owned()),
                Entry::Local("topic".to_owned()),
                Entry::Remote("origin/topic".to_owned())
            ]
        );
    }

    #[test]
    fn a_folded_group_hides_its_rows_until_something_is_typed() {
        let mut menu = menu();
        menu.collapsed.insert(Group::Remote);
        menu.collapsed.insert(Group::Recent);
        assert!(
            menu.entries()
                .iter()
                .all(|e| e.group() != Some(Group::Remote))
        );
        assert!(
            menu.entries()
                .iter()
                .all(|e| e.group() != Some(Group::Recent))
        );
        menu.field = TextField::with_text("origin");
        assert_eq!(menu.entries().len(), 2);
    }

    #[test]
    fn counts_are_capped_and_favorites_keep_their_order() {
        assert_eq!(count_text(7), "7");
        assert_eq!(count_text(99), "99");
        assert_eq!(count_text(100), "99+");
        let names = ["a", "b", "c", "d"].map(str::to_owned).to_vec();
        let favorites = ["d".to_owned(), "b".to_owned()];
        assert_eq!(favorites_first(names, &favorites), ["b", "d", "a", "c"]);
    }

    #[test]
    fn a_branch_menu_lists_mark_as_favorite_last() {
        let actions = actions_of("topic", false, Some("main"), false);
        assert_eq!(
            actions.last().map(|a| a.1.as_str()),
            Some("Mark as Favorite")
        );
        let actions = actions_of("topic", true, Some("main"), true);
        assert_eq!(
            actions.last().map(|a| a.1.as_str()),
            Some("Remove from Favorites")
        );
    }
}
