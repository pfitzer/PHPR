//! `New Project`: chooses where the code runs (this system, a running WSL distribution, ADR 0003,
//! or a Docker container, ADR 0010) and browses the file system for the project folder. With
//! Docker the folder is a folder of this system, and the dialog also asks which Compose service,
//! container or image runs its tools and where the container sees the folder.
//!
//! Listing a folder, asking `wsl.exe` for the distributions and asking `docker` run on background
//! tasks; the results of an older request are dropped.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_project::{
    DirEntry, Docker, DockerKind, DockerTarget, Location, MountCheck, OsFs, distribution_home,
    list_folders, parent_folder, project_key, running_distributions,
};

use super::{MainWindow, color};
use crate::icons::{SMALL_ICON_SIZE, icon};
use crate::metrics;

/// The key context of the window while the dialog is open.
pub(crate) const KEY_CONTEXT: &str = "NewProjectDialog";

/// Where the code runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    /// On the system PHPR runs on.
    Local,
    /// In a running WSL distribution.
    Wsl,
    /// On this system, with the tools run in a Docker container (ADR 0010).
    Docker,
}

/// The folder in the container of an image: where the project folder is mounted for each command.
const IMAGE_WORKDIR: &str = "/app";

/// A service, container or image to choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Source {
    name: String,
    label: String,
}

/// What is known about the project folder in the chosen container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MountState {
    /// Nothing is chosen yet.
    Unknown,
    /// Docker is being asked.
    Checking,
    /// The folder is mounted (an image gets it mounted per command).
    Mounted(MountCheck),
    /// The container does not mount the folder.
    NotMounted,
    /// Docker could not tell.
    Failed(String),
}

/// The Docker part of the dialog.
struct DockerPick {
    kind: DockerKind,
    /// The services, containers or images of `kind`; `None` until they are listed.
    sources: Option<Vec<Source>>,
    chosen: Option<usize>,
    mount: MountState,
    /// Counts the questions to Docker, so that a late answer to an older one is ignored.
    request: u64,
    /// Another program in place of `docker` (tests use a stand-in).
    program: Option<String>,
}

impl DockerPick {
    fn docker(&self, folder: &std::path::Path) -> Docker {
        let docker = Docker::for_directory(folder);
        match &self.program {
            Some(program) => docker.with_program(program),
            None => docker,
        }
    }

    /// The target the dialog would save for `workdir`.
    fn target(&self, workdir: &str) -> Option<DockerTarget> {
        let source = self.sources.as_ref()?.get(self.chosen?)?;
        Some(DockerTarget {
            kind: self.kind,
            name: source.name.clone(),
            workdir: workdir.to_owned(),
            ..Default::default()
        })
    }
}

/// The open dialog.
pub(super) struct NewProjectDialog {
    target: Target,
    /// The running distributions; `None` until they are listed.
    distros: Option<Vec<String>>,
    /// The index of the chosen distribution.
    distro: Option<usize>,
    /// The folder whose subfolders are shown.
    folder: Option<PathBuf>,
    entries: Vec<DirEntry>,
    selected: Option<usize>,
    /// Counts the requests, so that a late answer to an older one is ignored.
    request: u64,
    loading: bool,
    problem: Option<String>,
    scroll: ScrollHandle,
    docker: DockerPick,
}

impl NewProjectDialog {
    fn new() -> NewProjectDialog {
        NewProjectDialog {
            target: Target::Local,
            distros: None,
            distro: None,
            folder: None,
            entries: Vec::new(),
            selected: None,
            request: 0,
            loading: false,
            problem: None,
            scroll: ScrollHandle::new(),
            docker: DockerPick {
                kind: DockerKind::Service,
                sources: None,
                chosen: None,
                mount: MountState::Unknown,
                request: 0,
                program: None,
            },
        }
    }

    /// The project the dialog would open: the selected subfolder, else the shown folder.
    fn chosen(&self) -> Option<PathBuf> {
        match self.selected.and_then(|index| self.entries.get(index)) {
            Some(entry) => Some(entry.path.clone()),
            None => self.folder.clone(),
        }
    }

