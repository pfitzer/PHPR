//! The container of the interpreter a project chose on the `PHP` page: where it sees the project
//! folder (ADR 0010). The type and the name come from the interpreter (`CLI Interpreters`,
//! #467); `Detect` reads the folder from the mounts, `Test` runs PHP there and shows its version.

use std::path::Path;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_project::{Docker, DockerKind, DockerTarget, PhpInterpreter};
use phpr_settings::DockerOptions;

use super::{MainWindow, SettingsDialog, color};
use crate::text_field::TextField;

/// The container as it is being edited.
pub(super) struct DockerPage {
    /// `None`: the tools run on this system.
    kind: Option<DockerKind>,
    name: String,
    /// Compose files, environment and the PHP in the container, from the interpreter.
    options: DockerOptions,
    workdir: TextField,
    /// The answer of `Detect` or `Test`; `true` marks a failure.
    note: Option<(String, bool)>,
    busy: bool,
    /// Counts the questions to Docker, so that an answer to an older one is ignored.
    generation: u64,
    /// Another program in place of `docker` (tests use a stand-in).
    program: Option<String>,
}

impl DockerPage {
    pub(super) fn new(target: Option<&DockerTarget>) -> DockerPage {
        DockerPage {
            kind: target.map(|target| target.kind),
            name: target.map_or_else(String::new, |target| target.name.clone()),
            options: target.map(options_of).unwrap_or_default(),
            workdir: TextField::with_text(target.map_or("", |target| target.workdir.as_str())),
            note: None,
            busy: false,
            generation: 0,
            program: None,
        }
    }

    /// Uses the container `kind` and `name` (an interpreter was chosen), or this system.
    pub(super) fn use_container(&mut self, container: Option<(DockerKind, String, DockerOptions)>) {
        let changed = self.kind != container.as_ref().map(|(kind, ..)| *kind)
            || Some(&self.name) != container.as_ref().map(|(_, name, _)| name)
            || Some(&self.options) != container.as_ref().map(|(.., options)| options);
        match container {
            Some((kind, name, options)) => {
                self.kind = Some(kind);
                self.name = name;
                self.options = options;
            }
            None => {
                self.kind = None;
                self.name.clear();
                self.options = DockerOptions::default();
            }
        }
        if changed {
            self.note = None;
            self.generation += 1;
            self.busy = false;
        }
    }

    /// The container to save: none while the tools run on this system.
    pub(super) fn target(&self) -> Option<DockerTarget> {
        let kind = self.kind?;
        (!self.name.is_empty()).then(|| DockerTarget {
            kind,
            name: self.name.clone(),
            workdir: self.workdir.text().trim().to_owned(),
            config_files: self.options.config_files.clone(),
            environment: self
                .options
                .environment
                .iter()
                .map(|variable| (variable.name.clone(), variable.value.clone()))
                .collect(),
            php_path: self.options.php_path.clone(),
            lifecycle: match self.options.lifecycle {
                phpr_settings::Lifecycle::Automatic => phpr_project::Lifecycle::Automatic,
                phpr_settings::Lifecycle::Run => phpr_project::Lifecycle::Run,
                phpr_settings::Lifecycle::Exec => phpr_project::Lifecycle::Exec,
            },
        })
    }

    /// The folder in the container, which has the keyboard.
    pub(super) fn workdir_field(&mut self) -> &mut TextField {
        &mut self.workdir
    }

    /// Whether a container is chosen, so that there is a field to type into.
    pub(super) fn has_container(&self) -> bool {
        self.kind.is_some()
    }

    /// Typing clears what `Detect` and `Test` said.
    pub(super) fn typed(&mut self) {
        self.note = None;
    }

    pub(super) fn docker(&self, project: &Path) -> Docker {
        let docker = Docker::for_directory(project);
        match &self.program {
            Some(program) => docker.with_program(program),
            None => docker,
        }
    }

    #[cfg(test)]
    pub(super) fn use_program(&mut self, program: &str) {
        self.program = Some(program.to_owned());
    }
}

/// The options of a container as the settings write them.
pub(super) fn options_of(target: &DockerTarget) -> DockerOptions {
    DockerOptions {
        config_files: target.config_files.clone(),
        environment: target
            .environment
            .iter()
            .map(|(name, value)| phpr_settings::EnvironmentVariable {
                name: name.clone(),
                value: value.clone(),
            })
            .collect(),
        php_path: target.php_path.clone(),
        lifecycle: match target.lifecycle {
            phpr_project::Lifecycle::Automatic => phpr_settings::Lifecycle::Automatic,
            phpr_project::Lifecycle::Run => phpr_settings::Lifecycle::Run,
            phpr_project::Lifecycle::Exec => phpr_settings::Lifecycle::Exec,
        },
    }
}

/// The text for the kind in messages.
fn kind_label(kind: DockerKind) -> &'static str {
    match kind {
        DockerKind::Service => "Compose service",
        DockerKind::Container => "Container",
        DockerKind::Image => "Image",
    }
}

