//! The editor tabs of the main window: the tab bar (close, pin marker, drag to reorder,
//! scrolling), the close actions and the `Ctrl+Tab` switcher.

use super::FileStatus;
use gpui_kit::gpui::{
    AnyElement, AppContext as _, Context, Div, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, ParentElement, Render, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, deferred, div, px,
};

use super::{MainWindow, color};
use crate::editor_groups::GroupId;
use crate::icons::FileKind;
use crate::metrics;
use crate::tabs::CloseSet;

/// The tab that is being dragged; it also draws itself under the mouse.
struct DraggedTab {
    title: SharedString,
    background: gpui_kit::gpui::Rgba,
    foreground: gpui_kit::gpui::Rgba,
}

impl Render for DraggedTab {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(16.0))
            .py(px(4.0))
            .bg(self.background)
            .text_color(self.foreground)
            .child(self.title.clone())
    }
}

/// The open `Ctrl+Tab` switcher.
pub(super) struct Switcher {
    /// Tab indexes, most recently used first.
    order: Vec<usize>,
    selected: usize,
}

impl MainWindow {
    /// Closes the tabs an action of `Window | Editor Tabs` means.
    pub(super) fn close_tabs(
        &mut self,
        set: CloseSet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for index in self.tabs.close_set(set) {
            self.close_tab(index, window, cx);
        }
    }

    /// Closes the tabs an action of the context menu of the tab at `reference` means.
    pub(super) fn close_tabs_around(
        &mut self,
        set: CloseSet,
        reference: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for index in self.tabs.close_set_around(set, reference) {
            self.close_tab(index, window, cx);
        }
    }

    /// The tabs without unsaved changes, highest index first. Pinned tabs stay.
    pub(super) fn unmodified_tabs(&self, cx: &Context<Self>) -> Vec<usize> {
        (0..self.tabs.len())
            .rev()
            .filter(|&index| {
                !self.tabs.is_pinned(index)
                    && self
                        .tabs
                        .get(index)
                        .is_some_and(|editor| !editor.read(cx).is_modified())
            })
            .collect()
    }

    /// `Select Next/Previous Tab`.
    pub(super) fn select_neighbor_tab(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.tabs.neighbor(forward) {
            self.activate_tab(index, window, cx);
        }
    }

