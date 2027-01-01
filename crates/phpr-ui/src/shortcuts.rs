//! Bridge between GPUI key events and the action system of `phpr-keymap`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::search_everywhere::ActionEntry;
use gpui_kit::gpui;
use phpr_keymap::{
    Action, ActionId, ActionRegistry, Context, ContextFlag, DispatchOutcome,
    DoubleModifierDetector, Key, Keymap, KeymapResolver, Keystroke, LoadError, Modifier, Modifiers,
    RegistryHost, Resolution,
};

/// How many recent projects `File | Recent Projects` lists.
pub(crate) const MENU_PROJECTS: usize = 10;

/// The action that opens the `index`-th recent project of the menu.
pub(crate) fn recent_project_action(index: usize) -> String {
    format!("OpenRecentProject{index}")
}

/// `File | Recent Projects | Clear List`.
pub(crate) const CLEAR_RECENT_PROJECTS: &str = "ClearRecentProjects";

/// `Open` in the context menu of a recent project of the Welcome screen.
pub(crate) const WELCOME_OPEN: &str = "PHPR.WelcomeOpen";

/// `Remove from Welcome Screen` in that menu.
pub(crate) const WELCOME_REMOVE: &str = "PHPR.WelcomeRemove";

/// The entries of the context menu of a recent project.
pub(crate) const WELCOME_ACTIONS: [&str; 2] = [WELCOME_OPEN, WELCOME_REMOVE];

/// Actions the window implements itself. Their handlers only queue the id; the window drains the
/// queue with [`Shortcuts::take_performed`] and applies the change to its own state.
const WINDOW_ACTIONS: [&str; 126] = [
    "PhprCsFixerFixFile",
    "ComposerInstallAction",
    "ComposerUpdateAction",
    "ComposerValidateAction",
    "ComposerDumpAutoloadAction",
    "ComposerDryRunUpdate",
    "ComposerStatusAction",
    "ComposerLicensesAction",
    "ComposerDiagnoseAction",
    "ComposerSelfUpdateAction",
    "ComposerClearCacheAction",
    "com.jetbrains.php.composer.ComposerInitSupportAction",
    "ComposerShowLogAction",
    "ComposerAddDependencyAction",
    crate::desktop_entry::ACTION,
    "PhprDebugPathMappings",
    "EvaluateExpression",
    "StepOver",
    "StepInto",
    "StepOut",
    "RunToCursor",
    "ShowExecutionPoint",
    "ToggleLineBreakpoint",
    "Resume",
    "Stop",
    "Run",
    "RunClass",
    "Rerun",
    "PhprRunAllTests",
    "ChooseRunConfiguration",
    "ChooseDebugConfiguration",
    "editRunConfigurations",
    "Debug",
    "DebugClass",
    "PhpListenDebugAction",
    "ChangesView.Revert",
    "Git.Fetch",
    "Git.Pull",
    "Vcs.UpdateProject",
    "Git.Branches",
    "SplitVertically",
    "SplitHorizontally",
    "MoveTabRight",
    "MoveTabDown",
    "NextSplitter",
    "Unsplit",
    "UnsplitAll",
    "ChangeSplitOrientation",
    "PrevSplitter",
    "Git.Stash",
    "Git.Show.Stash",
    "Git.Show.WorkingTrees",
    "Git.CreateNewWorkingTree",
    "Vcs.ShowTabbedFileHistory",
    "Annotate",
    "NewElement",
    "NewScratchFile",
    "Vcs.Push",
    "CheckinProject",
    "SearchEverywhere",
    "GotoAction",
    "ShowLog",
    "EditorToggleUseSoftWraps",
    "EditorToggleShowWhitespaces",
    "EditorToggleShowIndentLines",
    "EditorToggleShowLineNumbers",
    "GotoLine",
    "Back",
    "Forward",
    "RecentLocations",
    "JumpToLastChange",
    "ToggleBookmark",
    "ToggleBookmarkWithMnemonic",
    "ShowBookmarks",
    "GotoBookmark0",
    "GotoBookmark1",
    "GotoBookmark2",
    "GotoBookmark3",
    "GotoBookmark4",
    "GotoBookmark5",
    "GotoBookmark6",
    "GotoBookmark7",
    "GotoBookmark8",
    "GotoBookmark9",
    "Find",
    "Replace",
    "FindNext",
    "FindPrevious",
    "PasteMultiple",
    "NextTab",
    "PreviousTab",
    "PinActiveEditorTab",
    "Switcher",
    "CloseAllEditorsButActive",
    "CloseAllEditors",
    "CloseAllUnpinnedEditors",
    "CloseAllToTheLeft",
    "CloseAllToTheRight",
    "Exit",
    "GotoFile",
    "RenameElement",
    "ReformatCode",
    "QuickJavaDoc",
    "ParameterInfo",
    "OptimizeImports",
    "ShowIntentionActions",
    "ExtractMethod",
    "IntroduceVariable",
    "GotoNextError",
    "GotoPreviousError",
    "GotoClass",
    "GotoSymbol",
    "GotoDeclaration",
    "FindUsages",
    "ShowUsages",
    "HighlightUsagesInFile",
    "FindInPath",
    "ReplaceInPath",
    "OpenFile",
    "CloseProject",
    "CloseContent",
    "CloseActiveTab",
    "ShowSettings",
    "HideAllWindows",
    "HideActiveWindow",
    "ViewStatusBar",
];

