//! The editor groups of the main window: `Split Right`, `Split Down`, moving a tab into a new
//! group, going from group to group, and keeping the views of one file in several groups equal.

use std::path::Path;

use gpui_kit::gpui::{AppContext as _, Context, Entity, ScrollHandle, Window};
use phpr_editor::TextChange;
use phpr_project::read_file;

use super::MainWindow;
use crate::editor_groups::GroupId;
use crate::editor_view::EditorView;

impl MainWindow {
    /// The scroll position of the tab bar of a group.
    pub(super) fn tab_scroll_of(&self, group: GroupId) -> ScrollHandle {
        self.tab_scrolls
            .get(&group)
            .cloned()
            .unwrap_or_else(ScrollHandle::new)
    }

    /// Adds an empty group next to the active one and makes it the active one.
    fn begin_group(&mut self, vertical: bool) {
        let id = self.tabs.split(vertical);
        self.tab_scrolls.insert(id, ScrollHandle::new());
    }

    /// Takes an emptied active group away (the last tab of a group closes it).
    pub(super) fn drop_group_if_empty(&mut self) {
        let id = self.tabs.active_id();
        if self.tabs.remove_if_empty(id) {
            self.tab_scrolls.remove(&id);
        }
    }

    /// Makes a group the active one, as a click in it does.
    pub(super) fn focus_group(
        &mut self,
        group: GroupId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.active_id() == group || !self.tabs.set_active(group) {
            return;
        }
        self.sync_focus(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }

    /// `Go to Next Splitter` and `Go to Previous Splitter`.
    pub(super) fn step_group(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = self.tabs.group_neighbor(forward);
        self.focus_group(next, window, cx);
    }

    /// `Split Right` (`vertical`) and `Split Down`: the file of the active tab opens in a new
    /// group next to the active one. Both views follow each other.
    pub(super) fn split_editor(
        &mut self,
        vertical: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let Some(path) = editor.read(cx).path().map(Path::to_owned) else {
            return;
        };
        if editor.read(cx).has_conflict() {
            self.show_message(
                "The file changed on disk: resolve that before splitting".to_owned(),
                cx,
            );
            return;
        }
        // The new view reads the file, so what the old one shows has to be in it.
        editor.update(cx, |editor, _| editor.save_now());
        if !self.opening.insert(path.clone()) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let source = path.clone();
            let result = cx.background_spawn(async move { read_file(&source) }).await;
            this.update_in(cx, |this, window, cx| {
                this.opening.remove(&path);
                match result {
                    Ok(file) => {
                        this.begin_group(vertical);
                        this.add_editor(path, file, false, window, cx);
                    }
                    Err(err) => tracing::error!(%err, "failed to split the editor"),
                }
            })
            .ok();
        })
        .detach();
    }

    /// `Split and Move Right` and `Split and Move Down`: the active tab goes to a new group.
    pub(super) fn move_tab_to_split(
        &mut self,
        vertical: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(index), true) = (self.tabs.active_index(), self.tabs.len() > 0) else {
            return;
        };
        let Some(editor) = self.tabs.remove(index) else {
            return;
        };
        self.begin_group(vertical);
        let at = self.tabs.push(editor);
        self.activate_tab(at, window, cx);
    }

    /// Brings the other views of the file of `editor` in line with the changes made in it.
    pub(super) fn sync_siblings(
        &mut self,
        editor: &Entity<EditorView>,
        changes: &[TextChange],
        cx: &mut Context<Self>,
    ) {
        if changes.is_empty() || self.tabs.group_count() < 2 {
            return;
        }
        let Some(path) = editor.read(cx).path().map(Path::to_owned) else {
            return;
        };
        let siblings: Vec<Entity<EditorView>> = self
            .tabs
            .all()
            .filter(|other| *other != editor && other.read(cx).path() == Some(path.as_path()))
            .cloned()
            .collect();
        if siblings.is_empty() {
            return;
        }
        let expected = editor.read(cx).document().buffer().len_bytes();
        for sibling in siblings {
            let equal = sibling.update(cx, |sibling, cx| {
                sibling.apply_remote_changes(changes, expected, cx)
            });
            if !equal {
                // The views drifted apart (it must not happen): the text of the edited one wins.
                let text = editor.read(cx).document().buffer().text();
                sibling.update(cx, |sibling, cx| sibling.replace_all_text(text, cx));
            }
        }
    }
}
