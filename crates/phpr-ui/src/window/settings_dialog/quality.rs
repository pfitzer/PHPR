//! The pages `Quality Tools | PHPStan` and `Quality Tools | PHP_CodeSniffer` of the Settings
//! dialog (`docs/parity/quality-tools.md`): the form with its controls, the keys, and the page.

use std::collections::BTreeMap;
use std::path::Path;

use gpui_kit::gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, px,
};
use phpr_settings::{PHPSTAN_MAX_LEVEL, QualityRun, QualityRunMode, QualityTools, WarningSeverity};

use super::{Focus, Page, SettingsDialog};
use crate::text_field::{FieldKey, TextField};
use crate::window::{MainWindow, color};

/// One control of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::window) enum Control {
    Inspection,
    Path,
    FullProjectRun,
    EditorMode,
    Level,
    ConfigurationFile,
    AutoloadFile,
    MemoryLimit,
    Extensions,
    ShowWarning,
    WarningAs,
    SniffName,
    StandardsPathCheck,
    StandardsPath,
    Standard,
    AllowRisky,
    Ruleset,
    RunMode,
    IdleThreshold,
    MinimumInterval,
}

/// What a control is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Check,
    Text,
    Number,
    Choice,
}

const PHPSTAN: [Control; 11] = [
    Control::Inspection,
    Control::Path,
    Control::FullProjectRun,
    Control::EditorMode,
    Control::Level,
    Control::ConfigurationFile,
    Control::AutoloadFile,
    Control::MemoryLimit,
    Control::RunMode,
    Control::IdleThreshold,
    Control::MinimumInterval,
];

const PHPCSFIXER: [Control; 6] = [
    Control::Inspection,
    Control::Path,
    Control::AllowRisky,
    Control::Ruleset,
    Control::RunMode,
    Control::IdleThreshold,
];

const PHPCS: [Control; 12] = [
    Control::Inspection,
    Control::Path,
    Control::Extensions,
    Control::ShowWarning,
    Control::WarningAs,
    Control::SniffName,
    Control::StandardsPathCheck,
    Control::StandardsPath,
    Control::Standard,
    Control::RunMode,
    Control::IdleThreshold,
    Control::MinimumInterval,
];

impl Control {
    fn kind(self) -> Kind {
        match self {
            Control::Inspection
            | Control::FullProjectRun
            | Control::EditorMode
            | Control::ShowWarning
            | Control::SniffName
            | Control::StandardsPathCheck
            | Control::AllowRisky => Kind::Check,
            Control::Level | Control::IdleThreshold | Control::MinimumInterval => Kind::Number,
            Control::WarningAs | Control::RunMode => Kind::Choice,
            _ => Kind::Text,
        }
    }

    fn label(self, tool: Tool) -> String {
        match self {
            Control::Inspection => format!("{} inspection:", tool.name()),
            Control::Path => format!("Path to {} executable:", tool.name()),
            Control::FullProjectRun => "Full project run (batch mode only)".to_owned(),
            Control::EditorMode => "Editor mode (requires PHPStan 1.12.27+ / 2.1.17+)".to_owned(),
            Control::Level => "Level:".to_owned(),
            Control::ConfigurationFile => "Configuration file:".to_owned(),
            Control::AutoloadFile => "Autoload file:".to_owned(),
            Control::MemoryLimit => "Memory limit:".to_owned(),
            Control::Extensions => "Check files with extensions:".to_owned(),
            Control::ShowWarning => "Show warning as:".to_owned(),
            Control::WarningAs => "Severity of warnings".to_owned(),
            Control::SniffName => "Show sniff name".to_owned(),
            Control::StandardsPathCheck => "Installed standards path:".to_owned(),
            Control::StandardsPath => "Installed standards path".to_owned(),
            Control::Standard => "Coding standard:".to_owned(),
            Control::AllowRisky => "Allow risky rules for built-in rulesets".to_owned(),
            Control::Ruleset => "Ruleset:".to_owned(),
            Control::RunMode => "Run mode".to_owned(),
            Control::IdleThreshold => "Idle threshold (ms):".to_owned(),
            Control::MinimumInterval => "Minimum interval (ms):".to_owned(),
        }
    }

