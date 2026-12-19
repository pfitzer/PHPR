//! The `Docker` page of the Settings dialog: which Compose service, container or image runs the
//! tools of the open project, and where it sees the project folder (ADR 0010). `Detect` reads the
//! folder from the mounts, `Test` runs PHP there and shows its version.

use std::path::Path;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_project::{Docker, DockerKind, DockerTarget, PhpInterpreter};

use super::{Focus, MainWindow, SettingsDialog, color};
use crate::text_field::TextField;

/// Which text field of the page has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DockerField {
    /// The service, container or image.
    Name,
    /// The folder in the container.
    Workdir,
}

/// The container as it is being edited.
pub(super) struct DockerPage {
    /// `None`: the tools run on this system.
    kind: Option<DockerKind>,
    name: TextField,
    workdir: TextField,
    field: DockerField,
    /// The services, containers or images Docker lists for `kind`; `None` until it answered.
    sources: Option<Vec<String>>,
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
            name: TextField::with_text(target.map_or("", |target| target.name.as_str())),
            workdir: TextField::with_text(target.map_or("", |target| target.workdir.as_str())),
            field: DockerField::Name,
            sources: None,
            note: None,
            busy: false,
            generation: 0,
            program: None,
        }
    }

    /// The container to save: none while the tools run on this system or no name is typed.
    pub(super) fn target(&self) -> Option<DockerTarget> {
        let kind = self.kind?;
        let name = self.name.text().trim().to_owned();
        (!name.is_empty()).then(|| DockerTarget {
            kind,
            name,
            workdir: self.workdir.text().trim().to_owned(),
        })
    }

    /// The field that has the keyboard.
    pub(super) fn active_field(&mut self) -> &mut TextField {
        match self.field {
            DockerField::Name => &mut self.name,
            DockerField::Workdir => &mut self.workdir,
        }
    }

    /// Whether a kind of container is chosen, so that there are fields to type into.
    pub(super) fn has_container(&self) -> bool {
        self.kind.is_some()
    }

    /// Typing clears what `Detect` and `Test` said.
    pub(super) fn typed(&mut self) {
        self.note = None;
    }

    fn docker(&self, project: &Path) -> Docker {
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

/// The text for the kind in messages and on the radio buttons.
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
    /// Chooses the kind and types the name and folder, as a user does.
    #[cfg(test)]
    pub(in crate::window) fn type_docker(
        &mut self,
        kind: Option<DockerKind>,
        name: &str,
        workdir: &str,
        program: &str,
    ) {
        self.page = super::Page::Docker;
        self.docker.kind = kind;
        self.docker.name = TextField::with_text(name);
        self.docker.workdir = TextField::with_text(workdir);
        self.docker.use_program(program);
    }

    #[cfg(test)]
    pub(in crate::window) fn docker_note(&self) -> Option<(String, bool)> {
        self.docker.note.clone()
    }

    /// Replaces the name of the container, as typing does.
    #[cfg(test)]
    pub(in crate::window) fn type_docker_name(&mut self, name: &str) {
        self.docker.name = TextField::with_text(name);
    }

    #[cfg(test)]
    pub(in crate::window) fn docker_name(&self) -> String {
        self.docker.name.text()
    }

    #[cfg(test)]
    pub(in crate::window) fn docker_workdir(&self) -> String {
        self.docker.workdir.text()
    }

    #[cfg(test)]
    pub(in crate::window) fn docker_names(&self) -> Option<Vec<String>> {
        self.docker.sources.clone()
    }
}

impl MainWindow {
    /// Switches between this system and the three kinds of container.
    pub(in crate::window) fn choose_settings_docker_kind(
        &mut self,
        kind: Option<DockerKind>,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.settings_dialog else {
            return;
        };
        let page = &mut dialog.docker;
        if page.kind == kind {
            return;
        }
        page.kind = kind;
        page.note = None;
        page.sources = None;
        page.generation += 1;
        dialog.focus = Focus::Page;
        if kind.is_some() {
            self.load_settings_docker_sources(cx);
        }
        cx.notify();
    }

