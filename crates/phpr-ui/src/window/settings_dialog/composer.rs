//! The page `Composer` of the Settings dialog (`docs/parity/composer.md`): the form with its
//! controls, the keys, and the page.

use std::collections::BTreeMap;
use std::path::Path;

use gpui_kit::gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, px,
};
use phpr_project::composer_root;
use phpr_settings::{ComposerExecution, ComposerSettings};

use super::{Focus, SettingsDialog};
use crate::text_field::{FieldKey, TextField};
use crate::window::{MainWindow, color};

/// One control of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::window) enum Control {
    ComposerJson,
    OpenInEditor,
    AddAsLibraries,
    Synchronize,
    CheckUpdates,
    TopPanel,
    NotifyVendor,
    IgnorePlatformReqs,
    Execution,
    Executable,
    Phar,
}

/// What a control is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Check,
    Text,
    Choice,
    Button,
}

/// The controls in the order of the page.
const CONTROLS: [Control; 11] = [
    Control::ComposerJson,
    Control::OpenInEditor,
    Control::AddAsLibraries,
    Control::Synchronize,
    Control::CheckUpdates,
    Control::TopPanel,
    Control::NotifyVendor,
    Control::IgnorePlatformReqs,
    Control::Execution,
    Control::Executable,
    Control::Phar,
];

impl Control {
    fn kind(self) -> Kind {
        match self {
            Control::ComposerJson | Control::Executable | Control::Phar => Kind::Text,
            Control::Execution => Kind::Choice,
            Control::OpenInEditor => Kind::Button,
            _ => Kind::Check,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Control::ComposerJson => "Path to composer.json:",
            Control::OpenInEditor => "Open In Editor",
            Control::AddAsLibraries => "Add packages as libraries",
            Control::Synchronize => "Synchronize IDE Settings with composer.json",
            Control::CheckUpdates => "Check for available package updates",
            Control::TopPanel => "Show composer.json top panel with quick actions",
            Control::NotifyVendor => "Notify about missing 'vendor' directory",
            Control::IgnorePlatformReqs => "Run install/update with --ignore-platform-reqs",
            Control::Execution => "Execution:",
            Control::Executable => "'composer' executable:",
            Control::Phar => "composer.phar:",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Control::ComposerJson => "composer-json",
            Control::OpenInEditor => "composer-open",
            Control::AddAsLibraries => "composer-libraries",
            Control::Synchronize => "composer-synchronize",
            Control::CheckUpdates => "composer-check-updates",
            Control::TopPanel => "composer-top-panel",
            Control::NotifyVendor => "composer-notify-vendor",
            Control::IgnorePlatformReqs => "composer-ignore-platform",
            Control::Execution => "composer-execution",
            Control::Executable => "composer-executable",
            Control::Phar => "composer-phar",
        }
    }

    /// The id of the browse button behind a path field.
    fn browse_id(self) -> &'static str {
        match self {
            Control::ComposerJson => "composer-json-browse",
            Control::Executable => "composer-executable-browse",
            _ => "composer-phar-browse",
        }
    }
}

/// The Composer settings as they are being edited.
pub(in crate::window) struct ComposerForm {
    settings: ComposerSettings,
    texts: BTreeMap<Control, TextField>,
    /// The control with the keyboard.
    focused: usize,
    project: std::path::PathBuf,
}

impl ComposerForm {
    /// The form for the saved settings of `project`.
    pub(in crate::window) fn new(project: &Path, settings: ComposerSettings) -> ComposerForm {
        let mut texts = BTreeMap::new();
        texts.insert(
            Control::ComposerJson,
            TextField::with_text(&settings.composer_json),
        );
        texts.insert(
            Control::Executable,
            TextField::with_text(&settings.executable),
        );
        texts.insert(Control::Phar, TextField::with_text(&settings.phar));
        ComposerForm {
            settings,
            texts,
            focused: 0,
            project: project.to_owned(),
        }
    }

    fn current(&self) -> Control {
        CONTROLS[self.focused.min(CONTROLS.len() - 1)]
    }

    fn focus(&mut self, control: Control) {
        if let Some(at) = CONTROLS.iter().position(|c| *c == control) {
            self.focused = at;
        }
    }

    /// `Tab`: the next control; `false` at the last one (the keyboard goes back to the search).
    pub(in crate::window) fn next(&mut self) -> bool {
        if self.focused + 1 < CONTROLS.len() {
            self.focused += 1;
            true
        } else {
            self.focused = 0;
            false
        }
    }