    fn id(self) -> &'static str {
        match self {
            Control::Inspection => "quality-inspection",
            Control::Path => "quality-path",
            Control::FullProjectRun => "quality-full-run",
            Control::EditorMode => "quality-editor-mode",
            Control::Level => "quality-level",
            Control::ConfigurationFile => "quality-configuration",
            Control::AutoloadFile => "quality-autoload",
            Control::MemoryLimit => "quality-memory",
            Control::Extensions => "quality-extensions",
            Control::ShowWarning => "quality-show-warning",
            Control::WarningAs => "quality-warning-as",
            Control::SniffName => "quality-sniff-name",
            Control::StandardsPathCheck => "quality-standards-check",
            Control::StandardsPath => "quality-standards-path",
            Control::Standard => "quality-standard",
            Control::AllowRisky => "quality-risky",
            Control::Ruleset => "quality-ruleset",
            Control::RunMode => "quality-run-mode",
            Control::IdleThreshold => "quality-idle",
            Control::MinimumInterval => "quality-interval",
        }
    }
}

/// The tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::enum_variant_names, reason = "the names of the tools")]
pub(in crate::window) enum Tool {
    PhpStan,
    PhpCs,
    PhpCsFixer,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Tool::PhpStan => "PHPStan",
            Tool::PhpCs => "PHP_CodeSniffer",
            Tool::PhpCsFixer => "PHP CS Fixer",
        }
    }

    /// The program in `vendor/bin`.
    fn binary(self) -> &'static str {
        match self {
            Tool::PhpStan => "phpstan",
            Tool::PhpCs => "phpcs",
            Tool::PhpCsFixer => "php-cs-fixer",
        }
    }

    fn controls(self) -> &'static [Control] {
        match self {
            Tool::PhpStan => &PHPSTAN,
            Tool::PhpCs => &PHPCS,
            Tool::PhpCsFixer => &PHPCSFIXER,
        }
    }

    pub(super) fn of_page(page: Page) -> Option<Tool> {
        match page {
            Page::PhpStan => Some(Tool::PhpStan),
            Page::PhpCs => Some(Tool::PhpCs),
            Page::PhpCsFixer => Some(Tool::PhpCsFixer),
            _ => None,
        }
    }
}

/// The settings of the quality tools as they are being edited.
pub(in crate::window) struct QualityForm {
    tools: QualityTools,
    texts: BTreeMap<(u8, Control), TextField>,
    /// The control with the keyboard, per tool.
    focused: [usize; 3],
    /// Whether `vendor/bin/<tool>` exists, per tool.
    found: [bool; 3],
    project: std::path::PathBuf,
}

fn slot(tool: Tool) -> usize {
    match tool {
        Tool::PhpStan => 0,
        Tool::PhpCs => 1,
        Tool::PhpCsFixer => 2,
    }
}

fn vendor_binary(project: &Path, tool: Tool) -> bool {
    let bin = project.join("vendor").join("bin");
    let name = tool.binary();
    bin.join(name).exists() || bin.join(format!("{name}.bat")).exists()
}

impl QualityForm {
    /// The form for the saved settings of `project`.
    pub(in crate::window) fn new(project: &Path, tools: QualityTools) -> QualityForm {
        let mut form = QualityForm {
            tools,
            texts: BTreeMap::new(),
            focused: [0; 3],
            found: [
                vendor_binary(project, Tool::PhpStan),
                vendor_binary(project, Tool::PhpCs),
                vendor_binary(project, Tool::PhpCsFixer),
            ],
            project: project.to_owned(),
        };
        for tool in [Tool::PhpStan, Tool::PhpCs, Tool::PhpCsFixer] {
            for &control in tool.controls() {
                if matches!(control.kind(), Kind::Text | Kind::Number) {
                    let text = form.text_of(tool, control);
                    form.texts
                        .insert((slot(tool) as u8, control), TextField::with_text(&text));
                }
            }
        }
        form
    }

