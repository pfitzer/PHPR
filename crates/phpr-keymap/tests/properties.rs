//! Property tests for the keystroke syntax.

use phpr_keymap::{Key, Keystroke, Modifier, Modifiers, NamedKey, Shortcut};
use proptest::prelude::*;

fn key() -> impl Strategy<Value = Key> {
    prop_oneof![
        proptest::char::range('a', 'z').prop_map(Key::Char),
        proptest::char::range('0', '9').prop_map(Key::Char),
        prop::sample::select(vec![
            '/', '\\', '[', ']', '`', '-', '=', ',', '.', ';', '\''
        ])
        .prop_map(Key::Char),
        (1u8..=24).prop_map(Key::Function),
        prop::sample::select(vec![
            NamedKey::Enter,
            NamedKey::Tab,
            NamedKey::Space,
            NamedKey::Backspace,
            NamedKey::Escape,
            NamedKey::PageUp,
            NamedKey::Up,
            NamedKey::ContextMenu,
        ])
        .prop_map(Key::Named),
        prop::sample::select(vec!['0', '5', '9', '+', '-', '*', '/', '.']).prop_map(Key::Numpad),
    ]
}

fn modifiers() -> impl Strategy<Value = Modifiers> {
    prop::collection::vec(prop::sample::select(Modifier::ALL.to_vec()), 0..4)
        .prop_map(|list| Modifiers::of(&list))
}

fn keystroke() -> impl Strategy<Value = Keystroke> {
    (modifiers(), key()).prop_map(|(modifiers, key)| Keystroke::new(modifiers, key))
}

fn data_syntax(stroke: &Keystroke) -> String {
    let mut parts: Vec<String> = Modifier::ALL
        .iter()
        .filter(|m| stroke.modifiers.contains(**m))
        .map(|m| m.display_name().to_lowercase())
        .collect();
    parts.push(stroke.key.awt_name());
    parts.join(" ")
}

proptest! {
    #[test]
    fn keystroke_syntax_round_trips(stroke in keystroke()) {
        let reparsed: Keystroke = data_syntax(&stroke).parse().expect("parses");
        prop_assert_eq!(reparsed, stroke);
    }

    #[test]
    fn sequences_round_trip(first in keystroke(), second in keystroke()) {
        let text = format!("{}, {}", data_syntax(&first), data_syntax(&second));
        let shortcut: Shortcut = text.parse().expect("parses");
        prop_assert_eq!(shortcut, Shortcut::Sequence(first, second));
    }

    #[test]
    fn parser_never_panics(text in r"\PC{0,40}") {
        let _ = text.parse::<Shortcut>();
    }
}