    fn checked(&self, control: Control) -> bool {
        let settings = &self.settings;
        match control {
            Control::AddAsLibraries => settings.add_as_libraries,
            Control::Synchronize => settings.synchronize,
            Control::CheckUpdates => settings.check_updates,
            Control::TopPanel => settings.top_panel,
            Control::NotifyVendor => settings.notify_vendor,
            Control::IgnorePlatformReqs => settings.ignore_platform_reqs,
            _ => false,
        }
    }

    fn toggle(&mut self, control: Control) {
        let settings = &mut self.settings;
        let flag = match control {
            Control::AddAsLibraries => &mut settings.add_as_libraries,
            Control::Synchronize => &mut settings.synchronize,
            Control::CheckUpdates => &mut settings.check_updates,
            Control::TopPanel => &mut settings.top_panel,
            Control::NotifyVendor => &mut settings.notify_vendor,
            Control::IgnorePlatformReqs => &mut settings.ignore_platform_reqs,
            _ => return,
        };
        *flag = !*flag;
    }

    /// The other way of starting Composer.
    fn step(&mut self) {
        self.settings.execution = match self.settings.execution {
            ComposerExecution::Executable => ComposerExecution::Phar,
            ComposerExecution::Phar => ComposerExecution::Executable,
        };
    }

    fn execution_label(&self) -> &'static str {
        match self.settings.execution {
            ComposerExecution::Executable => "'composer' executable",
            ComposerExecution::Phar => "composer.phar",
        }
    }

    /// Whether the path field of `control` is used by the way Composer starts now: the executable
    /// with `'composer' executable`, the phar with `composer.phar`.
    fn path_in_use(&self, control: Control) -> bool {
        match control {
            Control::Executable => self.settings.execution == ComposerExecution::Executable,
            Control::Phar => self.settings.execution == ComposerExecution::Phar,
            _ => true,
        }
    }

    /// The text of a path field.
    fn text_of_field(&self, control: Control) -> String {
        self.texts
            .get(&control)
            .map(TextField::text)
            .unwrap_or_default()
    }

    /// Replaces the text of a path field.
    pub(in crate::window) fn set_text(&mut self, control: Control, text: &str) {
        if let Some(field) = self.texts.get_mut(&control) {
            *field = TextField::with_text(text);
        }
    }

    fn field(&self, control: Control) -> Option<&TextField> {
        self.texts.get(&control)
    }

    fn field_mut(&mut self, control: Control) -> Option<&mut TextField> {
        self.texts.get_mut(&control)
    }

    /// The `composer.json` the path names (the one of the project if none).
    pub(in crate::window) fn manifest_path(&self) -> std::path::PathBuf {
        let typed = self
            .field(Control::ComposerJson)
            .map(TextField::text)
            .unwrap_or_default();
        let root = composer_root(&self.project, &typed);
        let typed = typed.trim();
        if typed.ends_with(".json") {
            self.project.join(typed)
        } else {
            root.join("composer.json")
        }
    }

    /// The settings with everything that is typed.
    pub(in crate::window) fn result(&self) -> ComposerSettings {
        let text = |control| {
            self.field(control)
                .map(|field| field.text().trim().to_owned())
                .unwrap_or_default()
        };
        ComposerSettings {
            composer_json: text(Control::ComposerJson),
            executable: text(Control::Executable),
            phar: text(Control::Phar),
            ..self.settings.clone()
        }
    }

    /// Types into a text control, for tests.
    #[cfg(test)]
    pub(in crate::window) fn type_into(&mut self, control: Control, text: &str) {
        self.focus(control);
        if let Some(field) = self.texts.get_mut(&control) {
            *field = TextField::with_text(text);
        }
    }

    /// The text of a path field, for tests.
    #[cfg(test)]
    pub(in crate::window) fn text_of(&self, control: Control) -> String {
        self.texts
            .get(&control)
            .map(TextField::text)
            .unwrap_or_default()
    }

    /// Whether the browse button of a path is usable now, for tests.
    #[cfg(test)]
    pub(in crate::window) fn browse_enabled(&self, control: Control) -> bool {
        self.path_in_use(control)
    }

    /// Toggles a check box, for tests.
    #[cfg(test)]
    pub(in crate::window) fn toggle_for_test(&mut self, control: Control) {
        self.toggle(control);
    }

    /// Chooses the other way of starting Composer, for tests.
    #[cfg(test)]
    pub(in crate::window) fn step_for_test(&mut self) {
        self.step();
    }
}

