//! Turns a stream of keystrokes into actions: multi-stroke sequences and double-modifier gestures.

use std::collections::HashMap;
use std::time::Duration;

use crate::action::{ActionId, ActionRegistry, Context};
use crate::key::{Keystroke, Modifier};
use crate::keymap::{Binding, Keymap};
use crate::shortcut::Shortcut;

/// The result of feeding one keystroke to the resolver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// The keystroke completes a shortcut of an enabled action.
    Matched(ActionId),
    /// The keystroke is the first of a two-stroke sequence; the next keystroke decides.
    Pending,
    /// The keystroke is not bound (or the pending sequence was not completed).
    NoMatch,
}

/// Resolves keystrokes against a keymap. Only enabled actions match, so the same shortcut can
/// mean different things in different contexts.
#[derive(Debug, Clone)]
pub struct KeymapResolver {
    by_first: HashMap<Keystroke, Vec<Binding>>,
    double_modifier: Vec<Binding>,
    pending: Option<Keystroke>,
}

impl KeymapResolver {
    /// Creates a resolver for `keymap`.
    pub fn new(keymap: &Keymap) -> KeymapResolver {
        KeymapResolver {
            by_first: keymap.by_first_keystroke(),
            double_modifier: keymap
                .bindings()
                .iter()
                .filter(|b| matches!(b.shortcut, Shortcut::DoubleModifier(_)))
                .cloned()
                .collect(),
            pending: None,
        }
    }

    /// Whether the resolver waits for the second keystroke of a sequence.
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Forgets a pending first keystroke (e.g. when the focus changes).
    pub fn reset(&mut self) {
        self.pending = None;
    }

    /// Feeds a keystroke. A chord that matches an enabled action wins over a sequence that starts
    /// with the same keystroke.
    pub fn feed(
        &mut self,
        stroke: Keystroke,
        registry: &ActionRegistry,
        context: &Context,
    ) -> Resolution {
        if let Some(first) = self.pending.take() {
            let matched = self.by_first.get(&first).into_iter().flatten().find(|b| {
                matches!(b.shortcut, Shortcut::Sequence(_, second) if second == stroke)
                    && registry.is_enabled(&b.action, context)
            });
            return matched.map_or(Resolution::NoMatch, |b| {
                Resolution::Matched(b.action.clone())
            });
        }
        let candidates = self.by_first.get(&stroke).map_or(&[][..], Vec::as_slice);
        if let Some(chord) = candidates.iter().find(|b| {
            matches!(b.shortcut, Shortcut::Chord(_)) && registry.is_enabled(&b.action, context)
        }) {
            return Resolution::Matched(chord.action.clone());
        }
        let starts_sequence = candidates.iter().any(|b| {
            matches!(b.shortcut, Shortcut::Sequence(..)) && registry.is_enabled(&b.action, context)
        });
        if starts_sequence {
            self.pending = Some(stroke);
            Resolution::Pending
        } else {
            Resolution::NoMatch
        }
    }

    /// The enabled action bound to "double `modifier`", if any.
    pub fn resolve_double_modifier(
        &self,
        modifier: Modifier,
        registry: &ActionRegistry,
        context: &Context,
    ) -> Option<ActionId> {
        self.double_modifier
            .iter()
            .find(|b| {
                b.shortcut == Shortcut::DoubleModifier(modifier)
                    && registry.is_enabled(&b.action, context)
            })
            .map(|b| b.action.clone())
    }
}

/// Detects a modifier that is pressed twice within a short time without another key in between
/// (`Double Shift` opens Search Everywhere). Time is passed in, so the logic is deterministic.
#[derive(Debug, Clone)]
pub struct DoubleModifierDetector {
    threshold: Duration,
    last: Option<(Modifier, Duration)>,
}

impl DoubleModifierDetector {
    /// The default maximum gap between the two presses (to be verified against PhpStorm).
    pub const DEFAULT_THRESHOLD: Duration = Duration::from_millis(500);

    /// Creates a detector with the given maximum gap between the two presses.
    pub fn new(threshold: Duration) -> DoubleModifierDetector {
        DoubleModifierDetector {
            threshold,
            last: None,
        }
    }

    /// Reports a modifier press at monotonic time `at`. Returns `true` when this press completes a
    /// double press.
    pub fn modifier_pressed(&mut self, modifier: Modifier, at: Duration) -> bool {
        let is_double = self.last.is_some_and(|(previous, time)| {
            previous == modifier
                && at
                    .checked_sub(time)
                    .is_some_and(|gap| gap <= self.threshold)
        });
        self.last = if is_double {
            None
        } else {
            Some((modifier, at))
        };
        is_double
    }

    /// Reports any non-modifier key press, which cancels a started double press.
    pub fn key_pressed(&mut self) {
        self.last = None;
    }
}