/// Where the keyboard focus is; it decides which context-dependent shortcuts apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// The editor.
    Editor,
    /// A tool window other than the Project view.
    ToolWindow,
    /// The Project tool window.
    ProjectView,
    /// A popup (Go to File, ...) that takes all keyboard input.
    Popup,
}

/// Converts a GPUI keystroke into a keymap keystroke. Returns `None` for keys the keymap does not
/// know (dead keys, media keys, ...).
pub fn keystroke_from_gpui(keystroke: &gpui::Keystroke) -> Option<Keystroke> {
    let mut modifiers = Modifiers::NONE;
    for (held, modifier) in [
        (keystroke.modifiers.control, Modifier::Ctrl),
        (keystroke.modifiers.alt, Modifier::Alt),
        (keystroke.modifiers.shift, Modifier::Shift),
        (keystroke.modifiers.platform, Modifier::Meta),
    ] {
        if held {
            modifiers = modifiers.with(modifier);
        }
    }
    Some(Keystroke::new(
        modifiers,
        Key::from_platform_name(&keystroke.key)?,
    ))
}

/// The modifiers that went from released to pressed between two states.
pub fn newly_pressed(before: &gpui::Modifiers, after: &gpui::Modifiers) -> Vec<Modifier> {
    [
        (before.control, after.control, Modifier::Ctrl),
        (before.alt, after.alt, Modifier::Alt),
        (before.shift, after.shift, Modifier::Shift),
        (before.platform, after.platform, Modifier::Meta),
    ]
    .into_iter()
    .filter(|(was, is, _)| !was && *is)
    .map(|(_, _, modifier)| modifier)
    .collect()
}

/// Keyboard handling of a window: resolves key events to actions and dispatches them.
pub struct Shortcuts {
    registry: ActionRegistry,
    keymap: Keymap,
    resolver: KeymapResolver,
    performed: Arc<Mutex<Vec<ActionId>>>,
    double: DoubleModifierDetector,
    modifiers: gpui::Modifiers,
    started: Instant,
    focus: Focus,
}