impl SettingsDialog {
    /// What the chooser for a container needs for a path of the page: the project folder, the
    /// container, `docker` and the text in the field. `None` where the path is one of this system
    /// (the `composer.json`, which PHPR reads) or the project has no container.
    pub(in crate::window) fn container_chooser(
        &self,
        control: Control,
    ) -> Option<(
        std::path::PathBuf,
        phpr_project::DockerTarget,
        phpr_project::Docker,
        String,
    )> {
        if control == Control::ComposerJson {
            return None;
        }
        let project = self.project.clone()?;
        let target = self.docker.target()?;
        let docker = self.docker.docker(&project);
        let text = self.composer.as_ref()?.text_of_field(control);
        Some((project, target, docker, text))
    }

    /// Puts a path inside the container into a field of the page.
    pub(in crate::window) fn set_container_path(&mut self, control: Control, text: &str) {
        self.focus = Focus::Page;
        if let Some(form) = &mut self.composer {
            form.set_text(control, text);
            form.focus(control);
        }
    }

    /// Shows the page with the keyboard on its first control, for tests.
    #[cfg(test)]
    pub(in crate::window) fn show_composer_page(&mut self) {
        self.page = super::Page::Composer;
        self.focus = Focus::Page;
    }

    /// The form of Composer, for tests.
    #[cfg(test)]
    pub(in crate::window) fn composer_form(&mut self) -> Option<&mut ComposerForm> {
        self.composer.as_mut()
    }

    /// A key for the page. A text control types, a check box takes `Space`, the choice steps.
    pub(in crate::window) fn composer_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<MainWindow>,
    ) {
        let Some(form) = &mut self.composer else {
            return;
        };
        let control = form.current();
        let key = event.keystroke.key.as_str();
        match control.kind() {
            Kind::Check if key == "space" => form.toggle(control),
            Kind::Choice if matches!(key, "space" | "down" | "right" | "up" | "left") => {
                form.step();
            }
            Kind::Text => {
                if let Some(field) = form.texts.get_mut(&control) {
                    let _ = field.handle_key(event, cx) == FieldKey::Changed;
                }
            }
            _ => {}
        }
    }
}

