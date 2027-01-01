//! `Settings` (`File | Settings...`, `Ctrl+Alt+S`): a tree of pages and the page of the chosen
//! entry. The values are changed in the dialog and written when `OK` or `Apply` is pressed.
//!
//! The paths of `git` and `php` are stored per project, with the distribution (or, for local
//! projects, all projects) behind it: see `phpr_project::ExecutablePaths`.

use std::path::{Path, PathBuf};

mod composer;
mod docker;
mod interpreters;
mod interpreters_ui;
mod quality;
#[cfg(test)]
pub(in crate::window) use composer::ComposerForm;
pub(in crate::window) use composer::Control as ComposerControl;
#[cfg(test)]
pub(in crate::window) use quality::{Control as QualityControl, Tool as QualityTool};

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_project::{ExecutablePaths, Location, PhpInterpreter, Source};
use phpr_vcs::Git;

use super::{MainWindow, color};
use crate::metrics;
use crate::session::Tool;
use crate::text_field::{FieldKey, TextField, pointer};

/// The key context of the window while the dialog is open (`Tab` moves between the controls).
pub(crate) const KEY_CONTEXT: &str = "SettingsDialog";

/// The pages of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    /// `Appearance & Behavior | System Settings`.
    System,
    /// `Version Control | Git`.
    Git,
    /// `PHP`.
    Php,
    /// `Composer`.
    Composer,
    /// `Quality Tools | PHPStan`.
    PhpStan,
    /// `Quality Tools | PHP_CodeSniffer`.
    PhpCs,
    /// `Quality Tools | PHP CS Fixer`.
    PhpCsFixer,
}

/// The pages in the order of the tree, with the group they stand under (none for a page at the
/// top) and what else finds them.
const PAGES: [(Page, Option<&str>, &str, &str); 7] = [
    (
        Page::System,
        Some("Appearance & Behavior"),
        "System Settings",
        "reopen projects on startup",
    ),
    (
        Page::Git,
        Some("Version Control"),
        "Git",
        "path to git executable",
    ),
    (
        Page::Php,
        None,
        "PHP",
        "cli interpreter php executable docker compose container image service remote",
    ),
    (
        Page::Composer,
        None,
        "Composer",
        "composer json packages vendor ignore platform reqs phar executable top panel libraries",
    ),
    (
        Page::PhpStan,
        Some("Quality Tools"),
        "PHPStan",
        "phpstan inspection level configuration file autoload memory limit run mode idle",
    ),
    (
        Page::PhpCs,
        Some("Quality Tools"),
        "PHP_CodeSniffer",
        "phpcs codesniffer sniff coding standard extensions warning run mode idle",
    ),
    (
        Page::PhpCsFixer,
        Some("Quality Tools"),
        "PHP CS Fixer",
        "php-cs-fixer fixer ruleset risky rules run mode idle",
    ),
];

/// For whom a path is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// The project that is open.
    Project,
    /// Its distribution, or all local projects.
    Everywhere,
}

/// What has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    /// The search of the tree.
    Search,
    /// The main control of the page: the path or the check box.
    Page,
}

/// The paths of one tool as they are being edited, for the two scopes.
struct Executable {
    in_project: TextField,
    everywhere: TextField,
    scope: Scope,
    /// The answer of `Test`; `Err` is what went wrong.
    result: Option<Result<String, String>>,
    testing: bool,
    /// Counts the tests, so that an answer to an older one is ignored.
    generation: u64,
}

impl Executable {
    fn new(in_project: &str, everywhere: &str, has_project: bool) -> Executable {
        Executable {
            in_project: TextField::with_text(in_project),
            everywhere: TextField::with_text(everywhere),
            scope: if has_project {
                Scope::Project
            } else {
                Scope::Everywhere
            },
            result: None,
            testing: false,
            generation: 0,
        }
    }

    /// The text of the field of the scope that is set.
    fn active_text(&self) -> String {
        self.field().text()
    }

    fn field(&self) -> &TextField {
        match self.scope {
            Scope::Project => &self.in_project,
            Scope::Everywhere => &self.everywhere,
        }
    }

    fn field_mut(&mut self) -> &mut TextField {
        match self.scope {
            Scope::Project => &mut self.in_project,
            Scope::Everywhere => &mut self.everywhere,
        }
    }
}