    fn run(&self, tool: Tool) -> &QualityRun {
        match tool {
            Tool::PhpStan => &self.tools.phpstan.run,
            Tool::PhpCs => &self.tools.phpcs.run,
            Tool::PhpCsFixer => &self.tools.php_cs_fixer.run,
        }
    }

    fn run_mut(&mut self, tool: Tool) -> &mut QualityRun {
        match tool {
            Tool::PhpStan => &mut self.tools.phpstan.run,
            Tool::PhpCs => &mut self.tools.phpcs.run,
            Tool::PhpCsFixer => &mut self.tools.php_cs_fixer.run,
        }
    }

    /// The text a control starts with.
    fn text_of(&self, tool: Tool, control: Control) -> String {
        let (stan, cs) = (&self.tools.phpstan, &self.tools.phpcs);
        let fixer = &self.tools.php_cs_fixer;
        match (tool, control) {
            (Tool::PhpStan, Control::Path) => stan.path.clone(),
            (Tool::PhpCs, Control::Path) => cs.path.clone(),
            (Tool::PhpCsFixer, Control::Path) => fixer.path.clone(),
            (_, Control::Ruleset) => fixer.ruleset.clone(),
            (_, Control::Level) => stan.level.to_string(),
            (_, Control::ConfigurationFile) => stan.configuration_file.clone(),
            (_, Control::AutoloadFile) => stan.autoload_file.clone(),
            (_, Control::MemoryLimit) => stan.memory_limit.clone(),
            (_, Control::Extensions) => cs.extensions.clone(),
            (_, Control::StandardsPath) => cs.installed_standards_path.clone().unwrap_or_default(),
            (_, Control::Standard) => cs.standard.clone(),
            (tool, Control::IdleThreshold) => self.run(tool).idle_threshold_ms.to_string(),
            (tool, Control::MinimumInterval) => self.run(tool).minimum_interval_ms.to_string(),
            _ => String::new(),
        }
    }

    /// Whether a check box is on.
    fn checked(&self, tool: Tool, control: Control) -> bool {
        let (stan, cs) = (&self.tools.phpstan, &self.tools.phpcs);
        let fixer = &self.tools.php_cs_fixer;
        match (tool, control) {
            (Tool::PhpStan, Control::Inspection) => stan.inspection,
            (Tool::PhpCs, Control::Inspection) => cs.inspection,
            (Tool::PhpCsFixer, Control::Inspection) => fixer.inspection,
            (_, Control::AllowRisky) => fixer.allow_risky,
            (_, Control::FullProjectRun) => stan.full_project_run,
            (_, Control::EditorMode) => stan.editor_mode,
            (_, Control::ShowWarning) => cs.show_warning_as.is_some(),
            (_, Control::SniffName) => cs.show_sniff_name,
            (_, Control::StandardsPathCheck) => cs.installed_standards_path.is_some(),
            _ => false,
        }
    }

    fn toggle(&mut self, tool: Tool, control: Control) {
        let (stan, cs) = (&mut self.tools.phpstan, &mut self.tools.phpcs);
        let fixer = &mut self.tools.php_cs_fixer;
        match (tool, control) {
            (Tool::PhpStan, Control::Inspection) => stan.inspection = !stan.inspection,
            (Tool::PhpCs, Control::Inspection) => cs.inspection = !cs.inspection,
            (Tool::PhpCsFixer, Control::Inspection) => fixer.inspection = !fixer.inspection,
            (_, Control::AllowRisky) => fixer.allow_risky = !fixer.allow_risky,
            (_, Control::FullProjectRun) => stan.full_project_run = !stan.full_project_run,
            (_, Control::EditorMode) => stan.editor_mode = !stan.editor_mode,
            (_, Control::ShowWarning) => {
                cs.show_warning_as = match cs.show_warning_as {
                    Some(_) => None,
                    None => Some(WarningSeverity::Warning),
                };
            }
            (_, Control::SniffName) => cs.show_sniff_name = !cs.show_sniff_name,
            (_, Control::StandardsPathCheck) => {
                cs.installed_standards_path = match cs.installed_standards_path {
                    Some(_) => None,
                    None => Some(String::new()),
                };
            }
            _ => {}
        }
    }

