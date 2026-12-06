//! Actions: named, user-triggerable commands with metadata, an enabled state and a handler.
//!
//! Everything the user can trigger (menu items, shortcuts, palettes) goes through an action,
//! identified by the same ID PhpStorm uses (`GotoFile`, `EditorDuplicate`, ...).

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use serde::Deserialize;

use crate::error::{DispatchError, LoadError};

/// The identifier of an action, as in PhpStorm's `plugin.xml` / keymaps (e.g. `GotoFile`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActionId(Arc<str>);

impl ActionId {
    /// Creates an id.
    pub fn new(id: &str) -> ActionId {
        ActionId(Arc::from(id))
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for ActionId {
    fn from(id: &str) -> ActionId {
        ActionId::new(id)
    }
}

impl fmt::Display for ActionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A fact about the current UI state that decides whether an action is enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextFlag {
    /// A project is open.
    ProjectOpen,
    /// A text editor has the keyboard focus.
    EditorFocused,
    /// A tool window has the keyboard focus.
    ToolWindowFocused,
    /// The project tree has the keyboard focus.
    ProjectViewFocused,
    /// A modal dialog is showing.
    ModalDialog,
}

impl ContextFlag {
    const fn bit(self) -> u16 {
        1 << self as u8
    }
}

/// The UI state used to evaluate enabled predicates and shortcut resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Context(u16);

impl Context {
    /// An empty context: nothing focused, no project open.
    pub const EMPTY: Context = Context(0);

    /// Returns a copy with `flag` set.
    #[must_use]
    pub fn with(self, flag: ContextFlag) -> Context {
        Context(self.0 | flag.bit())
    }

    /// Whether `flag` is set.
    pub fn contains(self, flag: ContextFlag) -> bool {
        self.0 & flag.bit() != 0
    }
}

/// The information passed to an action handler.
#[derive(Debug, Clone)]
pub struct ActionEvent {
    /// The action being performed.
    pub action: ActionId,
    /// The UI state at the time of dispatch.
    pub context: Context,
}

/// Performs an action.
pub type Handler = Arc<dyn Fn(&ActionEvent) + Send + Sync>;
/// Decides whether an action is enabled in a context (in addition to its required flags).
pub type Predicate = Arc<dyn Fn(&Context) -> bool + Send + Sync>;

/// An action with its metadata.
#[derive(Clone)]
pub struct Action {
    /// The PhpStorm action id.
    pub id: ActionId,
    /// The menu group the action belongs to (`File`, `Edit`, `Navigate`, ...).
    pub group: String,
    /// The text shown in menus, without the mnemonic marker.
    pub text: String,
    /// The mnemonic character (underlined in menus), if the text has one.
    pub mnemonic: Option<char>,
    /// A one-line description shown in the status bar and Search Everywhere.
    pub description: String,
    /// Flags that must all be set for the action to be enabled.
    pub requires: Vec<ContextFlag>,
    /// The checked state of a toggle action (`None` for ordinary actions).
    pub toggled: Option<bool>,
    predicate: Option<Predicate>,
    handler: Option<Handler>,
}

impl fmt::Debug for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Action")
            .field("id", &self.id)
            .field("text", &self.text)
            .field("requires", &self.requires)
            .field("has_handler", &self.handler.is_some())
            .finish_non_exhaustive()
    }
}

impl Action {
    /// Creates an action. A `_` in `text` marks the mnemonic (PhpStorm's `_File` convention).
    pub fn new(id: &str, group: &str, text: &str, description: &str) -> Action {
        let (text, mnemonic) = split_mnemonic(text);
        Action {
            id: ActionId::new(id),
            group: group.to_owned(),
            text,
            mnemonic,
            description: description.to_owned(),
            requires: Vec::new(),
            toggled: None,
            predicate: None,
            handler: None,
        }
    }

    /// Requires `flag` to be set in the context.
    #[must_use]
    pub fn requiring(mut self, flag: ContextFlag) -> Action {
        self.requires.push(flag);
        self
    }

    /// Whether the action is enabled in `context`.
    pub fn is_enabled(&self, context: &Context) -> bool {
        self.requires.iter().all(|flag| context.contains(*flag))
            && self
                .predicate
                .as_ref()
                .is_none_or(|predicate| predicate(context))
    }
}

/// Splits `_Save All` into (`Save All`, `Some('S')`).
pub(crate) fn split_mnemonic(text: &str) -> (String, Option<char>) {
    match text.find('_') {
        Some(index) => {
            let mut rest = text[index + 1..].chars();
            let mnemonic = rest.next();
            let mut plain = text[..index].to_owned();
            if let Some(c) = mnemonic {
                plain.push(c);
            }
            plain.push_str(rest.as_str());
            (plain, mnemonic)
        }
        None => (text.to_owned(), None),
    }
}

