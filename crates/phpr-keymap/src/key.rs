//! Keys, modifiers and keystrokes, with PhpStorm's keymap syntax (`control alt S`, `shift TAB`).

use std::fmt;
use std::str::FromStr;

use crate::error::ParseError;

/// A modifier key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Modifier {
    /// Control.
    Ctrl,
    /// Alt (Option on macOS).
    Alt,
    /// Shift.
    Shift,
    /// Meta: Command on macOS, the Windows/Super key elsewhere.
    Meta,
}

impl Modifier {
    /// All modifiers in display order.
    pub const ALL: [Modifier; 4] = [
        Modifier::Ctrl,
        Modifier::Alt,
        Modifier::Shift,
        Modifier::Meta,
    ];

    /// Parses a modifier name as used in PhpStorm keymaps (case-insensitive).
    pub fn from_name(name: &str) -> Option<Modifier> {
        match name.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Some(Modifier::Ctrl),
            "alt" => Some(Modifier::Alt),
            "shift" => Some(Modifier::Shift),
            "meta" | "cmd" | "command" => Some(Modifier::Meta),
            _ => None,
        }
    }

    /// The name shown in menus and tooltips.
    pub fn display_name(self) -> &'static str {
        match self {
            Modifier::Ctrl => "Ctrl",
            Modifier::Alt => "Alt",
            Modifier::Shift => "Shift",
            Modifier::Meta => "Meta",
        }
    }

    const fn bit(self) -> u8 {
        match self {
            Modifier::Ctrl => 1,
            Modifier::Alt => 2,
            Modifier::Shift => 4,
            Modifier::Meta => 8,
        }
    }
}

/// A set of held modifier keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct Modifiers(u8);

impl Modifiers {
    /// No modifier.
    pub const NONE: Modifiers = Modifiers(0);

    /// The set containing exactly the given modifiers.
    pub fn of(modifiers: &[Modifier]) -> Modifiers {
        Modifiers(modifiers.iter().fold(0, |bits, m| bits | m.bit()))
    }

    /// Returns a copy with `modifier` added.
    #[must_use]
    pub fn with(self, modifier: Modifier) -> Modifiers {
        Modifiers(self.0 | modifier.bit())
    }

    /// Whether `modifier` is in the set.
    pub fn contains(self, modifier: Modifier) -> bool {
        self.0 & modifier.bit() != 0
    }

    /// Whether the set is empty.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// A key that is not a modifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NamedKey {
    /// Enter / Return.
    Enter,
    /// Tab.
    Tab,
    /// Space bar.
    Space,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Insert.
    Insert,
    /// Escape.
    Escape,
    /// Home.
    Home,
    /// End.
    End,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// Cursor up.
    Up,
    /// Cursor down.
    Down,
    /// Cursor left.
    Left,
    /// Cursor right.
    Right,
    /// The context menu key.
    ContextMenu,
}

impl NamedKey {
    const TABLE: [(NamedKey, &'static str, &'static str, &'static str); 16] = [
        (NamedKey::Enter, "ENTER", "enter", "Enter"),
        (NamedKey::Tab, "TAB", "tab", "Tab"),
        (NamedKey::Space, "SPACE", "space", "Space"),
        (NamedKey::Backspace, "BACK_SPACE", "backspace", "Backspace"),
        (NamedKey::Delete, "DELETE", "delete", "Delete"),
        (NamedKey::Insert, "INSERT", "insert", "Insert"),
        (NamedKey::Escape, "ESCAPE", "escape", "Esc"),
        (NamedKey::Home, "HOME", "home", "Home"),
        (NamedKey::End, "END", "end", "End"),
        (NamedKey::PageUp, "PAGE_UP", "pageup", "Page Up"),
        (NamedKey::PageDown, "PAGE_DOWN", "pagedown", "Page Down"),
        (NamedKey::Up, "UP", "up", "Up"),
        (NamedKey::Down, "DOWN", "down", "Down"),
        (NamedKey::Left, "LEFT", "left", "Left"),
        (NamedKey::Right, "RIGHT", "right", "Right"),
        (
            NamedKey::ContextMenu,
            "CONTEXT_MENU",
            "menu",
            "Context Menu",
        ),
    ];

    fn row(self) -> (&'static str, &'static str, &'static str) {
        for (key, awt, platform, shown) in Self::TABLE {
            if key == self {
                return (awt, platform, shown);
            }
        }
        ("", "", "")
    }
}

/// A key on the keyboard, independent of modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    /// A printable key, lowercase for letters (`'a'`, `'1'`, `'/'`).
    Char(char),
    /// A function key `F1`..`F24`.
    Function(u8),
    /// A named non-printable key.
    Named(NamedKey),
    /// A numeric keypad key: `'0'..='9'`, `'+'`, `'-'`, `'*'`, `'/'` or `'.'`.
    Numpad(char),
}

