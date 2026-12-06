//! PhpStorm's `Push Commits` window: what would be sent, and `Push`. Nothing is pushed without
//! confirming it here; `Force Push` asks once more.

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use phpr_vcs::{CommitChange, PushOptions, PushTarget};

use super::{FileStatus, MainWindow, color};
use crate::metrics;

/// The key context of the window while the dialog is open.
pub(crate) const KEY_CONTEXT: &str = "PushDialog";

/// What is known about the push.
enum State {
    Loading,
    Ready(PushTarget),
    Failed(String),
}

/// The open dialog.
pub(super) struct PushDialog {
    state: State,
    /// The commit whose files are listed.
    selected: usize,
    files: Vec<CommitChange>,
    options: PushOptions,
    /// The menu of the `Push` button is open.
    menu: bool,
    /// Asking whether to really force.
    confirm_force: bool,
    pushing: bool,
    /// Why the last attempt failed.
    problem: Option<String>,
    /// Identifies this dialog, so that late answers are dropped.
    id: u64,
}

impl PushDialog {
    #[cfg(test)]
    pub(super) fn subjects(&self) -> Option<Vec<&str>> {
        match &self.state {
            State::Ready(target) => Some(target.commits.iter().map(|c| &*c.subject).collect()),
            _ => None,
        }
    }
}

