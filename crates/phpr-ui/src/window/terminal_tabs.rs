//! The tabs of the Terminal tool window: one session each, shown in the header.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, Entity, EntityId, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Point, SharedString,
    StatefulInteractiveElement, Styled, Window, anchored, deferred, div, px,
};
use phpr_terminal::{Choice, Launch, Section, detect, docker_section, menu};

use super::{MainWindow, color, home_directory};
use crate::terminal_links::Target;
use crate::terminal_view::{TerminalEvent, TerminalView};
use crate::text_field::TextField;

/// PhpStorm's name of a local terminal tab.
const DEFAULT_NAME: &str = "Local";

/// One tab.
pub(super) struct TerminalTab {
    pub(super) name: String,
    pub(super) view: Entity<TerminalView>,
    /// Where its shell starts.
    directory: PathBuf,
    /// The shell chosen in the menu; `None` is the default shell.
    pub(super) launch: Option<Launch>,
}

/// A tab name being edited.
struct Rename {
    index: usize,
    field: TextField,
    /// Nothing was edited yet: typing replaces the name, as with a selected text.
    fresh: bool,
}

/// The tabs and which of them is shown.
#[derive(Default)]
pub(super) struct TerminalTabs {
    tabs: Vec<TerminalTab>,
    active: usize,
    rename: Option<Rename>,
    /// The open shell menu.
    pub(super) menu: Option<ShellMenu>,
    /// Looking for the installed shells for a menu to open.
    looking: bool,
}

/// The menu next to `+`.
pub(super) struct ShellMenu {
    pub(super) sections: Vec<Section>,
    position: Point<Pixels>,
}

impl TerminalTabs {
    pub(super) fn active(&self) -> Option<&TerminalTab> {
        self.tabs.get(self.active)
    }

    pub(super) fn is_renaming(&self) -> bool {
        self.rename.is_some()
    }

    /// The tab names and the index of the shown one.
    #[cfg(test)]
    pub(super) fn names(&self) -> (Vec<String>, usize) {
        let names = self.tabs.iter().map(|tab| tab.name.clone()).collect();
        (names, self.active)
    }

    /// `base`, then `base (2)` and so on: the first one that is free.
    fn free_name(&self, base: &str) -> String {
        std::iter::once(base.to_owned())
            .chain((2..).map(|n| format!("{base} ({n})")))
            .find(|name| self.tabs.iter().all(|tab| &tab.name != name))
            .unwrap_or_else(|| base.to_owned())
    }

    fn remove(&mut self, index: usize) -> Option<TerminalTab> {
        if index >= self.tabs.len() {
            return None;
        }
        self.rename = None;
        let tab = self.tabs.remove(index);
        // The shown tab stays; closing it shows its right neighbor, or the new last one.
        if index < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        Some(tab)
    }
}

impl MainWindow {
    /// The project directory, without a project the home directory.
    fn terminal_directory(&self, cx: &Context<Self>) -> PathBuf {
        self.project_view
            .read(cx)
            .project_root()
            .or_else(home_directory)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// `Ctrl+Click` on a link of the terminal: a URL opens in the browser, a file in the editor at
    /// the place the text names.
    fn open_terminal_link(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            Target::Url(url) => cx.open_url(url),
            Target::File { path, line, column } => {
                self.pending_goto = Some((path.clone(), *line, *column));
                self.open_file(path, window, cx);
            }
        }
    }

    fn add_terminal_tab(
        &mut self,
        directory: PathBuf,
        choice: Option<Choice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme.clone();
        let view = cx.new(|cx| TerminalView::new(theme, cx));
        cx.subscribe_in(&view, window, |this, view, event, window, cx| match event {
            TerminalEvent::Exited => {
                this.close_terminal_view(view.entity_id(), window, cx);
            }
            TerminalEvent::ContextMenu(position) => this.open_terminal_menu(*position, cx),
            TerminalEvent::OpenLink(target) => this.open_terminal_link(target, window, cx),
        })
        .detach();
        let base = choice.as_ref().map_or(DEFAULT_NAME, |c| c.tab.as_str());
        let name = self.terminals.free_name(base);
        self.terminals.rename = None;
        self.terminals.tabs.push(TerminalTab {
            name,
            view,
            directory,
            launch: choice.map(|c| c.launch),
        });
        self.terminals.active = self.terminals.tabs.len() - 1;
    }

