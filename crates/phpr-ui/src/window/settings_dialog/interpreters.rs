//! The named PHP interpreters of the `PHP` page: the list that `CLI Interpreters` edits, the
//! interpreter a project chose, and the dialogs `CLI Interpreters` and `Configure Remote PHP
//! Interpreter` (#467). Choosing an interpreter fills the same state the page has always had
//! (the container in [`super::docker::DockerPage`], the path in the `php` field), so that Run,
//! tests and Debug read what they read before.

use phpr_project::DockerKind;
use phpr_settings::{PhpInterpreterEntry, PhpInterpreterKind};

use crate::text_field::TextField;

/// The kind as the settings file writes it.
pub(super) fn saved_kind(kind: DockerKind) -> phpr_settings::DockerKind {
    match kind {
        DockerKind::Service => phpr_settings::DockerKind::Service,
        DockerKind::Container => phpr_settings::DockerKind::Container,
        DockerKind::Image => phpr_settings::DockerKind::Image,
    }
}

/// The kind of a saved interpreter as the project crate names it.
pub(super) fn project_kind(kind: phpr_settings::DockerKind) -> DockerKind {
    match kind {
        phpr_settings::DockerKind::Service => DockerKind::Service,
        phpr_settings::DockerKind::Container => DockerKind::Container,
        phpr_settings::DockerKind::Image => DockerKind::Image,
    }
}

/// The text for the kind of a container interpreter, as PhpStorm names the types.
pub(super) fn kind_title(kind: DockerKind) -> &'static str {
    match kind {
        DockerKind::Service => "Docker Compose",
        DockerKind::Image => "Docker",
        DockerKind::Container => "Container",
    }
}

/// What the name of a container is called in the dialog of the type.
pub(super) fn kind_noun(kind: DockerKind) -> &'static str {
    match kind {
        DockerKind::Service => "Service",
        DockerKind::Image => "Image",
        DockerKind::Container => "Container",
    }
}

/// The interpreters of the settings and the choice of the project the dialog is about.
pub(super) struct Interpreters {
    /// Every interpreter of the settings, also those that other projects can see only.
    pub(super) all: Vec<PhpInterpreterEntry>,
    /// The key of the project; `None` on the Welcome screen.
    pub(super) key: Option<String>,
    /// The name of the interpreter the project uses; `None` is `Project Default`.
    pub(super) chosen: Option<String>,
    /// The path of `Project Default` as it was when the dialog opened.
    pub(super) default_path: String,
    /// The dialog `CLI Interpreters`, while it is open.
    pub(super) cli: Option<Cli>,
}

impl Interpreters {
    pub(super) fn new(
        all: Vec<PhpInterpreterEntry>,
        key: Option<String>,
        chosen: Option<String>,
        default_path: String,
    ) -> Interpreters {
        let mut interpreters = Interpreters {
            all,
            key,
            chosen: None,
            default_path,
            cli: None,
        };
        interpreters.chosen = chosen.filter(|name| interpreters.index_of(name).is_some());
        interpreters
    }

    /// The position of the interpreter called `name` that the project can see.
    pub(super) fn index_of(&self, name: &str) -> Option<usize> {
        self.visible()
            .into_iter()
            .find(|&i| self.all[i].name == name)
    }

