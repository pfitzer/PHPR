//! `Run | Edit Configurations...`: the run configurations of the project in a list with the fields
//! of the chosen one (`docs/parity/run.md`). Nothing is written until `OK` or `Apply`.

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_settings::{EnvironmentVariable, RunConfiguration, RunConfigurations, RunKind};

use super::MainWindow;
use super::running::{script_path, working_folder};
use crate::metrics;
use crate::text_field::{FieldKey, TextField};

const NAME: usize = 0;
const SCRIPT: usize = 1;
const ARGUMENTS: usize = 2;
const FOLDER: usize = 3;
const ENVIRONMENT: usize = 4;
/// `--filter` of a test configuration.
pub(super) const FILTER: usize = 5;
/// The configuration file of a test configuration.
pub(super) const CONFIG: usize = 6;
const FIELDS: usize = 7;

/// The children of the form before its first field: the heading and the row of the types.
const FIELDS_AFTER_HEADER: usize = 2;

/// The fields a configuration of this type shows, in the order of `Tab`.
fn visible_fields(kind: RunKind) -> &'static [usize] {
    match kind {
        RunKind::Script => &[NAME, SCRIPT, ARGUMENTS, FOLDER, ENVIRONMENT],
        RunKind::PhpUnit | RunKind::Pest => {
            &[NAME, SCRIPT, FILTER, CONFIG, ARGUMENTS, FOLDER, ENVIRONMENT]
        }
    }
}

/// What the type is called in the dialog.
fn kind_title(kind: RunKind) -> &'static str {
    match kind {
        RunKind::Script => "PHP Script",
        RunKind::PhpUnit => "PHPUnit",
        RunKind::Pest => "Pest",
    }
}

/// The open dialog.
pub(super) struct RunConfigDialog {
    /// The configurations as they are being edited.
    items: Vec<RunConfiguration>,
    /// The one that is shown in the fields.
    selected: Option<usize>,
    /// The one that `Run` starts, by position in `items`.
    chosen: Option<usize>,
    fields: [TextField; FIELDS],
    focus: usize,
    /// The scroll position of the form: a field that `Tab` reaches is brought into view.
    scroll: ScrollHandle,
    problem: Option<String>,
    project: PathBuf,
    key: String,
}

/// `NAME=value;OTHER=value` for the field of the environment.
pub(super) fn environment_text(variables: &[EnvironmentVariable]) -> String {
    variables
        .iter()
        .map(|variable| format!("{}={}", variable.name, variable.value))
        .collect::<Vec<_>>()
        .join(";")
}

/// The variables of the field of the environment.
///
/// # Errors
/// The entry that has no `=` or no name.
pub(super) fn parse_environment(text: &str) -> Result<Vec<EnvironmentVariable>, String> {
    let mut variables = Vec::new();
    for entry in text.split(';').map(str::trim).filter(|e| !e.is_empty()) {
        let Some((name, value)) = entry.split_once('=') else {
            return Err(format!("`{entry}` is not NAME=value"));
        };
        let name = name.trim();
        if name.is_empty() {
            return Err(format!("`{entry}` has no name"));
        }
        variables.push(EnvironmentVariable {
            name: name.to_owned(),
            value: value.to_owned(),
        });
    }
    Ok(variables)
}

