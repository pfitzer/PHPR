//! `New` (`Alt+Insert`, `+`): choose what to create from a searchable list, then name it.

use std::path::PathBuf;

use gpui_kit::gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_project::{Template, create};

use super::{MainWindow, color};
use crate::icons::{FileKind, SMALL_ICON_SIZE, icon};
use crate::metrics;
use crate::text_field::{TextField, pointer, text_children};

/// The action id of the context menu entry of each template.
pub(super) const TEMPLATE_ACTIONS: [(&str, Template); 11] = [
    ("New.PhpFile", Template::PhpFile),
    ("New.PhpClass", Template::PhpClass),
    ("New.File", Template::File),
    ("New.Directory", Template::Directory),
    ("New.JavaScript", Template::JavaScript),
    ("New.TypeScript", Template::TypeScript),
    ("New.Html", Template::Html),
    ("New.Stylesheet", Template::Stylesheet),
    ("New.ComposerJson", Template::ComposerJson),
    ("New.EditorConfig", Template::EditorConfig),
    ("New.Markdown", Template::Markdown),
];

enum Stage {
    /// The list, filtered by what is typed.
    Choose { selected: usize },
    /// The name of the chosen kind.
    Name(Template),
}

/// The open popup.
pub(super) struct NewElement {
    /// Where the new element goes.
    folder: PathBuf,
    stage: Stage,
    field: TextField,
    problem: Option<String>,
}

impl NewElement {
    /// The templates whose name contains the typed text.
    fn matches(&self) -> Vec<Template> {
        let typed = self.field.text().to_lowercase();
        Template::ALL
            .into_iter()
            .filter(|template| template.label().to_lowercase().contains(&typed))
            .collect()
    }

    #[cfg(test)]
    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

fn file_kind(template: Template) -> FileKind {
    match template {
        Template::Directory => FileKind::Folder,
        Template::PhpFile | Template::PhpClass => FileKind::Php,
        Template::Html => FileKind::Html,
        Template::Stylesheet => FileKind::Css,
        Template::JavaScript | Template::TypeScript => FileKind::JavaScript,
        Template::ComposerJson => FileKind::Json,
        Template::Markdown => FileKind::Markdown,
        Template::File | Template::EditorConfig => FileKind::Other,
    }
}

impl MainWindow {
    /// The folder `New` creates in: the selected one, or that of the selected file.
    pub(super) fn new_element_folder(&self, cx: &Context<Self>) -> Option<PathBuf> {
        let view = self.project_view.read(cx);
        let root = view.project_root()?;
        let selected = view.selected_path().unwrap_or_else(|| root.clone());
        if selected.is_dir() {
            Some(selected)
        } else {
            selected.parent().map(std::path::Path::to_owned)
        }
    }