    /// The text shown by a drop-down.
    fn choice_label(&self, tool: Tool, control: Control) -> &'static str {
        match control {
            Control::RunMode => self.run(tool).mode.label(),
            Control::WarningAs => self.tools.phpcs.show_warning_as.unwrap_or_default().label(),
            _ => "",
        }
    }

    /// The next (or previous) choice of a drop-down.
    fn step(&mut self, tool: Tool, control: Control, forward: bool) {
        fn moved<T: Copy + PartialEq>(all: &[T], current: T, forward: bool) -> T {
            let at = all.iter().position(|item| *item == current).unwrap_or(0);
            let next = if forward {
                (at + 1) % all.len()
            } else {
                (at + all.len() - 1) % all.len()
            };
            all[next]
        }
        match control {
            Control::RunMode => {
                let mode = moved(&QualityRunMode::ALL, self.run(tool).mode, forward);
                self.run_mut(tool).mode = mode;
            }
            Control::WarningAs => {
                if let Some(current) = self.tools.phpcs.show_warning_as {
                    self.tools.phpcs.show_warning_as =
                        Some(moved(&WarningSeverity::ALL, current, forward));
                }
            }
            _ => {}
        }
    }

    fn field(&self, tool: Tool, control: Control) -> Option<&TextField> {
        self.texts.get(&(slot(tool) as u8, control))
    }

    fn field_mut(&mut self, tool: Tool, control: Control) -> Option<&mut TextField> {
        self.texts.get_mut(&(slot(tool) as u8, control))
    }

    /// The control with the keyboard.
    fn current(&self, tool: Tool) -> Control {
        tool.controls()[self.focused[slot(tool)].min(tool.controls().len() - 1)]
    }

    fn focus(&mut self, tool: Tool, control: Control) {
        if let Some(at) = tool.controls().iter().position(|c| *c == control) {
            self.focused[slot(tool)] = at;
        }
    }

    /// `Tab`: the next control; `false` at the last one (the keyboard goes back to the search).
    pub(in crate::window) fn next(&mut self, tool: Tool) -> bool {
        let at = &mut self.focused[slot(tool)];
        if *at + 1 < tool.controls().len() {
            *at += 1;
            true
        } else {
            *at = 0;
            false
        }
    }

    /// The settings with everything that is typed.
    pub(in crate::window) fn result(&self) -> QualityTools {
        let mut tools = self.tools.clone();
        let text = |tool, control| {
            self.field(tool, control)
                .map(TextField::text)
                .unwrap_or_default()
        };
        let number = |tool, control, default: u32| {
            text(tool, control).trim().parse::<u32>().unwrap_or(default)
        };
        let (stan, cs, fixer) = (Tool::PhpStan, Tool::PhpCs, Tool::PhpCsFixer);
        tools.phpstan.path = text(stan, Control::Path).trim().to_owned();
        tools.phpstan.level = u8::try_from(number(stan, Control::Level, 4))
            .unwrap_or(PHPSTAN_MAX_LEVEL)
            .min(PHPSTAN_MAX_LEVEL);
        tools.phpstan.configuration_file = text(stan, Control::ConfigurationFile).trim().to_owned();
        tools.phpstan.autoload_file = text(stan, Control::AutoloadFile).trim().to_owned();
        tools.phpstan.memory_limit = text(stan, Control::MemoryLimit).trim().to_owned();
        tools.phpstan.run.idle_threshold_ms = number(stan, Control::IdleThreshold, 1500);
        tools.phpstan.run.minimum_interval_ms = number(stan, Control::MinimumInterval, 5000);
        tools.phpcs.path = text(cs, Control::Path).trim().to_owned();
        tools.phpcs.extensions = text(cs, Control::Extensions).trim().to_owned();
        tools.phpcs.standard = text(cs, Control::Standard).trim().to_owned();
        if tools.phpcs.installed_standards_path.is_some() {
            tools.phpcs.installed_standards_path =
                Some(text(cs, Control::StandardsPath).trim().to_owned());
        }
        tools.phpcs.run.idle_threshold_ms = number(cs, Control::IdleThreshold, 1500);
        tools.phpcs.run.minimum_interval_ms = number(cs, Control::MinimumInterval, 5000);
        tools.php_cs_fixer.path = text(fixer, Control::Path).trim().to_owned();
        tools.php_cs_fixer.ruleset = text(fixer, Control::Ruleset).trim().to_owned();
        tools.php_cs_fixer.run.idle_threshold_ms = number(fixer, Control::IdleThreshold, 1500);
        tools.php_cs_fixer.run.minimum_interval_ms = number(fixer, Control::MinimumInterval, 5000);
        tools
    }

    /// The error line under the page: there is no program to run.
    fn problem(&self, tool: Tool) -> Option<String> {
        let typed = self
            .field(tool, Control::Path)
            .map(TextField::text)
            .unwrap_or_default();
        (typed.trim().is_empty() && !self.found[slot(tool)])
            .then(|| format!("{} path is empty for selected configuration", tool.name()))
    }

    /// Re-checks `vendor/bin` after the path changed (it only matters while the path is empty).
    fn recheck(&mut self, tool: Tool) {
        self.found[slot(tool)] = vendor_binary(&self.project, tool);
    }

    /// Types into a text control, for tests.
    #[cfg(test)]
    pub(in crate::window) fn type_into(&mut self, tool: Tool, control: Control, text: &str) {
        self.focus(tool, control);
        if let Some(field) = self.field_mut(tool, control) {
            *field = TextField::with_text(text);
        }
    }

    /// Toggles a check box, for tests.
    #[cfg(test)]
    pub(in crate::window) fn toggle_for_test(&mut self, tool: Tool, control: Control) {
        self.toggle(tool, control);
    }

    /// Puts the keyboard on a control, for tests.
    #[cfg(test)]
    pub(in crate::window) fn focus_for_test(&mut self, tool: Tool, control: Control) {
        self.focus(tool, control);
    }

    /// The error line, for tests.
    #[cfg(test)]
    pub(in crate::window) fn problem_for_test(&self, tool: Tool) -> Option<String> {
        self.problem(tool)
    }
}