/// The open dialog.
pub(super) struct SettingsDialog {
    page: Page,
    search: TextField,
    focus: Focus,
    git: Executable,
    php: Executable,
    docker: docker::DockerPage,
    interp: interpreters::Interpreters,
    reopen: bool,
    /// The quality tools of the project; none without one.
    quality: Option<quality::QualityForm>,
    /// Composer of the project; none without one.
    composer: Option<composer::ComposerForm>,
    /// The project the pages are about; `None` on the Welcome screen.
    project: Option<PathBuf>,
}

impl SettingsDialog {
    fn executable(&mut self, tool: Tool) -> &mut Executable {
        match tool {
            Tool::Git => &mut self.git,
            Tool::Php => &mut self.php,
        }
    }

    fn tool(&self) -> Option<Tool> {
        match self.page {
            Page::Git => Some(Tool::Git),
            Page::Php => Some(Tool::Php),
            Page::System | Page::Composer | Page::PhpStan | Page::PhpCs | Page::PhpCsFixer => None,
        }
    }

    /// The paths of a tool with what is typed, for whatever the folder belongs to.
    fn paths_of(&self, tool: Tool, stored: ExecutablePaths) -> ExecutablePaths {
        let executable = match tool {
            Tool::Git => &self.git,
            Tool::Php => &self.php,
        };
        let (in_project, everywhere) = (executable.in_project.text(), executable.everywhere.text());
        let mut paths = stored;
        if let Some(project) = &self.project {
            let key = phpr_project::project_key(project);
            if in_project.trim().is_empty() {
                paths.projects.remove(&key);
            } else {
                paths.projects.insert(key, in_project);
            }
            if let Location::Wsl(wsl) = Location::of(project) {
                paths
                    .wsl
                    .retain(|distro, _| !distro.eq_ignore_ascii_case(wsl.distro()));
                if !everywhere.trim().is_empty() {
                    paths.wsl.insert(wsl.distro().to_owned(), everywhere);
                }
                return paths;
            }
        }
        paths.local = (!everywhere.trim().is_empty()).then_some(everywhere);
        paths
    }

    #[cfg(test)]
    pub(super) fn result(&self, tool: Tool) -> Option<Result<String, String>> {
        match tool {
            Tool::Git => self.git.result.clone(),
            Tool::Php => self.php.result.clone(),
        }
    }

    /// Types into the path of a tool and chooses its page, as a user does.
    #[cfg(test)]
    pub(super) fn type_path(&mut self, tool: Tool, scope_project: bool, text: &str) {
        self.page = match tool {
            Tool::Git => Page::Git,
            Tool::Php => Page::Php,
        };
        let executable = self.executable(tool);
        executable.scope = if scope_project {
            Scope::Project
        } else {
            Scope::Everywhere
        };
        *executable.field_mut() = TextField::with_text(text);
    }

    /// The text in the path field of a tool for the scope that is set.
    #[cfg(test)]
    pub(super) fn path_text(&self, tool: Tool) -> String {
        match tool {
            Tool::Git => self.git.field().text(),
            Tool::Php => self.php.field().text(),
        }
    }

    /// Whether the search of the tree has the keyboard, for tests.
    #[cfg(test)]
    pub(super) fn search_has_keyboard(&self) -> bool {
        self.focus == Focus::Search
    }

    /// What is typed in the search of the tree, for tests.
    #[cfg(test)]
    pub(super) fn search_text(&self) -> String {
        self.search.text()
    }

    #[cfg(test)]
    pub(super) fn set_reopen(&mut self, reopen: bool) {
        self.reopen = reopen;
    }
}

/// The text for the path field from the file the chooser returned: for a project in a WSL
/// distribution the Linux path of a file in it, else the path as it is.
///
/// # Errors
/// The message for a file that a project in WSL cannot use: one outside its distribution.
pub(super) fn chosen_executable(chosen: &Path, project: Option<&Path>) -> Result<String, String> {
    if let Some(Location::Wsl(wsl)) = project.map(Location::of) {
        return wsl.to_linux(chosen).ok_or_else(|| {
            format!(
                "Choose a file inside the WSL distribution {}: a program of Windows cannot run there",
                wsl.distro()
            )
        });
    }
    Ok(chosen.to_string_lossy().into_owned())
}

/// What a tool is called in the texts.
fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Git => "git",
        Tool::Php => "php",
    }
}