    /// Gives a visible Terminal tool window a tab and starts the shell of the shown one.
    pub(super) fn sync_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tool_windows.is_visible("Terminal") {
            return;
        }
        if self.terminals.tabs.is_empty() {
            let directory = self.terminal_directory(cx);
            self.add_terminal_tab(directory, None, window, cx);
        }
        let shell = self.session.terminal_shell();
        if let Some(tab) = self.terminals.active() {
            let (directory, launch) = (tab.directory.clone(), tab.launch.clone());
            tab.view
                .update(cx, |view, cx| view.open(directory, launch, shell, cx));
        }
        // The tool window shows the active session.
        let view = self.terminals.active().map(|tab| tab.view.clone().into());
        self.tool_windows.set_view("Terminal", view);
    }

    /// Shows the tool window with the shown tab focused.
    fn show_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_tool_windows(window, cx, |tool_windows| {
            tool_windows.show("Terminal");
            tool_windows.activate("Terminal");
        });
    }

    /// `+`: another shell, in the project directory.
    pub(super) fn new_terminal_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = self.terminal_directory(cx);
        self.open_terminal_in(directory, window, cx);
    }

    /// `Open in Terminal`: a new tab in `directory`.
    pub(super) fn open_terminal_in(
        &mut self,
        directory: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_terminal_tab(directory, None, window, cx);
        self.show_terminal(window, cx);
    }

    /// A new tab with the shell chosen in the menu, in the project directory.
    pub(super) fn open_chosen_shell(
        &mut self,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.terminals.menu = None;
        let directory = self.terminal_directory(cx);
        self.add_terminal_tab(directory, Some(choice), window, cx);
        self.show_terminal(window, cx);
    }

    /// The chevron: looks for the installed shells off the UI thread, then shows the menu.
    pub(super) fn open_shell_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.terminals.looking, true) {
            return;
        }
        let directory = self.terminal_directory(cx);
        // A Docker project can also open a shell in its container.
        let docker = self
            .project_view
            .read(cx)
            .project_root()
            .and_then(|project| {
                let target = self
                    .session
                    .docker_target(&phpr_project::project_key(&project))?;
                Some((target, self.session.is_trusted(&project)))
            });
        cx.spawn(async move |this, cx| {
            let sections = cx
                .background_spawn(async move {
                    let mut sections = menu(&directory, &detect(&directory));
                    if let Some((target, trusted)) = &docker {
                        sections.insert(0, docker_section(target, *trusted));
                    }
                    sections
                })
                .await;
            this.update(cx, |this, cx| {
                this.terminals.looking = false;
                this.terminals.menu = Some(ShellMenu { sections, position });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn shell_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shell_menu = self.terminals.menu.as_ref()?;
        let ui = &self.theme.ui;
        let (hover, hover_text) = (
            color(ui.selection_background),
            color(ui.selection_foreground),
        );
        let mut list = div()
            .id("shell-menu")
            .occlude()
            .py(px(4.0))
            .min_w(px(200.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .on_mouse_down_out(cx.listener(|this, _event, _window, cx| {
                this.terminals.menu = None;
                cx.notify();
            }));
        let mut number = 0;
        for (index, section) in shell_menu.sections.iter().enumerate() {
            if index > 0 {
                list = list.child(div().h(px(1.0)).my(px(4.0)).bg(color(ui.menu_separator)));
            }
            list = list.child(
                div()
                    .px(px(14.0))
                    .py(px(2.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(section.title),
            );
            for choice in &section.choices {
                number += 1;
                let chosen = choice.clone();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("shell-choice-{number}")))
                        .px(px(28.0))
                        .py(px(3.0))
                        .whitespace_nowrap()
                        .hover(move |style| style.bg(hover).text_color(hover_text))
                        .on_click(cx.listener(move |this, _event: &ClickEvent, window, cx| {
                            this.open_chosen_shell(chosen.clone(), window, cx);
                        }))
                        .child(SharedString::from(choice.label.clone())),
                );
            }
        }
        Some(
            deferred(
                anchored()
                    .position(shell_menu.position)
                    .snap_to_window()
                    .child(list),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }

    fn select_terminal_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.terminals.tabs.len() {
            if self.terminals.active != index {
                self.terminals.rename = None;
            }
            self.terminals.active = index;
            self.show_terminal(window, cx);
        }
    }

    /// Ends the shell of a tab; the last one takes the tool window with it.
    fn close_terminal_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.terminals.remove(index) else {
            return;
        };
        tab.view.update(cx, TerminalView::close);
        if self.terminals.tabs.is_empty() {
            self.tool_windows.set_view("Terminal", None);
            self.change_tool_windows(window, cx, |tool_windows| tool_windows.hide("Terminal"));
        } else {
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    fn close_terminal_view(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let index = self
            .terminals
            .tabs
            .iter()
            .position(|tab| tab.view.entity_id() == id);
        if let Some(index) = index {
            self.close_terminal_tab(index, window, cx);
        }
    }

    /// An entry of the terminal's context menu was chosen; it acts on the shown tab.
    pub(super) fn perform_terminal(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.terminals.active().map(|tab| tab.view.clone()) else {
            return;
        };
        match action {
            "Terminal.NewTab" => return self.new_terminal_tab(window, cx),
            "Terminal.CloseTab" => {
                let active = self.terminals.active;
                return self.close_terminal_tab(active, window, cx);
            }
            "Terminal.CopySelectedText" => view.update(cx, |view, cx| view.copy_selection(cx)),
            "Terminal.Paste" => view.update(cx, |view, cx| view.paste_clipboard(cx)),
            "Terminal.SelectAll" => view.update(cx, |view, cx| view.select_all(cx)),
            "Terminal.ClearBuffer" => view.update(cx, |view, cx| view.clear_buffer(cx)),
            "Terminal.PageUp" => view.update(cx, |view, cx| view.scroll_page(true, cx)),
            "Terminal.PageDown" => view.update(cx, |view, cx| view.scroll_page(false, cx)),
            "Terminal.LineUp" => view.update(cx, |view, cx| view.scroll_line(true, cx)),
            "Terminal.LineDown" => view.update(cx, |view, cx| view.scroll_line(false, cx)),
            other => tracing::debug!(action = other, "terminal menu entry without behavior"),
        }
        // The menu took the focus; typing goes on in the terminal.
        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    }

    /// Ends all shells (another project, or the application closes).
    pub(super) fn close_all_terminals(&mut self, cx: &mut Context<Self>) {
        for tab in std::mem::take(&mut self.terminals).tabs {
            tab.view.update(cx, TerminalView::close);
        }
        self.tool_windows.set_view("Terminal", None);
    }

    /// The keys of the tabs while the terminal has the focus. Returns whether the key was one.
    pub(super) fn terminal_tab_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.terminals.menu.is_some() && event.keystroke.key == "escape" {
            self.terminals.menu = None;
            cx.notify();
            return true;
        }
        if self.terminals.is_renaming() {
            self.rename_key_down(event, window, cx);
            return true;
        }
        let focused = self
            .terminals
            .active()
            .is_some_and(|tab| tab.view.read(cx).focus_handle(cx).is_focused(window));
        if !focused {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        let count = self.terminals.tabs.len();
        let active = self.terminals.active;
        match key {
            "t" if m.control && m.shift && !m.alt => self.new_terminal_tab(window, cx),
            "f4" if m.control && !m.shift && !m.alt => self.close_terminal_tab(active, window, cx),
            // With one tab the keys are the shell's.
            "left" | "right" if m.alt && !m.control && !m.shift && count > 1 => {
                let step = if key == "right" { 1 } else { count - 1 };
                self.select_terminal_tab((active + step) % count, window, cx);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn start_rename(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.terminals.tabs.get(index) else {
            return;
        };
        self.terminals.rename = Some(Rename {
            index,
            field: TextField::with_text(&tab.name),
            fresh: true,
        });
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn rename_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(rename) = &mut self.terminals.rename else {
            return;
        };
        match event.keystroke.key.as_str() {
            "enter" => {
                let name = rename.field.text().trim().to_owned();
                let index = rename.index;
                if let Some(tab) = self.terminals.tabs.get_mut(index)
                    && !name.is_empty()
                {
                    tab.name = name;
                }
                self.terminals.rename = None;
                self.sync_focus(window, cx);
            }
            "escape" => {
                self.terminals.rename = None;
                self.sync_focus(window, cx);
            }
            _ => {
                let m = event.keystroke.modifiers;
                if rename.fresh && !m.control && event.keystroke.key_char.is_some() {
                    rename.field = TextField::new();
                }
                rename.fresh = false;
                rename.field.handle_key(event, cx);
            }
        }
        cx.notify();
    }

    /// The tabs and `+` behind the title of the tool window.
    pub(super) fn terminal_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let selected = color(ui.tab_selected_background);
        let mut header = div().flex().flex_row().items_center().gap(px(4.0));
        for (index, tab) in self.terminals.tabs.iter().enumerate() {
            let label: AnyElement = match &self.terminals.rename {
                Some(rename) if rename.index == index => {
                    let (before, after) = rename.field.split();
                    div()
                        .flex()
                        .flex_row()
                        .child(SharedString::from(before))
                        .child(div().w(px(1.0)).h(px(14.0)).bg(color(ui.foreground)))
                        .child(SharedString::from(after))
                        .into_any_element()
                }
                _ => SharedString::from(tab.name.clone()).into_any_element(),
            };
            let mut element = div()
                .id(SharedString::from(format!("terminal-tab-{index}")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .px(px(8.0))
                .rounded(px(4.0))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.select_terminal_tab(index, window, cx);
                    if event.click_count() >= 2 {
                        this.start_rename(index, window, cx);
                    }
                }))
                .child(label)
                .child(
                    div()
                        .id(SharedString::from(format!("close-terminal-tab-{index}")))
                        .px(px(3.0))
                        .rounded(px(4.0))
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(move |this, _event: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.close_terminal_tab(index, window, cx);
                        }))
                        .child("\u{00d7}"),
                );
            if index == self.terminals.active {
                element = element.bg(selected);
            }
            header = header.child(element);
        }
        header
            .child(
                div()
                    .id("new-terminal-tab")
                    .px(px(7.0))
                    .rounded(px(4.0))
                    .hover(move |style| style.bg(hover))
                    .on_click(cx.listener(|this, _event: &ClickEvent, window, cx| {
                        this.new_terminal_tab(window, cx);
                    }))
                    .child("+"),
            )
            .child(
                div()
                    .id("choose-shell")
                    .px(px(4.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .hover(move |style| style.bg(hover))
                    .on_click(cx.listener(|this, event: &ClickEvent, _window, cx| {
                        this.open_shell_menu(event.position(), cx);
                    }))
                    .child(crate::icons::icon(
                        IconName::ChevronDown,
                        crate::icons::SMALL_ICON_SIZE,
                        color(ui.foreground),
                    )),
            )
            .children(self.shell_menu(cx))
            .into_any_element()
    }
}
