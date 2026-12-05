//! What a key press sends to the program in the terminal (the xterm conventions).

/// A key press. `name` is the key's name as the UI reports it (`a`, `enter`, `up`, `f5`),
/// `text` what it would type.
#[derive(Debug, Clone, Copy, Default)]
pub struct Key<'a> {
    /// The name of the key.
    pub name: &'a str,
    /// The text the key types, if any.
    pub text: Option<&'a str>,
    /// Control is held.
    pub control: bool,
    /// Alt is held.
    pub alt: bool,
    /// Shift is held.
    pub shift: bool,
}

/// The number xterm uses for the held modifiers in sequences like `ESC [ 1 ; 5 A`.
fn modifier_number(key: &Key<'_>) -> u8 {
    1 + u8::from(key.shift) + 2 * u8::from(key.alt) + 4 * u8::from(key.control)
}

/// Keys that send `ESC [ letter`, or `ESC O letter` in application cursor mode.
fn cursor_key(name: &str) -> Option<char> {
    Some(match name {
        "up" => 'A',
        "down" => 'B',
        "right" => 'C',
        "left" => 'D',
        "home" => 'H',
        "end" => 'F',
        _ => return None,
    })
}

/// Keys that send `ESC [ number ~`.
fn tilde_key(name: &str) -> Option<u8> {
    Some(match name {
        "insert" => 2,
        "delete" => 3,
        "pageup" => 5,
        "pagedown" => 6,
        "f5" => 15,
        "f6" => 17,
        "f7" => 18,
        "f8" => 19,
        "f9" => 20,
        "f10" => 21,
        "f11" => 23,
        "f12" => 24,
        _ => return None,
    })
}

/// The control code of Ctrl with a character.
fn control_code(name: &str) -> Option<u8> {
    let mut chars = name.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return (name == "space").then_some(0);
    };
    match c {
        'a'..='z' | 'A'..='Z' => Some((c.to_ascii_lowercase() as u8) - b'a' + 1),
        '@' => Some(0),
        '[' => Some(0x1b),
        '\\' => Some(0x1c),
        ']' => Some(0x1d),
        '^' => Some(0x1e),
        '_' | '/' => Some(0x1f),
        _ => None,
    }
}

/// The bytes a key press sends; `None` for keys that send nothing (modifiers, unknown keys).
/// `application_cursor` is the mode full screen programs switch on.
#[must_use]
pub fn encode_key(key: &Key<'_>, application_cursor: bool) -> Option<Vec<u8>> {
    let modified = key.shift || key.alt || key.control;
    if let Some(letter) = cursor_key(key.name) {
        let sequence = if modified {
            format!("\x1b[1;{}{letter}", modifier_number(key))
        } else if application_cursor {
            format!("\x1bO{letter}")
        } else {
            format!("\x1b[{letter}")
        };
        return Some(sequence.into_bytes());
    }
    if let Some(number) = tilde_key(key.name) {
        let sequence = if modified {
            format!("\x1b[{number};{}~", modifier_number(key))
        } else {
            format!("\x1b[{number}~")
        };
        return Some(sequence.into_bytes());
    }
    if let Some(letter) = match key.name {
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" => Some('S'),
        _ => None,
    } {
        return Some(format!("\x1bO{letter}").into_bytes());
    }
    let mut bytes: Vec<u8> = match key.name {
        "enter" => vec![b'\r'],
        "tab" if key.shift => return Some(b"\x1b[Z".to_vec()),
        "tab" => vec![b'\t'],
        "escape" => vec![0x1b],
        "backspace" if key.control => vec![0x08],
        "backspace" => vec![0x7f],
        // AltGr is Control and Alt together on Windows and types a character.
        _ if key.control && key.alt && key.text.is_some() => {
            return key.text.map(|text| text.as_bytes().to_vec());
        }
        name if key.control => vec![control_code(name)?],
        _ => {
            let text = key.text.filter(|text| !text.is_empty())?;
            text.as_bytes().to_vec()
        }
    };
    // Alt sends an escape in front.
    if key.alt {
        bytes.insert(0, 0x1b);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> Key<'_> {
        Key {
            name,
            ..Key::default()
        }
    }

    fn encoded(key: &Key<'_>) -> Option<String> {
        encode_key(key, false).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }

    #[test]
    fn typed_text_and_editing_keys() {
        let a = Key {
            text: Some("ä"),
            ..key("ä")
        };
        assert_eq!(encoded(&a).as_deref(), Some("ä"));
        assert_eq!(encoded(&key("enter")).as_deref(), Some("\r"));
        assert_eq!(encoded(&key("backspace")).as_deref(), Some("\x7f"));
        assert_eq!(encoded(&key("shift")), None);
        let space = Key {
            text: Some(" "),
            ..key("space")
        };
        assert_eq!(encoded(&space).as_deref(), Some(" "));
    }

    #[test]
    fn control_and_alt() {
        let ctrl_c = Key {
            control: true,
            ..key("c")
        };
        assert_eq!(encoded(&ctrl_c).as_deref(), Some("\x03"));
        let alt_b = Key {
            alt: true,
            text: Some("b"),
            ..key("b")
        };
        assert_eq!(encoded(&alt_b).as_deref(), Some("\x1bb"));
        // AltGr+Q on a German keyboard.
        let at = Key {
            control: true,
            alt: true,
            text: Some("@"),
            ..key("q")
        };
        assert_eq!(encoded(&at).as_deref(), Some("@"));
    }

    #[test]
    fn cursor_and_function_keys() {
        assert_eq!(encoded(&key("up")).as_deref(), Some("\x1b[A"));
        assert_eq!(encode_key(&key("up"), true), Some(b"\x1bOA".to_vec()));
        let ctrl_right = Key {
            control: true,
            ..key("right")
        };
        assert_eq!(encoded(&ctrl_right).as_deref(), Some("\x1b[1;5C"));
        assert_eq!(encoded(&key("delete")).as_deref(), Some("\x1b[3~"));
        assert_eq!(encoded(&key("f1")).as_deref(), Some("\x1bOP"));
        assert_eq!(encoded(&key("f12")).as_deref(), Some("\x1b[24~"));
    }
}