    fn move_selection(&mut self, down: bool) {
        let count = self.entries.len();
        if count == 0 {
            return;
        }
        let next = match (self.selected, down) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(index), true) => (index + 1) % count,
            (Some(index), false) => (index + count - 1) % count,
        };
        self.selected = Some(next);
        self.scroll.scroll_to_item(next);
    }

    #[cfg(test)]
    pub(super) fn target(&self) -> Target {
        self.target
    }

    #[cfg(test)]
    pub(super) fn folder(&self) -> Option<&std::path::Path> {
        self.folder.as_deref()
    }

    #[cfg(test)]
    pub(super) fn names(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|entry| entry.name.clone())
            .collect()
    }

    #[cfg(test)]
    pub(super) fn selected_name(&self) -> Option<&str> {
        let entry = self.entries.get(self.selected?)?;
        Some(&entry.name)
    }

    #[cfg(test)]
    pub(super) fn docker_sources(&self) -> Option<Vec<String>> {
        let sources = self.docker.sources.as_ref()?;
        Some(sources.iter().map(|source| source.name.clone()).collect())
    }

    #[cfg(test)]
    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    #[cfg(test)]
    pub(super) fn docker_mount(&self) -> &MountState {
        &self.docker.mount
    }

    #[cfg(test)]
    pub(super) fn use_docker_program(&mut self, program: &str) {
        self.docker.program = Some(program.to_owned());
    }

    #[cfg(test)]
    pub(super) fn distributions(&self) -> Option<&[String]> {
        self.distros.as_deref()
    }
}

/// The folder a local project is looked for first.
fn local_start() -> PathBuf {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .unwrap_or_else(std::env::temp_dir)
}