/// What `Test` found: the PHP of the container.
fn test_docker(
    docker: &Docker,
    project: &Path,
    target: &DockerTarget,
    trusted: bool,
) -> Result<String, String> {
    let running = docker
        .is_running(project, target)
        .map_err(|err| err.to_string())?;
    let interpreter =
        PhpInterpreter::for_docker_with(docker.clone(), project, target, running, trusted)
            .map_err(|err| err.to_string())?;
    let info = interpreter.detect().map_err(|err| err.to_string())?;
    Ok(format!(
        "PHP {} ({}) in the {} {}",
        info.version,
        info.binary,
        kind_label(target.kind).to_lowercase(),
        target.name
    ))
}

impl SettingsDialog {
    /// Types the folder in the container and chooses the page, as a user does; `program` is the
    /// stand-in for `docker`.
    #[cfg(test)]
    pub(in crate::window) fn type_docker(&mut self, workdir: &str, program: &str) {
        self.page = super::Page::Php;
        self.docker.workdir = TextField::with_text(workdir);
        self.docker.use_program(program);
    }

    #[cfg(test)]
    pub(in crate::window) fn docker_note(&self) -> Option<(String, bool)> {
        self.docker.note.clone()
    }

    #[cfg(test)]
    pub(in crate::window) fn docker_workdir(&self) -> String {
        self.docker.workdir.text()
    }
}

impl MainWindow {
    /// `Detect`: reads the folder of the project in the container from its mounts.
    pub(in crate::window) fn detect_settings_docker_folder(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.settings_dialog else {
            return;
        };
        let (Some(project), Some(target)) = (dialog.project.clone(), dialog.docker.target()) else {
            return;
        };
        let page = &mut dialog.docker;
        if page.busy {
            return;
        }
        page.busy = true;
        page.note = None;
        page.generation += 1;
        let generation = page.generation;
        let docker = page.docker(&project);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move { docker.mount_check(&project, &target) })
                .await;
            this.update(cx, |this, cx| {
                let Some(dialog) = &mut this.settings_dialog else {
                    return;
                };
                let page = &mut dialog.docker;
                if page.generation != generation {
                    return;
                }
                page.busy = false;
                page.note = Some(match answer {
                    Ok(check) => match check.workdir {
                        Some(workdir) => {
                            page.workdir = TextField::with_text(&workdir);
                            let mut text = format!("Folder in the container: {workdir}.");
                            if !check.covered.is_empty() {
                                text.push_str(&format!(
                                    " A volume covers {}: what the container has there is not \
                                     in the project folder, so PHPR does not index it.",
                                    check.covered.join(", ")
                                ));
                            }
                            (text, false)
                        }
                        None => (
                            "The project folder is not mounted into the container.".to_owned(),
                            true,
                        ),
                    },
                    Err(err) => (err.to_string(), true),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// `Test`: runs PHP in the container off the UI thread and shows its version.
    pub(in crate::window) fn test_settings_docker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.settings_dialog else {
            return;
        };
        let (Some(project), Some(target)) = (dialog.project.clone(), dialog.docker.target()) else {
            return;
        };
        let trusted = self.session.is_trusted(&project);
        let Some(dialog) = &mut self.settings_dialog else {
            return;
        };
        let page = &mut dialog.docker;
        if page.busy {
            return;
        }
        page.busy = true;
        page.note = None;
        page.generation += 1;
        let generation = page.generation;
        let docker = page.docker(&project);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { test_docker(&docker, &project, &target, trusted) })
                .await;
            this.update(cx, |this, cx| {
                if let Some(dialog) = &mut this.settings_dialog
                    && dialog.docker.generation == generation
                {
                    dialog.docker.busy = false;
                    dialog.docker.note = Some(match result {
                        Ok(text) => (text, false),
                        Err(text) => (text, true),
                    });
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The folder in the container, `Detect`, `Test` and their answers, for the container of the
    /// chosen interpreter (empty without one).
    pub(super) fn docker_details(
        &self,
        dialog: &SettingsDialog,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let page = &dialog.docker;
        let mut content = div().flex().flex_col().gap(px(10.0));
        let Some(kind) = page.kind else {
            return content.into_any_element();
        };
        let active = dialog.focus == super::Focus::Page;
        let ready = !page.busy && page.target().is_some();
        content = content
            .child(div().text_color(muted).child(SharedString::from(format!(
                "{}: {}",
                kind_label(kind),
                page.name
            ))))
            .child(div().text_color(muted).child("Folder in the container:"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(self.settings_input(
                        "docker-workdir",
                        &page.workdir,
                        active,
                        "e.g. /app",
                        cx,
                        |dialog| dialog.focus = super::Focus::Page,
                        |dialog| Some(dialog.docker.workdir_field()),
                    ))
                    .child(
                        self.settings_button("docker-detect", "Detect", false, ready)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.detect_settings_docker_folder(cx);
                            })),
                    )
                    .child(
                        self.settings_button("docker-test", "Test", false, ready)
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.test_settings_docker(window, cx);
                            })),
                    ),
            );
        if let Some((text, failed)) = &page.note {
            content = content.child(
                div()
                    .text_color(if *failed {
                        color(self.theme.editor.error)
                    } else {
                        color(ui.foreground)
                    })
                    .child(SharedString::from(text.clone())),
            );
        } else if page.busy {
            content = content.child(div().text_color(muted).child("Asking Docker\u{2026}"));
        }
        content
            .child(div().text_color(muted).child(
                "The files stay in the project folder; only commands run in the container. \
                 Run, tests, the debugger and the Terminal's shell menu use it.",
            ))
            .into_any_element()
    }
}
