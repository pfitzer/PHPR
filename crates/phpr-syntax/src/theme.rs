//! Syntax colors of PhpStorm's color schemes.
//!
//! Values were read from the default color schemes of PhpStorm 2026.3 (language defaults of the
//! `IntelliJ Light` (parent `Default`) and `Darcula` schemes plus `PhpDefault.xml` / `PhpDarcula.xml`). Groups for which the
//! scheme data does not prove a specific style use the plain text color; see
//! `docs/parity/php-highlighting.md` for the source of every value and the open items.

use crate::HighlightGroup;

/// An 8-bit RGB color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
}

impl Rgb {
    /// Creates a color from a `0xRRGGBB` value.
    #[must_use]
    pub const fn from_hex(hex: u32) -> Self {
        Self {
            r: (hex >> 16) as u8,
            g: (hex >> 8) as u8,
            b: hex as u8,
        }
    }

    /// The color as `0xRRGGBB`.
    #[must_use]
    pub const fn to_hex(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | self.b as u32
    }
}

/// The resolved style of a highlight group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextStyle {
    /// Text color.
    pub foreground: Rgb,
    /// Bold font.
    pub bold: bool,
    /// Italic font.
    pub italic: bool,
}

/// A mapping of [`HighlightGroup`]s to styles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxTheme {
    name: &'static str,
    default_foreground: Rgb,
    styles: &'static [(HighlightGroup, StyleSpec)],
}

/// Style data of a group; the foreground is optional because it falls back to the default text
/// color of the theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StyleSpec {
    foreground: Option<u32>,
    bold: bool,
    italic: bool,
}

const fn spec(foreground: u32, bold: bool, italic: bool) -> StyleSpec {
    StyleSpec {
        foreground: Some(foreground),
        bold,
        italic,
    }
}

const DARCULA: &[(HighlightGroup, StyleSpec)] = &[
    (HighlightGroup::Keyword, spec(0xCC7832, false, false)),
    (HighlightGroup::String, spec(0x6A8759, false, false)),
    (HighlightGroup::Number, spec(0x6897BB, false, false)),
    (HighlightGroup::Comment, spec(0x808080, false, false)),
    (HighlightGroup::DocComment, spec(0x629755, false, true)),
    (HighlightGroup::Variable, spec(0x9876AA, false, false)),
    (HighlightGroup::Constant, spec(0x9876AA, false, true)),
    (HighlightGroup::Tag, spec(0xE8BF6A, false, false)),
    (HighlightGroup::Attribute, spec(0xBABABA, false, false)),
    (HighlightGroup::AttributeValue, spec(0xA5C261, false, false)),
    (HighlightGroup::Key, spec(0xCC7832, false, false)),
];

const LIGHT: &[(HighlightGroup, StyleSpec)] = &[
    (HighlightGroup::Keyword, spec(0x0033B3, false, false)),
    (HighlightGroup::String, spec(0x067D17, false, false)),
    (HighlightGroup::Number, spec(0x1750EB, false, false)),
    (HighlightGroup::Comment, spec(0x8C8C8C, false, true)),
    (HighlightGroup::DocComment, spec(0x8C8C8C, false, true)),
    (HighlightGroup::Variable, spec(0x660000, false, false)),
    (HighlightGroup::Constant, spec(0x871094, false, true)),
    (HighlightGroup::Tag, spec(0x0033B3, false, false)),
    (HighlightGroup::Attribute, spec(0x174AD4, false, false)),
    (HighlightGroup::AttributeValue, spec(0x067D17, false, false)),
    (HighlightGroup::Key, spec(0x0033B3, false, false)),
];

impl SyntaxTheme {
    /// PhpStorm's `Darcula` color scheme.
    #[must_use]
    pub const fn darcula() -> Self {
        Self {
            name: "Darcula",
            default_foreground: Rgb::from_hex(0xA9B7C6),
            styles: DARCULA,
        }
    }

    /// PhpStorm's `IntelliJ Light` color scheme (`themes/Light.xml`, parent `Default`).
    #[must_use]
    pub const fn light() -> Self {
        Self {
            name: "Light",
            default_foreground: Rgb::from_hex(0x080808),
            styles: LIGHT,
        }
    }

    /// Name of the theme.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The color of text that has no highlight group.
    #[must_use]
    pub const fn default_foreground(&self) -> Rgb {
        self.default_foreground
    }

    /// The style of `group`. Groups without a specific style use the default text color.
    #[must_use]
    pub fn style(&self, group: HighlightGroup) -> TextStyle {
        let found = self
            .styles
            .iter()
            .find(|(g, _)| *g == group)
            .map(|(_, spec)| *spec);
        let spec = found.unwrap_or(StyleSpec {
            foreground: None,
            bold: false,
            italic: false,
        });
        TextStyle {
            foreground: spec
                .foreground
                .map_or(self.default_foreground, Rgb::from_hex),
            bold: spec.bold,
            italic: spec.italic,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_hex_round_trip() {
        assert_eq!(
            Rgb::from_hex(0xCC7832),
            Rgb {
                r: 0xCC,
                g: 0x78,
                b: 0x32
            }
        );
        assert_eq!(Rgb::from_hex(0xCC7832).to_hex(), 0xCC7832);
    }

    #[test]
    fn darcula_matches_phpstorm_values() {
        let theme = SyntaxTheme::darcula();
        assert_eq!(
            theme.style(HighlightGroup::Keyword).foreground.to_hex(),
            0xCC7832
        );
        assert_eq!(
            theme.style(HighlightGroup::String).foreground.to_hex(),
            0x6A8759
        );
        assert_eq!(
            theme.style(HighlightGroup::Number).foreground.to_hex(),
            0x6897BB
        );
        assert_eq!(
            theme.style(HighlightGroup::Variable).foreground.to_hex(),
            0x9876AA
        );
        assert!(theme.style(HighlightGroup::DocComment).italic);
        assert!(!theme.style(HighlightGroup::Keyword).bold);
    }

    #[test]
    fn light_matches_phpstorm_values() {
        let theme = SyntaxTheme::light();
        let keyword = theme.style(HighlightGroup::Keyword);
        assert_eq!(keyword.foreground.to_hex(), 0x0033B3);
        assert!(!keyword.bold);
        assert_eq!(
            theme.style(HighlightGroup::String).foreground.to_hex(),
            0x067D17
        );
        assert_eq!(
            theme.style(HighlightGroup::Number).foreground.to_hex(),
            0x1750EB
        );
        let comment = theme.style(HighlightGroup::Comment);
        assert_eq!(comment.foreground.to_hex(), 0x8C8C8C);
        assert!(comment.italic);
        assert_eq!(
            theme.style(HighlightGroup::Variable).foreground.to_hex(),
            0x660000
        );
    }

    #[test]
    fn unspecified_groups_use_default_text_color() {
        for theme in [SyntaxTheme::darcula(), SyntaxTheme::light()] {
            let style = theme.style(HighlightGroup::Function);
            assert_eq!(style.foreground, theme.default_foreground());
            assert!(!style.bold && !style.italic);
        }
    }

    #[test]
    fn every_group_has_a_style() {
        use HighlightGroup::*;
        for theme in [SyntaxTheme::darcula(), SyntaxTheme::light()] {
            for group in [
                Keyword,
                String,
                Number,
                Comment,
                DocComment,
                Variable,
                Constant,
                BuiltinConstant,
                Type,
                Function,
                Property,
                PhpTag,
                Tag,
                Attribute,
                AttributeValue,
                Key,
            ] {
                let _ = theme.style(group);
            }
        }
    }
}