    /// The positions of the interpreters the project can see: those for all projects and those
    /// that are visible only for it.
    pub(super) fn visible(&self) -> Vec<usize> {
        self.all
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                entry
                    .project
                    .as_ref()
                    .is_none_or(|project| Some(project) == self.key.as_ref())
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// The interpreter the project uses.
    pub(super) fn chosen_entry(&self) -> Option<&PhpInterpreterEntry> {
        self.chosen
            .as_ref()
            .and_then(|name| self.index_of(name))
            .map(|index| &self.all[index])
    }

    /// `base`, or `base (2)`, `base (3)`... if a name is taken (not by the entry `except`).
    pub(super) fn unique_name(&self, base: &str, except: Option<usize>) -> String {
        let base = base.trim();
        let base = if base.is_empty() { "PHP" } else { base };
        let taken = |name: &str| {
            self.all
                .iter()
                .enumerate()
                .any(|(index, entry)| Some(index) != except && entry.name == name)
        };
        if !taken(base) {
            return base.to_owned();
        }
        (2..)
            .map(|n| format!("{base} ({n})"))
            .find(|name| !taken(name))
            .unwrap_or_else(|| base.to_owned())
    }

    /// Adds an interpreter for all projects under a name that is free; returns its position.
    pub(super) fn add(&mut self, name: &str, kind: PhpInterpreterKind) -> usize {
        let name = self.unique_name(name, None);
        self.all.push(PhpInterpreterEntry {
            name,
            project: None,
            kind,
        });
        self.all.len() - 1
    }

    /// Copies the interpreter at `index` (`Copy`), under a new name.
    pub(super) fn copy(&mut self, index: usize) -> Option<usize> {
        let mut entry = self.all.get(index)?.clone();
        entry.name = self.unique_name(&format!("{} copy", entry.name), None);
        self.all.push(entry);
        Some(self.all.len() - 1)
    }

    /// Removes the interpreter at `index`; a project that uses it falls back to `Project Default`.
    pub(super) fn remove(&mut self, index: usize) {
        if index >= self.all.len() {
            return;
        }
        let removed = self.all.remove(index);
        if self.chosen.as_deref() == Some(removed.name.as_str()) {
            self.chosen = None;
        }
    }

    /// Renames the interpreter at `index`; the name stays unique and not empty. A project that
    /// uses it keeps using it.
    pub(super) fn rename(&mut self, index: usize, name: &str) {
        let Some(old) = self.all.get(index).map(|entry| entry.name.clone()) else {
            return;
        };
        let new = self.unique_name(name, Some(index));
        if self.chosen.as_deref() == Some(old.as_str()) {
            self.chosen = Some(new.clone());
        }
        self.all[index].name = new;
    }

    /// `Visible only for this project`.
    pub(super) fn set_project_only(&mut self, index: usize, only: bool) {
        let key = self.key.clone();
        if let Some(entry) = self.all.get_mut(index) {
            entry.project = if only { key } else { None };
        }
    }
}

/// Which text field of the dialog `CLI Interpreters` has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CliField {
    /// `Name:`.
    Name,
    /// `PHP executable:` of a local interpreter.
    Path,
}

/// The dialog `CLI Interpreters`: the list at the left, the interpreter at the right.
pub(super) struct Cli {
    /// The list and the choice as they were when the dialog opened, for `Cancel`.
    pub(super) snapshot: (Vec<PhpInterpreterEntry>, Option<String>),
    /// The position in [`Interpreters::all`] of the selected interpreter.
    pub(super) selected: Option<usize>,
    pub(super) field: CliField,
    pub(super) name: TextField,
    pub(super) path: TextField,
    /// `Configure Remote PHP Interpreter`, while it is open.
    pub(super) remote: Option<Remote>,
}

impl Cli {
    pub(super) fn new(interpreters: &Interpreters) -> Cli {
        let mut cli = Cli {
            snapshot: (interpreters.all.clone(), interpreters.chosen.clone()),
            selected: None,
            field: CliField::Name,
            name: TextField::new(),
            path: TextField::new(),
            remote: None,
        };
        let first = interpreters
            .chosen_entry()
            .and_then(|entry| interpreters.index_of(&entry.name))
            .or_else(|| interpreters.visible().first().copied());
        cli.select(interpreters, first);
        cli
    }

    /// Selects the interpreter at `index` and shows its values in the fields.
    pub(super) fn select(&mut self, interpreters: &Interpreters, index: Option<usize>) {
        self.selected = index.filter(|&i| i < interpreters.all.len());
        let entry = self.selected.map(|i| &interpreters.all[i]);
        self.name = TextField::with_text(entry.map_or("", |entry| entry.name.as_str()));
        self.path = TextField::with_text(match entry.map(|entry| &entry.kind) {
            Some(PhpInterpreterKind::Local { path }) => path.as_str(),
            _ => "",
        });
        self.field = CliField::Name;
    }

    /// The field that has the keyboard, if the selected interpreter has it.
    pub(super) fn active_field(&mut self, interpreters: &Interpreters) -> Option<&mut TextField> {
        let entry = &interpreters.all[self.selected?];
        match self.field {
            CliField::Name => Some(&mut self.name),
            CliField::Path if matches!(entry.kind, PhpInterpreterKind::Local { .. }) => {
                Some(&mut self.path)
            }
            CliField::Path => None,
        }
    }
}