    /// `Pin Active Tab` (and unpin).
    pub(super) fn toggle_pin_active_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.tabs.active_index() {
            self.tabs.toggle_pin(index);
            self.scroll_to_active_tab();
            self.save_editor_state(cx);
            cx.notify();
        }
    }

    pub(super) fn scroll_to_active_tab(&self) {
        if let Some(index) = self.tabs.active_index() {
            self.tab_scroll_of(self.tabs.active_id())
                .scroll_to_item(index);
        }
    }

    /// `Ctrl+Tab`: opens the switcher on the previously used file, or steps through it.
    pub(super) fn step_switcher(&mut self, backwards: bool, cx: &mut Context<Self>) {
        let switcher = self.switcher.get_or_insert_with(|| Switcher {
            order: self.tabs.recently_used(),
            selected: 0,
        });
        let len = switcher.order.len();
        if len == 0 {
            self.switcher = None;
            return;
        }
        switcher.selected = (switcher.selected + if backwards { len - 1 } else { 1 }) % len;
        cx.notify();
    }

    /// Closes the switcher, activating its selection if `activate`.
    pub(super) fn finish_switcher(
        &mut self,
        activate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(switcher) = self.switcher.take() else {
            return;
        };
        if activate && let Some(&index) = switcher.order.get(switcher.selected) {
            self.activate_tab(index, window, cx);
        }
        cx.notify();
    }

    /// The keys of the open switcher, apart from `Ctrl+Tab` itself. Returns whether it used one.
    pub(super) fn switcher_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(switcher) = &mut self.switcher else {
            return false;
        };
        let len = switcher.order.len().max(1);
        match event.keystroke.key.as_str() {
            "escape" => self.finish_switcher(false, window, cx),
            "enter" => self.finish_switcher(true, window, cx),
            "up" => switcher.selected = (switcher.selected + len - 1) % len,
            "down" => switcher.selected = (switcher.selected + 1) % len,
            "backspace" | "delete" => {
                if let Some(&index) = switcher.order.get(switcher.selected) {
                    let before = self.tabs.len();
                    self.close_tab(index, window, cx);
                    if self.tabs.len() < before
                        && let Some(switcher) = &mut self.switcher
                    {
                        switcher.order.remove(switcher.selected);
                        for other in &mut switcher.order {
                            *other -= usize::from(*other > index);
                        }
                        switcher.selected = switcher
                            .selected
                            .min(switcher.order.len().saturating_sub(1));
                        if switcher.order.is_empty() {
                            self.switcher = None;
                        }
                    }
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// The switcher popup in the middle of the window.
    pub(super) fn switcher_popup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let switcher = self.switcher.as_ref()?;
        let ui = &self.theme.ui;
        let mut list = div()
            .flex()
            .flex_col()
            .w(px(420.0))
            .rounded(px(metrics::MENU_POPUP_RADIUS))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .overflow_hidden()
            .child(
                div()
                    .px(px(12.0))
                    .py(px(6.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("Switcher"),
            );
        for (row, &index) in switcher.order.iter().enumerate() {
            let Some(editor) = self.tabs.get(index) else {
                continue;
            };
            let title = editor.read(cx).title();
            let mut line = div()
                .id(SharedString::from(format!("switcher-{row}")))
                .px(px(12.0))
                .h(px(metrics::TREE_ROW_HEIGHT))
                .flex()
                .items_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                        if let Some(switcher) = &mut this.switcher {
                            switcher.selected = row;
                        }
                        this.finish_switcher(true, window, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(title);
            if row == switcher.selected {
                line = line
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            list = list.child(line);
        }
        Some(
            deferred(
                div()
                    .absolute()
                    .top(px(120.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(list),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    fn tab(
        &self,
        group: GroupId,
        index: usize,
        title: String,
        kind: FileKind,
        status: Option<FileStatus>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ui = &self.theme.ui;
        let tabs = self.tabs.group(group);
        let selected = tabs.is_some_and(|tabs| tabs.active_index() == Some(index));
        let pinned = tabs.is_some_and(|tabs| tabs.is_pinned(index));
        let preview = tabs.is_some_and(|tabs| tabs.is_preview(index));
        let hover = color(ui.tab_hover_background);
        let hover_close = color(ui.hover_background);
        let hover_group = SharedString::from(format!("tab-group-{group}-{index}"));
        let dragged = (
            SharedString::from(title.clone()),
            color(ui.tab_selected_background),
            color(ui.tab_foreground),
        );
        // The close button shows on the selected tab and on hover; a pinned tab shows its pin.
        let mut close = div()
            .id(SharedString::from(format!("close-{group}-{index}")))
            .px(px(4.0))
            .rounded(px(4.0))
            .hover(move |style| style.bg(hover_close))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                    this.tabs.set_active(group);
                    if this.tabs.is_pinned(index) {
                        this.tabs.toggle_pin(index);
                        this.save_editor_state(cx);
                        cx.notify();
                    } else {
                        this.close_tab(index, window, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .child(if pinned { "\u{2022}" } else { "\u{d7}" });
        if !selected && !pinned {
            close = close
                .invisible()
                .group_hover(hover_group.clone(), |style| style.visible());
        }
        let mut tab = div()
            .id(SharedString::from(format!("tab-{group}-{index}")))
            .group(hover_group)
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(8.0))
            .h_full()
            .pl(px(16.0))
            .pr(px(8.0))
            .whitespace_nowrap()
            .text_color(color(ui.tab_foreground))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.tabs.set_active(group);
                    // A double click keeps a preview tab.
                    if event.click_count >= 2 {
                        this.tabs.set_preview(index, false);
                    }
                    this.activate_tab(index, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                    this.tabs.set_active(group);
                    this.close_tab(index, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                    this.tabs.set_active(group);
                    this.open_tab_menu(index, event.position, cx);
                    cx.stop_propagation();
                }),
            )
            .on_drag((group, index), move |_, _offset, _window, cx| {
                let (title, background, foreground) = dragged.clone();
                cx.new(|_| DraggedTab {
                    title,
                    background,
                    foreground,
                })
            })
            .on_drop(
                cx.listener(move |this, from: &(GroupId, usize), window, cx| {
                    // Tabs are reordered within their group.
                    if from.0 == group {
                        this.tabs.set_active(group);
                        if let Some(to) = this.tabs.move_to(from.1, index) {
                            this.activate_tab(to, window, cx);
                        }
                    }
                }),
            )
            .child(kind.icon(self.theme.dark))
            .child({
                // The title of a preview tab is in italics.
                let name = match status {
                    Some(status) => div().text_color(color(self.theme.file_status_color(status))),
                    None => div(),
                };
                if preview {
                    name.italic().child(title)
                } else {
                    name.child(title)
                }
            })
            .child(close);
        if selected {
            tab = tab
                .bg(color(ui.tab_selected_background))
                .border_b(px(metrics::TAB_UNDERLINE_HEIGHT))
                .border_color(color(ui.tab_selected_underline));
        } else {
            tab = tab.hover(move |style| style.bg(hover));
        }
        tab
    }

    /// The row of tabs; it scrolls sideways when they do not fit.
    pub(super) fn tab_bar(
        &self,
        group: GroupId,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let titles: Vec<(String, FileKind, Option<FileStatus>)> = self
            .tabs
            .group(group)
            .into_iter()
            .flat_map(crate::tabs::Tabs::iter)
            .map(|e| {
                let editor = e.read(cx);
                let kind = editor.path().map_or(FileKind::Other, FileKind::of_file);
                let status = editor
                    .path()
                    .and_then(|path| self.git.files.get(path))
                    .copied();
                (editor.title(), kind, status)
            })
            .collect();
        let tabs: Vec<_> = titles
            .into_iter()
            .enumerate()
            .map(|(index, (title, kind, status))| self.tab(group, index, title, kind, status, cx))
            .collect();
        let ui = &self.theme.ui;
        div()
            .id(SharedString::from(format!("editor-tabs-{group}")))
            .flex()
            .flex_row()
            .flex_none()
            .w_full()
            .h(px(metrics::TAB_BAR_HEIGHT))
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll_of(group))
            .bg(color(ui.tab_bar_background))
            .border_b_1()
            .border_color(color(ui.tab_border))
            .children(tabs)
    }
}