impl MainWindow {
    /// The page `Composer`.
    pub(in crate::window) fn composer_page(
        &self,
        dialog: &SettingsDialog,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let mut page = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(div().text_size(px(15.0)).child("Composer"));
        let Some(form) = &dialog.composer else {
            return page
                .child(
                    div()
                        .text_color(muted)
                        .child("Open a project to set up Composer."),
                )
                .into_any_element();
        };
        let current = (dialog.focus == Focus::Page).then(|| form.current());
        // The paths of a project that runs Composer in a container are paths in it.
        let in_container = dialog.docker.has_container();
        let border = |active: bool| {
            color(if active {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            })
        };
        for control in CONTROLS {
            let active = current == Some(control);
            let label = control.label();
            let row = match control.kind() {
                Kind::Check => div()
                    .id(control.id())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(dialog) = &mut this.settings_dialog
                            && let Some(form) = &mut dialog.composer
                        {
                            form.focus(control);
                            form.toggle(control);
                            dialog.focus = Focus::Page;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .w(px(14.0))
                            .h(px(14.0))
                            .flex_none()
                            .rounded(px(3.0))
                            .border_1()
                            .border_color(border(active))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if form.checked(control) {
                                "\u{2713}"
                            } else {
                                ""
                            }),
                    )
                    .child(SharedString::from(label))
                    .into_any_element(),
                Kind::Text => div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(190.0))
                            .flex_none()
                            .text_color(muted)
                            .child(SharedString::from(label)),
                    )
                    .child(self.composer_input(control, form, active, cx))
                    .child(
                        self.settings_button(
                            control.browse_id(),
                            "...",
                            false,
                            form.path_in_use(control),
                        )
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, window, cx| {
                                this.browse_composer_path(control, window, cx);
                            },
                        )),
                    )
                    .into_any_element(),
                Kind::Choice => div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(190.0))
                            .flex_none()
                            .text_color(muted)
                            .child(SharedString::from(label)),
                    )
                    .child(
                        div()
                            .id(control.id())
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(border(active))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if let Some(dialog) = &mut this.settings_dialog
                                    && let Some(form) = &mut dialog.composer
                                {
                                    form.focus(control);
                                    form.step();
                                    dialog.focus = Focus::Page;
                                    cx.notify();
                                }
                            }))
                            .child(SharedString::from(format!(
                                "{} \u{25be}",
                                form.execution_label()
                            ))),
                    )
                    .into_any_element(),
                Kind::Button => div()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .id(control.id())
                            .px(px(10.0))
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(border(active))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.open_composer_json_from_settings(window, cx);
                            }))
                            .child(SharedString::from(label)),
                    )
                    .into_any_element(),
            };
            page = page.child(row);
        }
        if in_container {
            page = page.child(div().text_color(muted).child(
                "The project runs in a container: the paths of the program are paths inside it, which the ... buttons let you choose (the composer.json is a file of this system).",
            ));
        }
        page.child(div().text_color(muted).child(
            "Empty paths: composer.json of the project, composer.phar of the project or `composer` as the terminal finds it. Takes effect when Composer runs.",
        ))
        .into_any_element()
    }

    /// The button behind a path: the file chooser of the system; the file goes into the field.
    /// For a project in WSL the path of the program is the one in the distribution.
    fn browse_composer_path(
        &mut self,
        control: Control,
        window: &mut gpui_kit::gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_dialog.is_none() {
            return;
        }
        // A project in a container: the files of the container, not of this system.
        if self.open_remote_dialog(control, cx) {
            return;
        }
        let (current, project) = self
            .settings_dialog
            .as_ref()
            .map(|dialog| {
                let text = dialog
                    .composer
                    .as_ref()
                    .map(|form| form.text_of_field(control))
                    .unwrap_or_default();
                (text, dialog.project.clone())
            })
            .unwrap_or_default();
        let start = crate::file_dialog::start_folder(&current, project.as_deref());
        let chosen = crate::file_dialog::choose(window, cx, crate::file_dialog::Pick::File, start);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update(cx, |this, cx| {
                if let Some(path) = this.chosen_path(chosen, cx) {
                    this.set_composer_path(control, &path, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Puts a file of the chooser into a path field of the page. The `composer.json` stays a path
    /// of this system (PHPR reads it); a program is the path where it runs.
    pub(in crate::window) fn set_composer_path(
        &mut self,
        control: Control,
        chosen: &Path,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.settings_dialog else {
            return;
        };
        let text = if control == Control::ComposerJson {
            Ok(chosen.to_string_lossy().into_owned())
        } else {
            super::chosen_executable(chosen, dialog.project.as_deref())
        };
        dialog.focus = Focus::Page;
        match text {
            Ok(text) => {
                if let Some(form) = &mut dialog.composer {
                    form.set_text(control, &text);
                    form.focus(control);
                }
            }
            Err(message) => self.show_message(message, cx),
        }
        cx.notify();
    }

    /// `Open In Editor`: keeps what is set, closes the dialog and opens the `composer.json`.
    fn open_composer_json_from_settings(
        &mut self,
        window: &mut gpui_kit::gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self
            .settings_dialog
            .as_ref()
            .and_then(|dialog| dialog.composer.as_ref())
            .map(ComposerForm::manifest_path)
        else {
            return;
        };
        if !path.is_file() {
            self.show_message(format!("{} does not exist", path.display()), cx);
            return;
        }
        self.apply_settings();
        self.close_settings_dialog(window, cx);
        self.open_file(&path, window, cx);
    }

    fn composer_input(
        &self,
        control: Control,
        form: &ComposerForm,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(field) = form.field(control) else {
            return div().into_any_element();
        };
        let placeholder = match control {
            Control::ComposerJson => "empty: composer.json of the project",
            Control::Executable => "empty: composer",
            Control::Phar => "empty: composer.phar of the project",
            _ => "",
        };
        self.settings_input(
            control.id(),
            field,
            active,
            placeholder,
            cx,
            move |dialog| {
                if let Some(form) = &mut dialog.composer {
                    form.focus(control);
                }
                dialog.focus = Focus::Page;
            },
            move |dialog| {
                dialog
                    .composer
                    .as_mut()
                    .and_then(|form| form.field_mut(control))
            },
        )
    }
}
