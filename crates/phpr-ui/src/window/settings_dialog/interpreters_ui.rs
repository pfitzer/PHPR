//! The window side of the named PHP interpreters (#467): choosing one on the `PHP` page, the
//! dialog `CLI Interpreters` and, on top of it, `Configure Remote PHP Interpreter`.

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    div, px,
};
use phpr_project::{Docker, DockerKind};
use phpr_settings::{Lifecycle, PhpInterpreterEntry, PhpInterpreterKind};

use super::interpreters::{
    Cli, CliField, Remote, RemoteField, join_environment, join_files, kind_noun, kind_title,
    lifecycle_title, project_kind,
};
use super::{Focus, MainWindow, Scope, SettingsDialog, color};
use crate::text_field::{FieldKey, TextField};

impl SettingsDialog {
    /// Uses the interpreter called `name` (`None`: `Project Default`): the container or the path
    /// that the page edits is the one of the interpreter.
    pub(in crate::window) fn choose_interpreter(&mut self, name: Option<String>) {
        let was_local = matches!(
            self.interp.chosen_entry().map(|entry| &entry.kind),
            Some(PhpInterpreterKind::Local { .. })
        );
        let entry = name
            .and_then(|name| self.interp.index_of(&name))
            .map(|index| self.interp.all[index].clone());
        self.interp.chosen = entry.as_ref().map(|entry| entry.name.clone());
        match entry.map(|entry| entry.kind) {
            Some(PhpInterpreterKind::Docker {
                kind,
                name,
                options,
            }) => {
                self.docker
                    .use_container(Some((project_kind(kind), name, options)));
            }
            Some(PhpInterpreterKind::Local { path }) => {
                self.docker.use_container(None);
                self.php.in_project = TextField::with_text(&path);
                self.php.scope = Scope::Project;
                self.php.result = None;
            }
            None => {
                self.docker.use_container(None);
                if was_local {
                    self.php.in_project = TextField::with_text(&self.interp.default_path);
                    self.php.result = None;
                }
            }
        }
    }

    /// Takes the name and the path typed in `CLI Interpreters` into the selected interpreter.
    fn commit_cli(&mut self) {
        let Some(cli) = &self.interp.cli else {
            return;
        };
        let (Some(index), name, path) = (cli.selected, cli.name.text(), cli.path.text()) else {
            return;
        };
        self.interp.rename(index, &name);
        if let Some(PhpInterpreterEntry {
            kind: PhpInterpreterKind::Local { path: saved },
            ..
        }) = self.interp.all.get_mut(index)
        {
            *saved = path.trim().to_owned();
        }
    }

    /// Selects an interpreter in `CLI Interpreters`.
    fn select_in_cli(&mut self, index: Option<usize>) {
        self.commit_cli();
        if let Some(mut cli) = self.interp.cli.take() {
            cli.select(&self.interp, index);
            self.interp.cli = Some(cli);
        }
    }

    #[cfg(test)]
    pub(in crate::window) fn chosen_interpreter(&self) -> Option<String> {
        self.interp.chosen.clone()
    }

    #[cfg(test)]
    pub(in crate::window) fn interpreter_names(&self) -> Vec<String> {
        self.interp
            .visible()
            .into_iter()
            .map(|index| self.interp.all[index].name.clone())
            .collect()
    }

    /// Types the name in `Configure Remote PHP Interpreter` and uses a stand-in for `docker`.
    #[cfg(test)]
    pub(in crate::window) fn type_remote(&mut self, name: &str, program: &str) {
        if let Some(remote) = self.interp.cli.as_mut().and_then(|cli| cli.remote.as_mut()) {
            remote.name = TextField::with_text(name);
            remote.program = Some(program.to_owned());
        }
    }

    /// Types the options in `Configure Remote PHP Interpreter`, for tests.
    #[cfg(test)]
    pub(in crate::window) fn type_remote_options(&mut self, files: &str, env: &str, php: &str) {
        if let Some(remote) = self.interp.cli.as_mut().and_then(|cli| cli.remote.as_mut()) {
            remote.config_files = TextField::with_text(files);
            remote.environment = TextField::with_text(env);
            remote.php_path = TextField::with_text(php);
        }
    }