impl SettingsDialog {
    /// Shows the page of a tool with the keyboard on its first control, for tests.
    #[cfg(test)]
    pub(in crate::window) fn show_quality_page(&mut self, tool: Tool) {
        self.page = match tool {
            Tool::PhpStan => Page::PhpStan,
            Tool::PhpCs => Page::PhpCs,
            Tool::PhpCsFixer => Page::PhpCsFixer,
        };
        self.focus = Focus::Page;
    }

    /// The form of the quality tools, for tests.
    #[cfg(test)]
    pub(in crate::window) fn quality_form(&mut self) -> Option<&mut QualityForm> {
        self.quality.as_mut()
    }

    /// A key for the page of a quality tool. Returns whether it was used.
    pub(in crate::window) fn quality_key(
        &mut self,
        tool: Tool,
        event: &KeyDownEvent,
        cx: &mut Context<MainWindow>,
    ) {
        let Some(form) = &mut self.quality else {
            return;
        };
        let control = form.current(tool);
        let key = event.keystroke.key.as_str();
        match control.kind() {
            Kind::Check if key == "space" => form.toggle(tool, control),
            Kind::Choice if matches!(key, "space" | "down" | "right") => {
                form.step(tool, control, true);
            }
            Kind::Choice if matches!(key, "up" | "left") => form.step(tool, control, false),
            Kind::Text | Kind::Number => {
                let numeric = control.kind() == Kind::Number;
                if let Some(field) = form.field_mut(tool, control) {
                    let changed = field.handle_key(event, cx) == FieldKey::Changed;
                    if changed && numeric {
                        let digits: String =
                            field.text().chars().filter(char::is_ascii_digit).collect();
                        if digits != field.text() {
                            *field = TextField::with_text(&digits);
                        }
                    }
                    if changed && control == Control::Path {
                        form.recheck(tool);
                    }
                }
            }
            _ => {}
        }
    }
}

