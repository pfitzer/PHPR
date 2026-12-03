//! A keymap: the mapping from shortcuts to action ids.

use std::collections::HashMap;

use serde::Deserialize;

use crate::action::{ActionId, ActionRegistry, ContextFlag};
use crate::error::LoadError;
use crate::shortcut::Shortcut;

/// The platform family a keymap targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Platform {
    /// Windows and Linux share PhpStorm's `$default` keymap.
    WindowsLinux,
    /// macOS (`Mac OS X 10.5+` keymap in PhpStorm).
    Macos,
}

impl Platform {
    /// The platform PHPR was compiled for.
    pub const fn current() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::Macos
        } else {
            Platform::WindowsLinux
        }
    }
}

/// One shortcut bound to one action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// The shortcut.
    pub shortcut: Shortcut,
    /// The action it triggers.
    pub action: ActionId,
}

#[derive(Deserialize)]
struct KeymapFile {
    name: String,
    platform: Platform,
    bindings: Vec<BindingEntry>,
}

#[derive(Deserialize)]
struct BindingEntry {
    action: String,
    shortcuts: Vec<String>,
}

/// Two actions bound to the same shortcut, or a shortcut that is the prefix of a sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// The shortcut involved (for a prefix conflict: the single-stroke shortcut).
    pub shortcut: Shortcut,
    /// The actions that compete for it.
    pub actions: Vec<ActionId>,
}

/// A set of bindings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    name: String,
    platform: Platform,
    bindings: Vec<Binding>,
}

impl Keymap {
    /// PhpStorm's default keymap for Windows and Linux (embedded data file).
    ///
    /// # Errors
    /// Returns an error if the embedded data is malformed (guarded by a unit test).
    pub fn default_keymap() -> Result<Keymap, LoadError> {
        Keymap::from_json(include_str!("../data/default-keymap.json"))
    }

    /// A keymap without bindings.
    pub fn empty() -> Keymap {
        Keymap {
            name: String::new(),
            platform: Platform::current(),
            bindings: Vec::new(),
        }
    }

    /// Parses a keymap from JSON (`{"name", "platform", "bindings": [{"action", "shortcuts"}]}`).
    ///
    /// # Errors
    /// Returns an error for invalid JSON or an unparsable shortcut.
    pub fn from_json(json: &str) -> Result<Keymap, LoadError> {
        let file: KeymapFile = serde_json::from_str(json)?;
        let mut bindings = Vec::new();
        for entry in file.bindings {
            for text in &entry.shortcuts {
                let shortcut = text.parse().map_err(|source| LoadError::Shortcut {
                    action: entry.action.clone(),
                    shortcut: text.clone(),
                    source,
                })?;
                bindings.push(Binding {
                    shortcut,
                    action: ActionId::new(&entry.action),
                });
            }
        }
        Ok(Keymap {
            name: file.name,
            platform: file.platform,
            bindings,
        })
    }

    /// The keymap name (`$default`).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The platform family the keymap targets.
    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// All bindings in file order.
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// The shortcuts of an action in file order (the first one is shown in menus).
    pub fn shortcuts_of<'a>(&'a self, action: &'a ActionId) -> impl Iterator<Item = &'a Shortcut> {
        self.bindings
            .iter()
            .filter(move |b| &b.action == action)
            .map(|b| &b.shortcut)
    }

    /// Returns a copy where the bindings of `overrides` replace all bindings of the same actions.
    /// This is how user keymaps layer over the default keymap.
    #[must_use]
    pub fn with_overrides(&self, overrides: &Keymap) -> Keymap {
        let overridden: Vec<&ActionId> = overrides.bindings.iter().map(|b| &b.action).collect();
        let mut bindings: Vec<Binding> = self
            .bindings
            .iter()
            .filter(|b| !overridden.contains(&&b.action))
            .cloned()
            .collect();
        bindings.extend(overrides.bindings.iter().cloned());
        Keymap {
            name: overrides.name.clone(),
            platform: self.platform,
            bindings,
        }
    }