/// The dialog `Configure Remote PHP Interpreter`: the type and the name of the container.
pub(super) struct Remote {
    /// `Docker Compose`, `Docker` or `Container`.
    pub(super) kind: DockerKind,
    /// The service, image or container.
    pub(super) name: TextField,
    /// The names Docker lists for `kind`; `None` until it answered.
    pub(super) sources: Option<Vec<String>>,
    /// What went wrong when asking Docker.
    pub(super) problem: Option<String>,
    /// Counts the questions to Docker, so that an answer to an older one is ignored.
    pub(super) generation: u64,
    /// Another program in place of `docker` (tests use a stand-in).
    pub(super) program: Option<String>,
}

impl Remote {
    pub(super) fn new() -> Remote {
        Remote {
            kind: DockerKind::Service,
            name: TextField::new(),
            sources: None,
            problem: None,
            generation: 0,
            program: None,
        }
    }

    /// The interpreter that `OK` adds, with its default name (`Docker Compose: web`); none while
    /// no name is typed.
    pub(super) fn result(&self) -> Option<(String, PhpInterpreterKind)> {
        let name = self.name.text().trim().to_owned();
        (!name.is_empty()).then(|| {
            (
                format!("{}: {name}", kind_title(self.kind)),
                PhpInterpreterKind::Docker {
                    kind: saved_kind(self.kind),
                    name,
                },
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(name: &str, project: Option<&str>) -> PhpInterpreterEntry {
        PhpInterpreterEntry {
            name: name.to_owned(),
            project: project.map(str::to_owned),
            kind: PhpInterpreterKind::Local {
                path: format!("/usr/bin/{name}"),
            },
        }
    }

    fn interpreters() -> Interpreters {
        Interpreters::new(
            vec![
                local("a", None),
                local("b", Some("/p")),
                local("c", Some("/other")),
            ],
            Some("/p".to_owned()),
            Some("b".to_owned()),
            String::new(),
        )
    }

    #[test]
    fn a_project_sees_the_interpreters_for_all_and_its_own() {
        let list = interpreters();
        assert_eq!(list.visible(), [0, 1]);
        assert_eq!(list.index_of("c"), None);
        assert_eq!(list.chosen_entry().map(|e| e.name.as_str()), Some("b"));
        // A choice that is gone or that the project cannot see is no choice.
        let gone = Interpreters::new(
            list.all.clone(),
            Some("/p".to_owned()),
            Some("c".into()),
            String::new(),
        );
        assert_eq!(gone.chosen, None);
    }

    #[test]
    fn names_are_unique_and_not_empty() {
        let mut list = interpreters();
        let kind = PhpInterpreterKind::Local {
            path: String::new(),
        };
        let first = list.add("a", kind.clone());
        assert_eq!(list.all[first].name, "a (2)");
        let second = list.add("a", kind);
        assert_eq!(list.all[second].name, "a (3)");
        assert_eq!(list.unique_name("  ", None), "PHP");
        let copy = list.copy(0).unwrap();
        assert_eq!(list.all[copy].name, "a copy");
        assert_eq!(list.all[copy].kind, list.all[0].kind);
    }

    #[test]
    fn renaming_keeps_the_choice_and_removing_drops_it() {
        let mut list = interpreters();
        list.rename(1, "PHP 8.4");
        assert_eq!(list.chosen.as_deref(), Some("PHP 8.4"));
        // Keeping the own name is not a clash with itself; another's name is.
        list.rename(1, "PHP 8.4");
        assert_eq!(list.all[1].name, "PHP 8.4");
        list.rename(1, "a");
        assert_eq!(list.all[1].name, "a (2)");
        assert_eq!(list.chosen.as_deref(), Some("a (2)"));
        list.remove(1);
        assert_eq!(list.chosen, None);
        assert_eq!(list.all.len(), 2);
    }

    #[test]
    fn visible_only_for_this_project_sets_and_clears_the_project() {
        let mut list = interpreters();
        list.set_project_only(0, true);
        assert_eq!(list.all[0].project.as_deref(), Some("/p"));
        list.set_project_only(0, false);
        assert_eq!(list.all[0].project, None);
    }

    #[test]
    fn the_remote_dialog_makes_a_named_interpreter_once_a_name_is_typed() {
        let mut remote = Remote::new();
        assert_eq!(remote.result(), None);
        remote.name = TextField::with_text(" web ");
        let (name, kind) = remote.result().unwrap();
        assert_eq!(name, "Docker Compose: web");
        assert_eq!(
            kind,
            PhpInterpreterKind::Docker {
                kind: phpr_settings::DockerKind::Service,
                name: "web".to_owned()
            }
        );
        remote.kind = DockerKind::Image;
        assert_eq!(remote.result().unwrap().0, "Docker: web");
    }
}
