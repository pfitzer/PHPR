//! `Git | Fetch`, `Git | Pull...` and `Update Project...` (`Ctrl+T`): bring in what others pushed.

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use phpr_vcs::PullMode;

use super::{MainWindow, color};

/// The open `Pull` dialog.
pub(super) struct PullDialog {
    mode: PullMode,
    busy: bool,
    problem: Option<String>,
}

impl PullDialog {
    #[cfg(test)]
    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    #[cfg(test)]
    pub(super) fn mode(&self) -> PullMode {
        self.mode
    }
}

impl MainWindow {
    /// `Git | Fetch`: asks the remotes, reports what came in.
    pub(super) fn fetch(&mut self, cx: &mut Context<Self>) {
        let Some(repository) = self.repository.clone() else {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        };
        if std::mem::replace(&mut self.syncing, true) {
            return;
        }
        self.show_message("Fetching...".to_owned(), cx);
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { repository.fetch() }).await;
            this.update(cx, |this, cx| {
                this.syncing = false;
                let text = match result {
                    Ok(()) => "Fetched all remotes".to_owned(),
                    Err(err) => format!("Fetch failed: {err}"),
                };
                this.show_message(text, cx);
            })
            .ok();
        })
        .detach();
    }

    /// `Update Project...`: pulls with the default, a merge, without asking.
    pub(super) fn update_project(&mut self, cx: &mut Context<Self>) {
        self.run_pull(PullMode::Merge, false, cx);
    }

    /// `Git | Pull...`.
    pub(super) fn open_pull_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pull_dialog.is_some() {
            return;
        }
        if self.repository.is_none() {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        }
        self.popup = None;
        self.pull_dialog = Some(PullDialog {
            mode: PullMode::Merge,
            busy: false,
            problem: None,
        });
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn close_pull_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pull_dialog.as_ref().is_some_and(|d| !d.busy) {
            self.pull_dialog = None;
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// Pulls off the UI thread. With `dialog` its failures stay in the dialog, else they are a
    /// message.
    fn run_pull(&mut self, mode: PullMode, dialog: bool, cx: &mut Context<Self>) {
        let Some(repository) = self.repository.clone() else {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        };
        if std::mem::replace(&mut self.syncing, true) {
            return;
        }
        if let Some(open) = &mut self.pull_dialog {
            open.busy = true;
            open.problem = None;
        }
        self.show_message("Updating...".to_owned(), cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { repository.pull(mode) })
                .await;
            this.update(cx, |this, cx| {
                this.syncing = false;
                match result {
                    Ok(()) => {
                        this.pull_dialog = None;
                        this.show_message("Updated the project".to_owned(), cx);
                        // The files changed on disk.
                        if let Some(root) = this.project_view.read(cx).project_root() {
                            this.project_view
                                .update(cx, |view, cx| view.reload(&root, cx));
                        }
                    }
                    Err(err) => match &mut this.pull_dialog {
                        Some(open) if dialog => {
                            open.busy = false;
                            open.problem = Some(err.to_string());
                        }
                        _ => {
                            this.pull_dialog = None;
                            this.show_message(format!("Update failed: {err}"), cx);
                        }
                    },
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The dialog is modal. Returns whether it is open.
    pub(super) fn pull_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.pull_dialog else {
            return false;
        };
        if dialog.busy {
            return true;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.close_pull_dialog(window, cx),
            "up" | "down" | "space" => {
                dialog.mode = match dialog.mode {
                    PullMode::Merge => PullMode::Rebase,
                    PullMode::Rebase => PullMode::Merge,
                };
            }
            "enter" if !event.is_held => {
                let mode = dialog.mode;
                self.run_pull(mode, true, cx);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn pull_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.pull_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let (select_bg, select_fg) = (
            color(ui.selection_background),
            color(ui.selection_foreground),
        );
        let target = match (&self.git.branch, &self.git.upstream) {
            (Some(branch), Some(upstream)) => format!("Pull {upstream} into {branch}"),
            (Some(branch), None) => format!("Pull into {branch}"),
            _ => "Pull".to_owned(),
        };
        let option = |id: &'static str, label: &'static str, mode: PullMode| {
            let mut row = div()
                .id(id)
                .px(px(8.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .child(label);
            if dialog.mode == mode {
                row = row.bg(select_bg).text_color(select_fg);
            }
            row.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(open) = &mut this.pull_dialog
                    && !open.busy
                {
                    open.mode = mode;
                    cx.notify();
                }
            }))
        };
        let button = |id: &'static str, label: &'static str, primary: bool| {
            let border = if primary {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            };
            div()
                .id(id)
                .px(px(14.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_2()
                .border_color(color(border))
                .child(label)
        };
        let mut panel = div()
            .id("pull-dialog")
            .flex()
            .flex_col()
            .gap(px(8.0))
            .w(px(400.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .child(SharedString::from(target))
            .child(option(
                "pull-merge",
                "Merge incoming changes into the current branch",
                PullMode::Merge,
            ))
            .child(option(
                "pull-rebase",
                "Rebase the current branch on top of the incoming changes",
                PullMode::Rebase,
            ));
        if let Some(problem) = &dialog.problem {
            panel = panel.child(
                div()
                    .id("pull-problem")
                    .max_h(px(160.0))
                    .overflow_y_scroll()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        let busy = dialog.busy;
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(8.0))
                .child(button("pull-cancel", "Cancel", false).on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| this.close_pull_dialog(window, cx),
                )))
                .child(
                    button("pull-run", if busy { "Pulling..." } else { "Pull" }, true).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            if let Some(open) = &this.pull_dialog
                                && !open.busy
                            {
                                let mode = open.mode;
                                this.run_pull(mode, true, cx);
                            }
                        }),
                    ),
                ),
        );
        Some(
            div()
                .id("pull-backdrop")
                .absolute()
                .size_full()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_pull_dialog(window, cx)),
                )
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }
}