    /// Finds shortcuts bound to several actions and single strokes that are also the first stroke
    /// of a sequence (the resolver could not decide between them). Actions that require different
    /// focus targets (editor, project view, tool window) never conflict: PhpStorm binds e.g.
    /// `Ctrl+D` to `EditorDuplicate` in the editor and to `CompareTwoFiles` in the project view.
    pub fn conflicts(&self, registry: &ActionRegistry) -> Vec<Conflict> {
        let mut by_shortcut: Vec<(Shortcut, Vec<ActionId>)> = Vec::new();
        for binding in &self.bindings {
            match by_shortcut.iter_mut().find(|(s, _)| *s == binding.shortcut) {
                Some((_, actions)) => {
                    if !actions.contains(&binding.action) {
                        actions.push(binding.action.clone());
                    }
                }
                None => by_shortcut.push((binding.shortcut, vec![binding.action.clone()])),
            }
        }
        let mut conflicts: Vec<Conflict> = by_shortcut
            .iter()
            .filter_map(|(shortcut, actions)| {
                let overlapping: Vec<ActionId> = actions
                    .iter()
                    .filter(|a| {
                        actions
                            .iter()
                            .any(|b| a != &b && can_overlap(registry, a, b))
                    })
                    .cloned()
                    .collect();
                (overlapping.len() > 1).then_some(Conflict {
                    shortcut: *shortcut,
                    actions: overlapping,
                })
            })
            .collect();
        for (shortcut, actions) in &by_shortcut {
            if let Shortcut::Chord(stroke) = shortcut {
                let sequence_actions: Vec<ActionId> = by_shortcut
                    .iter()
                    .filter_map(|(s, a)| match s {
                        Shortcut::Sequence(first, _) if first == stroke => Some(a.clone()),
                        _ => None,
                    })
                    .flatten()
                    .collect();
                if !sequence_actions.is_empty() {
                    let mut all = actions.clone();
                    all.extend(sequence_actions);
                    conflicts.push(Conflict {
                        shortcut: *shortcut,
                        actions: all,
                    });
                }
            }
        }
        conflicts
    }

    /// The action ids used by this keymap that are not registered.
    pub fn unknown_actions(&self, registry: &ActionRegistry) -> Vec<ActionId> {
        let mut unknown: Vec<ActionId> = Vec::new();
        for binding in &self.bindings {
            if registry.get(&binding.action).is_none() && !unknown.contains(&binding.action) {
                unknown.push(binding.action.clone());
            }
        }
        unknown
    }

    /// Bindings indexed by their first keystroke, for the resolver.
    pub(crate) fn by_first_keystroke(&self) -> HashMap<crate::key::Keystroke, Vec<Binding>> {
        let mut map: HashMap<_, Vec<Binding>> = HashMap::new();
        for binding in &self.bindings {
            if let Some(first) = binding.shortcut.first_keystroke() {
                map.entry(first).or_default().push(binding.clone());
            }
        }
        map
    }
}

/// The focus targets that exclude each other: only one of them has the keyboard focus.
const FOCUS_FLAGS: [ContextFlag; 3] = [
    ContextFlag::EditorFocused,
    ContextFlag::ToolWindowFocused,
    ContextFlag::ProjectViewFocused,
];