/// What happened when an action was dispatched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchOutcome {
    /// The handler ran.
    Handled,
    /// The action exists but is disabled in this context.
    Disabled,
    /// The action exists and is enabled, but no feature has attached a handler yet.
    NoHandler,
}

#[derive(Deserialize)]
struct CatalogFile {
    actions: Vec<CatalogEntry>,
}

#[derive(Deserialize)]
struct CatalogEntry {
    id: String,
    group: String,
    text: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    requires: Vec<String>,
}

/// All known actions, in registration order.
#[derive(Debug, Default, Clone)]
pub struct ActionRegistry {
    actions: Vec<Action>,
    index: HashMap<ActionId, usize>,
}

impl ActionRegistry {
    /// An empty registry.
    pub fn new() -> ActionRegistry {
        ActionRegistry::default()
    }

    /// The registry of all actions PHPR knows metadata for (embedded catalog).
    ///
    /// # Errors
    /// Returns an error if the embedded catalog is malformed (guarded by a unit test).
    pub fn builtin() -> Result<ActionRegistry, LoadError> {
        ActionRegistry::from_catalog(include_str!("../data/actions.json"))
    }

    /// Builds a registry from a JSON catalog (`{"actions": [{"id", "group", "text", ...}]}`).
    ///
    /// # Errors
    /// Returns an error for invalid JSON, unknown context flags or duplicate ids.
    pub fn from_catalog(json: &str) -> Result<ActionRegistry, LoadError> {
        let file: CatalogFile = serde_json::from_str(json)?;
        let mut registry = ActionRegistry::new();
        for entry in file.actions {
            let mut action = Action::new(&entry.id, &entry.group, &entry.text, &entry.description);
            for flag in &entry.requires {
                let parsed: ContextFlag = serde_json::from_value(serde_json::Value::String(
                    flag.clone(),
                ))
                .map_err(|_| LoadError::UnknownContext {
                    action: entry.id.clone(),
                    flag: flag.clone(),
                })?;
                action.requires.push(parsed);
            }
            registry.register(action)?;
        }
        Ok(registry)
    }

    /// Registers an action.
    ///
    /// # Errors
    /// Returns [`LoadError::DuplicateAction`] if the id is already registered.
    pub fn register(&mut self, action: Action) -> Result<(), LoadError> {
        if self.index.contains_key(&action.id) {
            return Err(LoadError::DuplicateAction(action.id.to_string()));
        }
        self.index.insert(action.id.clone(), self.actions.len());
        self.actions.push(action);
        Ok(())
    }

    /// The action with this id.
    pub fn get(&self, id: &ActionId) -> Option<&Action> {
        self.index.get(id).map(|&i| &self.actions[i])
    }

    /// All actions in registration order.
    pub fn iter(&self) -> impl Iterator<Item = &Action> {
        self.actions.iter()
    }

    /// The number of registered actions.
    pub fn len(&self) -> usize {
        self.actions.len()
    }

    /// Whether no action is registered.
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    /// Whether the action exists and is enabled in `context`.
    pub fn is_enabled(&self, id: &ActionId, context: &Context) -> bool {
        self.get(id)
            .is_some_and(|action| action.is_enabled(context))
    }

    /// Whether the action is enabled in `context` and a feature has attached a handler to it.
    /// Menus show actions without a handler as unavailable.
    pub fn is_available(&self, id: &ActionId, context: &Context) -> bool {
        self.get(id)
            .is_some_and(|action| action.handler.is_some() && action.is_enabled(context))
    }

    /// Sets the checked state of a toggle action (`None` makes it an ordinary action).
    ///
    /// # Errors
    /// Returns [`DispatchError::Unknown`] if the action is not registered.
    pub fn set_toggled(
        &mut self,
        id: &ActionId,
        toggled: Option<bool>,
    ) -> Result<(), DispatchError> {
        self.action_mut(id)?.toggled = toggled;
        Ok(())
    }

    /// Replaces the text shown in menus, for actions whose text follows a state ("Start Listening"
    /// / "Stop Listening"). The text has no mnemonic marker.
    ///
    /// # Errors
    /// Returns [`DispatchError::Unknown`] if the action is not registered.
    pub fn set_text(&mut self, id: &ActionId, text: &str) -> Result<(), DispatchError> {
        self.action_mut(id)?.text = text.to_owned();
        Ok(())
    }

    /// Attaches the handler that performs the action.
    ///
    /// # Errors
    /// Returns [`DispatchError::Unknown`] if the action is not registered.
    pub fn set_handler(&mut self, id: &ActionId, handler: Handler) -> Result<(), DispatchError> {
        self.action_mut(id)?.handler = Some(handler);
        Ok(())
    }