impl MainWindow {
    /// The page of PHPStan or PHP_CodeSniffer.
    pub(in crate::window) fn quality_page(
        &self,
        tool: Tool,
        dialog: &SettingsDialog,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let mut page = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(div().text_size(px(15.0)).child(SharedString::from(format!(
                "Quality Tools | {}",
                tool.name()
            ))));
        let Some(form) = &dialog.quality else {
            return page
                .child(
                    div()
                        .text_color(muted)
                        .child("Open a project to set up its quality tools."),
                )
                .into_any_element();
        };
        let current = (dialog.focus == Focus::Page).then(|| form.current(tool));
        for &control in tool.controls() {
            let active = current == Some(control);
            let label = control.label(tool);
            let row = match control.kind() {
                Kind::Check => {
                    let on = form.checked(tool, control);
                    // The path field of PhpStorm's `Installed standards path` follows its box.
                    let mut row = div()
                        .id(control.id())
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(dialog) = &mut this.settings_dialog
                                && let Some(form) = &mut dialog.quality
                            {
                                form.focus(tool, control);
                                form.toggle(tool, control);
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
                                .border_color(color(if active {
                                    ui.tab_selected_underline
                                } else {
                                    ui.popup_border
                                }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if on { "\u{2713}" } else { "" }),
                        )
                        .child(SharedString::from(label));
                    if control == Control::StandardsPathCheck && on {
                        row = row.child(self.quality_input(tool, control, form, active, cx));
                    }
                    row.into_any_element()
                }
                Kind::Text | Kind::Number => div()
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
                    .child(self.quality_input(tool, control, form, active, cx))
                    .into_any_element(),
                Kind::Choice => {
                    if control == Control::WarningAs && !form.checked(tool, Control::ShowWarning) {
                        continue;
                    }
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().w(px(190.0)).flex_none().text_color(muted).child(
                            SharedString::from(if control == Control::RunMode {
                                label
                            } else {
                                String::new()
                            }),
                        ))
                        .child(
                            div()
                                .id(control.id())
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(color(if active {
                                    ui.tab_selected_underline
                                } else {
                                    ui.popup_border
                                }))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    if let Some(dialog) = &mut this.settings_dialog
                                        && let Some(form) = &mut dialog.quality
                                    {
                                        form.focus(tool, control);
                                        form.step(tool, control, true);
                                        dialog.focus = Focus::Page;
                                        cx.notify();
                                    }
                                }))
                                .child(SharedString::from(format!(
                                    "{} \u{25be}",
                                    form.choice_label(tool, control)
                                ))),
                        )
                        .into_any_element()
                }
            };
            page = page.child(row);
        }
        if let Some(problem) = form.problem(tool) {
            page = page.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem)),
            );
        }
        page.child(div().text_color(muted).child(
            "Without a path the program is vendor/bin of the project. Takes effect when the tool runs.",
        ))
        .into_any_element()
    }

    fn quality_input(
        &self,
        tool: Tool,
        control: Control,
        form: &QualityForm,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(field) = form.field(tool, control) else {
            return div().into_any_element();
        };
        let placeholder = if control == Control::Path {
            format!("empty: vendor/bin/{}", tool.binary())
        } else {
            String::new()
        };
        self.settings_input(
            control.id(),
            field,
            active,
            &placeholder,
            cx,
            move |dialog| {
                if let Some(form) = &mut dialog.quality {
                    form.focus(tool, control);
                }
                dialog.focus = Focus::Page;
            },
            move |dialog| {
                dialog
                    .quality
                    .as_mut()
                    .and_then(|form| form.field_mut(tool, control))
            },
        )
    }
}