impl MainWindow {
    /// `New Project`: opens the dialog on this system's home folder.
    pub(super) fn open_new_project_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_project_dialog.is_some() {
            return;
        }
        self.popup = None;
        self.find_dialog = None;
        self.new_project_dialog = Some(NewProjectDialog::new());
        self.show_new_project_folder(local_start(), cx);
        self.sync_focus(window, cx);
        cx.notify();
    }

    fn close_new_project_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_project_dialog = None;
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// Lists the subfolders of `folder` in the background and shows them.
    pub(super) fn show_new_project_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.new_project_dialog else {
            return;
        };
        dialog.request += 1;
        dialog.loading = true;
        dialog.problem = None;
        let request = dialog.request;
        let listed = folder.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { list_folders(&OsFs, &listed) })
                .await;
            this.update(cx, |this, cx| {
                let Some(dialog) = &mut this.new_project_dialog else {
                    return;
                };
                if dialog.request != request {
                    return;
                }
                dialog.loading = false;
                match result {
                    Ok(entries) => {
                        dialog.entries = entries;
                        dialog.selected = None;
                        dialog.folder = Some(folder);
                        dialog.scroll.scroll_to_item(0);
                        this.docker_folder_changed(cx);
                    }
                    Err(err) => dialog.problem = Some(err.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Switches between this system and WSL.
    pub(super) fn set_new_project_target(&mut self, target: Target, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.new_project_dialog else {
            return;
        };
        if dialog.target == target {
            return;
        }
        dialog.target = target;
        dialog.problem = None;
        let known = dialog.distros.is_some().then(|| dialog_distro(dialog));
        match (target, known) {
            (Target::Local, _) => self.show_new_project_folder(local_start(), cx),
            (Target::Wsl, Some(distro)) => self.choose_new_project_distro(distro, cx),
            (Target::Wsl, None) => self.list_new_project_distributions(cx),
            (Target::Docker, _) => {
                // The folder is one of this system, so a folder of a distribution is left.
                let local = dialog
                    .folder
                    .as_ref()
                    .is_some_and(|folder| Location::of(folder) == Location::Local);
                if local {
                    self.load_docker_sources(cx);
                } else {
                    self.show_new_project_folder(local_start(), cx);
                }
            }
        }
        cx.notify();
    }

    /// The shown folder changed: the services depend on it, and the mount of every source.
    fn docker_folder_changed(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &self.new_project_dialog else {
            return;
        };
        if dialog.target != Target::Docker {
            return;
        }
        if dialog.docker.kind == DockerKind::Service || dialog.docker.sources.is_none() {
            self.load_docker_sources(cx);
        } else {
            self.check_docker_mount(cx);
        }
    }

    /// Another subfolder is selected: the mount is asked for again.
    fn docker_selection_changed(&mut self, cx: &mut Context<Self>) {
        let docker = self
            .new_project_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.target == Target::Docker);
        if docker {
            self.check_docker_mount(cx);
        }
    }

    /// Asks Docker for the services of the shown folder, the containers or the images, in the
    /// background.
    fn load_docker_sources(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.new_project_dialog else {
            return;
        };
        let Some(folder) = dialog.folder.clone() else {
            return;
        };
        let pick = &mut dialog.docker;
        pick.request += 1;
        pick.sources = None;
        pick.chosen = None;
        pick.mount = MountState::Unknown;
        dialog.problem = None;
        let (request, kind) = (pick.request, pick.kind);
        let docker = pick.docker(&folder);
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move {
                    match kind {
                        DockerKind::Service => docker.services(&folder).map(|names| {
                            names
                                .into_iter()
                                .map(|name| Source {
                                    label: name.clone(),
                                    name,
                                })
                                .collect::<Vec<_>>()
                        }),
                        DockerKind::Container => docker.containers().map(|containers| {
                            containers
                                .into_iter()
                                .map(|container| Source {
                                    label: format!(
                                        "{} ({}){}",
                                        container.name,
                                        container.image,
                                        if container.running { "" } else { ", stopped" }
                                    ),
                                    name: container.name,
                                })
                                .collect()
                        }),
                        DockerKind::Image => docker.images().map(|images| {
                            images
                                .into_iter()
                                .map(|name| Source {
                                    label: name.clone(),
                                    name,
                                })
                                .collect()
                        }),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(dialog) = &mut this.new_project_dialog else {
                    return;
                };
                if dialog.docker.request != request {
                    return;
                }
                match answer {
                    Ok(sources) => dialog.docker.sources = Some(sources),
                    Err(err) => {
                        dialog.docker.sources = Some(Vec::new());
                        dialog.problem = Some(err.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Switches between services, containers and images.
    fn choose_docker_kind(&mut self, kind: DockerKind, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.new_project_dialog else {
            return;
        };
        if dialog.docker.kind == kind {
            return;
        }
        dialog.docker.kind = kind;
        self.load_docker_sources(cx);
    }

    #[cfg(test)]
    pub(super) fn choose_docker_source_for_test(&mut self, index: usize, cx: &mut Context<Self>) {
        self.choose_docker_source(index, cx);
    }

    /// Takes a service, container or image and asks where the container sees the folder.
    fn choose_docker_source(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.new_project_dialog else {
            return;
        };
        if dialog
            .docker
            .sources
            .as_ref()
            .is_none_or(|sources| index >= sources.len())
        {
            return;
        }
        dialog.docker.chosen = Some(index);
        self.check_docker_mount(cx);
    }

    /// Asks Docker where the container has the chosen folder, and what covers parts of it.
    fn check_docker_mount(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.new_project_dialog else {
            return;
        };
        let folder = dialog.chosen();
        let pick = &mut dialog.docker;
        pick.request += 1;
        let request = pick.request;
        let Some((target, folder)) = pick.target("").zip(folder) else {
            pick.mount = MountState::Unknown;
            cx.notify();
            return;
        };
        if target.kind == DockerKind::Image {
            pick.mount = MountState::Mounted(MountCheck {
                workdir: Some(IMAGE_WORKDIR.to_owned()),
                covered: Vec::new(),
            });
            cx.notify();
            return;
        }
        pick.mount = MountState::Checking;
        let docker = pick.docker(&folder);
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move { docker.mount_check(&folder, &target) })
                .await;
            this.update(cx, |this, cx| {
                let Some(dialog) = &mut this.new_project_dialog else {
                    return;
                };
                if dialog.docker.request != request {
                    return;
                }
                dialog.docker.mount = match answer {
                    Ok(check) if check.workdir.is_some() => MountState::Mounted(check),
                    Ok(_) => MountState::NotMounted,
                    Err(err) => MountState::Failed(err.to_string()),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Asks `wsl.exe` for the running distributions and picks the first.
    fn list_new_project_distributions(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let distros = cx.background_spawn(async { running_distributions() }).await;
            this.update(cx, |this, cx| {
                this.set_new_project_distributions(distros, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Takes over the running distributions and shows the first one.
    pub(super) fn set_new_project_distributions(
        &mut self,
        distros: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.new_project_dialog else {
            return;
        };
        let first = (!distros.is_empty()).then_some(0);
        dialog.distros = Some(distros);
        dialog.distro = None;
        if dialog.target == Target::Wsl {
            self.choose_new_project_distro(first, cx);
        }
        cx.notify();
    }

    /// Shows the home folder of a distribution (the root if it cannot be found).
    fn choose_new_project_distro(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.new_project_dialog else {
            return;
        };
        let Some(index) = index else {
            dialog.folder = None;
            dialog.entries.clear();
            dialog.selected = None;
            return;
        };
        let Some(name) = dialog.distros.as_ref().and_then(|d| d.get(index)).cloned() else {
            return;
        };
        dialog.distro = Some(index);
        dialog.folder = None;
        dialog.entries.clear();
        dialog.selected = None;
        dialog.loading = true;
        dialog.request += 1;
        let request = dialog.request;
        cx.spawn(async move |this, cx| {
            let home = cx
                .background_spawn(async move { distribution_home(&name) })
                .await;
            this.update(cx, |this, cx| {
                let current = this
                    .new_project_dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.request == request);
                if !current {
                    return;
                }
                match home {
                    Some(home) => this.show_new_project_folder(home, cx),
                    None => {
                        if let Some(dialog) = &mut this.new_project_dialog {
                            dialog.loading = false;
                            dialog.problem = Some("The distribution cannot be reached.".to_owned());
                        }
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Goes into the selected subfolder.
    fn enter_new_project_folder(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &self.new_project_dialog else {
            return;
        };
        if let Some(entry) = dialog.selected.and_then(|index| dialog.entries.get(index)) {
            let path = entry.path.clone();
            self.show_new_project_folder(path, cx);
        }
    }

    /// Goes to the parent folder.
    fn leave_new_project_folder(&mut self, cx: &mut Context<Self>) {
        let parent = self
            .new_project_dialog
            .as_ref()
            .and_then(|dialog| dialog.folder.as_deref())
            .and_then(parent_folder);
        if let Some(parent) = parent {
            self.show_new_project_folder(parent, cx);
        }
    }

    /// `Open`: opens the chosen folder as the project.
    pub(super) fn open_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self
            .new_project_dialog
            .as_ref()
            .and_then(NewProjectDialog::chosen)
        else {
            return;
        };
        let docker = match self.new_project_docker_target() {
            Ok(target) => target,
            Err(problem) => {
                if let Some(dialog) = &mut self.new_project_dialog {
                    dialog.problem = Some(problem);
                }
                cx.notify();
                return;
            }
        };
        if let Some(target) = docker {
            self.session
                .set_docker_target(project_key(&path), Some(target));
        }
        self.new_project_dialog = None;
        self.sync_focus(window, cx);
        self.open_project(&path, window, cx);
        cx.notify();
    }

    /// The container to save for the chosen folder: `None` for the other targets, and the reason
    /// why the dialog cannot open the folder while the choice is not complete.
    fn new_project_docker_target(&self) -> Result<Option<DockerTarget>, String> {
        let Some(dialog) = &self.new_project_dialog else {
            return Ok(None);
        };
        if dialog.target != Target::Docker {
            return Ok(None);
        }
        let pick = &dialog.docker;
        let workdir = match &pick.mount {
            MountState::Mounted(check) => check.workdir.clone(),
            MountState::NotMounted => {
                return Err("This folder is not mounted into the container.".to_owned());
            }
            MountState::Checking => return Err("Docker is still being asked.".to_owned()),
            MountState::Failed(message) => return Err(message.clone()),
            MountState::Unknown => None,
        };
        let workdir = workdir.ok_or_else(|| "Choose a service, container or image.".to_owned())?;
        pick.target(&workdir)
            .map(Some)
            .ok_or_else(|| "Choose a service, container or image.".to_owned())
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn new_project_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.new_project_dialog else {
            return false;
        };
        match event.keystroke.key.as_str() {
            "escape" => self.close_new_project_dialog(window, cx),
            "enter" => self.open_new_project(window, cx),
            "down" => {
                dialog.move_selection(true);
                self.docker_selection_changed(cx);
            }
            "up" => {
                dialog.move_selection(false);
                self.docker_selection_changed(cx);
            }
            "right" => self.enter_new_project_folder(cx),
            "left" | "backspace" => self.leave_new_project_folder(cx),
            "tab" => {
                let next = match dialog.target {
                    Target::Local => Target::Wsl,
                    Target::Wsl => Target::Docker,
                    Target::Docker => Target::Local,
                };
                self.set_new_project_target(next, cx);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn new_project_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.new_project_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let chip = |id: SharedString, text: SharedString, active: bool| {
            let mut chip = div()
                .id(id)
                .px(px(12.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .child(text);
            chip = if active {
                chip.bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
            } else {
                chip.hover(move |style| style.bg(hover))
            };
            chip
        };
        let mut targets = div().flex().flex_row().items_center().gap(px(8.0)).child(
            div()
                .w(px(72.0))
                .text_color(color(ui.menu_disabled_foreground))
                .child("Runs on:"),
        );
        for (target, label) in [
            (Target::Local, "Local"),
            (Target::Wsl, "WSL"),
            (Target::Docker, "Docker"),
        ] {
            targets = targets.child(
                chip(
                    format!("np-target-{label}").into(),
                    label.into(),
                    dialog.target == target,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.set_new_project_target(target, cx);
                })),
            );
        }
        let mut panel = div()
            .id("new-project-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(560.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(div().text_size(px(15.0)).child("New Project"))
            .child(targets);
        if dialog.target == Target::Wsl {
            let mut row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(72.0))
                        .text_color(color(ui.menu_disabled_foreground))
                        .child("Distribution:"),
                );
            match &dialog.distros {
                None => {
                    row = row.child(
                        div()
                            .text_color(color(ui.menu_disabled_foreground))
                            .child("Looking for running distributions\u{2026}"),
                    );
                }
                Some(distros) if distros.is_empty() => {
                    row = row.child(
                        div()
                            .text_color(color(ui.menu_disabled_foreground))
                            .child("No running WSL distribution found."),
                    );
                }
                Some(distros) => {
                    for (index, name) in distros.iter().enumerate() {
                        row = row.child(
                            chip(
                                format!("np-distro-{index}").into(),
                                name.clone().into(),
                                dialog.distro == Some(index),
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _window, cx| {
                                    this.choose_new_project_distro(Some(index), cx);
                                },
                            )),
                        );
                    }
                }
            }
            panel = panel.child(row);
        }
        if dialog.target == Target::Docker {
            let muted = color(ui.menu_disabled_foreground);
            let label = |text: &'static str| div().w(px(72.0)).text_color(muted).child(text);
            let mut kinds = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(label("Tools in:"));
            for (kind, text) in [
                (DockerKind::Service, "Compose service"),
                (DockerKind::Container, "Container"),
                (DockerKind::Image, "Image"),
            ] {
                kinds = kinds.child(
                    chip(
                        format!("np-docker-kind-{text}").into(),
                        text.into(),
                        dialog.docker.kind == kind,
                    )
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _window, cx| {
                            this.choose_docker_kind(kind, cx);
                        },
                    )),
                );
            }
            panel = panel.child(kinds);
            let mut sources = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(label("Name:"));
            match &dialog.docker.sources {
                None => {
                    sources = sources.child(div().text_color(muted).child("Asking Docker\u{2026}"));
                }
                Some(list) if list.is_empty() => {
                    sources =
                        sources.child(div().text_color(muted).child(match dialog.docker.kind {
                            DockerKind::Service => "No Compose service in this folder.",
                            DockerKind::Container => "No container found.",
                            DockerKind::Image => "No image found.",
                        }));
                }
                Some(list) => {
                    for (index, source) in list.iter().enumerate() {
                        sources = sources.child(
                            chip(
                                format!("np-docker-source-{index}").into(),
                                source.label.clone().into(),
                                dialog.docker.chosen == Some(index),
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _window, cx| {
                                    this.choose_docker_source(index, cx);
                                },
                            )),
                        );
                    }
                }
            }
            panel = panel.child(sources);
            let (text, warning) = mount_text(&dialog.docker.mount, dialog.docker.kind);
            if let Some(text) = text {
                panel = panel.child(div().text_color(muted).child(SharedString::from(text)));
            }
            if let Some(warning) = warning {
                panel = panel.child(
                    div()
                        .text_color(color(self.theme.editor.warning))
                        .child(SharedString::from(warning)),
                );
            }
        }
        let folder_text = dialog
            .folder
            .as_ref()
            .map(|folder| folder.to_string_lossy().into_owned())
            .unwrap_or_default();
        let can_go_up = dialog.folder.as_deref().and_then(parent_folder).is_some();
        let mut up = div()
            .id("np-up")
            .px(px(10.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.popup_border));
        up = if can_go_up {
            up.hover(move |style| style.bg(hover))
        } else {
            up.text_color(color(ui.menu_disabled_foreground))
        };
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    up.on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.leave_new_project_folder(cx);
                    }))
                    .child("\u{2191}"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(SharedString::from(folder_text)),
                ),
        );
        let mut list = div()
            .id("np-list")
            .flex()
            .flex_col()
            .h(px(260.0))
            .overflow_y_scroll()
            .track_scroll(&dialog.scroll)
            .border_1()
            .border_color(color(ui.popup_border))
            .rounded(px(4.0));
        for (index, entry) in dialog.entries.iter().enumerate() {
            let selected = dialog.selected == Some(index);
            let mut row = div()
                .id(SharedString::from(format!("np-row-{index}")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .h(px(24.0))
                .px(px(8.0))
                .flex_none();
            row = if selected {
                row.bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
            } else {
                row.hover(move |style| style.bg(hover))
            };
            list = list.child(
                row.on_click(cx.listener(move |this, event: &ClickEvent, _window, cx| {
                    if let Some(dialog) = &mut this.new_project_dialog {
                        dialog.selected = Some(index);
                    }
                    if event.click_count() >= 2 {
                        this.enter_new_project_folder(cx);
                    } else {
                        this.docker_selection_changed(cx);
                    }
                    cx.notify();
                }))
                .child(icon(
                    IconName::Folder,
                    SMALL_ICON_SIZE,
                    if selected {
                        color(ui.selection_foreground)
                    } else {
                        color(ui.foreground)
                    },
                ))
                .child(SharedString::from(entry.name.clone())),
            );
        }
        if dialog.entries.is_empty() {
            let text = if dialog.loading {
                "Loading\u{2026}"
            } else {
                "No subfolders"
            };
            list = list.child(
                div()
                    .p(px(8.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(text),
            );
        }
        panel = panel.child(list);
        if let Some(problem) = &dialog.problem {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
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
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(8.0))
                .child(button("np-cancel", "Cancel", false).on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| this.close_new_project_dialog(window, cx),
                )))
                .child(button("np-open", "Open", true).on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| this.open_new_project(window, cx),
                ))),
        );
        Some(
            div()
                .id("new-project-backdrop")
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
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }
}

/// What the dialog says about the folder in the container, and the warning for volumes that
/// cover parts of it.
fn mount_text(mount: &MountState, kind: DockerKind) -> (Option<String>, Option<String>) {
    match mount {
        MountState::Unknown => (None, None),
        MountState::Checking => (Some("Checking the mount\u{2026}".to_owned()), None),
        MountState::NotMounted => (
            Some(
                "This folder is not mounted into the container: choose another folder or one \
                 that the container mounts."
                    .to_owned(),
            ),
            None,
        ),
        MountState::Failed(message) => (Some(message.clone()), None),
        MountState::Mounted(check) => {
            let workdir = check.workdir.as_deref().unwrap_or(IMAGE_WORKDIR);
            let text = match kind {
                DockerKind::Image => {
                    format!("The folder is mounted at {workdir} for each command.")
                }
                _ => format!("Folder in the container: {workdir}"),
            };
            let warning = (!check.covered.is_empty()).then(|| {
                format!(
                    "A volume covers {}: what the container has there is not in this folder, so \
                     PHPR does not index it.",
                    check.covered.join(", ")
                )
            });
            (Some(text), warning)
        }
    }
}

/// The distribution to show when switching back to WSL: the one chosen before, else the first.
fn dialog_distro(dialog: &NewProjectDialog) -> Option<usize> {
    let count = dialog.distros.as_ref().map_or(0, Vec::len);
    dialog
        .distro
        .filter(|index| *index < count)
        .or((count > 0).then_some(0))
}