    /// Adds an enabled predicate on top of the required context flags.
    ///
    /// # Errors
    /// Returns [`DispatchError::Unknown`] if the action is not registered.
    pub fn set_predicate(
        &mut self,
        id: &ActionId,
        predicate: Predicate,
    ) -> Result<(), DispatchError> {
        self.action_mut(id)?.predicate = Some(predicate);
        Ok(())
    }

    fn action_mut(&mut self, id: &ActionId) -> Result<&mut Action, DispatchError> {
        let index = *self
            .index
            .get(id)
            .ok_or_else(|| DispatchError::Unknown(id.to_string()))?;
        Ok(&mut self.actions[index])
    }

    /// Performs the action if it is enabled in `context`.
    ///
    /// # Errors
    /// Returns [`DispatchError::Unknown`] if the action is not registered.
    pub fn dispatch(
        &self,
        id: &ActionId,
        context: &Context,
    ) -> Result<DispatchOutcome, DispatchError> {
        let action = self
            .get(id)
            .ok_or_else(|| DispatchError::Unknown(id.to_string()))?;
        if !action.is_enabled(context) {
            return Ok(DispatchOutcome::Disabled);
        }
        match &action.handler {
            Some(handler) => {
                handler(&ActionEvent {
                    action: id.clone(),
                    context: *context,
                });
                Ok(DispatchOutcome::Handled)
            }
            None => Ok(DispatchOutcome::NoHandler),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn mnemonics_are_extracted() {
        assert_eq!(
            split_mnemonic("_Save All"),
            ("Save All".to_owned(), Some('S'))
        );
        assert_eq!(
            split_mnemonic("Se_ttings…"),
            ("Settings…".to_owned(), Some('t'))
        );
        assert_eq!(split_mnemonic("Plain"), ("Plain".to_owned(), None));
    }

    #[test]
    fn builtin_catalog_loads() {
        let registry = ActionRegistry::builtin().expect("catalog");
        assert!(registry.len() > 80);
        let goto_file = registry.get(&"GotoFile".into()).expect("GotoFile");
        assert_eq!(goto_file.text, "Go to File…");
        assert_eq!(goto_file.mnemonic, None);
        let save_all = registry.get(&"SaveAll".into()).expect("SaveAll");
        assert_eq!(save_all.text, "Save All");
        assert_eq!(save_all.mnemonic, Some('S'));
    }

    #[test]
    fn duplicate_ids_are_rejected() {
        let mut registry = ActionRegistry::new();
        registry
            .register(Action::new("A", "G", "A", ""))
            .expect("first");
        assert!(matches!(
            registry.register(Action::new("A", "G", "A", "")),
            Err(LoadError::DuplicateAction(_))
        ));
    }

    #[test]
    fn unknown_context_flag_is_rejected() {
        let json = r#"{"actions":[{"id":"A","group":"G","text":"A","requires":["nope"]}]}"#;
        assert!(matches!(
            ActionRegistry::from_catalog(json),
            Err(LoadError::UnknownContext { .. })
        ));
    }

    #[test]
    fn dispatch_respects_enabled_state() {
        let mut registry = ActionRegistry::new();
        registry
            .register(
                Action::new("Dup", "Edit", "Duplicate", "").requiring(ContextFlag::EditorFocused),
            )
            .expect("register");
        let id = ActionId::new("Dup");
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        registry
            .set_handler(
                &id,
                Arc::new(move |_| {
                    counter.fetch_add(1, Ordering::SeqCst);
                }),
            )
            .expect("handler");

        let editor = Context::EMPTY.with(ContextFlag::EditorFocused);
        assert_eq!(
            registry.dispatch(&id, &Context::EMPTY),
            Ok(DispatchOutcome::Disabled)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            registry.dispatch(&id, &editor),
            Ok(DispatchOutcome::Handled)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        registry
            .set_predicate(&id, Arc::new(|_| false))
            .expect("predicate");
        assert_eq!(
            registry.dispatch(&id, &editor),
            Ok(DispatchOutcome::Disabled)
        );
    }

    #[test]
    fn dispatch_without_handler_and_unknown() {
        let registry = ActionRegistry::builtin().expect("catalog");
        assert_eq!(
            registry.dispatch(&"GotoFile".into(), &Context::EMPTY),
            Ok(DispatchOutcome::NoHandler)
        );
        assert_eq!(
            registry.dispatch(&"NoSuchAction".into(), &Context::EMPTY),
            Err(DispatchError::Unknown("NoSuchAction".to_owned()))
        );
    }
}
