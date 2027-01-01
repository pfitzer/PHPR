//! `Init Composer...` and `Manage Dependencies...` of `Tools | Composer`
//! (`docs/parity/composer.md`): one question each, then the Composer command runs in the Run
//! window.

use std::path::Path;

use gpui_kit::gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_project::{ComposerCommand, ComposerManifest, composer_root, project_key};

use super::{MainWindow, color};
use crate::metrics;
use crate::text_field::{FieldKey, TextField, pointer};

/// The key context of the window while the dialog is open.
pub(crate) const KEY_CONTEXT: &str = "ComposerDialog";

/// What the dialog asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// `Init Composer...`: the name of the new package.
    Init,
    /// `Manage Dependencies...`: the packages to require or remove.
    Manage,
}

/// The open dialog.
pub(super) struct ComposerDialog {
    mode: Mode,
    /// The package name (`Init`) or the packages (`Manage`).
    field: TextField,
    /// `Dev dependency`: `require-dev` instead of `require`.
    dev: bool,
    /// `Remove`: `composer remove` instead of `composer require`.
    remove: bool,
    /// The requirements of the `composer.json` that is there, for `Manage`.
    current: Vec<String>,
    problem: Option<String>,
}

/// Whether `name` is a package name Composer takes: `vendor/package`, lower case.
fn valid_package_name(name: &str) -> bool {
    let part = |part: &str| {
        !part.is_empty()
            && part.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-')
            })
            && part.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
    };
    name.split_once('/')
        .is_some_and(|(vendor, package)| part(vendor) && part(package))
}

/// The name that `Init Composer...` starts with: `vendor/<folder>`.
fn suggested_name(project: &Path) -> String {
    let folder: String = project
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("vendor/{}", folder.trim_matches(['-', '.', '_']))
}