/// Printable symbol keys: AWT name and character.
const SYMBOLS: [(&str, char); 11] = [
    ("SLASH", '/'),
    ("BACK_SLASH", '\\'),
    ("OPEN_BRACKET", '['),
    ("CLOSE_BRACKET", ']'),
    ("BACK_QUOTE", '`'),
    ("MINUS", '-'),
    ("EQUALS", '='),
    ("COMMA", ','),
    ("PERIOD", '.'),
    ("SEMICOLON", ';'),
    ("QUOTE", '\''),
];

/// Keypad operator keys: AWT name and character.
const NUMPAD_OPERATORS: [(&str, char); 5] = [
    ("ADD", '+'),
    ("SUBTRACT", '-'),
    ("MULTIPLY", '*'),
    ("DIVIDE", '/'),
    ("DECIMAL", '.'),
];

impl Key {
    /// Parses a key name as written in PhpStorm keymaps: `S`, `5`, `F11`, `BACK_SPACE`, `SLASH`,
    /// `NUMPAD1`, `MULTIPLY` (case-insensitive).
    pub fn from_awt_name(name: &str) -> Option<Key> {
        let upper = name.to_ascii_uppercase();
        if let Some(key) = Self::single_char(&upper) {
            return Some(key);
        }
        if let Some(number) = upper.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
            return (1..=24).contains(&number).then_some(Key::Function(number));
        }
        if let Some(digit) = upper.strip_prefix("NUMPAD")
            && let Some(c) = Self::single_char_raw(digit)
            && c.is_ascii_digit()
        {
            return Some(Key::Numpad(c));
        }
        if let Some((_, c)) = NUMPAD_OPERATORS.iter().find(|(n, _)| *n == upper) {
            return Some(Key::Numpad(*c));
        }
        if let Some((_, c)) = SYMBOLS.iter().find(|(n, _)| *n == upper) {
            return Some(Key::Char(*c));
        }
        NamedKey::TABLE
            .iter()
            .find(|(_, awt, _, _)| *awt == upper)
            .map(|(key, ..)| Key::Named(*key))
    }

    /// Parses the key name reported by the windowing system (`a`, `enter`, `pageup`, `f5`, `/`).
    ///
    /// Keypad keys are reported like the main keys and therefore map to [`Key::Char`].
    pub fn from_platform_name(name: &str) -> Option<Key> {
        if let Some(c) = Self::single_char_raw(name) {
            return Some(Key::Char(c.to_ascii_lowercase()));
        }
        let lower = name.to_ascii_lowercase();
        if let Some(number) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
            return (1..=24).contains(&number).then_some(Key::Function(number));
        }
        NamedKey::TABLE
            .iter()
            .find(|(_, _, platform, _)| *platform == lower)
            .map(|(key, ..)| Key::Named(*key))
    }

    fn single_char_raw(text: &str) -> Option<char> {
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    }

    fn single_char(upper: &str) -> Option<Key> {
        Self::single_char_raw(upper)
            .filter(char::is_ascii_alphanumeric)
            .map(|c| Key::Char(c.to_ascii_lowercase()))
    }

    /// The name written in keymap files (the inverse of [`Key::from_awt_name`]).
    pub fn awt_name(self) -> String {
        match self {
            Key::Char(c) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase().to_string(),
            Key::Char(c) => SYMBOLS
                .iter()
                .find(|(_, s)| *s == c)
                .map_or_else(|| c.to_string(), |(n, _)| (*n).to_owned()),
            Key::Function(n) => format!("F{n}"),
            Key::Named(named) => named.row().0.to_owned(),
            Key::Numpad(c) if c.is_ascii_digit() => format!("NUMPAD{c}"),
            Key::Numpad(c) => NUMPAD_OPERATORS
                .iter()
                .find(|(_, s)| *s == c)
                .map_or_else(|| c.to_string(), |(n, _)| (*n).to_owned()),
        }
    }
}

impl fmt::Display for Key {
    /// The text shown in menus: `S`, `F11`, `Page Up`, `/`, `NumPad 1`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Char(c) => write!(f, "{}", c.to_ascii_uppercase()),
            Key::Function(n) => write!(f, "F{n}"),
            Key::Named(named) => f.write_str(named.row().2),
            Key::Numpad(c) if c.is_ascii_digit() => write!(f, "NumPad {c}"),
            Key::Numpad(c) => write!(f, "NumPad {c}"),
        }
    }
}