impl Default for DoubleModifierDetector {
    fn default() -> DoubleModifierDetector {
        DoubleModifierDetector::new(Self::DEFAULT_THRESHOLD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::{Action, ContextFlag};

    fn setup() -> (KeymapResolver, ActionRegistry) {
        let mut registry = ActionRegistry::new();
        for (id, flag) in [
            ("Comment", Some(ContextFlag::EditorFocused)),
            ("Uncomment", None),
            ("Open", None),
            ("Dup", Some(ContextFlag::EditorFocused)),
            ("Search", None),
        ] {
            let mut action = Action::new(id, "G", id, "");
            if let Some(flag) = flag {
                action = action.requiring(flag);
            }
            registry.register(action).expect("register");
        }
        let keymap = Keymap::from_json(
            r#"{"name":"t","platform":"windows-linux","bindings":[
              {"action":"Comment","shortcuts":["ctrl K, ctrl C"]},
              {"action":"Uncomment","shortcuts":["ctrl K, ctrl U"]},
              {"action":"Open","shortcuts":["ctrl O","ctrl D"]},
              {"action":"Dup","shortcuts":["ctrl D"]},
              {"action":"Search","shortcuts":["double shift"]}]}"#,
        )
        .expect("keymap");
        (KeymapResolver::new(&keymap), registry)
    }

    fn ks(text: &str) -> Keystroke {
        text.parse().expect("keystroke")
    }

    #[test]
    fn single_chord_matches() {
        let (mut resolver, registry) = setup();
        assert_eq!(
            resolver.feed(ks("ctrl O"), &registry, &Context::EMPTY),
            Resolution::Matched("Open".into())
        );
        assert_eq!(
            resolver.feed(ks("ctrl Q"), &registry, &Context::EMPTY),
            Resolution::NoMatch
        );
    }

    #[test]
    fn sequence_needs_both_strokes() {
        let (mut resolver, registry) = setup();
        let ctx = Context::EMPTY.with(ContextFlag::EditorFocused);
        assert_eq!(
            resolver.feed(ks("ctrl K"), &registry, &ctx),
            Resolution::Pending
        );
        assert!(resolver.is_pending());
        assert_eq!(
            resolver.feed(ks("ctrl U"), &registry, &ctx),
            Resolution::Matched("Uncomment".into())
        );
        assert!(!resolver.is_pending());
    }

    #[test]
    fn wrong_second_stroke_cancels() {
        let (mut resolver, registry) = setup();
        let ctx = Context::EMPTY.with(ContextFlag::EditorFocused);
        assert_eq!(
            resolver.feed(ks("ctrl K"), &registry, &ctx),
            Resolution::Pending
        );
        assert_eq!(
            resolver.feed(ks("ctrl X"), &registry, &ctx),
            Resolution::NoMatch
        );
        assert!(!resolver.is_pending());
        resolver.feed(ks("ctrl K"), &registry, &ctx);
        resolver.reset();
        assert!(!resolver.is_pending());
    }

    #[test]
    fn disabled_actions_do_not_match() {
        let (mut resolver, registry) = setup();
        // `Comment` needs the editor, `Uncomment` does not: Ctrl+K still starts the sequence.
        assert_eq!(
            resolver.feed(ks("ctrl K"), &registry, &Context::EMPTY),
            Resolution::Pending
        );
        assert_eq!(
            resolver.feed(ks("ctrl C"), &registry, &Context::EMPTY),
            Resolution::NoMatch
        );
    }

    #[test]
    fn first_enabled_binding_wins() {
        let (mut resolver, registry) = setup();
        // Ctrl+D is bound to `Open` (always enabled, first in file order) and `Dup`.
        let editor = Context::EMPTY.with(ContextFlag::EditorFocused);
        assert_eq!(
            resolver.feed(ks("ctrl D"), &registry, &editor),
            Resolution::Matched("Open".into())
        );
    }

    #[test]
    fn double_modifier_resolves_and_detects() {
        let (resolver, registry) = setup();
        assert_eq!(
            resolver.resolve_double_modifier(Modifier::Shift, &registry, &Context::EMPTY),
            Some("Search".into())
        );
        assert_eq!(
            resolver.resolve_double_modifier(Modifier::Ctrl, &registry, &Context::EMPTY),
            None
        );

        let ms = Duration::from_millis;
        let mut detector = DoubleModifierDetector::default();
        assert!(!detector.modifier_pressed(Modifier::Shift, ms(0)));
        assert!(detector.modifier_pressed(Modifier::Shift, ms(300)));
        // The sequence was consumed: a third press starts over.
        assert!(!detector.modifier_pressed(Modifier::Shift, ms(400)));
        // Too slow.
        assert!(!detector.modifier_pressed(Modifier::Shift, ms(1_000)));
        // Another key in between cancels.
        detector.key_pressed();
        assert!(!detector.modifier_pressed(Modifier::Shift, ms(1_100)));
        // A different modifier does not complete it.
        assert!(!detector.modifier_pressed(Modifier::Ctrl, ms(1_200)));
    }
}