    /// Chooses the lifecycle in `Configure Remote PHP Interpreter`, for tests.
    #[cfg(test)]
    pub(in crate::window) fn type_remote_lifecycle(&mut self, lifecycle: Lifecycle) {
        if let Some(remote) = self.interp.cli.as_mut().and_then(|cli| cli.remote.as_mut()) {
            remote.lifecycle = lifecycle;
        }
    }

    /// The names Docker listed in `Configure Remote PHP Interpreter`, for tests.
    #[cfg(test)]
    pub(in crate::window) fn remote_sources(&self) -> Option<Vec<String>> {
        self.interp
            .cli
            .as_ref()
            .and_then(|cli| cli.remote.as_ref())
            .and_then(|remote| remote.sources.clone())
    }

    /// Whether the field `Name:` of `CLI Interpreters` has the keyboard, for tests.
    #[cfg(test)]
    pub(in crate::window) fn cli_name_has_keyboard(&self) -> bool {
        self.interp
            .cli
            .as_ref()
            .is_some_and(|cli| cli.field == CliField::Name)
    }

    /// Whether `CLI Interpreters` is open, for tests.
    #[cfg(test)]
    pub(in crate::window) fn cli_open(&self) -> bool {
        self.interp.cli.is_some()
    }

    /// Adds an interpreter as `Configure Remote PHP Interpreter` does, for tests.
    #[cfg(test)]
    pub(in crate::window) fn add_interpreter(&mut self, name: &str, kind: PhpInterpreterKind) {
        self.interp.add(name, kind);
    }
}