/// Where the program of `directory` comes from, in words.
fn effect_text(tool: Tool, paths: &ExecutablePaths, directory: Option<&Path>) -> String {
    let name = tool_name(tool);
    let Some(directory) = directory else {
        return match &paths.local {
            Some(path) if !path.trim().is_empty() => {
                format!("In effect for local projects: the path for all of them (`{path}`)")
            }
            _ => format!("In effect for local projects: `{name}` from the PATH"),
        };
    };
    let chosen = paths.choose(directory);
    match (chosen.source, Location::of(directory)) {
        (Source::Project, _) => "In effect: the path set for this project".to_owned(),
        (Source::Distribution, Location::Wsl(wsl)) => format!(
            "In effect: the path set for all projects in the WSL distribution {}",
            wsl.distro()
        ),
        (Source::General, _) => "In effect: the path set for all local projects".to_owned(),
        (_, Location::Wsl(wsl)) => format!(
            "In effect: `{name}` as the login shell of {} finds it",
            wsl.distro()
        ),
        _ => format!("In effect: `{name}` from the PATH"),
    }
}

/// How long `Test` waits for `git`: it answers at once; a program that opens a window instead
/// (the launcher of Git Bash) never does.
const GIT_TEST_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// The programs of a Git installation that look like `git` but open a terminal window.
const GIT_LAUNCHERS: [&str; 3] = ["git-bash.exe", "git-cmd.exe", "bash.exe"];

/// Why a program cannot be the `git` of PHPR when its name says it is a launcher of a terminal.
fn launcher_message(program: &str) -> Option<String> {
    let name = program
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(program)
        .to_ascii_lowercase();
    GIT_LAUNCHERS.contains(&name.as_str()).then(|| {
        format!(
            "`{name}` opens a terminal window and is not git: choose `git.exe` in the folder `cmd` or `bin` of the Git installation"
        )
    })
}

/// The result of `f`, or `None` if it takes longer than `limit`. `f` goes on in its thread.
fn within<T: Send + 'static>(
    limit: std::time::Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // The receiver is gone after the limit.
        let _ = sender.send(f());
    });
    receiver.recv_timeout(limit).ok()
}

/// What `Test` found.
fn test_tool(tool: Tool, paths: &ExecutablePaths, directory: &Path) -> Result<String, String> {
    match tool {
        Tool::Git => {
            if let Some(program) = paths.choose(directory).program
                && let Some(message) = launcher_message(&program)
            {
                return Err(message);
            }
            let (paths, directory) = (paths.clone(), directory.to_owned());
            within(GIT_TEST_LIMIT, move || {
                let git = Git::for_directory(&directory, &paths, std::slice::from_ref(&directory))
                    .map_err(|err| err.to_string())?;
                let version = git.version().map_err(|err| err.to_string())?;
                Ok(format!("git {version}"))
            })
            .unwrap_or_else(|| {
                Err(format!(
                    "git did not answer within {} seconds: is it a program that opens a window?",
                    GIT_TEST_LIMIT.as_secs()
                ))
            })
        }
        Tool::Php => {
            let info = PhpInterpreter::for_directory(directory, paths)
                .detect()
                .map_err(|err| err.to_string())?;
            Ok(format!("PHP {} ({})", info.version, info.binary))
        }
    }
}