impl Shortcuts {
    /// Creates the handler with the built-in action catalog and PhpStorm's default keymap.
    ///
    /// # Errors
    /// Returns an error if the embedded catalog or keymap is malformed.
    pub fn new() -> Result<Shortcuts, LoadError> {
        let mut registry = ActionRegistry::builtin()?;
        let keymap = Keymap::default_keymap()?;
        let performed = Arc::new(Mutex::new(Vec::new()));
        // The entries of `File | Recent Projects` are not in the catalog: the window words them
        // after the list of projects.
        let mut dynamic: Vec<String> = (0..MENU_PROJECTS).map(recent_project_action).collect();
        dynamic.push(CLEAR_RECENT_PROJECTS.to_owned());
        for id in &dynamic {
            let text = if id == CLEAR_RECENT_PROJECTS {
                "Clear List"
            } else {
                "Recent project"
            };
            if let Err(err) = registry.register(Action::new(id, "File", text, "")) {
                tracing::warn!(%err, "failed to register a recent projects action");
            }
        }
        // Entries of the context menu of the Welcome screen; the menu performs them itself.
        for (id, text) in [
            (WELCOME_OPEN, "Open"),
            (WELCOME_REMOVE, "Remove from Welcome Screen"),
        ] {
            if let Err(err) = registry.register(Action::new(id, "File", text, "")) {
                tracing::warn!(%err, "failed to register a Welcome screen action");
            }
        }
        for id in WINDOW_ACTIONS
            .into_iter()
            .chain(crate::tool_window::ACTIVATE_ACTIONS)
            .chain(crate::editor_view::EDITOR_ACTIONS)
            // Elsewhere the action stays without a handler, so it is never offered.
            .filter(|id| *id != crate::desktop_entry::ACTION || crate::desktop_entry::SUPPORTED)
            .map(str::to_owned)
            .chain(dynamic)
        {
            let id = ActionId::new(&id);
            let queue = Arc::clone(&performed);
            let attached = registry.set_handler(
                &id,
                Arc::new(move |event| {
                    if let Ok(mut queue) = queue.lock() {
                        queue.push(event.action.clone());
                    }
                }),
            );
            if let Err(err) = attached {
                tracing::warn!(%err, "window action missing from the catalog");
            }
        }
        // `View | Appearance | Status Bar` is a check item.
        if let Err(err) = registry.set_toggled(&ActionId::new("ViewStatusBar"), Some(true)) {
            tracing::warn!(%err, "window action missing from the catalog");
        }
        Ok(Shortcuts {
            resolver: KeymapResolver::new(&keymap),
            registry,
            keymap,
            performed,
            double: DoubleModifierDetector::default(),
            modifiers: gpui::Modifiers::default(),
            started: Instant::now(),
            focus: Focus::Editor,
        })
    }

    /// A handler without actions or bindings, used if the embedded data cannot be loaded.
    pub fn empty() -> Shortcuts {
        Shortcuts {
            resolver: KeymapResolver::new(&Keymap::empty()),
            registry: ActionRegistry::new(),
            keymap: Keymap::empty(),
            performed: Arc::new(Mutex::new(Vec::new())),
            double: DoubleModifierDetector::default(),
            modifiers: gpui::Modifiers::default(),
            started: Instant::now(),
            focus: Focus::Editor,
        }
    }

    /// The UI context for enabled checks, derived from where the focus is.
    fn context(&self) -> Context {
        match self.focus {
            Focus::Editor => Context::EMPTY.with(ContextFlag::EditorFocused),
            Focus::ToolWindow => Context::EMPTY.with(ContextFlag::ToolWindowFocused),
            Focus::ProjectView => Context::EMPTY
                .with(ContextFlag::ToolWindowFocused)
                .with(ContextFlag::ProjectViewFocused),
            Focus::Popup => Context::EMPTY.with(ContextFlag::ModalDialog),
        }
    }

    /// Tells the handler where the focus is, so context-dependent shortcuts resolve correctly.
    pub fn set_focus(&mut self, focus: Focus) {
        self.focus = focus;
    }

    /// The registry (texts, enabled state, toggles) for rendering menus.
    pub fn registry(&self) -> &ActionRegistry {
        &self.registry
    }

    /// Mutable access, e.g. to update toggle states.
    pub fn registry_mut(&mut self) -> &mut ActionRegistry {
        &mut self.registry
    }

