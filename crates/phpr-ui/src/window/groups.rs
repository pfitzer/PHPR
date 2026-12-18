//! The editor groups of the main window: `Split Right`, `Split Down`, moving a tab into a new
//! group, going from group to group, and keeping the views of one file in several groups equal.

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{AppContext as _, Context, Entity, ScrollHandle, Window};
use phpr_editor::TextChange;
use phpr_project::{LoadedFile, project_key};
use phpr_settings::{SavedEditors, SavedGroup, SavedLayout, SavedTab};

use super::MainWindow;
use crate::editor_groups::{GroupId, Shape, Taken};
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
        self.save_editor_state(cx);
        cx.notify();
    }

    /// Closes the tabs of every group (a group goes with its last tab). A tab whose file changed on
    /// disk stays, as with any close.
    pub(super) fn close_all_groups(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for id in self.tabs.ids() {
            // A group that went with its last tab is not there any more.
            if self.tabs.set_active(id) {
                self.close_tabs(crate::tabs::CloseSet::All, window, cx);
            }
        }
    }

    /// Puts the tabs of a group that was taken out into `target`. A file that is open there
    /// already is not opened twice; the tab that was active stays the active one.
    fn merge_into(
        &mut self,
        taken: Taken<Entity<EditorView>>,
        target: GroupId,
        cx: &mut Context<Self>,
    ) {
        let mut active = None;
        for (position, (editor, pinned)) in taken.items.into_iter().enumerate() {
            let was_active = taken.active == Some(position);
            let path = editor.read(cx).path().map(Path::to_owned);
            let existing = path.as_deref().and_then(|path| {
                self.tabs
                    .group(target)?
                    .iter()
                    .position(|other| other.read(cx).path() == Some(path))
            });
            if let Some(index) = existing {
                // The other view has the same text; what this one has not written is.
                editor.update(cx, |editor, cx| editor.save(cx));
                if was_active {
                    active = Some(index);
                }
                continue;
            }
            let Some(tabs) = self.tabs.group_mut(target) else {
                continue;
            };
            let index = tabs.push(editor.clone());
            if pinned {
                tabs.toggle_pin(index);
            }
            if was_active {
                active = tabs.iter().position(|other| *other == editor);
            }
        }
        if let (Some(index), Some(tabs)) = (active, self.tabs.group_mut(target)) {
            tabs.activate(index);
        }
    }

    /// What the window shows after groups went.
    fn groups_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_to_active_tab();
        self.sync_focus(window, cx);
        self.update_window_title(window, cx);
        self.save_editor_state(cx);
        cx.notify();
    }

    /// `Unsplit`: the active group goes; its tabs join the group next to it.
    pub(super) fn unsplit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.tabs.active_id();
        let Some(taken) = self.tabs.take_group(id) else {
            return;
        };
        self.tab_scrolls.remove(&id);
        let target = self.tabs.active_id();
        self.merge_into(taken, target, cx);
        self.groups_changed(window, cx);
    }

    /// `Unsplit All`: one group with the tabs of all, the first group's first.
    pub(super) fn unsplit_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.tabs.ids();
        let Some(&first) = ids.first() else {
            return;
        };
        let active = self.active_editor().cloned();
        for id in ids.into_iter().skip(1) {
            if let Some(taken) = self.tabs.take_group(id) {
                self.tab_scrolls.remove(&id);
                self.merge_into(taken, first, cx);
            }
        }
        self.tabs.set_active(first);
        // The tab that was shown stays the one that is shown.
        let shown = active.and_then(|active| {
            self.tabs
                .group(first)?
                .iter()
                .position(|other| *other == active)
        });
        if let (Some(index), Some(tabs)) = (shown, self.tabs.group_mut(first)) {
            tabs.activate(index);
        }
        self.groups_changed(window, cx);
    }

    /// `Change Splitter Orientation`: side by side becomes one above the other, and back.
    pub(super) fn change_split_orientation(&mut self, cx: &mut Context<Self>) {
        if self.tabs.change_orientation() {
            self.save_editor_state(cx);
            cx.notify();
        }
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
            let result = cx
                .background_spawn(async move { crate::media::read_for_editor(&source) })
                .await;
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

/// The arrangement as it is saved.
fn saved_layout(shape: &Shape) -> SavedLayout {
    match shape {
        Shape::Group(index) => SavedLayout::Group { index: *index },
        Shape::Split {
            vertical,
            first,
            second,
        } => SavedLayout::Split {
            vertical: *vertical,
            first: Box::new(saved_layout(first)),
            second: Box::new(saved_layout(second)),
        },
    }
}

/// The arrangement that was saved.
fn shape_of(layout: &SavedLayout) -> Shape {
    match layout {
        SavedLayout::Group { index } => Shape::Group(*index),
        SavedLayout::Split {
            vertical,
            first,
            second,
        } => Shape::Split {
            vertical: *vertical,
            first: Box::new(shape_of(first)),
            second: Box::new(shape_of(second)),
        },
    }
}

impl MainWindow {
    /// The tabs and groups as they are now, for saving; `None` without a file in any tab.
    pub(super) fn editor_state(&self, cx: &gpui_kit::gpui::App) -> Option<SavedEditors> {
        let ids = self.tabs.ids();
        let mut groups = Vec::new();
        for id in &ids {
            let tabs = self.tabs.group(*id)?;
            let mut group = SavedGroup::default();
            let mut active = None;
            for (index, editor) in tabs.iter().enumerate() {
                let editor = editor.read(cx);
                // A tab without a file (a text that was never saved) cannot be opened again.
                let Some(path) = editor.path() else { continue };
                if tabs.active_index() == Some(index) {
                    active = Some(group.tabs.len());
                }
                let caret = editor.caret_position();
                group.tabs.push(SavedTab {
                    path: path.to_string_lossy().into_owned(),
                    pinned: tabs.is_pinned(index),
                    line: caret.line,
                    column: caret.column,
                    scroll: editor.scroll_top(),
                });
            }
            group.active = active.unwrap_or(0);
            groups.push(group);
        }
        if groups.iter().all(|group| group.tabs.is_empty()) {
            return None;
        }
        Some(SavedEditors {
            groups,
            layout: saved_layout(&self.tabs.shape()),
            active_group: ids
                .iter()
                .position(|id| *id == self.tabs.active_id())
                .unwrap_or(0),
        })
    }

    /// Writes the tabs and groups of the open project to the settings, now.
    pub(super) fn write_editor_state(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project_view.read(cx).project_root() else {
            return;
        };
        let state = self.editor_state(cx);
        self.session.set_editors(project_key(&root), state);
    }

    /// Remembers the tabs and groups after a change; written to disk at most once in a while,
    /// and when PHPR ends.
    pub(super) fn save_editor_state(&mut self, cx: &mut Context<Self>) {
        // While they are restored or closed on purpose the saved state is what counts.
        if self.keep_editor_state || self.closing {
            return;
        }
        self.write_editor_state(cx);
        self.session.save_throttled();
    }

    /// Opens the tabs of a project as they were when it was closed: the files are read off the UI
    /// thread, the groups are made as they were, and files that are gone are skipped.
    pub(super) fn restore_editors(
        &mut self,
        root: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Something was opened already (a file named on the command line): leave it.
        if self.tabs.all().next().is_some() {
            return;
        }
        let Some(saved) = self.session.editors(&project_key(root)) else {
            return;
        };
        let paths: Vec<Vec<PathBuf>> = saved
            .groups
            .iter()
            .map(|group| {
                group
                    .tabs
                    .iter()
                    .map(|tab| PathBuf::from(&tab.path))
                    .collect()
            })
            .collect();
        self.keep_editor_state = true;
        let project = root.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let read = cx
                .background_spawn(async move {
                    paths
                        .into_iter()
                        .map(|group| {
                            group
                                .into_iter()
                                .map(|path| {
                                    crate::media::read_for_editor(&path)
                                        .ok()
                                        .map(|file| (path, file))
                                })
                                .collect::<Vec<_>>()
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.finish_restoring(&project, &saved, read, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Makes the groups and tabs that were read.
    fn finish_restoring(
        &mut self,
        root: &Path,
        saved: &SavedEditors,
        read: Vec<Vec<Option<(PathBuf, LoadedFile)>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let still_there = self.project_view.read(cx).project_root().as_deref() == Some(root)
            && self.tabs.all().next().is_none();
        if !still_there {
            self.keep_editor_state = false;
            return;
        }
        let ids = self.tabs.rebuild(&shape_of(&saved.layout));
        for id in ids.iter().skip(1) {
            self.tab_scrolls
                .insert(*id, gpui_kit::gpui::ScrollHandle::new());
        }
        for (index, files) in read.into_iter().enumerate() {
            let (Some(&id), Some(group)) = (ids.get(index), saved.groups.get(index)) else {
                continue;
            };
            self.tabs.set_active(id);
            let mut kept = Vec::new();
            for (tab, file) in group.tabs.iter().zip(files) {
                if let Some((path, file)) = file {
                    self.add_editor(path, file, false, window, cx);
                    kept.push(tab);
                }
            }
            // Pinned tabs are the first ones; the active one and the caret of each.
            let Some(tabs) = self.tabs.group_mut(id) else {
                continue;
            };
            for (at, tab) in kept.iter().enumerate() {
                if tab.pinned {
                    tabs.toggle_pin(at);
                }
            }
            let active = group
                .tabs
                .get(group.active)
                .and_then(|active| kept.iter().position(|tab| std::ptr::eq(*tab, active)))
                .unwrap_or(0);
            tabs.activate(active);
            for (at, tab) in kept.iter().enumerate() {
                if let Some(editor) = tabs.get(at) {
                    let (line, column, scroll) = (tab.line, tab.column, tab.scroll);
                    editor.update(cx, |editor, cx| {
                        editor.restore_view(line, column, scroll, cx)
                    });
                }
            }
        }
        // A group whose files are all gone goes.
        for id in ids.iter().rev() {
            if self.tabs.remove_if_empty(*id) {
                self.tab_scrolls.remove(id);
            }
        }
        if let Some(&id) = ids.get(saved.active_group) {
            self.tabs.set_active(id);
        }
        self.keep_editor_state = false;
        self.scroll_to_active_tab();
        self.sync_focus(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }
}