impl MainWindow {
    /// `Vcs.Push` and `Commit and Push...`.
    pub(super) fn open_push_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.push_dialog.is_some() || self.trust_dialog.is_some() {
            return;
        }
        let Some(repository) = self.repository.clone() else {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        };
        self.popup = None;
        self.find_dialog = None;
        self.push_seq += 1;
        let id = self.push_seq;
        self.push_dialog = Some(PushDialog {
            state: State::Loading,
            selected: 0,
            files: Vec::new(),
            options: PushOptions::default(),
            menu: false,
            confirm_force: false,
            pushing: false,
            problem: None,
            id,
        });
        self.sync_focus(window, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let target = cx
                .background_spawn(async move { repository.push_target() })
                .await;
            this.update(cx, |this, cx| {
                let Some(dialog) = this.push_dialog.as_mut().filter(|d| d.id == id) else {
                    return;
                };
                dialog.state = match target {
                    Ok(target) => State::Ready(target),
                    Err(err) => State::Failed(err.to_string()),
                };
                this.select_outgoing(0, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Lists the files of a commit.
    fn select_outgoing(&mut self, index: usize, cx: &mut Context<Self>) {
        let (Some(repository), Some(dialog)) = (self.repository.clone(), &mut self.push_dialog)
        else {
            return;
        };
        let State::Ready(target) = &dialog.state else {
            return;
        };
        let Some(commit) = target.commits.get(index) else {
            return;
        };
        dialog.selected = index;
        dialog.files.clear();
        let (commit, id) = (commit.id.clone(), dialog.id);
        cx.spawn(async move |this, cx| {
            let files = cx
                .background_spawn(async move { repository.commit_changes(&commit) })
                .await;
            this.update(cx, |this, cx| {
                let dialog = this.push_dialog.as_mut();
                if let Some(dialog) = dialog.filter(|d| d.id == id && d.selected == index) {
                    match files {
                        Ok(files) => dialog.files = files,
                        Err(err) => dialog.problem = Some(err.to_string()),
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Whether there is something to send and nothing is being sent.
    fn can_push(&self) -> bool {
        self.push_dialog.as_ref().is_some_and(|dialog| {
            !dialog.pushing
                && matches!(&dialog.state, State::Ready(target)
                    if !target.commits.is_empty() || target.new_upstream)
        })
    }

    pub(super) fn run_push(&mut self, force: bool, cx: &mut Context<Self>) {
        if !self.can_push() {
            return;
        }
        let (Some(repository), Some(dialog)) = (self.repository.clone(), &mut self.push_dialog)
        else {
            return;
        };
        let State::Ready(target) = &dialog.state else {
            return;
        };
        let target = target.clone();
        let options = PushOptions {
            force,
            ..dialog.options
        };
        dialog.pushing = true;
        dialog.menu = false;
        dialog.confirm_force = false;
        dialog.problem = None;
        let id = dialog.id;
        cx.notify();
        let count = target.commits.len();
        let place = format!("{}/{}", target.remote, target.remote_branch);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { repository.push(&target, options) })
                .await;
            this.update(cx, |this, cx| {
                if this.push_dialog.as_ref().is_none_or(|d| d.id != id) {
                    return;
                }
                match result {
                    Ok(()) => {
                        this.push_dialog = None;
                        let commits = if count == 1 { "commit" } else { "commits" };
                        this.show_message(format!("Pushed {count} {commits} to {place}"), cx);
                        this.focus_after_dialog = true;
                    }
                    Err(err) => {
                        if let Some(dialog) = &mut this.push_dialog {
                            dialog.pushing = false;
                            let mut problem = err.to_string();
                            // Somebody else pushed first.
                            if problem.contains("rejected") || problem.contains("non-fast-forward")
                            {
                                problem.push_str(
                                    "
Pull the new commits first (Git | Pull...), then push again.",
                                );
                            }
                            dialog.problem = Some(problem);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn close_push_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A running push cannot be taken back by closing the window.
        if self.push_dialog.as_ref().is_some_and(|d| !d.pushing) {
            self.push_dialog = None;
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// The dialog is modal. `Enter` is `Push`; a held key does nothing, so that `Ctrl+Enter` of
    /// `Commit and Push` cannot run on into a push.
    pub(super) fn push_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.push_dialog else {
            return false;
        };
        match event.keystroke.key.as_str() {
            "escape" if dialog.confirm_force || dialog.menu => {
                dialog.confirm_force = false;
                dialog.menu = false;
                cx.notify();
            }
            "escape" => self.close_push_dialog(window, cx),
            "enter"
                if !event.is_held
                    && !event.keystroke.modifiers.modified()
                    && !dialog.confirm_force =>
            {
                self.run_push(false, cx);
            }
            _ => {}
        }
        true
    }

    fn push_button(
        &self,
        id: &'static str,
        label: &'static str,
        primary: bool,
    ) -> gpui_kit::gpui::Stateful<gpui_kit::gpui::Div> {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let border = if primary {
            ui.tab_selected_underline
        } else {
            ui.popup_border
        };
        div()
            .id(id)
            .px(px(14.0))
            .py(px(4.0))
            .rounded(px(4.0))
            .border_2()
            .border_color(color(border))
            .hover(move |style| style.bg(hover))
            .child(label)
    }

    fn option_box(
        &self,
        checked: bool,
        label: &'static str,
    ) -> gpui_kit::gpui::Stateful<gpui_kit::gpui::Div> {
        div()
            .id(label)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(14.0))
                    .h(px(14.0))
                    .rounded(px(3.0))
                    .border_1()
                    .border_color(color(self.theme.ui.popup_border))
                    .child(if checked { "\u{2713}" } else { "" }),
            )
            .child(label)
    }

    fn outgoing_lists(
        &self,
        target: &PushTarget,
        dialog: &PushDialog,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let new = if target.new_upstream { " (new)" } else { "" };
        let heading = format!(
            "{} \u{2192} {}/{}{new}",
            target.branch, target.remote, target.remote_branch
        );
        let mut commits = div()
            .id("outgoing-commits")
            .flex()
            .flex_col()
            .w(px(330.0))
            .overflow_y_scroll()
            .border_r_1()
            .border_color(color(ui.border))
            .child(
                div()
                    .px(px(6.0))
                    .whitespace_nowrap()
                    .child(SharedString::from(heading)),
            );
        if target.commits.is_empty() {
            commits = commits.child(div().px(px(6.0)).text_color(muted).child("Nothing to push"));
        }
        for (index, commit) in target.commits.iter().enumerate() {
            let mut row = div()
                .id(SharedString::from(format!("outgoing-{index}")))
                .flex_none()
                .pl(px(18.0))
                .whitespace_nowrap()
                .on_click(cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                    this.select_outgoing(index, cx);
                }))
                .child(SharedString::from(commit.subject.clone()));
            if index == dialog.selected {
                row = row
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            commits = commits.child(row);
        }
        let files = dialog.files.iter().map(|change| {
            let status = match change.kind {
                'A' => FileStatus::Added,
                'D' => FileStatus::Deleted,
                'R' | 'C' => FileStatus::Renamed,
                _ => FileStatus::Modified,
            };
            let (folder, name) = change
                .path
                .rsplit_once('/')
                .unwrap_or(("", change.path.as_str()));
            div()
                .flex()
                .flex_row()
                .flex_none()
                .gap(px(6.0))
                .px(px(8.0))
                .whitespace_nowrap()
                .child(
                    div()
                        .text_color(color(self.theme.file_status_color(status)))
                        .child(SharedString::from(name.to_owned())),
                )
                .child(
                    div()
                        .text_color(muted)
                        .child(SharedString::from(folder.to_owned())),
                )
        });
        div()
            .flex()
            .flex_row()
            .h(px(300.0))
            .border_1()
            .border_color(color(ui.border))
            .child(commits)
            .child(
                div()
                    .id("outgoing-files")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_scroll()
                    .children(files),
            )
            .into_any_element()
    }

    /// The dialog over the window below the menu bar.
    pub(super) fn push_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.push_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let project = self
            .project_view
            .read(cx)
            .project_name()
            .unwrap_or("PHPR")
            .to_owned();
        let mut panel = div()
            .id("push-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(760.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .child(SharedString::from(format!("Push Commits to {project}")));
        panel = match &dialog.state {
            State::Loading => panel.child("Looking for commits to push..."),
            State::Failed(problem) => panel.child(SharedString::from(problem.clone())),
            State::Ready(target) => panel.child(self.outgoing_lists(target, dialog, cx)),
        };
        if let Some(problem) = &dialog.problem {
            panel = panel.child(
                div()
                    .id("push-problem")
                    .max_h(px(120.0))
                    .overflow_y_scroll()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        if dialog.confirm_force {
            let place = match &dialog.state {
                State::Ready(target) => format!("{}/{}", target.remote, target.remote_branch),
                _ => String::new(),
            };
            panel = panel
                .child(SharedString::from(format!(
                    "Force push overwrites {place}. Commits there that you do not have are lost. \
                     Continue?"
                )))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap(px(8.0))
                        .child(self.push_button("force-cancel", "Cancel", true).on_click(
                            cx.listener(|this, _event: &ClickEvent, _window, cx| {
                                if let Some(dialog) = &mut this.push_dialog {
                                    dialog.confirm_force = false;
                                    cx.notify();
                                }
                            }),
                        ))
                        .child(
                            self.push_button("force-confirm", "Force Push", false)
                                .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                                    this.run_push(true, cx);
                                })),
                        ),
                );
        } else {
            let options = dialog.options;
            let label = if dialog.pushing { "Pushing..." } else { "Push" };
            let mut buttons = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(16.0))
                .child(
                    self.option_box(options.tags, "Push tags")
                        .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                            if let Some(dialog) = &mut this.push_dialog {
                                dialog.options.tags = !dialog.options.tags;
                                cx.notify();
                            }
                        })),
                )
                .child(
                    self.option_box(options.hooks, "Run Git hooks")
                        .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                            if let Some(dialog) = &mut this.push_dialog {
                                dialog.options.hooks = !dialog.options.hooks;
                                cx.notify();
                            }
                        })),
                )
                .child(div().flex_1());
            if dialog.menu {
                buttons = buttons.child(
                    self.push_button("force-push", "Force Push", false)
                        .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                            if let Some(dialog) = &mut this.push_dialog {
                                dialog.menu = false;
                                dialog.confirm_force = true;
                                cx.notify();
                            }
                        })),
                );
            }
            let can_push = self.can_push();
            let mut push = self
                .push_button("push", label, can_push)
                .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.run_push(false, cx);
                }));
            if !can_push && !dialog.pushing {
                push = push.text_color(color(ui.menu_disabled_foreground));
            }
            buttons = buttons
                .child(
                    div().flex().flex_row().child(push).child(
                        self.push_button("push-menu", "\u{25be}", false)
                            .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                                if this.can_push()
                                    && let Some(dialog) = &mut this.push_dialog
                                {
                                    dialog.menu = !dialog.menu;
                                    cx.notify();
                                }
                            })),
                    ),
                )
                .child(
                    self.push_button("push-cancel", "Cancel", false)
                        .on_click(cx.listener(|this, _event: &ClickEvent, window, cx| {
                            this.close_push_dialog(window, cx);
                        })),
                );
            panel = panel.child(buttons);
        }
        Some(
            div()
                .id("push-backdrop")
                .absolute()
                .top(px(metrics::MENU_BAR_HEIGHT))
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(60.0))
                .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                    cx.stop_propagation();
                })
                .child(panel)
                .into_any_element(),
        )
    }
}
