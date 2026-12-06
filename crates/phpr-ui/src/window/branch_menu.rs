//! The branch popup (`Git | Branches...`, the branch in the status bar): switch, create, rename and
//! delete branches.

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use phpr_vcs::Branches;

use super::{MainWindow, color};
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

/// An entry of the list.
#[derive(Clone, PartialEq, Eq)]
enum Entry {
    New,
    /// Ends the merge or rebase that stopped.
    Continue(phpr_vcs::Operation),
    /// Gives it up.
    Abort(phpr_vcs::Operation),
    Local(String),
    Remote(String),
}

/// The open popup.
pub(super) struct BranchMenu {
    branches: Option<Branches>,
    stage: Stage,
    field: TextField,
    problem: Option<String>,
    busy: bool,
}

/// What can be done with a branch, in this order.
fn actions_of(
    branch: &str,
    remote: bool,
    current: Option<&str>,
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
    actions
}

impl BranchMenu {
    /// The entries the typed text leaves.
    fn entries(&self) -> Vec<Entry> {
        let typed = self.field.text().to_lowercase();
        let shows = |name: &str| name.to_lowercase().contains(&typed);
        let mut entries = vec![Entry::New];
        let Some(branches) = &self.branches else {
            return entries;
        };
        if let Some(operation) = branches.operation {
            entries.push(Entry::Continue(operation));
            entries.push(Entry::Abort(operation));
        }
        entries.extend(
            branches
                .local
                .iter()
                .filter(|b| shows(&b.name))
                .map(|b| Entry::Local(b.name.clone())),
        );
        entries.extend(
            branches
                .remote
                .iter()
                .filter(|name| shows(name))
                .map(|name| Entry::Remote(name.clone())),
        );
        entries
    }

    #[cfg(test)]
    pub(super) fn local_names(&self) -> Option<Vec<String>> {
        self.branches
            .as_ref()
            .map(|b| b.local.iter().map(|l| l.name.clone()).collect())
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
            stage: Stage::List { selected: 1 },
            field: TextField::new(),
            problem: None,
            busy: false,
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
                menu.stage = Stage::List { selected: 1 };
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
            (Stage::List { selected }, "enter") => match menu.entries().get(selected).cloned() {
                Some(Entry::Continue(operation)) => {
                    self.run_branch_operation(Operation::Finish(operation), cx);
                }
                Some(Entry::Abort(operation)) => {
                    self.run_branch_operation(Operation::Abort(operation), cx);
                }
                Some(Entry::New) => {
                    menu.stage = Stage::Name(Purpose::New { from: None });
                    menu.field = TextField::new();
                }
                Some(Entry::Local(branch)) => {
                    menu.stage = Stage::Actions {
                        branch,
                        remote: false,
                        selected: 0,
                    };
                }
                Some(Entry::Remote(branch)) => {
                    menu.stage = Stage::Actions {
                        branch,
                        remote: true,
                        selected: 0,
                    };
                }
                None => {}
            },
            (
                Stage::Actions {
                    branch,
                    remote,
                    selected,
                },
                "up" | "down",
            ) => {
                let count = actions_of(&branch, remote, current.as_deref()).len();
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
                menu.stage = Stage::List { selected: 1 };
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
                    *selected = 1;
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
        let Some((kind, _, enabled)) = actions_of(branch, remote, current.as_deref())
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
            Stage::List { .. } => "Search",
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
            Stage::List { .. } => "Branches".to_owned(),
        };
        panel = panel.child(div().px(px(6.0)).child(SharedString::from(title)));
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
            panel = panel.child(input);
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
                let mut shown_local = false;
                let mut shown_remote = false;
                for (index, entry) in menu.entries().into_iter().enumerate() {
                    let heading = |text: &'static str| {
                        div().px(px(6.0)).pt(px(6.0)).text_color(muted).child(text)
                    };
                    let (label, mark) = match &entry {
                        Entry::New => ("New Branch\u{2026}".to_owned(), "+"),
                        Entry::Continue(operation) => {
                            (format!("Continue {}", noun(*operation)), "\u{25b6}")
                        }
                        Entry::Abort(operation) => {
                            (format!("Abort {}", noun(*operation)), "\u{2715}")
                        }
                        Entry::Local(name) => {
                            if !shown_local {
                                shown_local = true;
                                list = list.child(heading("Local Branches"));
                            }
                            (
                                name.clone(),
                                if current.as_deref() == Some(name) {
                                    "\u{2713}"
                                } else {
                                    ""
                                },
                            )
                        }
                        Entry::Remote(name) => {
                            if !shown_remote {
                                shown_remote = true;
                                list = list.child(heading("Remote Branches"));
                            }
                            (name.clone(), "")
                        }
                    };
                    let target = entry.clone();
                    list = list.child(
                        row(
                            SharedString::from(format!("branch-{index}")),
                            label,
                            index == *selected,
                            true,
                            mark,
                        )
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                this.click_branch_entry(&target, cx);
                            },
                        )),
                    );
                }
                panel = panel.child(list);
            }
            Stage::Actions {
                branch,
                remote,
                selected,
            } => {
                for (index, (_, label, enabled)) in actions_of(branch, *remote, current.as_deref())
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

    fn click_branch_entry(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.branch_menu else {
            return;
        };
        match entry {
            Entry::Continue(operation) => {
                self.run_branch_operation(Operation::Finish(*operation), cx);
                return;
            }
            Entry::Abort(operation) => {
                self.run_branch_operation(Operation::Abort(*operation), cx);
                return;
            }
            Entry::New => {
                menu.stage = Stage::Name(Purpose::New { from: None });
                menu.field = TextField::new();
            }
            Entry::Local(branch) => {
                menu.stage = Stage::Actions {
                    branch: branch.clone(),
                    remote: false,
                    selected: 0,
                };
            }
            Entry::Remote(branch) => {
                menu.stage = Stage::Actions {
                    branch: branch.clone(),
                    remote: true,
                    selected: 0,
                };
            }
        }
        cx.notify();
    }
}

/// What git says about a branch it will not delete.
const UNMERGED: &str = "not fully merged";