impl MainWindow {
    /// `File | Settings...`: opens the dialog.
    pub(super) fn open_settings_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_dialog.is_some() {
            return;
        }
        let project = self.project_view.read(cx).project_root();
        let values = |tool| self.session.executable_values(tool, project.as_deref());
        let (git, php) = (values(Tool::Git), values(Tool::Php));
        let has_project = project.is_some();
        self.popup = None;
        self.find_dialog = None;
        let key = project.as_deref().map(phpr_project::project_key);
        let target = key
            .as_deref()
            .and_then(|key| self.session.docker_target(key));
        let mut all = self.session.php_interpreters();
        let mut chosen = key
            .as_deref()
            .and_then(|key| self.session.chosen_interpreter(key));
        // A container that was saved before there were named interpreters becomes one that only
        // this project sees (#467).
        if chosen.is_none()
            && let (Some(key), Some(target)) = (&key, &target)
        {
            let name = format!("{}: {}", interpreters::kind_title(target.kind), target.name);
            if !all.iter().any(|entry| entry.name == name) {
                all.push(phpr_settings::PhpInterpreterEntry {
                    name: name.clone(),
                    project: Some(key.clone()),
                    kind: phpr_settings::PhpInterpreterKind::Docker {
                        kind: interpreters::saved_kind(target.kind),
                        name: target.name.clone(),
                        options: docker::options_of(target),
                    },
                });
            }
            chosen = Some(name);
        }
        let chosen_is_local = chosen.as_ref().is_some_and(|name| {
            all.iter().any(|entry| {
                &entry.name == name
                    && matches!(entry.kind, phpr_settings::PhpInterpreterKind::Local { .. })
            })
        });
        let default_path = if chosen_is_local {
            String::new()
        } else {
            php.0.clone()
        };
        self.settings_dialog = Some(SettingsDialog {
            page: Page::System,
            search: TextField::new(),
            focus: Focus::Page,
            git: Executable::new(&git.0, &git.1, has_project),
            php: Executable::new(&php.0, &php.1, has_project),
            docker: docker::DockerPage::new(target.as_ref()),
            interp: interpreters::Interpreters::new(all, key, chosen, default_path),
            reopen: self.session.reopen_last_project(),
            quality: project.as_deref().map(|project| {
                quality::QualityForm::new(
                    project,
                    self.session
                        .quality_tools(&phpr_project::project_key(project)),
                )
            }),
            composer: project.as_deref().map(|project| {
                composer::ComposerForm::new(
                    project,
                    self.session
                        .composer_settings(&phpr_project::project_key(project)),
                )
            }),
            project,
        });
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn close_settings_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_dialog = None;
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// `Apply`: writes what is in the dialog.
    pub(super) fn apply_settings(&mut self) {
        let Some(dialog) = &self.settings_dialog else {
            return;
        };
        let project = dialog.project.clone();
        let (git, php) = (
            (dialog.git.in_project.text(), dialog.git.everywhere.text()),
            (dialog.php.in_project.text(), dialog.php.everywhere.text()),
        );
        let reopen = dialog.reopen;
        let quality = dialog
            .quality
            .as_ref()
            .map(|form| form.result())
            .zip(project.as_deref().map(phpr_project::project_key));
        let composer = dialog
            .composer
            .as_ref()
            .map(|form| form.result())
            .zip(project.as_deref().map(phpr_project::project_key));
        let interpreters = dialog.interp.all.clone();
        let chosen = dialog.interp.chosen.clone();
        let docker = project
            .as_deref()
            .map(|project| (phpr_project::project_key(project), dialog.docker.target()));
        if let Some((key, target)) = docker {
            self.session.set_chosen_interpreter(key.clone(), chosen);
            self.session.set_docker_target(key, target);
        }
        self.session.set_php_interpreters(interpreters);
        self.session
            .set_executables(Tool::Git, project.as_deref(), &git.0, &git.1);
        self.session
            .set_executables(Tool::Php, project.as_deref(), &php.0, &php.1);
        self.session.set_reopen_last_project(reopen);
        if let Some((tools, key)) = quality {
            self.session.set_quality_tools(key, tools);
        }
        if let Some((settings, key)) = composer {
            self.session.set_composer_settings(key, settings);
        }
        self.session.save();
    }

