//! Bridge between GPUI key events and the action system of `phpr-keymap`.

use std::time::{Duration, Instant};

use gpui_kit::gpui;
use phpr_keymap::{
    ActionId, ActionRegistry, Context, ContextFlag, DispatchOutcome, DoubleModifierDetector, Key,
    Keymap, KeymapResolver, Keystroke, LoadError, Modifier, Modifiers, Resolution,
};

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
    resolver: KeymapResolver,
    double: DoubleModifierDetector,
    modifiers: gpui::Modifiers,
    started: Instant,
}

impl Shortcuts {
    /// Creates the handler with the built-in action catalog and PhpStorm's default keymap.
    ///
    /// # Errors
    /// Returns an error if the embedded catalog or keymap is malformed.
    pub fn new() -> Result<Shortcuts, LoadError> {
        let registry = ActionRegistry::builtin()?;
        let keymap = Keymap::default_keymap()?;
        Ok(Shortcuts {
            resolver: KeymapResolver::new(&keymap),
            registry,
            double: DoubleModifierDetector::default(),
            modifiers: gpui::Modifiers::default(),
            started: Instant::now(),
        })
    }

    /// A handler without actions or bindings, used if the embedded data cannot be loaded.
    pub fn empty() -> Shortcuts {
        Shortcuts {
            resolver: KeymapResolver::new(&Keymap::empty()),
            registry: ActionRegistry::new(),
            double: DoubleModifierDetector::default(),
            modifiers: gpui::Modifiers::default(),
            started: Instant::now(),
        }
    }

    /// The action registry, for attaching handlers.
    pub fn registry_mut(&mut self) -> &mut ActionRegistry {
        &mut self.registry
    }

    /// The UI context for enabled checks. Until focus tracking exists the editor counts as focused.
    fn context() -> Context {
        Context::EMPTY.with(ContextFlag::EditorFocused)
    }

    /// Handles a key press. Returns the dispatched action, if the keystroke completed a shortcut.
    pub fn on_key_down(&mut self, keystroke: &gpui::Keystroke) -> Option<ActionId> {
        self.double.key_pressed();
        let stroke = keystroke_from_gpui(keystroke)?;
        match self.resolver.feed(stroke, &self.registry, &Self::context()) {
            Resolution::Matched(action) => {
                self.dispatch(&action);
                Some(action)
            }
            Resolution::Pending | Resolution::NoMatch => None,
        }
    }

    /// Handles a change of the held modifiers (for double-modifier shortcuts).
    pub fn on_modifiers_changed(&mut self, modifiers: &gpui::Modifiers) -> Option<ActionId> {
        let pressed = newly_pressed(&self.modifiers, modifiers);
        self.modifiers = *modifiers;
        self.on_modifiers_pressed(&pressed, self.started.elapsed())
    }

    fn on_modifiers_pressed(&mut self, pressed: &[Modifier], at: Duration) -> Option<ActionId> {
        for &modifier in pressed {
            if self.double.modifier_pressed(modifier, at)
                && let Some(action) = self.resolver.resolve_double_modifier(
                    modifier,
                    &self.registry,
                    &Self::context(),
                )
            {
                self.dispatch(&action);
                return Some(action);
            }
        }
        None
    }

    fn dispatch(&self, action: &ActionId) {
        match self.registry.dispatch(action, &Self::context()) {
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