/// A key pressed together with a set of modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Keystroke {
    /// The held modifiers.
    pub modifiers: Modifiers,
    /// The pressed key.
    pub key: Key,
}

impl Keystroke {
    /// Creates a keystroke.
    pub fn new(modifiers: Modifiers, key: Key) -> Keystroke {
        Keystroke { modifiers, key }
    }
}

impl FromStr for Keystroke {
    type Err = ParseError;

    /// Parses `control alt S`, `shift TAB`, `F5` (modifier names and keys are case-insensitive).
    fn from_str(text: &str) -> Result<Keystroke, ParseError> {
        let mut tokens: Vec<&str> = text.split_whitespace().collect();
        let key_token = tokens.pop().ok_or(ParseError::Empty)?;
        let mut modifiers = Modifiers::NONE;
        for token in tokens {
            let modifier = Modifier::from_name(token)
                .ok_or_else(|| ParseError::UnknownModifier(token.to_owned()))?;
            modifiers = modifiers.with(modifier);
        }
        let key = Key::from_awt_name(key_token)
            .ok_or_else(|| ParseError::UnknownKey(key_token.to_owned()))?;
        Ok(Keystroke { modifiers, key })
    }
}

impl fmt::Display for Keystroke {
    /// The text shown in menus: `Ctrl+Alt+S`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for modifier in Modifier::ALL {
            if self.modifiers.contains(modifier) {
                write!(f, "{}+", modifier.display_name())?;
            }
        }
        write!(f, "{}", self.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ks(text: &str) -> Keystroke {
        text.parse().expect("valid keystroke")
    }

    #[test]
    fn parses_phpstorm_syntax() {
        assert_eq!(
            ks("control alt S"),
            Keystroke::new(
                Modifiers::of(&[Modifier::Ctrl, Modifier::Alt]),
                Key::Char('s')
            )
        );
        assert_eq!(ks("shift TAB").key, Key::Named(NamedKey::Tab));
        assert_eq!(ks("F11").key, Key::Function(11));
        assert_eq!(ks("ctrl BACK_QUOTE").key, Key::Char('`'));
        assert_eq!(ks("ctrl MULTIPLY").key, Key::Numpad('*'));
        assert_eq!(ks("alt NUMPAD3").key, Key::Numpad('3'));
        assert_eq!(ks("Alt Shift Enter"), ks("alt shift ENTER"));
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!("".parse::<Keystroke>(), Err(ParseError::Empty));
        assert_eq!(
            "foo S".parse::<Keystroke>(),
            Err(ParseError::UnknownModifier("foo".into()))
        );
        assert_eq!(
            "ctrl F99".parse::<Keystroke>(),
            Err(ParseError::UnknownKey("F99".into()))
        );
        assert_eq!(
            "ctrl".parse::<Keystroke>(),
            Err(ParseError::UnknownKey("ctrl".into()))
        );
    }

    #[test]
    fn displays_like_phpstorm_menus() {
        assert_eq!(ks("control alt shift S").to_string(), "Ctrl+Alt+Shift+S");
        assert_eq!(ks("ctrl PAGE_UP").to_string(), "Ctrl+Page Up");
        assert_eq!(ks("ctrl SLASH").to_string(), "Ctrl+/");
    }

    #[test]
    fn awt_names_round_trip() {
        for name in [
            "A",
            "5",
            "F1",
            "F24",
            "SLASH",
            "BACK_SLASH",
            "OPEN_BRACKET",
            "NUMPAD7",
            "ADD",
            "DIVIDE",
            "ESCAPE",
            "CONTEXT_MENU",
        ] {
            let key = Key::from_awt_name(name).expect("known key");
            assert_eq!(key.awt_name(), name);
        }
    }

    #[test]
    fn platform_names() {
        assert_eq!(Key::from_platform_name("a"), Some(Key::Char('a')));
        assert_eq!(Key::from_platform_name("A"), Some(Key::Char('a')));
        assert_eq!(Key::from_platform_name("/"), Some(Key::Char('/')));
        assert_eq!(
            Key::from_platform_name("pageup"),
            Some(Key::Named(NamedKey::PageUp))
        );
        assert_eq!(Key::from_platform_name("f12"), Some(Key::Function(12)));
        assert_eq!(Key::from_platform_name("f25"), None);
        assert_eq!(Key::from_platform_name("unknown"), None);
    }
}