/// A name that no configuration has: `base`, else `base 2`, `base 3`, ...
pub(super) fn unique_name(items: &[RunConfiguration], base: &str) -> String {
    let taken = |name: &str| items.iter().any(|item| item.name == name);
    if !taken(base) {
        return base.to_owned();
    }
    (2..)
        .map(|number| format!("{base} {number}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| base.to_owned())
}

/// What is wrong with the configurations: an empty or repeated name, a folder or a script that
/// does not exist.
///
/// # Errors
/// The first problem, in words.
pub(super) fn validate(items: &[RunConfiguration], project: &Path) -> Result<(), String> {
    for (index, item) in items.iter().enumerate() {
        let name = item.name.trim();
        if name.is_empty() {
            return Err("A configuration has no name".to_owned());
        }
        if items[..index].iter().any(|other| other.name.trim() == name) {
            return Err(format!("There are two configurations named `{name}`"));
        }
        let working = working_folder(item, project);
        if !working.is_dir() {
            return Err(format!(
                "`{name}`: the working directory {} does not exist",
                working.display()
            ));
        }
        if let Some(script) = script_path(item, &working) {
            let tests = item.kind != RunKind::Script;
            // A script is a file; the tests of a configuration may be a folder as well.
            if !(script.is_file() || tests && script.is_dir()) {
                return Err(format!(
                    "`{name}`: the {} {} does not exist",
                    if tests { "folder or file" } else { "file" },
                    script.display()
                ));
            }
        }
        let config = item.config_file.trim();
        if item.kind != RunKind::Script && !config.is_empty() {
            let file = if Path::new(config).is_absolute() {
                PathBuf::from(config)
            } else {
                working.join(config)
            };
            if !file.is_file() {
                return Err(format!(
                    "`{name}`: the configuration file {} does not exist",
                    file.display()
                ));
            }
        }
    }
    Ok(())
}

impl RunConfigDialog {
    fn new(configurations: RunConfigurations, project: PathBuf, key: String) -> RunConfigDialog {
        let chosen = configurations
            .selected
            .as_ref()
            .and_then(|name| {
                configurations
                    .configurations
                    .iter()
                    .position(|c| &c.name == name)
            })
            .or_else(|| (!configurations.configurations.is_empty()).then_some(0));
        let mut dialog = RunConfigDialog {
            items: configurations.configurations,
            selected: chosen,
            chosen,
            fields: std::array::from_fn(|_| TextField::new()),
            focus: NAME,
            scroll: ScrollHandle::new(),
            problem: None,
            project,
            key,
        };
        dialog.load();
        dialog
    }

    /// The configurations with the one that `Run` starts, as they are saved.
    fn result(&self) -> RunConfigurations {
        RunConfigurations {
            configurations: self.items.clone(),
            selected: self
                .chosen
                .and_then(|index| self.items.get(index))
                .map(|item| item.name.clone()),
        }
    }

    /// Shows the chosen configuration in the fields.
    fn load(&mut self) {
        let texts = match self.selected.and_then(|index| self.items.get(index)) {
            Some(item) => [
                item.name.clone(),
                item.script.clone(),
                item.arguments.clone(),
                item.working_directory.clone(),
                environment_text(&item.environment),
                item.filter.clone(),
                item.config_file.clone(),
            ],
            None => Default::default(),
        };
        self.fields = texts.map(|text| TextField::with_text(&text));
    }

    /// Takes the fields into the configuration that is shown.
    ///
    /// # Errors
    /// The problem of the environment field, which is then not taken.
    fn store(&mut self) -> Result<(), String> {
        let Some(item) = self.selected.and_then(|index| self.items.get_mut(index)) else {
            return Ok(());
        };
        let environment = parse_environment(&self.fields[ENVIRONMENT].text())?;
        item.name = self.fields[NAME].text().trim().to_owned();
        item.script = self.fields[SCRIPT].text().trim().to_owned();
        item.arguments = self.fields[ARGUMENTS].text().trim().to_owned();
        item.working_directory = self.fields[FOLDER].text().trim().to_owned();
        item.environment = environment;
        item.filter = self.fields[FILTER].text().trim().to_owned();
        item.config_file = self.fields[CONFIG].text().trim().to_owned();
        Ok(())
    }

    /// Chooses another configuration, keeping what was typed.
    pub(super) fn select(&mut self, index: usize) {
        match self.store() {
            Ok(()) => {
                self.problem = None;
                self.selected = Some(index);
                self.load();
            }
            Err(problem) => self.problem = Some(problem),
        }
    }

    /// The type of the configuration that is shown.
    fn kind(&self) -> RunKind {
        self.selected
            .and_then(|index| self.items.get(index))
            .map_or(RunKind::Script, |item| item.kind)
    }

    /// Changes the type of the configuration that is shown; what was typed stays.
    pub(super) fn set_kind(&mut self, kind: RunKind) {
        if let Err(problem) = self.store() {
            self.problem = Some(problem);
            return;
        }
        self.problem = None;
        if let Some(item) = self.selected.and_then(|index| self.items.get_mut(index)) {
            item.kind = kind;
        }
        if !visible_fields(kind).contains(&self.focus) {
            self.focus = NAME;
        }
    }

    pub(super) fn add(&mut self, copy: bool) {
        if let Err(problem) = self.store() {
            self.problem = Some(problem);
            return;
        }
        self.problem = None;
        let item = match (copy, self.selected.and_then(|index| self.items.get(index))) {
            (true, Some(item)) => RunConfiguration {
                name: unique_name(&self.items, &item.name),
                ..item.clone()
            },
            _ => RunConfiguration {
                name: unique_name(&self.items, "Unnamed"),
                ..RunConfiguration::default()
            },
        };
        self.items.push(item);
        self.selected = Some(self.items.len() - 1);
        self.load();
        self.focus = if copy { NAME } else { SCRIPT };
    }

    pub(super) fn remove(&mut self) {
        let Some(index) = self.selected else {
            return;
        };
        self.items.remove(index);
        self.chosen = match self.chosen {
            Some(chosen) if chosen == index => None,
            Some(chosen) if chosen > index => Some(chosen - 1),
            other => other,
        };
        self.problem = None;
        self.selected = (!self.items.is_empty()).then(|| index.min(self.items.len() - 1));
        self.load();
    }

    #[cfg(test)]
    pub(super) fn names(&self) -> Vec<String> {
        self.items.iter().map(|item| item.name.clone()).collect()
    }

    #[cfg(test)]
    pub(super) fn type_into(&mut self, field: usize, text: &str) {
        self.fields[field] = TextField::with_text(text);
        self.focus = field;
    }

    /// Whether the form is scrolled down from its top, for tests.
    #[cfg(test)]
    pub(super) fn is_scrolled(&self) -> bool {
        self.scroll.offset().y < px(0.0)
    }

    #[cfg(test)]
    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

impl MainWindow {
    /// `Run | Edit Configurations...`.
    pub(super) fn open_run_config_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.run_dialog.is_some() || self.popup.is_some() || self.find_dialog.is_some() {
            return;
        }
        let Some(project) = self.project_view.read(cx).project_root() else {
            self.show_message(
                "Open a project to edit its run configurations".to_owned(),
                cx,
            );
            return;
        };
        let key = project.to_string_lossy().into_owned();
        let configurations = self.session.run_configurations(&key);
        self.run_dialog = Some(RunConfigDialog::new(configurations, project, key));
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn close_run_config_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_dialog = None;
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// `Apply`: writes what is in the dialog if it is right. Returns whether it was.
    pub(super) fn apply_run_configurations(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(dialog) = &mut self.run_dialog else {
            return false;
        };
        if let Err(problem) = dialog.store() {
            dialog.problem = Some(problem);
            cx.notify();
            return false;
        }
        // What is shown when `OK` is pressed is what `Run` starts next.
        if dialog.selected.is_some() {
            dialog.chosen = dialog.selected;
        }
        if let Err(problem) = validate(&dialog.items, &dialog.project) {
            dialog.problem = Some(problem);
            cx.notify();
            return false;
        }
        dialog.problem = None;
        let (key, result) = (dialog.key.clone(), dialog.result());
        self.session.set_run_configurations(key, result);
        self.session.save();
        cx.notify();
        true
    }

    /// `OK`.
    pub(super) fn confirm_run_configurations(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.apply_run_configurations(cx) {
            self.close_run_config_dialog(window, cx);
        }
    }

    /// The `...` of a field: the file chooser of the system for the script, the folder chooser for
    /// the working directory.
    fn browse_run_field(&mut self, field: usize, window: &mut Window, cx: &mut Context<Self>) {
        let tests = self
            .run_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.kind() != RunKind::Script);
        // The working directory and the folder of the tests are folders; the rest are files.
        let folders = field == FOLDER || (tests && field == SCRIPT);
        let current = self
            .run_dialog
            .as_ref()
            .map(|dialog| dialog.fields[field].text())
            .unwrap_or_default();
        let start = crate::file_dialog::start_folder(
            &current,
            self.project_view.read(cx).project_root().as_deref(),
        );
        let pick = if folders {
            crate::file_dialog::Pick::Folder
        } else {
            crate::file_dialog::Pick::File
        };
        let chosen = crate::file_dialog::choose(window, cx, pick, start);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update(cx, |this, cx| {
                if let Some(path) = this.chosen_path(chosen, cx) {
                    this.set_chosen_run_path(field, &path, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Puts a file or folder of the chooser into its field: inside the project as a path relative
    /// to it, written with `/`.
    pub(super) fn set_chosen_run_path(
        &mut self,
        field: usize,
        path: &Path,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.run_dialog else {
            return;
        };
        let text = match path.strip_prefix(&dialog.project) {
            Ok(relative) if !relative.as_os_str().is_empty() => {
                relative.to_string_lossy().replace('\\', "/")
            }
            _ => path.to_string_lossy().into_owned(),
        };
        dialog.fields[field] = TextField::with_text(&text);
        dialog.focus = field;
        dialog.problem = None;
        cx.notify();
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn run_dialog_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.run_dialog else {
            return false;
        };
        let modifiers = event.keystroke.modifiers;
        let altgr = event
            .keystroke
            .key_char
            .as_deref()
            .filter(|_| modifiers.control && modifiers.alt);
        match event.keystroke.key.as_str() {
            "escape" => self.close_run_config_dialog(window, cx),
            "enter" if !event.is_held => self.confirm_run_configurations(window, cx),
            "tab" => {
                let order = visible_fields(dialog.kind());
                let at = order.iter().position(|&f| f == dialog.focus).unwrap_or(0);
                let next = if modifiers.shift {
                    (at + order.len() - 1) % order.len()
                } else {
                    (at + 1) % order.len()
                };
                dialog.focus = order[next];
                // The heading, the types and the name come first in the form.
                dialog.scroll.scroll_to_item(next + FIELDS_AFTER_HEADER);
            }
            _ if dialog.selected.is_some() => {
                let field = &mut dialog.fields[dialog.focus];
                let changed = match altgr {
                    Some(text) => field.insert(text),
                    None => field.handle_key(event, cx) == FieldKey::Changed,
                };
                if changed {
                    dialog.problem = None;
                }
            }
            _ => {}
        }
        cx.notify();
        true
    }

    /// The dialog on its backdrop.
    pub(super) fn run_dialog_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.run_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = crate::window::color(ui.hover_background);
        let muted = crate::window::color(ui.menu_disabled_foreground);
        // The list: one row per configuration; the one that `Run` starts has a play sign.
        let mut list = div().flex().flex_col().gap(px(2.0));
        for (index, item) in dialog.items.iter().enumerate() {
            let shown = if dialog.selected == Some(index) {
                dialog.fields[NAME].text()
            } else {
                item.name.clone()
            };
            let mark = if dialog.chosen == Some(index) {
                "\u{25B6} "
            } else {
                ""
            };
            let mut row = div()
                .id(SharedString::from(format!("run-config-{index}")))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(dialog) = &mut this.run_dialog {
                        dialog.select(index);
                        cx.notify();
                    }
                }))
                .child(SharedString::from(format!("{mark}{shown}")));
            row = if dialog.selected == Some(index) {
                row.bg(crate::window::color(ui.selection_background))
                    .text_color(crate::window::color(ui.selection_foreground))
            } else {
                row.hover(move |style| style.bg(hover))
            };
            list = list.child(row);
        }
        let tool = |id: &'static str, text: &'static str, enabled: bool| {
            self.settings_button(id, text, false, enabled)
        };
        let toolbar = div()
            .flex()
            .flex_row()
            .gap(px(6.0))
            .child(tool("run-config-add", "+", true).on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| {
                    if let Some(dialog) = &mut this.run_dialog {
                        dialog.add(false);
                        cx.notify();
                    }
                },
            )))
            .child(
                tool("run-config-remove", "\u{2212}", dialog.selected.is_some()).on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(dialog) = &mut this.run_dialog {
                            dialog.remove();
                            cx.notify();
                        }
                    }),
                ),
            )
            .child(
                tool("run-config-copy", "Copy", dialog.selected.is_some()).on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        if let Some(dialog) = &mut this.run_dialog {
                            dialog.add(true);
                            cx.notify();
                        }
                    },
                )),
            );
        let left = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .w(px(220.0))
            .flex_none()
            .p(px(10.0))
            .border_r_1()
            .border_color(crate::window::color(ui.border))
            .child(toolbar)
            .child(list);
        // The fields of the chosen configuration.
        let labelled = |index: usize, label: &'static str, hint: &'static str, browse: bool| {
            let field = self.settings_field(&dialog.fields[index], dialog.focus == index, hint);
            let mut row = div()
                .id(SharedString::from(format!("run-field-{index}")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(dialog) = &mut this.run_dialog {
                        dialog.focus = index;
                        cx.notify();
                    }
                }))
                .child(field);
            if browse {
                row = row.child(
                    self.settings_button("run-browse", "...", false, true)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.browse_run_field(index, window, cx);
                        })),
                );
            }
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(div().text_color(muted).child(label))
                .child(row)
        };
        let kind = dialog.kind();
        let tests = kind != RunKind::Script;
        let types = {
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(div().text_color(muted).child("Type:"));
            for choice in [RunKind::Script, RunKind::PhpUnit, RunKind::Pest] {
                let mut chip = div()
                    .id(SharedString::from(format!(
                        "run-kind-{}",
                        kind_title(choice)
                    )))
                    .px(px(10.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(crate::window::color(ui.popup_border))
                    .child(kind_title(choice));
                chip = if kind == choice {
                    chip.bg(crate::window::color(ui.selection_background))
                        .text_color(crate::window::color(ui.selection_foreground))
                } else {
                    chip.hover(move |style| style.bg(hover))
                };
                row = row.child(
                    chip.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(dialog) = &mut this.run_dialog {
                            dialog.set_kind(choice);
                            cx.notify();
                        }
                    })),
                );
            }
            row
        };
        let form = if dialog.selected.is_some() {
            let mut form = div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(div().text_size(px(15.0)).child(kind_title(kind)))
                .child(types)
                .child(labelled(NAME, "Name:", "name of the configuration", false));
            form = if tests {
                form.child(labelled(
                    SCRIPT,
                    "Directory or file:",
                    "empty: all tests",
                    true,
                ))
                .child(labelled(
                    FILTER,
                    "Filter (--filter):",
                    "a name or /regular expression/",
                    false,
                ))
                .child(labelled(
                    CONFIG,
                    "Configuration file:",
                    "empty: phpunit.xml as the runner finds it",
                    true,
                ))
                .child(labelled(
                    ARGUMENTS,
                    "Test runner options:",
                    "separated by spaces",
                    false,
                ))
            } else {
                form.child(labelled(
                    SCRIPT,
                    "File:",
                    "the script, empty for the arguments alone",
                    true,
                ))
                .child(labelled(
                    ARGUMENTS,
                    "Arguments:",
                    "separated by spaces",
                    false,
                ))
            };
            form.child(labelled(
                FOLDER,
                "Working directory:",
                "empty: the project folder",
                true,
            ))
            .child(labelled(
                ENVIRONMENT,
                "Environment variables:",
                "NAME=value;OTHER=value",
                false,
            ))
        } else {
            div()
                .text_color(muted)
                .child("No configurations: add one with +, or run a file with Ctrl+Shift+F10")
        };
        let problem = dialog.problem.clone().map(|text| {
            div()
                .text_color(crate::window::color(self.theme.editor.error))
                .child(SharedString::from(text))
        });
        let buttons = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .p(px(10.0))
            .border_t_1()
            .border_color(crate::window::color(ui.border))
            .child(
                self.settings_button("run-config-ok", "OK", true, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.confirm_run_configurations(window, cx);
                    })),
            )
            .child(
                self.settings_button("run-config-cancel", "Cancel", false, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.close_run_config_dialog(window, cx);
                    })),
            )
            .child(
                self.settings_button("run-config-apply", "Apply", false, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.apply_run_configurations(cx);
                    })),
            );
        let panel = div()
            .id("run-config-dialog")
            .flex()
            .flex_col()
            .w(px(800.0))
            .h(px(520.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(crate::window::color(ui.popup_border))
            .bg(crate::window::color(ui.popup_background))
            .text_color(crate::window::color(ui.foreground))
            .child(
                div()
                    .px(px(16.0))
                    .pt(px(10.0))
                    .child("Run/Debug Configurations"),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(left)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .flex_1()
                            .min_w(px(0.0))
                            .min_h(px(0.0))
                            .p(px(16.0))
                            // The form scrolls when it is higher than the dialog (a test
                            // configuration has seven fields); a problem stays in sight below it.
                            .child(
                                form.id("run-config-form")
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .overflow_y_scroll()
                                    .track_scroll(&dialog.scroll),
                            )
                            .children(problem),
                    ),
            )
            .child(buttons);
        Some(
            div()
                .id("run-config-backdrop")
                .absolute()
                .top(px(metrics::MENU_BAR_HEIGHT))
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(40.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variable(name: &str, value: &str) -> EnvironmentVariable {
        EnvironmentVariable {
            name: name.to_owned(),
            value: value.to_owned(),
        }
    }

    #[test]
    fn the_environment_goes_through_its_field_and_back() {
        let variables = vec![variable("APP_ENV", "dev"), variable("EMPTY", "")];
        let text = environment_text(&variables);
        assert_eq!(text, "APP_ENV=dev;EMPTY=");
        assert_eq!(parse_environment(&text), Ok(variables));
        assert_eq!(
            parse_environment(" A = 1 ; ;B=x=y "),
            Ok(vec![variable("A", " 1"), variable("B", "x=y")])
        );
        assert_eq!(parse_environment(""), Ok(Vec::new()));
        assert!(parse_environment("NOVALUE").is_err());
        assert!(parse_environment("=x").is_err());
    }

    #[test]
    fn a_new_name_is_one_that_is_free() {
        let named = |name: &str| RunConfiguration {
            name: name.to_owned(),
            ..RunConfiguration::default()
        };
        let items = [named("a.php"), named("a.php 2")];
        assert_eq!(unique_name(&items, "b.php"), "b.php");
        assert_eq!(unique_name(&items, "a.php"), "a.php 3");
        assert_eq!(unique_name(&[], "Unnamed"), "Unnamed");
    }

    #[test]
    fn the_configurations_are_checked_before_they_are_kept() {
        let project = std::env::temp_dir().join(format!("phpr-run-dialog-{}", std::process::id()));
        std::fs::create_dir_all(&project).unwrap_or_default();
        std::fs::write(project.join("a.php"), "<?php").unwrap_or_default();
        let config = |name: &str, script: &str, folder: &str| RunConfiguration {
            name: name.to_owned(),
            script: script.to_owned(),
            working_directory: folder.to_owned(),
            ..RunConfiguration::default()
        };
        assert_eq!(validate(&[config("a", "a.php", "")], &project), Ok(()));
        assert_eq!(
            validate(&[config("", "a.php", "")], &project).unwrap_err(),
            "A configuration has no name"
        );
        let twice = validate(&[config("a", "a.php", ""), config("a", "", "")], &project);
        assert!(twice.unwrap_err().contains("two configurations"));
        assert!(
            validate(&[config("a", "missing.php", "")], &project)
                .unwrap_err()
                .contains("does not exist")
        );
        assert!(
            validate(&[config("a", "", "no-folder")], &project)
                .unwrap_err()
                .contains("working directory")
        );
        std::fs::remove_dir_all(&project).unwrap_or_default();
    }
}
