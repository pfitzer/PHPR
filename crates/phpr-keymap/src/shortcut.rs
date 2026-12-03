//! Shortcuts: single keystrokes, two-stroke sequences and double-modifier gestures.

use std::fmt;
use std::str::FromStr;

use crate::error::ParseError;
use crate::key::{Keystroke, Modifier};

/// What the user presses to trigger an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shortcut {
    /// A single keystroke, e.g. `Ctrl+Shift+N`.
    Chord(Keystroke),
    /// Two keystrokes in a row, e.g. `Ctrl+K, Ctrl+C`.
    Sequence(Keystroke, Keystroke),
    /// A modifier pressed twice in quick succession, e.g. `Double Shift`.
    DoubleModifier(Modifier),
}

impl Shortcut {
    /// The first keystroke, or `None` for a double-modifier gesture.
    pub fn first_keystroke(&self) -> Option<Keystroke> {
        match self {
            Shortcut::Chord(first) | Shortcut::Sequence(first, _) => Some(*first),
            Shortcut::DoubleModifier(_) => None,
        }
    }
}

impl FromStr for Shortcut {
    type Err = ParseError;

    /// Parses the keymap data syntax: `ctrl shift N`, `ctrl K, ctrl C` (two strokes separated by a
    /// comma) or `double shift`.
    fn from_str(text: &str) -> Result<Shortcut, ParseError> {
        let trimmed = text.trim();
        if let Some(rest) = trimmed
            .get(..7)
            .filter(|prefix| prefix.eq_ignore_ascii_case("double "))
            .map(|_| trimmed[7..].trim())
        {
            let modifier = Modifier::from_name(rest)
                .ok_or_else(|| ParseError::NotAModifier(rest.to_owned()))?;
            return Ok(Shortcut::DoubleModifier(modifier));
        }
        let strokes: Vec<&str> = trimmed.split(',').collect();
        match strokes.as_slice() {
            [single] => Ok(Shortcut::Chord(single.parse()?)),
            [first, second] => Ok(Shortcut::Sequence(first.parse()?, second.parse()?)),
            more => Err(ParseError::TooManyStrokes(more.len())),
        }
    }
}

impl fmt::Display for Shortcut {
    /// The text shown in menus: `Ctrl+K, Ctrl+C` or `Double Shift`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Shortcut::Chord(stroke) => write!(f, "{stroke}"),
            Shortcut::Sequence(first, second) => write!(f, "{first}, {second}"),
            Shortcut::DoubleModifier(modifier) => write!(f, "Double {}", modifier.display_name()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_three_forms() {
        let chord: Shortcut = "ctrl shift N".parse().expect("chord");
        assert_eq!(chord.to_string(), "Ctrl+Shift+N");
        let sequence: Shortcut = "ctrl K, ctrl C".parse().expect("sequence");
        assert_eq!(sequence.to_string(), "Ctrl+K, Ctrl+C");
        let double: Shortcut = "double shift".parse().expect("double");
        assert_eq!(double, Shortcut::DoubleModifier(Modifier::Shift));
        assert_eq!(double.to_string(), "Double Shift");
        assert_eq!(double.first_keystroke(), None);
    }

    #[test]
    fn rejects_invalid_shortcuts() {
        assert_eq!(
            "ctrl A, ctrl B, ctrl C".parse::<Shortcut>(),
            Err(ParseError::TooManyStrokes(3))
        );
        assert_eq!(
            "double enter".parse::<Shortcut>(),
            Err(ParseError::NotAModifier("enter".into()))
        );
        assert!("".parse::<Shortcut>().is_err());
    }

    #[test]
    fn multi_stroke_with_numpad() {
        let shortcut: Shortcut = "control shift MULTIPLY, NUMPAD1".parse().expect("sequence");
        assert!(matches!(shortcut, Shortcut::Sequence(..)));
    }
}
