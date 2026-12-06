//! Integration tests for the embedded catalog and the PhpStorm default keymap.

use phpr_keymap::{
    ActionRegistry, Context, ContextFlag, Keymap, KeymapResolver, Resolution, Shortcut,
};

#[test]
fn every_bound_action_is_in_the_catalog() {
    let registry = ActionRegistry::builtin().expect("catalog");
    let keymap = Keymap::default_keymap().expect("keymap");
    assert_eq!(keymap.unknown_actions(&registry), Vec::new());
}

#[test]
fn default_keymap_has_no_conflicts() {
    let registry = ActionRegistry::builtin().expect("catalog");
    let keymap = Keymap::default_keymap().expect("keymap");
    // PhpStorm binds Tab to `EditorTab` and `EditorIndentSelection`; the enabled state (a
    // selection spanning lines) decides which one runs. Ctrl+Enter is `EditorSplitLine` in the
    // editor and `ViewSource` for a selected item elsewhere. Ctrl+Alt+Z is `Vcs.RollbackChangedLines`
    // in the editor and `ChangesView.Revert` in the Commit window. All are known, intended overlaps.
    let conflicts: Vec<_> = keymap
        .conflicts(&registry)
        .into_iter()
        .filter(|c| {
            let ids: Vec<&str> = c.actions.iter().map(|a| a.as_str()).collect();
            ids != ["EditorIndentSelection", "EditorTab"]
                && ids != ["EditorSplitLine", "ViewSource"]
                && ids != ["ChangesView.Revert", "Vcs.RollbackChangedLines"]
        })
        .collect();
    assert!(conflicts.is_empty(), "conflicts: {conflicts:?}");
}

#[test]
fn shortcuts_round_trip_through_display() {
    let keymap = Keymap::default_keymap().expect("keymap");
    for binding in keymap.bindings() {
        if let Shortcut::Chord(stroke) = binding.shortcut {
            let text = stroke.to_string();
            assert!(!text.is_empty());
            let awt = format!("{} {}", modifier_words(&stroke), stroke.key.awt_name());
            let reparsed: phpr_keymap::Keystroke = awt.parse().expect("reparse");
            assert_eq!(reparsed, stroke, "{text}");
        }
    }
}

fn modifier_words(stroke: &phpr_keymap::Keystroke) -> String {
    phpr_keymap::Modifier::ALL
        .iter()
        .filter(|m| stroke.modifiers.contains(**m))
        .map(|m| m.display_name().to_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn resolver_runs_the_default_keymap() {
    let registry = ActionRegistry::builtin().expect("catalog");
    let keymap = Keymap::default_keymap().expect("keymap");
    let mut resolver = KeymapResolver::new(&keymap);
    let ctx = Context::EMPTY.with(ContextFlag::EditorFocused);
    let stroke = "ctrl shift N".parse().expect("keystroke");
    assert_eq!(
        resolver.feed(stroke, &registry, &ctx),
        Resolution::Matched("GotoFile".into())
    );
    let stroke = "ctrl D".parse().expect("keystroke");
    assert_eq!(
        resolver.feed(stroke, &registry, &ctx),
        Resolution::Matched("EditorDuplicate".into())
    );
    // `EditorDuplicate` needs the editor.
    let stroke = "ctrl D".parse().expect("keystroke");
    assert_eq!(
        resolver.feed(stroke, &registry, &Context::EMPTY),
        Resolution::NoMatch
    );
}