    /// `OK`.
    pub(super) fn confirm_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_settings();
        self.close_settings_dialog(window, cx);
    }

    /// The button at the end of the path: the file chooser of the system; the file chosen goes
    /// into the field of the scope that is set.
    pub(super) fn browse_settings_tool(
        &mut self,
        tool: Tool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_dialog.is_none() {
            return;
        }
        let (current, project) = self
            .settings_dialog
            .as_mut()
            .map(|dialog| {
                let text = dialog.executable(tool).active_text();
                (text, dialog.project.clone())
            })
            .unwrap_or_default();
        let start = crate::file_dialog::start_folder(&current, project.as_deref());
        let chosen = crate::file_dialog::choose(window, cx, crate::file_dialog::Pick::File, start);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update(cx, |this, cx| {
                if let Some(path) = this.chosen_path(chosen, cx) {
                    this.set_chosen_path(tool, &path, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Puts a file of the chooser into the path field of a tool, or says why it cannot be used.
    pub(super) fn set_chosen_path(&mut self, tool: Tool, chosen: &Path, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.settings_dialog else {
            return;
        };
        let text = chosen_executable(chosen, dialog.project.as_deref());
        let executable = dialog.executable(tool);
        match text {
            Ok(text) => {
                // A launcher of a terminal is taken, as typed would be, and the reason is said.
                executable.result = (tool == Tool::Git)
                    .then(|| launcher_message(&text))
                    .flatten()
                    .map(Err);
                *executable.field_mut() = TextField::with_text(&text);
            }
            Err(message) => executable.result = Some(Err(message)),
        }
        dialog.focus = Focus::Page;
        cx.notify();
    }

    /// `Test`: tries the program that is set, with what is typed, off the UI thread.
    pub(super) fn test_settings_tool(
        &mut self,
        tool: Tool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stored = self.session.executables(tool);
        let Some(dialog) = &mut self.settings_dialog else {
            return;
        };
        let paths = dialog.paths_of(tool, stored);
        let directory = dialog.project.clone().unwrap_or_else(std::env::temp_dir);
        let executable = dialog.executable(tool);
        if executable.testing {
            return;
        }
        executable.testing = true;
        executable.result = None;
        executable.generation += 1;
        let generation = executable.generation;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { test_tool(tool, &paths, &directory) })
                .await;
            this.update(cx, |this, cx| {
                if let Some(dialog) = &mut this.settings_dialog {
                    let executable = dialog.executable(tool);
                    if executable.generation == generation {
                        executable.testing = false;
                        executable.result = Some(result);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn settings_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.settings_dialog else {
            return false;
        };
        // `CLI Interpreters` takes the keys while it is open.
        if dialog.interp.cli.is_some() {
            self.cli_key_down(event, cx);
            return true;
        }
        let modifiers = event.keystroke.modifiers;
        let altgr = event
            .keystroke
            .key_char
            .as_deref()
            .filter(|_| modifiers.control && modifiers.alt);
        match event.keystroke.key.as_str() {
            "escape" => self.close_settings_dialog(window, cx),
            "enter" if !event.is_held => self.confirm_settings(window, cx),
            "tab" => {
                let tool = quality::Tool::of_page(dialog.page);
                let stays = match (tool, dialog.quality.as_mut()) {
                    // Through the controls of the page, then back to the search.
                    (Some(tool), Some(form)) => form.next(tool),
                    _ if dialog.page == Page::Composer => {
                        dialog.composer.as_mut().is_some_and(|form| form.next())
                    }
                    _ => false,
                };
                dialog.focus = match dialog.focus {
                    Focus::Search => Focus::Page,
                    Focus::Page if stays => Focus::Page,
                    Focus::Page => Focus::Search,
                };
            }
            "space" if dialog.focus == Focus::Page && dialog.page == Page::System => {
                dialog.reopen = !dialog.reopen;
            }
            _ if dialog.focus == Focus::Search => {
                // The tree shows what matches; the page stays.
                match altgr {
                    Some(text) => dialog.search.insert(text),
                    None => dialog.search.handle_key(event, cx) == FieldKey::Changed,
                };
            }
            _ if dialog.page == Page::Composer => dialog.composer_key(event, cx),
            _ if quality::Tool::of_page(dialog.page).is_some() => {
                if let Some(tool) = quality::Tool::of_page(dialog.page) {
                    dialog.quality_key(tool, event, cx);
                }
            }
            // The folder in the container of the interpreter that the PHP page shows.
            _ if dialog.page == Page::Php
                && dialog.project.is_some()
                && dialog.docker.has_container() =>
            {
                let field = dialog.docker.workdir_field();
                let changed = match altgr {
                    Some(text) => field.insert(text),
                    None => field.handle_key(event, cx) == FieldKey::Changed,
                };
                if changed {
                    dialog.docker.typed();
                }
            }
            _ => {
                if let Some(tool) = dialog.tool() {
                    let field = dialog.executable(tool).field_mut();
                    let changed = match altgr {
                        Some(text) => field.insert(text),
                        None => field.handle_key(event, cx) == FieldKey::Changed,
                    };
                    if changed {
                        dialog.executable(tool).result = None;
                    }
                }
            }
        }
        cx.notify();
        true
    }

    /// A text field that takes the keyboard when it is clicked: `focus` says what that means for
    /// the dialog (which field has the keyboard).
    #[allow(
        clippy::too_many_arguments,
        reason = "the field, where it is, and what a click does"
    )]
    pub(super) fn settings_input(
        &self,
        id: &'static str,
        field: &TextField,
        active: bool,
        placeholder: &str,
        cx: &mut Context<Self>,
        focus: impl Fn(&mut SettingsDialog) + 'static,
        field_of: impl Fn(&mut SettingsDialog) -> Option<&mut TextField> + Clone + 'static,
    ) -> AnyElement {
        let input = div()
            .id(id)
            .flex()
            .flex_1()
            .min_w(px(0.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    if let Some(dialog) = &mut this.settings_dialog {
                        focus(dialog);
                        cx.notify();
                    }
                }),
            )
            .child(self.settings_field(field, active, placeholder));
        pointer(input, field, field.text(), cx, move |this| {
            this.settings_dialog.as_mut().and_then(&field_of)
        })
        .into_any_element()
    }

    /// A text field of the dialog: the text with a caret while it has the keyboard.
    pub(super) fn settings_field(
        &self,
        field: &TextField,
        active: bool,
        placeholder: &str,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let (before, selected, after) = field.split3();
        let selector = format!("settings-field-{placeholder}");
        let mut input = div()
            .debug_selector(move || selector)
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w(px(0.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(if active {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            }))
            .child(SharedString::from(before));
        if !selected.is_empty() {
            input = input.child(
                div()
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
                    .child(SharedString::from(selected)),
            );
        }
        if active {
            input = input.child(div().w(px(1.0)).h(px(15.0)).bg(color(ui.foreground)));
        }
        input = input.child(SharedString::from(after));
        if field.text().is_empty() {
            input = input.child(
                div()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(SharedString::from(placeholder.to_owned())),
            );
        }
        input.into_any_element()
    }

    /// A button.
    pub(super) fn settings_button(
        &self,
        id: &'static str,
        text: &'static str,
        primary: bool,
        enabled: bool,
    ) -> gpui_kit::gpui::Stateful<gpui_kit::gpui::Div> {
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let mut button = div()
            .id(id)
            .px(px(14.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .child(text);
        if !enabled {
            return button.text_color(color(ui.menu_disabled_foreground));
        }
        button = button.hover(move |style| style.bg(hover));
        if primary {
            button = button
                .bg(color(ui.selection_background))
                .text_color(color(ui.selection_foreground));
        }
        button
    }

    /// The page of `git` or `php`: the path for the chosen scope, what is in effect, `Test`.
    fn executable_page(
        &self,
        tool: Tool,
        dialog: &SettingsDialog,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let executable = match tool {
            Tool::Git => &dialog.git,
            Tool::Php => &dialog.php,
        };
        let (heading, title, hint) = match tool {
            Tool::Git => (
                "Git",
                "Path to Git executable:",
                "Takes effect when the project is opened again.",
            ),
            Tool::Php => (
                "PHP",
                "CLI Interpreter:",
                "Used to run PHP scripts (Run, Shift+F10).",
            ),
        };
        let mut page = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(div().text_size(px(15.0)).child(heading));
        // With a project the interpreter is chosen from the named ones (#467); one that runs in
        // Docker has its folder in the container here, a local one its path in `CLI Interpreters`.
        if tool == Tool::Php && dialog.project.is_some() {
            page = page.child(self.interpreter_selector(dialog, cx));
            if dialog.docker.has_container() {
                return page
                    .child(self.docker_details(dialog, cx))
                    .into_any_element();
            }
        }
        // For whom the path is set.
        if let Some(project) = &dialog.project {
            let everywhere = match Location::of(project) {
                Location::Wsl(wsl) => format!("All projects in {}", wsl.distro()),
                Location::Local => "All local projects".to_owned(),
            };
            let radio = |id: &'static str, label: String, scope: Scope| {
                let on = executable.scope == scope;
                div()
                    .id(id)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(dialog) = &mut this.settings_dialog
                            && let Some(tool) = dialog.tool()
                        {
                            let executable = dialog.executable(tool);
                            executable.scope = scope;
                            executable.result = None;
                            dialog.focus = Focus::Page;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .w(px(14.0))
                            .h(px(14.0))
                            .rounded(px(7.0))
                            .border_1()
                            .flex_none()
                            .border_color(color(if on {
                                ui.tab_selected_underline
                            } else {
                                ui.popup_border
                            }))
                            .flex()
                            .items_center()
                            .justify_center()
                            // The dot is a circle of its own, not a text glyph.
                            .children(on.then(|| {
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded(px(3.0))
                                    .bg(color(ui.tab_selected_underline))
                            })),
                    )
                    .child(SharedString::from(label))
            };
            page = page.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(16.0))
                    .child(div().text_color(muted).child("For:"))
                    .child(radio(
                        "scope-project",
                        "This project".to_owned(),
                        Scope::Project,
                    ))
                    .child(radio("scope-everywhere", everywhere, Scope::Everywhere)),
            );
        }
        let tested = match &executable.result {
            Some(Ok(text)) => Some((text.clone(), false)),
            Some(Err(text)) => Some((text.clone(), true)),
            None if executable.testing => Some((
                "Testing... (an environment that is loaded for the first time can take minutes)"
                    .to_owned(),
                false,
            )),
            None => None,
        };
        page = page.child(div().text_color(muted).child(title)).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(self.settings_input(
                    "settings-path",
                    executable.field(),
                    dialog.focus == Focus::Page,
                    &format!("empty: {} as it is found", tool_name(tool)),
                    cx,
                    |dialog| dialog.focus = Focus::Page,
                    move |dialog| Some(dialog.executable(tool).field_mut()),
                ))
                .child(
                    self.settings_button("settings-browse", "...", false, true)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.browse_settings_tool(tool, window, cx);
                        })),
                )
                .child(
                    self.settings_button("settings-test", "Test", false, !executable.testing)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.test_settings_tool(tool, window, cx);
                        })),
                ),
        );
        if let Some((text, failed)) = tested {
            page = page.child(
                div()
                    .text_color(if failed {
                        color(self.theme.editor.error)
                    } else {
                        color(ui.foreground)
                    })
                    .child(SharedString::from(text)),
            );
        }
        let paths = dialog.paths_of(tool, self.session.executables(tool));
        page.child(
            div()
                .text_color(muted)
                .child(SharedString::from(effect_text(
                    tool,
                    &paths,
                    dialog.project.as_deref(),
                ))),
        )
        .child(div().text_color(muted).child(hint))
        .into_any_element()
    }

    /// `System Settings`.
    fn system_page(&self, dialog: &SettingsDialog, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(div().text_size(px(15.0)).child("System Settings"))
            .child(
                div()
                    .id("settings-reopen")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(dialog) = &mut this.settings_dialog {
                            dialog.reopen = !dialog.reopen;
                            dialog.focus = Focus::Page;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .w(px(14.0))
                            .h(px(14.0))
                            .rounded(px(3.0))
                            .border_1()
                            .border_color(color(if dialog.focus == Focus::Page {
                                ui.tab_selected_underline
                            } else {
                                ui.popup_border
                            }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if dialog.reopen { "\u{2713}" } else { "" }),
                    )
                    .child("Reopen projects on startup"),
            )
            .child(
                div()
                    .text_color(muted)
                    .child("Takes effect at the next start."),
            )
            .into_any_element()
    }

    pub(super) fn settings_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.settings_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let muted = color(ui.menu_disabled_foreground);
        // The tree: the pages that match the search, under their groups.
        let typed = dialog.search.text().to_lowercase();
        let matches = |title: &str, group: Option<&str>, words: &str| {
            typed.is_empty()
                || [title, group.unwrap_or(""), words]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&typed))
        };
        let mut tree = div().flex().flex_col().gap(px(2.0));
        let mut last_group: Option<&str> = None;
        for (page, group, title, words) in PAGES {
            if !matches(title, group, words) {
                continue;
            }
            if let Some(group) = group
                && last_group != Some(group)
            {
                tree = tree.child(div().px(px(8.0)).py(px(3.0)).text_color(muted).child(group));
                last_group = Some(group);
            }
            let mut row = div()
                .id(SharedString::from(format!("settings-page-{title}")))
                .px(px(if group.is_some() { 22.0 } else { 8.0 }))
                .py(px(3.0))
                .rounded(px(4.0))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(dialog) = &mut this.settings_dialog {
                        dialog.page = page;
                        dialog.focus = Focus::Page;
                        cx.notify();
                    }
                }))
                .child(title);
            row = if dialog.page == page {
                row.bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
            } else {
                row.hover(move |style| style.bg(hover))
            };
            tree = tree.child(row);
        }
        let page = match dialog.page {
            Page::System => self.system_page(dialog, cx),
            Page::Git => self.executable_page(Tool::Git, dialog, cx),
            Page::Php => self.executable_page(Tool::Php, dialog, cx),
            Page::Composer => self.composer_page(dialog, cx),
            Page::PhpStan => self.quality_page(quality::Tool::PhpStan, dialog, cx),
            Page::PhpCs => self.quality_page(quality::Tool::PhpCs, dialog, cx),
            Page::PhpCsFixer => self.quality_page(quality::Tool::PhpCsFixer, dialog, cx),
        };
        let left = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .w(px(220.0))
            .flex_none()
            .p(px(10.0))
            .border_r_1()
            .border_color(color(ui.border))
            // In a row: the field grows to the width, not to the height of the column.
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .child(self.settings_input(
                        "settings-search",
                        &dialog.search,
                        dialog.focus == Focus::Search,
                        "Search",
                        cx,
                        |dialog| dialog.focus = Focus::Search,
                        |dialog| Some(&mut dialog.search),
                    )),
            )
            .child(tree);
        let buttons = div()
            .flex()
            .flex_row()
            .justify_end()
            .gap(px(8.0))
            .p(px(10.0))
            .border_t_1()
            .border_color(color(ui.border))
            .child(
                self.settings_button("settings-ok", "OK", true, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.confirm_settings(window, cx);
                    })),
            )
            .child(
                self.settings_button("settings-cancel", "Cancel", false, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.close_settings_dialog(window, cx);
                    })),
            )
            .child(
                self.settings_button("settings-apply", "Apply", false, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.apply_settings();
                        cx.notify();
                    })),
            );
        let panel = div()
            .id("settings-dialog")
            .flex()
            .flex_col()
            .w(px(800.0))
            .h(px(480.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(left)
                    .child(
                        div()
                            .id("settings-page")
                            .flex_1()
                            .min_w(px(0.0))
                            .min_h(px(0.0))
                            .p(px(16.0))
                            // A page that is higher than the dialog scrolls.
                            .overflow_y_scroll()
                            .child(page),
                    ),
            )
            .child(buttons);
        Some(
            div()
                .id("settings-backdrop")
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
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .children(self.cli_overlay(dialog, cx))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_launchers_of_a_terminal_are_not_git() {
        for program in [
            "git-bash.exe",
            "GIT-BASH.EXE",
            r"C:\Program Files\Git\git-bash.exe",
            "/c/Program Files/Git/git-cmd.exe",
        ] {
            let message = launcher_message(program).unwrap_or_default();
            assert!(message.contains("not git"), "{program}: {message}");
        }
        for program in [
            "git",
            r"C:\Program Files\Git\cmd\git.exe",
            "/usr/bin/git",
            "git-bash-wrapper",
        ] {
            assert_eq!(launcher_message(program), None, "{program}");
        }
    }

    #[test]
    fn a_program_that_does_not_answer_is_given_up_on() {
        use std::time::{Duration, Instant};
        assert_eq!(within(Duration::from_secs(5), || 7), Some(7));
        let started = Instant::now();
        let slow = within(Duration::from_millis(100), || {
            std::thread::sleep(Duration::from_secs(3));
        });
        assert_eq!(slow, None);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_chosen_file_is_taken_as_it_is_for_a_local_project() {
        let chosen = Path::new(r"C:\php\php.exe");
        assert_eq!(
            chosen_executable(chosen, Some(Path::new(r"C:\work\app"))).as_deref(),
            Ok(r"C:\php\php.exe")
        );
        assert_eq!(
            chosen_executable(chosen, None).as_deref(),
            Ok(r"C:\php\php.exe")
        );
    }

    #[test]
    fn a_chosen_file_of_the_distribution_becomes_its_linux_path() {
        let project = Path::new(r"\\wsl.localhost\Ubuntu\home\me\erp");
        let chosen = Path::new(r"\\wsl.localhost\Ubuntu\usr\bin\php");
        assert_eq!(
            chosen_executable(chosen, Some(project)).as_deref(),
            Ok("/usr/bin/php")
        );
        // A program of Windows, or of another distribution, cannot run in this one.
        for other in [
            Path::new(r"C:\php\php.exe"),
            Path::new(r"\\wsl.localhost\Debian\usr\bin\php"),
        ] {
            let message = chosen_executable(other, Some(project)).unwrap_err();
            assert!(message.contains("WSL distribution Ubuntu"), "{message}");
        }
    }

    #[test]
    fn what_is_in_effect_is_said_for_every_source() {
        let wsl = Path::new(r"\\wsl.localhost\Ubuntu\home\me\erp");
        let mut paths = ExecutablePaths::default();
        assert_eq!(
            effect_text(Tool::Php, &paths, Some(wsl)),
            "In effect: `php` as the login shell of Ubuntu finds it"
        );
        paths
            .wsl
            .insert("Ubuntu".to_owned(), "/usr/bin/php".to_owned());
        assert!(effect_text(Tool::Php, &paths, Some(wsl)).contains("WSL distribution Ubuntu"));
        paths
            .projects
            .insert(phpr_project::project_key(wsl), "/nix/php".to_owned());
        assert_eq!(
            effect_text(Tool::Php, &paths, Some(wsl)),
            "In effect: the path set for this project"
        );
        let local = std::env::temp_dir();
        assert_eq!(
            effect_text(Tool::Git, &ExecutablePaths::default(), Some(&local)),
            "In effect: `git` from the PATH"
        );
        paths.local = Some("C:\\git\\git.exe".to_owned());
        assert_eq!(
            effect_text(Tool::Git, &paths, Some(&local)),
            "In effect: the path set for all local projects"
        );
        assert!(effect_text(Tool::Git, &paths, None).contains("C:\\git\\git.exe"));
    }
}