    /// Asks Docker for the services of the project folder, the containers or the images.
    pub(in crate::window) fn load_settings_docker_sources(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.settings_dialog else {
            return;
        };
        let (Some(project), Some(kind)) = (dialog.project.clone(), dialog.docker.kind) else {
            return;
        };
        let page = &mut dialog.docker;
        page.generation += 1;
        let generation = page.generation;
        let docker = page.docker(&project);
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move {
                    match kind {
                        DockerKind::Service => docker.services(&project),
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
                let Some(dialog) = &mut this.settings_dialog else {
                    return;
                };
                if dialog.docker.generation != generation {
                    return;
                }
                match answer {
                    Ok(names) => dialog.docker.sources = Some(names),
                    Err(err) => {
                        dialog.docker.sources = Some(Vec::new());
                        dialog.docker.note = Some((err.to_string(), true));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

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

    /// The page `Docker`.
    pub(super) fn docker_page(
        &self,
        dialog: &SettingsDialog,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = color(self.theme.ui.menu_disabled_foreground);
        let content = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(div().text_size(px(15.0)).child("Docker"));
        if dialog.project.is_none() {
            return content
                .child(
                    div()
                        .text_color(muted)
                        .child("Open a project to choose the container that runs its tools."),
                )
                .into_any_element();
        }
        let content = content.child(self.docker_choice(dialog, cx));
        if dialog.docker.kind.is_none() {
            return content
                .child(
                    div()
                        .text_color(muted)
                        .child("PHP runs on this system, as set on the PHP page."),
                )
                .into_any_element();
        }
        content
            .child(self.docker_details(dialog, cx))
            .into_any_element()
    }

    /// `Run PHP, Composer and tests in:` with `This system` and the three kinds of container.
    /// Shared by the `PHP` and the `Docker` page: both edit the same container.
    pub(super) fn docker_choice(
        &self,
        dialog: &SettingsDialog,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let page = &dialog.docker;
        let radio = |id: String, label: &'static str, kind: Option<DockerKind>| {
            let on = page.kind == kind;
            div()
                .id(SharedString::from(id))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.choose_settings_docker_kind(kind, cx);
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
                .child(label)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_color(muted)
                    .child("Run PHP, Composer and tests in:"),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(16.0))
                    .child(radio("docker-none".to_owned(), "This system", None))
                    .child(radio(
                        "docker-service".to_owned(),
                        "Compose service",
                        Some(DockerKind::Service),
                    ))
                    .child(radio(
                        "docker-container".to_owned(),
                        "Container",
                        Some(DockerKind::Container),
                    ))
                    .child(radio(
                        "docker-image".to_owned(),
                        "Image",
                        Some(DockerKind::Image),
                    )),
            )
            .into_any_element()
    }

    /// The name, the folder in the container, `Detect`, `Test` and their answers, for a kind of
    /// container that is chosen (empty without one).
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
        let active = |field| dialog.focus == Focus::Page && page.field == field;
        let field = |id: &'static str, text: &TextField, which: DockerField, placeholder: &str| {
            div()
                .id(id)
                .flex()
                .flex_1()
                .min_w(px(0.0))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(dialog) = &mut this.settings_dialog {
                        dialog.docker.field = which;
                        dialog.focus = Focus::Page;
                        cx.notify();
                    }
                }))
                .child(self.settings_field(text, active(which), placeholder))
        };
        content = content
            .child(
                div()
                    .text_color(muted)
                    .child(format!("{}:", kind_label(kind))),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(field("docker-name", &page.name, DockerField::Name, "name")),
            );
        if let Some(names) = &page.sources {
            let mut chips = div().flex().flex_row().flex_wrap().gap(px(8.0));
            let hover = color(ui.hover_background);
            for (index, name) in names.iter().enumerate() {
                let chosen = page.name.text() == *name;
                let mut chip = div()
                    .id(SharedString::from(format!("docker-source-{index}")))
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
                        if let Some(dialog) = &mut this.settings_dialog {
                            dialog.docker.name = TextField::with_text(&name);
                            dialog.docker.note = None;
                            cx.notify();
                        }
                    },
                )));
            }
            if names.is_empty() {
                chips = chips.child(div().text_color(muted).child("None found."));
            }
            content = content.child(chips);
        } else {
            content = content.child(div().text_color(muted).child("Asking Docker\u{2026}"));
        }
        let ready = !page.busy && page.target().is_some();
        content = content
            .child(div().text_color(muted).child("Folder in the container:"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(field(
                        "docker-workdir",
                        &page.workdir,
                        DockerField::Workdir,
                        "e.g. /app",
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
