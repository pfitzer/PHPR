//! `Merge...` for a file in conflict, as a dialog over the window, and `Accept Yours` /
//! `Accept Theirs` for a whole file.

use gpui_kit::gpui::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Styled, Window, div, px,
};

use super::{MainWindow, color};
use crate::editor_view::EditorView;
use crate::merge_view::{MergeView, MergeViewEvent, ResultStyle};

/// The open dialog.
pub(super) struct MergeDialog {
    pub(super) view: Entity<MergeView>,
}

impl MainWindow {
    /// Opens the dialog for the file with this path in the repository.
    pub(super) fn show_merge(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repository) = self.repository.clone() else {
            self.show_message("There is no Git repository".to_owned(), cx);
            return;
        };
        if self.merge_dialog.is_some() {
            return;
        }
        self.popup = None;
        let (theme, target) = (self.theme.clone(), path.to_owned());
        let (tab_width, indent) = self.session.code_style();
        let style = ResultStyle {
            kind: self.kind,
            highlight_limit: self.session.highlight_limit(),
            tab_width,
            indent,
            appearance: self.session.editor_settings(),
        };
        let view = cx.new(|cx| MergeView::new(theme, style, repository, target, cx));
        cx.subscribe_in(&view, window, |this, _view, event, window, cx| {
            match event {
                MergeViewEvent::Resolved(path) => {
                    this.show_message(format!("Resolved {path}"), cx);
                    this.reread_git_status(cx);
                }
                MergeViewEvent::Cancelled => {}
                MergeViewEvent::Loaded => {
                    // The editor of the result takes the keyboard.
                    this.sync_focus(window, cx);
                    return;
                }
            }
            this.close_merge_dialog(window, cx);
        })
        .detach();
        self.merge_dialog = Some(MergeDialog { view });
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn close_merge_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.merge_dialog.take().is_some() {
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// The dialog is modal; `Escape` is `Cancel`. Returns whether it is open.
    pub(super) fn merge_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.merge_dialog.is_none() {
            return false;
        }
        if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
            self.close_merge_dialog(window, cx);
            return true;
        }
        // Everything else goes to the editor of the result; before it exists the dialog takes all.
        self.merge_editor(cx).is_none()
    }

    /// The editor of the result in the open dialog.
    pub(super) fn merge_editor(&self, cx: &gpui_kit::gpui::App) -> Option<Entity<EditorView>> {
        self.merge_dialog
            .as_ref()
            .and_then(|dialog| dialog.view.read(cx).editor().cloned())
    }

    pub(super) fn merge_overlay(&self) -> Option<AnyElement> {
        let dialog = self.merge_dialog.as_ref()?;
        let ui = &self.theme.ui;
        Some(
            div()
                .id("merge-backdrop")
                .absolute()
                .size_full()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .id("merge-dialog")
                        .w(gpui_kit::gpui::relative(0.9))
                        .h(gpui_kit::gpui::relative(0.8))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(color(ui.popup_border))
                        .overflow_hidden()
                        .child(dialog.view.clone()),
                )
                .into_any_element(),
        )
    }

    /// `Accept Yours` and `Accept Theirs` for a whole file.
    pub(super) fn accept_conflict(
        &mut self,
        path: String,
        side: phpr_vcs::Side,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.repository.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let target = path.clone();
            let result = cx
                .background_spawn(async move { repository.accept(&target, side) })
                .await;
            this.update(cx, |this, cx| {
                let text = match result {
                    Ok(()) => format!("Resolved {path}"),
                    Err(err) => format!("Cannot resolve {path}: {err}"),
                };
                this.show_message(text, cx);
                this.reread_git_status(cx);
            })
            .ok();
        })
        .detach();
    }
}