impl MainWindow {
    /// The `PHP` page: `CLI Interpreter:` with the interpreters to choose from and `...`.
    pub(super) fn interpreter_selector(
        &self,
        dialog: &SettingsDialog,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let hover = color(ui.hover_background);
        let chip = |id: String, label: String, on: bool, name: Option<String>| {
            let mut chip = div()
                .id(SharedString::from(id))
                .px(px(10.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .child(SharedString::from(label));
            chip = if on {
                chip.bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
            } else {
                chip.hover(move |style| style.bg(hover))
            };
            chip.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(dialog) = &mut this.settings_dialog {
                    dialog.choose_interpreter(name.clone());
                    dialog.focus = Focus::Page;
                    cx.notify();
                }
            }))
        };
        let mut chips = div().flex().flex_row().flex_wrap().gap(px(8.0)).child(chip(
            "interpreter-default".to_owned(),
            "Project Default".to_owned(),
            dialog.interp.chosen.is_none(),
            None,
        ));
        for index in dialog.interp.visible() {
            let name = dialog.interp.all[index].name.clone();
            chips = chips.child(chip(
                format!("interpreter-{index}"),
                name.clone(),
                dialog.interp.chosen.as_deref() == Some(name.as_str()),
                Some(name),
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(div().text_color(muted).child("CLI Interpreter:"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(chips)
                    .child(
                        self.settings_button("interpreters-open", "...", false, true)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.open_cli_interpreters(cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    /// `...` of the `PHP` page: opens `CLI Interpreters`.
    pub(in crate::window) fn open_cli_interpreters(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.settings_dialog
            && dialog.interp.cli.is_none()
        {
            dialog.interp.cli = Some(Cli::new(&dialog.interp));
            cx.notify();
        }
    }

    /// `OK` of `CLI Interpreters`: keeps the list; the page shows the interpreter it chose.
    pub(in crate::window) fn confirm_cli_interpreters(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.settings_dialog {
            dialog.commit_cli();
            dialog.interp.cli = None;
            let chosen = dialog.interp.chosen.clone();
            dialog.choose_interpreter(chosen);
        }
        cx.notify();
    }

    /// `Cancel` of `CLI Interpreters`: the list is as it was.
    pub(in crate::window) fn cancel_cli_interpreters(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.settings_dialog
            && let Some(cli) = dialog.interp.cli.take()
        {
            let (all, chosen) = cli.snapshot;
            dialog.interp.all = all;
            dialog.interp.chosen = chosen.clone();
            dialog.choose_interpreter(chosen);
        }
        cx.notify();
    }

    /// `+ Local`: a new interpreter that runs a `php` of this system.
    pub(in crate::window) fn add_local_interpreter(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.settings_dialog {
            dialog.commit_cli();
            let index = dialog.interp.add(
                "PHP",
                PhpInterpreterKind::Local {
                    path: String::new(),
                },
            );
            if let Some(mut cli) = dialog.interp.cli.take() {
                cli.select(&dialog.interp, Some(index));
                cli.field = CliField::Path;
                dialog.interp.cli = Some(cli);
            }
        }
        cx.notify();
    }

    /// `Copy`.
    fn copy_interpreter(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.settings_dialog {
            dialog.commit_cli();
            let selected = dialog.interp.cli.as_ref().and_then(|cli| cli.selected);
            if let Some(index) = selected.and_then(|index| dialog.interp.copy(index)) {
                dialog.select_in_cli(Some(index));
            }
        }
        cx.notify();
    }

    /// `-`: removes the selected interpreter and selects the one before it.
    pub(in crate::window) fn remove_interpreter(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.settings_dialog {
            let selected = dialog.interp.cli.as_ref().and_then(|cli| cli.selected);
            if let Some(index) = selected {
                dialog.interp.remove(index);
                let visible = dialog.interp.visible();
                let next = visible
                    .iter()
                    .rev()
                    .find(|&&i| i < index)
                    .or_else(|| visible.first())
                    .copied();
                if let Some(mut cli) = dialog.interp.cli.take() {
                    cli.select(&dialog.interp, next);
                    dialog.interp.cli = Some(cli);
                }
            }
        }
        cx.notify();
    }

    /// `+ Remote...`: opens `Configure Remote PHP Interpreter`.
    pub(in crate::window) fn open_remote_interpreter(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.settings_dialog {
            dialog.commit_cli();
            if let Some(cli) = &mut dialog.interp.cli {
                cli.remote = Some(Remote::new());
            }
        }
        self.load_remote_sources(cx);
        cx.notify();
    }

    /// `Configure...`: opens `Configure Remote PHP Interpreter` for the selected Docker
    /// interpreter, to change its container and how PHP is started in it.
    pub(in crate::window) fn configure_interpreter(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.settings_dialog {
            dialog.commit_cli();
            let selected = dialog.interp.cli.as_ref().and_then(|cli| cli.selected);
            let entry = selected.and_then(|index| Some((index, dialog.interp.all.get(index)?)));
            if let Some((
                index,
                PhpInterpreterEntry {
                    kind:
                        PhpInterpreterKind::Docker {
                            kind,
                            name,
                            options,
                        },
                    ..
                },
            )) = entry
            {
                let remote = Remote::editing(index, project_kind(*kind), name, options);
                if let Some(cli) = &mut dialog.interp.cli {
                    cli.remote = Some(remote);
                }
            }
        }
        self.load_remote_sources(cx);
        cx.notify();
    }

    /// A type of `Configure Remote PHP Interpreter`.
    pub(in crate::window) fn choose_remote_kind(
        &mut self,
        kind: DockerKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(remote) = self.remote_mut()
            && remote.kind != kind
        {
            remote.kind = kind;
            remote.sources = None;
            remote.problem = None;
            self.load_remote_sources(cx);
        }
        cx.notify();
    }

    fn remote_mut(&mut self) -> Option<&mut Remote> {
        self.settings_dialog
            .as_mut()
            .and_then(|dialog| dialog.interp.cli.as_mut())
            .and_then(|cli| cli.remote.as_mut())
    }

    /// `OK` of `Configure Remote PHP Interpreter`: adds the interpreter and selects it.
    pub(in crate::window) fn confirm_remote_interpreter(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.settings_dialog
            && let Some(cli) = &mut dialog.interp.cli
            && let Some(remote) = &cli.remote
            && let Some((name, kind)) = remote.result()
        {
            let editing = remote.editing;
            cli.remote = None;
            let index = match editing {
                // The name of an interpreter that is changed stays, as a project may use it.
                Some(index) if index < dialog.interp.all.len() => {
                    dialog.interp.all[index].kind = kind;
                    index
                }
                _ => dialog.interp.add(&name, kind),
            };
            dialog.select_in_cli(Some(index));
        }
        cx.notify();
    }

    pub(in crate::window) fn cancel_remote_interpreter(&mut self, cx: &mut Context<Self>) {
        if let Some(cli) = self
            .settings_dialog
            .as_mut()
            .and_then(|dialog| dialog.interp.cli.as_mut())
        {
            cli.remote = None;
        }
        cx.notify();
    }

    /// Asks Docker for the services of the project folder, the containers or the images.
    pub(in crate::window) fn load_remote_sources(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.settings_dialog else {
            return;
        };
        let Some(project) = dialog.project.clone() else {
            return;
        };
        let Some(remote) = dialog
            .interp
            .cli
            .as_mut()
            .and_then(|cli| cli.remote.as_mut())
        else {
            return;
        };
        remote.generation += 1;
        let (generation, kind, files) = (remote.generation, remote.kind, remote.files());
        let docker = Docker::for_directory(&project);
        let docker = match &remote.program {
            Some(program) => docker.with_program(program),
            None => docker,
        };
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move {
                    match kind {
                        DockerKind::Service => docker.services_in(&project, &files),
                        DockerKind::Container => docker.containers().map(|containers| {
                            containers
                                .into_iter()
                                .map(|container| container.name)
                                .collect()
                        }),
                        DockerKind::Image => docker.images(),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some(remote) = this.remote_mut()
                    && remote.generation == generation
                {
                    match answer {
                        Ok(names) => remote.sources = Some(names),
                        Err(err) => {
                            remote.sources = Some(Vec::new());
                            remote.problem = Some(err.to_string());
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The keys while `CLI Interpreters` (or `Configure Remote PHP Interpreter` on top of it) is
    /// open.
    pub(super) fn cli_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let remote_open = self
            .settings_dialog
            .as_ref()
            .and_then(|dialog| dialog.interp.cli.as_ref())
            .is_some_and(|cli| cli.remote.is_some());
        let modifiers = event.keystroke.modifiers;
        let altgr = event
            .keystroke
            .key_char
            .as_deref()
            .filter(|_| modifiers.control && modifiers.alt);
        match event.keystroke.key.as_str() {
            "escape" if remote_open => self.cancel_remote_interpreter(cx),
            "escape" => self.cancel_cli_interpreters(cx),
            "enter" if !event.is_held && remote_open => self.confirm_remote_interpreter(cx),
            "enter" if !event.is_held => self.confirm_cli_interpreters(cx),
            "tab" if remote_open => {
                let mut reload = false;
                if let Some(remote) = self.remote_mut() {
                    // The services depend on the files: ask again when they were typed.
                    reload = remote.field == RemoteField::ConfigFiles;
                    remote.next_field();
                }
                if reload {
                    self.load_remote_sources(cx);
                }
            }
            "tab" => {
                if let Some(dialog) = &mut self.settings_dialog
                    && let Some(cli) = &mut dialog.interp.cli
                {
                    cli.field = match cli.field {
                        CliField::Name => CliField::Path,
                        CliField::Path => CliField::Name,
                    };
                }
            }
            _ => {
                let Some(dialog) = &mut self.settings_dialog else {
                    return;
                };
                let Some(mut cli) = dialog.interp.cli.take() else {
                    return;
                };
                let field = match cli.remote.as_mut() {
                    Some(remote) => Some(remote.active_field()),
                    None => cli.active_field(&dialog.interp),
                };
                if let Some(field) = field {
                    match altgr {
                        Some(text) => field.insert(text),
                        None => field.handle_key(event, cx) == FieldKey::Changed,
                    };
                }
                dialog.interp.cli = Some(cli);
            }
        }
        cx.notify();
    }

    /// The dialogs `CLI Interpreters` and, on top of it, `Configure Remote PHP Interpreter`.
    pub(super) fn cli_overlay(
        &self,
        dialog: &SettingsDialog,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let cli = dialog.interp.cli.as_ref()?;
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let hover = color(ui.hover_background);
        // The list at the left.
        let mut list = div().flex().flex_col().gap(px(2.0));
        for index in dialog.interp.visible() {
            let entry = &dialog.interp.all[index];
            let selected = cli.selected == Some(index);
            let mut row = div()
                .id(SharedString::from(format!("cli-row-{index}")))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .child(SharedString::from(entry.name.clone()));
            row = if selected {
                row.bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
            } else {
                row.hover(move |style| style.bg(hover))
            };
            list = list.child(
                row.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(dialog) = &mut this.settings_dialog {
                        dialog.select_in_cli(Some(index));
                        cx.notify();
                    }
                })),
            );
        }
        let toolbar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .child(
                self.settings_button("cli-add-local", "+ Local", false, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.add_local_interpreter(cx);
                    })),
            )
            .child(
                self.settings_button("cli-add-remote", "+ Remote...", false, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.open_remote_interpreter(cx);
                    })),
            )
            .child(
                self.settings_button("cli-remove", "-", false, cli.selected.is_some())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.remove_interpreter(cx);
                    })),
            )
            .child(
                self.settings_button("cli-copy", "Copy", false, cli.selected.is_some())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.copy_interpreter(cx);
                    })),
            );
        let left = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .w(px(200.0))
            .flex_none()
            .p(px(10.0))
            .border_r_1()
            .border_color(color(ui.border))
            .child(toolbar)
            .child(list);
        // The interpreter at the right.
        let mut detail = div()
            .id("cli-detail")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll();
        match cli.selected.and_then(|index| dialog.interp.all.get(index)) {
            None => {
                detail = detail.child(
                    div()
                        .text_color(muted)
                        .child("No interpreter. Add one with + Local or + Remote..."),
                );
            }
            Some(entry) => {
                let project_only = entry.project.is_some();
                let selected = cli.selected;
                detail = detail
                    .child(div().text_color(muted).child("Name:"))
                    .child(div().flex().flex_row().child(self.cli_input(
                        "cli-name",
                        &cli.name,
                        cli.remote.is_none() && cli.field == CliField::Name,
                        "Interpreter name",
                        CliField::Name,
                        cx,
                    )))
                    .child(
                        div()
                            .id("cli-project-only")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if let Some(dialog) = &mut this.settings_dialog
                                    && let Some(index) = selected
                                {
                                    dialog.interp.set_project_only(index, !project_only);
                                    cx.notify();
                                }
                            }))
                            .child(
                                div()
                                    .w(px(14.0))
                                    .h(px(14.0))
                                    .rounded(px(3.0))
                                    .border_1()
                                    .border_color(color(ui.popup_border))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(if project_only { "\u{2713}" } else { "" }),
                            )
                            .child("Visible only for this project"),
                    );
                match &entry.kind {
                    PhpInterpreterKind::Local { .. } => {
                        detail = detail
                            .child(div().text_color(muted).child("PHP executable:"))
                            .child(div().flex().flex_row().child(self.cli_input(
                                "cli-path",
                                &cli.path,
                                cli.remote.is_none() && cli.field == CliField::Path,
                                "empty: php as it is found",
                                CliField::Path,
                                cx,
                            )));
                    }
                    PhpInterpreterKind::Docker {
                        kind,
                        name,
                        options,
                    } => {
                        let kind = project_kind(*kind);
                        let mut lines = vec![format!(
                            "{} {}: {name}.",
                            kind_title(kind),
                            kind_noun(kind).to_lowercase()
                        )];
                        if !options.config_files.is_empty() {
                            lines.push(format!(
                                "Configuration files: {}",
                                join_files(&options.config_files)
                            ));
                        }
                        if !options.environment.is_empty() {
                            lines.push(format!(
                                "Environment variables: {}",
                                join_environment(&options.environment)
                            ));
                        }
                        lines.push(format!(
                            "PHP interpreter path: {}",
                            if options.php_path.is_empty() {
                                "php"
                            } else {
                                &options.php_path
                            }
                        ));
                        if kind == DockerKind::Service && options.lifecycle != Lifecycle::Automatic
                        {
                            lines
                                .push(format!("Lifecycle: {}", lifecycle_title(options.lifecycle)));
                        }
                        lines.push(
                            "The folder in the container is set on the PHP page, per project."
                                .to_owned(),
                        );
                        detail =
                            detail.children(lines.into_iter().map(|line| {
                                div().text_color(muted).child(SharedString::from(line))
                            }));
                        detail = detail.child(
                            div().flex().flex_row().child(
                                self.settings_button("cli-configure", "Configure...", false, true)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.configure_interpreter(cx);
                                    })),
                            ),
                        );
                    }
                }
            }
        }
        let buttons = div()
            .flex()
            .flex_row()
            .justify_end()
            .gap(px(8.0))
            .p(px(10.0))
            .border_t_1()
            .border_color(color(ui.border))
            .child(
                self.settings_button("cli-ok", "OK", true, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.confirm_cli_interpreters(cx);
                    })),
            )
            .child(
                self.settings_button("cli-cancel", "Cancel", false, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.cancel_cli_interpreters(cx);
                    })),
            );
        let panel = div()
            .id("cli-interpreters")
            .flex()
            .flex_col()
            .w(px(640.0))
            .h(px(360.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(div().px(px(14.0)).py(px(8.0)).child("CLI Interpreters"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .border_t_1()
                    .border_color(color(ui.border))
                    .child(left)
                    .child(detail),
            )
            .child(buttons);
        let remote = cli
            .remote
            .as_ref()
            .map(|remote| self.remote_panel(dialog, remote, cx));
        let mut layer = div()
            .id("cli-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()));
        if let Some(remote) = remote {
            layer = layer.child(remote);
        }
        Some(layer.into_any_element())
    }

    /// A field of `CLI Interpreters` that takes the keyboard when it is clicked.
    fn cli_input(
        &self,
        id: &'static str,
        field: &TextField,
        active: bool,
        placeholder: &str,
        which: CliField,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.settings_input(
            id,
            field,
            active,
            placeholder,
            cx,
            move |dialog| {
                if let Some(cli) = &mut dialog.interp.cli {
                    cli.field = which;
                }
            },
            move |dialog| {
                let cli = dialog.interp.cli.as_mut()?;
                Some(match which {
                    CliField::Name => &mut cli.name,
                    CliField::Path => &mut cli.path,
                })
            },
        )
    }

    /// `Configure Remote PHP Interpreter`.
    fn remote_panel(
        &self,
        dialog: &SettingsDialog,
        remote: &Remote,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let hover = color(ui.hover_background);
        let mut chips = div().flex().flex_row().flex_wrap().gap(px(8.0));
        match &remote.sources {
            None => {
                chips = chips.child(div().text_color(muted).child("Asking Docker\u{2026}"));
            }
            Some(names) if names.is_empty() => {
                chips = chips.child(div().text_color(muted).child("None found."));
            }
            Some(names) => {
                for (index, name) in names.iter().enumerate() {
                    let chosen = remote.name.text() == *name;
                    let mut chip = div()
                        .id(SharedString::from(format!("remote-source-{index}")))
                        .px(px(10.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(color(ui.popup_border))
                        .child(SharedString::from(name.clone()));
                    chip = if chosen {
                        chip.bg(color(ui.selection_background))
                            .text_color(color(ui.selection_foreground))
                    } else {
                        chip.hover(move |style| style.bg(hover))
                    };
                    let name = name.clone();
                    chips = chips.child(chip.on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            if let Some(remote) = this.remote_mut() {
                                remote.name = TextField::with_text(&name);
                                cx.notify();
                            }
                        },
                    )));
                }
            }
        }
        let mut kinds = div().flex().flex_row().gap(px(16.0));
        for kind in [
            DockerKind::Image,
            DockerKind::Service,
            DockerKind::Container,
        ] {
            let on = remote.kind == kind;
            kinds = kinds.child(
                div()
                    .id(SharedString::from(format!(
                        "remote-kind-{}",
                        kind_title(kind)
                    )))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.choose_remote_kind(kind, cx);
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
                            .children(on.then(|| {
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded(px(3.0))
                                    .bg(color(ui.tab_selected_underline))
                            })),
                    )
                    .child(kind_title(kind)),
            );
        }
        // A field with its label; a click gives it the keyboard.
        let field = |id: &'static str,
                     label: String,
                     text: &TextField,
                     which: RemoteField,
                     placeholder: &str| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(div().text_color(muted).child(SharedString::from(label)))
                .child(
                    div()
                        .id(id)
                        .flex()
                        .flex_row()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(remote) = this.remote_mut() {
                                remote.field = which;
                                cx.notify();
                            }
                        }))
                        .child(self.settings_field(text, remote.field == which, placeholder)),
                )
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .child(kinds);
        if remote.kind == DockerKind::Service {
            body = body.child(field(
                "remote-files",
                "Configuration files (separated by ;):".to_owned(),
                &remote.config_files,
                RemoteField::ConfigFiles,
                "Configuration files",
            ));
        }
        body = body
            .child(field(
                "remote-name",
                format!("{}:", kind_noun(remote.kind)),
                &remote.name,
                RemoteField::Name,
                "Docker name",
            ))
            .child(chips)
            .child(field(
                "remote-env",
                "Environment variables (NAME=value, separated by ;):".to_owned(),
                &remote.environment,
                RemoteField::Environment,
                "Environment variables",
            ))
            .child(field(
                "remote-php",
                "PHP interpreter path:".to_owned(),
                &remote.php_path,
                RemoteField::PhpPath,
                "PHP interpreter path",
            ));
        // How a command goes into a Compose service (#494).
        if remote.kind == DockerKind::Service {
            let mut group = div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(div().text_color(muted).child("Lifecycle:"));
            for choice in [Lifecycle::Automatic, Lifecycle::Run, Lifecycle::Exec] {
                let on = remote.lifecycle == choice;
                group = group.child(
                    div()
                        .id(SharedString::from(format!("remote-lifecycle-{choice:?}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(remote) = this.remote_mut() {
                                remote.lifecycle = choice;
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
                                .children(on.then(|| {
                                    div()
                                        .w(px(6.0))
                                        .h(px(6.0))
                                        .rounded(px(3.0))
                                        .bg(color(ui.tab_selected_underline))
                                })),
                        )
                        .child(lifecycle_title(choice)),
                );
            }
            body = body.child(group);
        }
        if dialog.project.is_none() {
            body = body.child(
                div()
                    .text_color(muted)
                    .child("Open a project to list what Docker has for it; type a name."),
            );
        }
        if let Some(problem) = &remote.problem {
            body = body.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        let ok = remote.result().is_some();
        div()
            .id("remote-interpreter")
            .flex()
            .flex_col()
            .w(px(520.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(
                div()
                    .px(px(14.0))
                    .py(px(8.0))
                    .child("Configure Remote PHP Interpreter"),
            )
            // The form scrolls if the window is too low for it.
            .child(body.id("remote-body").max_h(px(380.0)).overflow_y_scroll())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.0))
                    .p(px(10.0))
                    .child(
                        self.settings_button("remote-ok", "OK", true, ok)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.confirm_remote_interpreter(cx);
                            })),
                    )
                    .child(
                        self.settings_button("remote-cancel", "Cancel", false, true)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.cancel_remote_interpreter(cx);
                            })),
                    ),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .into_any_element()
    }
}