    /// Opens the list of what can be created in `folder`.
    pub(super) fn open_new_element(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.popup = None;
        self.find_dialog = None;
        self.new_element = Some(NewElement {
            folder,
            stage: Stage::Choose { selected: 0 },
            field: TextField::new(),
            problem: None,
        });
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// A kind was chosen: ask for its name, or create it if the name is fixed.
    pub(super) fn choose_template(
        &mut self,
        folder: PathBuf,
        template: Template,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_new_element(folder, window, cx);
        if let Some(popup) = &mut self.new_element {
            popup.stage = Stage::Name(template);
        }
        if template.fixed_name().is_some() {
            self.create_new_element(window, cx);
        }
    }

    fn close_new_element(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_element = None;
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn create_new_element(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.project_view.read(cx).project_root();
        let (Some(root), Some(popup)) = (root, &mut self.new_element) else {
            return;
        };
        let Stage::Name(template) = popup.stage else {
            return;
        };
        let folder = popup.folder.clone();
        match create(template, &root, &folder, &popup.field.text()) {
            Ok(path) => {
                self.new_element = None;
                self.project_view.update(cx, |view, cx| {
                    view.reload(&folder, cx);
                    view.reveal(&path, cx);
                });
                if template == Template::Directory {
                    self.sync_focus(window, cx);
                } else {
                    self.tool_windows.deactivate();
                    self.open_file(&path, window, cx);
                    self.sync_focus(window, cx);
                }
            }
            Err(err) => popup.problem = Some(err.to_string()),
        }
        cx.notify();
    }

    /// The popup takes every key while it is open. Returns whether it is open.
    pub(super) fn new_element_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(popup) = &mut self.new_element else {
            return false;
        };
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        match (&mut popup.stage, key) {
            (_, "escape") => self.close_new_element(window, cx),
            (Stage::Name(_), "enter") => self.create_new_element(window, cx),
            (Stage::Choose { selected }, "up" | "down") => {
                let count = Template::ALL.len();
                let shown = {
                    let typed = popup.field.text().to_lowercase();
                    Template::ALL
                        .iter()
                        .filter(|t| t.label().to_lowercase().contains(&typed))
                        .count()
                };
                let shown = shown.clamp(1, count);
                let step = if key == "down" { 1 } else { shown - 1 };
                *selected = (*selected + step) % shown;
                cx.notify();
            }
            (Stage::Choose { selected }, "enter") => {
                let index = *selected;
                if let Some(&template) = popup.matches().get(index) {
                    let folder = popup.folder.clone();
                    self.choose_template(folder, template, window, cx);
                }
            }
            _ => {
                // AltGr (Control and Alt) types characters such as `\` on many layouts.
                let text = event.keystroke.key_char.as_deref();
                match text.filter(|_| m.control && m.alt) {
                    Some(text) => {
                        popup.field.insert(text);
                    }
                    None => {
                        popup.field.handle_key(event, cx);
                    }
                }
                popup.problem = None;
                if let Stage::Choose { selected } = &mut popup.stage {
                    *selected = 0;
                }
                cx.notify();
            }
        }
        true
    }

    pub(super) fn new_element_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let popup = self.new_element.as_ref()?;
        let ui = &self.theme.ui;
        let hint = match popup.stage {
            Stage::Choose { .. } => "Search file type",
            Stage::Name(_) => "Name",
        };
        let mut input = div()
            .flex()
            .flex_row()
            .items_center()
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.tab_selected_underline));
        input = pointer(input, &popup.field, popup.field.text(), cx, |this| {
            this.new_element.as_mut().map(|popup| &mut popup.field)
        });
        input = text_children(input, &popup.field, ui, Some(px(15.0)));
        if popup.field.text().is_empty() {
            input = input.child(
                div()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(hint),
            );
        }
        let title = match popup.stage {
            Stage::Choose { .. } => "New".to_owned(),
            Stage::Name(template) => format!("New {}", template.label()),
        };
        let mut panel = div()
            .id("new-element")
            .flex()
            .flex_col()
            .gap(px(6.0))
            .w(px(360.0))
            .p(px(10.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .child(SharedString::from(title))
            .child(input);
        if let Stage::Choose { selected } = popup.stage {
            let folder = popup.folder.clone();
            let rows = popup
                .matches()
                .into_iter()
                .enumerate()
                .map(|(index, template)| {
                    let kind = file_kind(template);
                    let hover = color(ui.hover_background);
                    let folder = folder.clone();
                    let mut row = div()
                        .id(template.label())
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.choose_template(folder.clone(), template, window, cx);
                        }))
                        .child(icon(
                            kind.name(),
                            SMALL_ICON_SIZE,
                            kind.color(self.theme.dark),
                        ))
                        .child(template.label());
                    if index == selected {
                        row = row
                            .bg(color(ui.selection_background))
                            .text_color(color(ui.selection_foreground));
                    }
                    row
                });
            panel = panel.children(rows);
        }
        if let Some(problem) = &popup.problem {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        Some(
            div()
                .id("new-element-backdrop")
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
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_new_element(window, cx)),
                )
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }
}