    /// What menus need to know about actions in the current context.
    pub fn menu_host(&self) -> RegistryHost<'_> {
        RegistryHost {
            registry: &self.registry,
            context: self.context(),
        }
    }

    /// The first shortcut of an action as shown in menus (`Ctrl+Shift+N`).
    pub fn shortcut_text(&self, action: &ActionId) -> Option<String> {
        let shown = |id: &ActionId| self.keymap.shortcuts_of(id).next().map(ToString::to_string);
        // The tree's speed search starts by typing; PhpStorm says so in its menu.
        if action.as_str() == "SpeedSearch" {
            return Some("Ctrl+F or any symbol".to_owned());
        }
        // The terminal's actions use the keys of the global ones; they are not bound twice.
        let donor = match action.as_str() {
            "Terminal.CopySelectedText" => Some("$Copy"),
            "Terminal.Paste" => Some("$Paste"),
            "Terminal.CloseTab" => Some("CloseContent"),
            _ => None,
        };
        shown(action).or_else(|| donor.and_then(|id| shown(&ActionId::new(id))))
    }

    /// Performs an action chosen in a menu: the handler runs if the action is enabled.
    pub fn perform(&self, action: &ActionId) {
        self.dispatch(action);
    }

    /// The window actions that ran since the last call, in order.
    pub fn take_performed(&self) -> Vec<ActionId> {
        self.performed
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default()
    }

    /// Handles a key press. Returns the dispatched action, if the keystroke completed a shortcut.
    pub fn on_key_down(&mut self, keystroke: &gpui::Keystroke) -> Option<ActionId> {
        self.double.key_pressed();
        let stroke = keystroke_from_gpui(keystroke)?;
        let context = self.context();
        match self.resolver.feed(stroke, &self.registry, &context) {
            Resolution::Matched(action) => {
                self.dispatch(&action);
                Some(action)
            }
            Resolution::Pending | Resolution::NoMatch => None,
        }
    }

    /// A mouse button was pressed: modifiers pressed around it are not a double modifier.
    pub(crate) fn mouse_pressed(&mut self) {
        self.double.key_pressed();
    }

    /// The actions that can run now, for `Find Action`; those of the editor only if there is one.
    pub(crate) fn available_actions(&self, has_editor: bool) -> Vec<ActionEntry> {
        let context = self.context();
        // Opening the search from itself, and what is not implemented behind its handler.
        let hidden = ["SearchEverywhere", "GotoAction", "ShowSettings"];
        self.registry
            .iter()
            .filter(|a| !hidden.contains(&a.id.as_str()))
            .filter(|a| self.registry.is_available(&a.id, &context))
            .filter(|a| has_editor || !a.requires.contains(&ContextFlag::EditorFocused))
            .map(|a| ActionEntry {
                id: a.id.clone(),
                text: a.text.clone(),
                group: a.group.clone(),
                shortcut: self.shortcut_text(&a.id),
            })
            .collect()
    }

    /// Handles a change of the held modifiers (for double-modifier shortcuts).
    pub fn on_modifiers_changed(&mut self, modifiers: &gpui::Modifiers) -> Option<ActionId> {
        let pressed = newly_pressed(&self.modifiers, modifiers);
        self.modifiers = *modifiers;
        self.on_modifiers_pressed(&pressed, self.started.elapsed())
    }

    fn on_modifiers_pressed(&mut self, pressed: &[Modifier], at: Duration) -> Option<ActionId> {
        let context = self.context();
        for &modifier in pressed {
            if self.double.modifier_pressed(modifier, at)
                && let Some(action) =
                    self.resolver
                        .resolve_double_modifier(modifier, &self.registry, &context)
            {
                self.dispatch(&action);
                return Some(action);
            }
        }
        None
    }

    fn dispatch(&self, action: &ActionId) {
        let context = self.context();
        match self.registry.dispatch(action, &context) {
            Ok(DispatchOutcome::Handled) => tracing::debug!(%action, "action performed"),
            Ok(DispatchOutcome::NoHandler) => tracing::debug!(%action, "action has no handler yet"),
            Ok(DispatchOutcome::Disabled) => tracing::debug!(%action, "action is disabled"),
            Err(err) => tracing::warn!(%err, "failed to dispatch an action"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpui_stroke(text: &'static str) -> gpui::Keystroke {
        gpui::Keystroke::parse(text).expect("valid gpui keystroke")
    }

    #[test]
    fn converts_gpui_keystrokes() {
        let converted = keystroke_from_gpui(&gpui_stroke("ctrl-shift-n")).expect("known key");
        assert_eq!(converted, "ctrl shift N".parse().expect("keystroke"));
        let converted = keystroke_from_gpui(&gpui_stroke("alt-pageup")).expect("known key");
        assert_eq!(converted, "alt PAGE_UP".parse().expect("keystroke"));
        assert_eq!(
            keystroke_from_gpui(&gpui_stroke("ctrl-/")).map(|k| k.key),
            Some(Key::Char('/'))
        );
    }

    #[test]
    fn detects_newly_pressed_modifiers() {
        let none = gpui::Modifiers::default();
        let shift = gpui::Modifiers::shift();
        assert_eq!(newly_pressed(&none, &shift), vec![Modifier::Shift]);
        assert_eq!(newly_pressed(&shift, &none), Vec::<Modifier>::new());
    }

    #[test]
    fn key_events_resolve_to_phpstorm_actions() {
        let mut shortcuts = Shortcuts::new().expect("embedded data");
        assert_eq!(
            shortcuts.on_key_down(&gpui_stroke("ctrl-shift-n")),
            Some(ActionId::new("GotoFile"))
        );
        assert_eq!(
            shortcuts.on_key_down(&gpui_stroke("ctrl-d")),
            Some(ActionId::new("EditorDuplicate"))
        );
        assert_eq!(
            shortcuts.on_key_down(&gpui_stroke("ctrl-alt-shift-f12")),
            None
        );
    }

    #[test]
    fn line_action_shortcuts_resolve() {
        let mut shortcuts = Shortcuts::new().expect("embedded data");
        for (stroke, action) in [
            ("shift-tab", "EditorUnindentSelection"),
            ("ctrl-shift-v", "PasteMultiple"),
            ("ctrl-f", "Find"),
            ("ctrl-g", "GotoLine"),
            ("ctrl--", "CollapseRegion"),
            ("ctrl-=", "ExpandRegion"),
            ("ctrl-shift--", "CollapseAllRegions"),
            ("ctrl-alt-left", "Back"),
            ("ctrl-alt-right", "Forward"),
            ("ctrl-shift-e", "RecentLocations"),
            ("ctrl-shift-backspace", "JumpToLastChange"),
            ("f11", "ToggleBookmark"),
            ("ctrl-f11", "ToggleBookmarkWithMnemonic"),
            ("shift-f11", "ShowBookmarks"),
            ("ctrl-3", "GotoBookmark3"),
            ("ctrl-r", "Replace"),
            ("f3", "FindNext"),
            ("shift-f3", "FindPrevious"),
            ("ctrl-alt-shift-v", "EditorPasteSimple"),
            ("alt-j", "SelectNextOccurrence"),
            ("alt-shift-j", "UnselectPreviousOccurrence"),
            ("ctrl-alt-shift-j", "SelectAllOccurrences"),
            ("alt-shift-g", "EditorAddCaretPerSelectedLine"),
            ("alt-shift-insert", "EditorToggleColumnMode"),
            ("ctrl-y", "EditorDeleteLine"),
            ("alt-shift-up", "MoveLineUp"),
            ("ctrl-shift-down", "MoveStatementDown"),
            ("ctrl-shift-j", "EditorJoinLines"),
            ("ctrl-enter", "EditorSplitLine"),
            ("shift-enter", "EditorStartNewLine"),
            ("ctrl-/", "CommentByLineComment"),
            ("ctrl-shift-/", "CommentByBlockComment"),
            ("ctrl-shift-u", "EditorToggleCase"),
        ] {
            assert_eq!(
                shortcuts.on_key_down(&gpui_stroke(stroke)),
                Some(ActionId::new(action)),
                "{stroke}"
            );
        }
    }

    #[test]
    fn window_actions_are_queued_when_performed() {
        let shortcuts = Shortcuts::new().expect("embedded data");
        assert!(shortcuts.take_performed().is_empty());
        shortcuts.perform(&ActionId::new("Exit"));
        shortcuts.perform(&ActionId::new("GotoImplementation")); // no handler: ignored
        assert_eq!(shortcuts.take_performed(), vec![ActionId::new("Exit")]);
        assert!(shortcuts.take_performed().is_empty());
    }

    #[test]
    fn create_desktop_entry_is_offered_only_where_desktop_entries_exist() {
        use phpr_keymap::MenuHost;
        let shortcuts = Shortcuts::new().expect("embedded data");
        let action = ActionId::new(crate::desktop_entry::ACTION);
        assert_eq!(
            shortcuts.menu_host().is_available(&action),
            crate::desktop_entry::SUPPORTED
        );
        shortcuts.perform(&action);
        let performed = !shortcuts.take_performed().is_empty();
        assert_eq!(performed, crate::desktop_entry::SUPPORTED);
    }

    #[test]
    fn menus_see_window_actions_as_available_and_others_not() {
        use phpr_keymap::MenuHost;
        let shortcuts = Shortcuts::new().expect("embedded data");
        let host = shortcuts.menu_host();
        assert!(host.is_available(&ActionId::new("Exit")));
        assert!(!host.is_available(&ActionId::new("GotoImplementation")));
        assert_eq!(
            shortcuts
                .shortcut_text(&ActionId::new("ShowSettings"))
                .as_deref(),
            Some("Ctrl+Alt+S")
        );
        assert_eq!(
            shortcuts
                .registry()
                .get(&ActionId::new("ViewStatusBar"))
                .and_then(|a| a.toggled),
            Some(true)
        );
    }

    #[test]
    fn tool_window_shortcuts_are_queued_for_the_window() {
        let mut shortcuts = Shortcuts::new().expect("embedded data");
        assert_eq!(
            shortcuts.on_key_down(&gpui_stroke("alt-1")),
            Some(ActionId::new("ActivateProjectToolWindow"))
        );
        assert_eq!(
            shortcuts.on_key_down(&gpui_stroke("alt-f12")),
            Some(ActionId::new("ActivateTerminalToolWindow"))
        );
        assert_eq!(
            shortcuts.on_key_down(&gpui_stroke("shift-escape")),
            Some(ActionId::new("HideActiveWindow"))
        );
        assert_eq!(
            shortcuts.on_key_down(&gpui_stroke("ctrl-shift-f12")),
            Some(ActionId::new("HideAllWindows"))
        );
        assert_eq!(shortcuts.take_performed().len(), 4);
    }

    #[test]
    fn focus_decides_which_context_shortcuts_apply() {
        let mut shortcuts = Shortcuts::new().expect("embedded data");
        let resize = ActionId::new("ResizeToolWindowLeft");
        assert!(
            !shortcuts
                .registry()
                .is_enabled(&resize, &shortcuts.context())
        );
        shortcuts.set_focus(Focus::ToolWindow);
        assert!(
            shortcuts
                .registry()
                .is_enabled(&resize, &shortcuts.context())
        );
    }
    #[test]
    fn double_shift_opens_search_everywhere() {
        let mut shortcuts = Shortcuts::new().expect("embedded data");
        let ms = Duration::from_millis;
        assert_eq!(
            shortcuts.on_modifiers_pressed(&[Modifier::Shift], ms(0)),
            None
        );
        assert_eq!(
            shortcuts.on_modifiers_pressed(&[Modifier::Shift], ms(200)),
            Some(ActionId::new("SearchEverywhere"))
        );
    }
}