/// The packages typed into the field of `Manage Dependencies...`, separated by blanks.
fn packages(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

impl ComposerDialog {
    /// The command the answer stands for, or what is wrong with it.
    fn command(&self) -> Result<ComposerCommand, String> {
        let text = self.field.text();
        match self.mode {
            Mode::Init => {
                let name = text.trim();
                if valid_package_name(name) {
                    Ok(ComposerCommand::Init {
                        name: name.to_owned(),
                    })
                } else {
                    Err("The name must look like vendor/package (lower case)".to_owned())
                }
            }
            Mode::Manage => {
                let packages = packages(&text);
                if packages.is_empty() {
                    return Err("Enter vendor/package or vendor/package:constraint".to_owned());
                }
                Ok(if self.remove {
                    ComposerCommand::Remove {
                        packages,
                        dev: self.dev,
                    }
                } else {
                    ComposerCommand::Require {
                        packages,
                        dev: self.dev,
                    }
                })
            }
        }
    }

    #[cfg(test)]
    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Types into the field, for tests.
    #[cfg(test)]
    pub(super) fn type_text(&mut self, text: &str) {
        self.field = TextField::with_text(text);
    }

    /// The text of the field, for tests.
    #[cfg(test)]
    pub(super) fn text(&self) -> String {
        self.field.text()
    }

    /// The requirements shown, for tests.
    #[cfg(test)]
    pub(super) fn requirements(&self) -> &[String] {
        &self.current
    }

    /// Turns `Dev dependency` or `Remove` on, for tests.
    #[cfg(test)]
    pub(super) fn set_options(&mut self, dev: bool, remove: bool) {
        self.dev = dev;
        self.remove = remove;
    }
}

impl MainWindow {
    /// `Init Composer...`.
    pub(super) fn open_composer_init(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_composer_dialog(Mode::Init, window, cx);
    }

    /// `Manage Dependencies...`.
    pub(super) fn open_composer_dependencies(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_composer_dialog(Mode::Manage, window, cx);
    }

    fn open_composer_dialog(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer_dialog.is_some() {
            return;
        }
        let Some(project) = self.project_view.read(cx).project_root() else {
            self.show_message("Open a project to use Composer".to_owned(), cx);
            return;
        };
        let settings = self.session.composer_settings(&project_key(&project));
        let root = composer_root(&project, &settings.composer_json);
        let manifest = ComposerManifest::read(&root).ok().flatten();
        let (field, problem, current) = match (mode, &manifest) {
            (Mode::Init, Some(_)) => (
                TextField::new(),
                Some("There is a composer.json in the project already".to_owned()),
                Vec::new(),
            ),
            (Mode::Init, None) => (
                TextField::with_text(&suggested_name(&root)),
                None,
                Vec::new(),
            ),
            (Mode::Manage, None) => (
                TextField::new(),
                Some("There is no composer.json: use Init Composer first".to_owned()),
                Vec::new(),
            ),
            (Mode::Manage, Some(manifest)) => {
                let line = |kind: &str, (name, constraint): (&String, &String)| {
                    format!("{kind}  {name}  {constraint}")
                };
                let current = manifest
                    .require
                    .iter()
                    .map(|entry| line("require", entry))
                    .chain(
                        manifest
                            .require_dev
                            .iter()
                            .map(|entry| line("require-dev", entry)),
                    )
                    .collect();
                (TextField::new(), None, current)
            }
        };
        self.popup = None;
        self.find_dialog = None;
        self.composer_dialog = Some(ComposerDialog {
            mode,
            field,
            dev: false,
            remove: false,
            current,
            problem,
        });
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// `Show Log`: PHPR writes the output of Composer to the Run window, so that is the log.
    pub(super) fn show_composer_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_tool_windows(window, cx, |tool_windows| {
            tool_windows.show("Run");
        });
        cx.notify();
    }

    fn close_composer_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer_dialog.take().is_some() {
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// `OK`: runs the command and closes the dialog; a wrong answer stays in the dialog.
    pub(super) fn run_composer_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.composer_dialog else {
            return;
        };
        match dialog.command() {
            Ok(command) => {
                self.close_composer_dialog(window, cx);
                self.run_composer(&command, window, cx);
            }
            Err(message) => {
                dialog.problem = Some(message);
                cx.notify();
            }
        }
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn composer_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.composer_dialog else {
            return false;
        };
        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "escape" => self.close_composer_dialog(window, cx),
            "enter" if !event.is_held => self.run_composer_dialog(window, cx),
            // The mnemonics of `&Dev dependency` and `&Remove`.
            "d" if modifiers.alt && dialog.mode == Mode::Manage => dialog.dev = !dialog.dev,
            "r" if modifiers.alt && dialog.mode == Mode::Manage => dialog.remove = !dialog.remove,
            _ => {
                let changed = match event
                    .keystroke
                    .key_char
                    .as_deref()
                    .filter(|_| modifiers.control && modifiers.alt)
                {
                    Some(text) => dialog.field.insert(text),
                    None => dialog.field.handle_key(event, cx) == FieldKey::Changed,
                };
                if changed {
                    dialog.problem = None;
                }
            }
        }
        cx.notify();
        true
    }

    pub(super) fn composer_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.composer_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let (before, selected, after) = dialog.field.split3();
        let mut input = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w(px(0.0))
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.tab_selected_underline));
        input = pointer(input, &dialog.field, dialog.field.text(), cx, |this| {
            this.composer_dialog.as_mut().map(|d| &mut d.field)
        })
        .child(SharedString::from(before));
        if !selected.is_empty() {
            input = input.child(
                div()
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
                    .child(SharedString::from(selected)),
            );
        }
        input = input
            .child(div().w(px(1.0)).h(px(15.0)).bg(color(ui.foreground)))
            .child(SharedString::from(after));
        let checkbox = |id: &'static str, label: &'static str, on: bool| {
            div()
                .id(id)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .w(px(14.0))
                        .h(px(14.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(3.0))
                        .border_1()
                        .border_color(color(ui.popup_border))
                        .child(if on { "\u{2713}" } else { "" }),
                )
                .child(label)
        };
        let button = |id: &'static str, text: &'static str, primary: bool| {
            let mut button = div()
                .id(id)
                .px(px(14.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .hover(move |style| style.bg(hover))
                .child(text);
            if primary {
                button = button
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            button
        };
        let (title, label, ok) = match dialog.mode {
            Mode::Init => ("Init Composer", "Package name:", "Init"),
            Mode::Manage => ("Manage Dependencies", "Packages:", "OK"),
        };
        let mut panel = div()
            .id("composer-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(520.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(div().text_size(px(15.0)).child(title))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_color(color(ui.menu_disabled_foreground))
                            .child(label),
                    )
                    .child(input),
            );
        if dialog.mode == Mode::Manage {
            let muted = color(ui.menu_disabled_foreground);
            let mut list = div().flex().flex_col().text_color(muted);
            for line in &dialog.current {
                list = list.child(SharedString::from(line.clone()));
            }
            panel = panel
                .child(list)
                .child(
                    checkbox("composer-dev", "Dev dependency (Alt+D)", dialog.dev).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            if let Some(dialog) = &mut this.composer_dialog {
                                dialog.dev = !dialog.dev;
                                cx.notify();
                            }
                        }),
                    ),
                )
                .child(
                    checkbox("composer-remove", "Remove (Alt+R)", dialog.remove).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            if let Some(dialog) = &mut this.composer_dialog {
                                dialog.remove = !dialog.remove;
                                cx.notify();
                            }
                        }),
                    ),
                );
        }
        if let Some(problem) = &dialog.problem {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(8.0))
                .child(
                    button("composer-cancel", "Cancel", false).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.close_composer_dialog(window, cx),
                    )),
                )
                .child(button("composer-ok", ok, true).on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| this.run_composer_dialog(window, cx),
                ))),
        );
        Some(
            div()
                .id("composer-backdrop")
                .absolute()
                .top(px(metrics::MENU_BAR_HEIGHT))
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(80.0))
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names_are_vendor_slash_package() {
        assert!(valid_package_name("acme/app"));
        assert!(valid_package_name("acme-corp/my.app_2"));
        assert!(!valid_package_name("acme"));
        assert!(!valid_package_name("Acme/app"));
        assert!(!valid_package_name("acme/"));
        assert!(!valid_package_name("acme/app/x"));
        assert!(!valid_package_name("-acme/app"));
    }

    #[test]
    fn the_suggestion_is_a_valid_name() {
        let name = suggested_name(Path::new("/work/My Shop"));
        assert_eq!(name, "vendor/my-shop");
        assert!(valid_package_name(&name));
    }

    #[test]
    fn packages_are_separated_by_blanks() {
        assert_eq!(
            packages(" a/b:^1  c/d "),
            ["a/b:^1".to_owned(), "c/d".to_owned()]
        );
        assert!(packages("  ").is_empty());
    }
}