/// Whether two actions can be enabled at the same time.
fn can_overlap(registry: &ActionRegistry, a: &ActionId, b: &ActionId) -> bool {
    let (Some(a), Some(b)) = (registry.get(a), registry.get(b)) else {
        return true;
    };
    let focus = |action: &crate::action::Action| {
        FOCUS_FLAGS
            .into_iter()
            .find(|f| action.requires.contains(f))
    };
    match (focus(a), focus(b)) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keymap(bindings: &str) -> Keymap {
        Keymap::from_json(&format!(
            r#"{{"name":"t","platform":"windows-linux","bindings":[{bindings}]}}"#
        ))
        .expect("keymap")
    }

    #[test]
    fn default_keymap_loads_and_has_known_bindings() {
        let keymap = Keymap::default_keymap().expect("default keymap");
        assert_eq!(keymap.name(), "$default");
        let first = |action: &str| {
            keymap
                .shortcuts_of(&action.into())
                .next()
                .map(ToString::to_string)
        };
        assert_eq!(first("GotoFile").as_deref(), Some("Ctrl+Shift+N"));
        assert_eq!(first("SearchEverywhere").as_deref(), Some("Double Shift"));
        assert_eq!(first("EditorDuplicate").as_deref(), Some("Ctrl+D"));
        assert_eq!(first("ReformatCode").as_deref(), Some("Ctrl+Alt+L"));
        assert_eq!(first("ShowSettings").as_deref(), Some("Ctrl+Alt+S"));
    }

    #[test]
    fn invalid_shortcut_reports_action() {
        let result = Keymap::from_json(
            r#"{"name":"t","platform":"windows-linux","bindings":[{"action":"X","shortcuts":["ctrl FOO"]}]}"#,
        );
        match result {
            Err(LoadError::Shortcut {
                action, shortcut, ..
            }) => {
                assert_eq!(action, "X");
                assert_eq!(shortcut, "ctrl FOO");
            }
            other => panic!("unexpected result: {other:?}"),
        }
    }

    #[test]
    fn detects_duplicate_and_prefix_conflicts() {
        let km = keymap(
            r#"{"action":"A","shortcuts":["ctrl N"]},
               {"action":"B","shortcuts":["ctrl N"]},
               {"action":"C","shortcuts":["ctrl K"]},
               {"action":"D","shortcuts":["ctrl K, ctrl C"]},
               {"action":"E","shortcuts":["ctrl E"]}"#,
        );
        let mut registry = ActionRegistry::new();
        for id in ["A", "B", "C", "D", "E"] {
            registry
                .register(crate::action::Action::new(id, "G", id, ""))
                .expect("register");
        }
        let conflicts = km.conflicts(&registry);
        assert_eq!(conflicts.len(), 2);
        assert_eq!(
            conflicts[0].actions,
            vec![ActionId::new("A"), ActionId::new("B")]
        );
        assert_eq!(
            conflicts[1].actions,
            vec![ActionId::new("C"), ActionId::new("D")]
        );
    }

    #[test]
    fn different_focus_targets_do_not_conflict() {
        let km = keymap(
            r#"{"action":"A","shortcuts":["ctrl D"]},{"action":"B","shortcuts":["ctrl D"]},{"action":"C","shortcuts":["ctrl D"]}"#,
        );
        let mut registry = ActionRegistry::new();
        let editor =
            crate::action::Action::new("A", "G", "A", "").requiring(ContextFlag::EditorFocused);
        let tree = crate::action::Action::new("B", "G", "B", "")
            .requiring(ContextFlag::ProjectViewFocused);
        let anywhere = crate::action::Action::new("C", "G", "C", "");
        for action in [editor, tree, anywhere] {
            registry.register(action).expect("register");
        }
        // A and B are exclusive, but C is enabled everywhere and overlaps with both.
        let conflicts = km.conflicts(&registry);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].actions.len(), 3);

        let mut registry = ActionRegistry::new();
        for (id, flag) in [
            ("A", ContextFlag::EditorFocused),
            ("B", ContextFlag::ProjectViewFocused),
        ] {
            registry
                .register(crate::action::Action::new(id, "G", id, "").requiring(flag))
                .expect("register");
        }
        let km = keymap(
            r#"{"action":"A","shortcuts":["ctrl D"]},{"action":"B","shortcuts":["ctrl D"]}"#,
        );
        assert!(km.conflicts(&registry).is_empty());
    }

    #[test]
    fn overrides_replace_all_bindings_of_an_action() {
        let base = keymap(
            r#"{"action":"A","shortcuts":["ctrl N","alt N"]},{"action":"B","shortcuts":["ctrl B"]}"#,
        );
        let user = keymap(r#"{"action":"A","shortcuts":["ctrl M"]}"#);
        let merged = base.with_overrides(&user);
        let a: Vec<String> = merged
            .shortcuts_of(&"A".into())
            .map(ToString::to_string)
            .collect();
        assert_eq!(a, vec!["Ctrl+M"]);
        assert_eq!(merged.shortcuts_of(&"B".into()).count(), 1);
    }
}
