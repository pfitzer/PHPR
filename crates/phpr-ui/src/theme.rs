//! Theme tokens: the colors of the window chrome and the editor.
//!
//! Themes are data files (`themes/*.json`) so that palettes can be changed without touching code.
//! The built-in Darcula and Light themes are embedded in the binary. Their values come from
//! PhpStorm's `darcula.theme.json`, `intellijlaf.theme.json` / `Light.theme.json` and the editor
//! color schemes; see `docs/parity/main-window.md` for the source of every token.

use std::str::FromStr;

use serde::Deserialize;

use phpr_syntax::SyntaxTheme;

const DARCULA_JSON: &str = include_str!("../themes/darcula.json");
const LIGHT_JSON: &str = include_str!("../themes/light.json");

/// Errors when loading a theme.
#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    /// A color string is not `#RRGGBB` or `#RRGGBBAA`.
    #[error("invalid color {0:?}: expected #RRGGBB or #RRGGBBAA")]
    InvalidColor(String),
    /// The theme file is not valid JSON or does not match the token schema.
    #[error("invalid theme file: {0}")]
    Parse(#[from] serde_json::Error),
    /// The requested built-in theme name is unknown.
    #[error("unknown theme {0:?}: expected \"darcula\" or \"light\"")]
    UnknownTheme(String),
}

/// An 8-bit RGBA color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Color {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
    /// Alpha channel (255 = opaque).
    pub a: u8,
}

impl Color {
    /// An opaque color from a `0xRRGGBB` value.
    #[must_use]
    pub const fn rgb(hex: u32) -> Self {
        Self {
            r: (hex >> 16) as u8,
            g: (hex >> 8) as u8,
            b: hex as u8,
            a: 255,
        }
    }

    /// The color as `0xRRGGBBAA`, the format GPUI's `rgba()` takes.
    #[must_use]
    pub const fn to_rgba_u32(self) -> u32 {
        ((self.r as u32) << 24) | ((self.g as u32) << 16) | ((self.b as u32) << 8) | self.a as u32
    }
}

impl FromStr for Color {
    type Err = ThemeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || ThemeError::InvalidColor(s.to_owned());
        let digits = s.strip_prefix('#').ok_or_else(invalid)?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        let value = u32::from_str_radix(digits, 16).map_err(|_| invalid())?;
        match digits.len() {
            6 => Ok(Self::rgb(value)),
            8 => Ok(Self {
                r: (value >> 24) as u8,
                g: (value >> 16) as u8,
                b: (value >> 8) as u8,
                a: value as u8,
            }),
            _ => Err(invalid()),
        }
    }
}

impl TryFrom<String> for Color {
    type Error = ThemeError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

/// Colors of the window chrome (menu bar, tool windows, tabs, status bar).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiColors {
    /// Default panel background.
    pub background: Color,
    /// Default text color.
    pub foreground: Color,
    /// Selected item background.
    pub selection_background: Color,
    /// Selected item text.
    pub selection_foreground: Color,
    /// Borders and separators.
    pub border: Color,
    /// Hovered button/item background.
    pub hover_background: Color,
    /// Pressed button/item background.
    pub pressed_background: Color,
    /// Menu bar background.
    pub menu_bar_background: Color,
    /// Menu bar text.
    pub menu_bar_foreground: Color,
    /// Menu bar bottom border.
    pub menu_bar_border: Color,
    /// Popup menu background (`Popup.background` / `PopupMenu.translucentBackground`).
    pub popup_background: Color,
    /// Popup menu border (`Popup.borderColor`).
    pub popup_border: Color,
    /// Separator lines in popup menus (`Menu.separatorColor`).
    pub menu_separator: Color,
    /// Shortcut text in popup menus (`MenuItem.acceleratorForeground`).
    pub menu_accelerator_foreground: Color,
    /// Text of disabled menu items (`MenuItem.disabledForeground`).
    pub menu_disabled_foreground: Color,
    /// Tool window stripe background.
    pub stripe_background: Color,
    /// Hovered stripe button.
    pub stripe_button_hover_background: Color,
    /// Stripe button of an open tool window.
    pub stripe_button_selected_background: Color,
    /// Tool window content background.
    pub tool_window_background: Color,
    /// Active tool window header.
    pub tool_window_header_background: Color,
    /// Inactive tool window header.
    pub tool_window_header_inactive_background: Color,
    /// Editor tab bar background.
    pub tab_bar_background: Color,
    /// Selected editor tab background.
    pub tab_selected_background: Color,
    /// Underline of the selected editor tab.
    pub tab_selected_underline: Color,
    /// Hovered editor tab background.
    pub tab_hover_background: Color,
    /// Tab bar border.
    pub tab_border: Color,
    /// Tab title text.
    pub tab_foreground: Color,
    /// Status bar background.
    pub status_bar_background: Color,
    /// Status bar text.
    pub status_bar_foreground: Color,
    /// Status bar top border.
    pub status_bar_border: Color,
    /// Hovered status bar widget.
    pub status_bar_hover_background: Color,
    /// Tree view background.
    pub tree_background: Color,
    /// Tree view text.
    pub tree_foreground: Color,
}

/// Colors of the editor surface.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditorColors {
    /// Editor background.
    pub background: Color,
    /// Default text color.
    pub foreground: Color,
    /// Caret color.
    pub caret: Color,
    /// Background of the line with the caret.
    pub caret_row: Color,
    /// Gutter background.
    pub gutter_background: Color,
    /// Line number color.
    pub line_numbers: Color,
    /// Line number color on the caret row.
    pub line_numbers_caret_row: Color,
    /// Selection background.
    pub selection_background: Color,
    /// Indent guide lines.
    pub indent_guide: Color,
    /// Syntax errors: the underline and the mark on the error stripe.
    pub error: Color,
    /// Error output in consoles (Run, Git console): `Console | Error output` of the color scheme,
    /// a color of its own that stays readable on the tool window background.
    pub console_error: Color,
    /// The places of a symbol marked by `Highlight Usages in File`.
    pub usage_highlight: Color,
    /// Warnings of the language server: the underline and the mark on the error stripe.
    pub warning: Color,
    /// Information and hints of the language server (weak warnings).
    pub weak_warning: Color,
    /// The right margin line.
    pub right_margin: Color,
    /// Marks of spaces and tabs.
    pub whitespace: Color,
    /// Background of a bracket pair at the caret.
    pub matched_brace: Color,
    /// Gutter mark of added lines.
    pub added_lines: Color,
    /// Gutter mark of modified lines.
    pub modified_lines: Color,
    /// Gutter mark of deleted lines.
    pub deleted_lines: Color,
    /// Gutter mark of lines where only the white space changed.
    pub whitespace_lines: Color,
    /// Background of added lines in a diff.
    pub diff_inserted: Color,
    /// Background of changed lines in a diff.
    pub diff_modified: Color,
    /// Background of deleted lines in a diff.
    pub diff_deleted: Color,
    /// Background of the matches of a search in the file.
    pub search_match: Color,
    /// Background of a line with a breakpoint.
    pub breakpoint_line: Color,
    /// The mark of a breakpoint in the gutter.
    pub breakpoint: Color,
    /// Background of the line where the debugged script stands.
    pub execution_line: Color,
    /// Text color on the execution line; the editor's own color keeps the syntax colors.
    pub execution_text: Color,
}

/// Colors of the terminal; text and background are the editor's.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalColors {
    /// The eight ANSI colors followed by their bright variants.
    pub ansi: [Color; 16],
}

/// Colors of file names by their Git status (`FILESTATUS_*` of PhpStorm's color schemes).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VcsColors {
    /// Changed files.
    pub modified: Color,
    /// New files that git tracks.
    pub added: Color,
    /// Files git does not track.
    pub untracked: Color,
    /// Renamed files.
    pub renamed: Color,
    /// Deleted files.
    pub deleted: Color,
    /// Files with merge conflicts.
    pub conflict: Color,
}

/// Which built-in theme to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemeKind {
    /// PhpStorm's Darcula (dark).
    #[default]
    Darcula,
    /// PhpStorm's IntelliJ Light.
    Light,
}

impl ThemeKind {
    /// The name used on the command line and in the settings file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Darcula => "darcula",
            Self::Light => "light",
        }
    }

    /// The syntax highlighting colors that belong to this theme.
    #[must_use]
    pub const fn syntax_theme(self) -> SyntaxTheme {
        match self {
            Self::Darcula => SyntaxTheme::darcula(),
            Self::Light => SyntaxTheme::light(),
        }
    }
}

impl FromStr for ThemeKind {
    type Err = ThemeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "darcula" | "dark" => Ok(Self::Darcula),
            "light" => Ok(Self::Light),
            _ => Err(ThemeError::UnknownTheme(s.to_owned())),
        }
    }
}

/// A complete theme.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    /// Display name.
    pub name: String,
    /// Whether this is a dark theme.
    pub dark: bool,
    /// Window chrome colors.
    pub ui: UiColors,
    /// Editor colors.
    pub editor: EditorColors,
    /// Terminal colors.
    pub terminal: TerminalColors,
    /// Version control colors.
    pub vcs: VcsColors,
}

impl Theme {
    /// The color of a file name with this Git status.
    pub(crate) fn file_status_color(&self, status: crate::window::FileStatus) -> Color {
        use crate::window::FileStatus;
        match status {
            FileStatus::Modified => self.vcs.modified,
            FileStatus::Added => self.vcs.added,
            FileStatus::Untracked => self.vcs.untracked,
            FileStatus::Renamed => self.vcs.renamed,
            FileStatus::Deleted => self.vcs.deleted,
            FileStatus::Conflict => self.vcs.conflict,
        }
    }

    /// Parses a theme from JSON.
    ///
    /// # Errors
    /// Returns an error if the JSON is malformed, a token is missing or unknown, or a color is
    /// invalid.
    pub fn from_json(json: &str) -> Result<Self, ThemeError> {
        Ok(serde_json::from_str(json)?)
    }

    /// Loads one of the built-in themes.
    ///
    /// # Errors
    /// Returns an error only if the embedded data file is broken (covered by tests).
    pub fn builtin(kind: ThemeKind) -> Result<Self, ThemeError> {
        Self::from_json(match kind {
            ThemeKind::Darcula => DARCULA_JSON,
            ThemeKind::Light => LIGHT_JSON,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_names_round_trip() {
        for kind in [ThemeKind::Darcula, ThemeKind::Light] {
            assert_eq!(kind.name().parse::<ThemeKind>().unwrap(), kind);
        }
    }

    #[test]
    fn parses_rgb_and_rgba_colors() {
        assert_eq!("#3C3F41".parse::<Color>().unwrap(), Color::rgb(0x3C3F41));
        assert_eq!("#3c3f41".parse::<Color>().unwrap(), Color::rgb(0x3C3F41));
        let translucent = "#55555528".parse::<Color>().unwrap();
        assert_eq!((translucent.r, translucent.a), (0x55, 0x28));
        assert_eq!(Color::rgb(0x112233).to_rgba_u32(), 0x1122_33FF);
    }

    #[test]
    fn rejects_malformed_colors() {
        for bad in [
            "", "3C3F41", "#3C3F4", "#3C3F411", "#GGGGGG", "red", "#+12345", "# 12345",
        ] {
            assert!(
                matches!(bad.parse::<Color>(), Err(ThemeError::InvalidColor(_))),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn builtin_themes_load() {
        let darcula = Theme::builtin(ThemeKind::Darcula).unwrap();
        let light = Theme::builtin(ThemeKind::Light).unwrap();
        assert_eq!((darcula.name.as_str(), darcula.dark), ("Darcula", true));
        assert_eq!((light.name.as_str(), light.dark), ("Light", false));
    }

    #[test]
    fn builtin_values_match_phpstorm_sources() {
        let darcula = Theme::builtin(ThemeKind::Darcula).unwrap();
        assert_eq!(darcula.ui.background, Color::rgb(0x3C3F41));
        assert_eq!(darcula.ui.foreground, Color::rgb(0xBBBBBB));
        assert_eq!(darcula.ui.tab_selected_background, Color::rgb(0x4E5254));
        assert_eq!(darcula.editor.background, Color::rgb(0x2B2B2B));
        assert_eq!(darcula.editor.gutter_background, Color::rgb(0x313335));
        assert_eq!(darcula.editor.line_numbers, Color::rgb(0x606366));

        let light = Theme::builtin(ThemeKind::Light).unwrap();
        assert_eq!(light.ui.background, Color::rgb(0xF2F2F2));
        assert_eq!(light.ui.tab_selected_underline, Color::rgb(0x4083C9));
        assert_eq!(light.editor.caret_row, Color::rgb(0xFCFAED));
        assert_eq!(light.editor.selection_background, Color::rgb(0xA6D2FF));
    }

    /// Error output in the consoles is painted on the tool window background, so it must be
    /// readable there: the editor's error color (`#BC3F3C`) is not (about 2:1 in Darcula).
    #[test]
    fn console_error_output_is_readable_on_the_tool_window_background() {
        fn luminance(c: Color) -> f64 {
            let linear = |channel: u8| {
                let value = f64::from(channel) / 255.0;
                if value <= 0.03928 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
        }
        fn contrast(a: Color, b: Color) -> f64 {
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        }
        let darcula = Theme::builtin(ThemeKind::Darcula).unwrap();
        let light = Theme::builtin(ThemeKind::Light).unwrap();
        // The values of `Console | Error output` in PhpStorm's Darcula and Default schemes.
        assert_eq!(darcula.editor.console_error, Color::rgb(0xFF6B68));
        assert_eq!(light.editor.console_error, Color::rgb(0x7F0000));
        for theme in [&darcula, &light] {
            let ratio = contrast(theme.editor.console_error, theme.ui.tree_background);
            assert!(ratio >= 3.5, "{}: {ratio:.2}:1", theme.name);
        }
        assert!(
            contrast(darcula.editor.error, darcula.ui.tree_background) < 3.0,
            "the editor error color is the one that was too dark"
        );
    }

    #[test]
    fn dark_theme_has_dark_editor_and_light_theme_light_editor() {
        let luma = |c: Color| u32::from(c.r) + u32::from(c.g) + u32::from(c.b);
        let darcula = Theme::builtin(ThemeKind::Darcula).unwrap();
        let light = Theme::builtin(ThemeKind::Light).unwrap();
        assert!(luma(darcula.editor.background) < luma(darcula.editor.foreground));
        assert!(luma(light.editor.background) > luma(light.editor.foreground));
    }

    #[test]
    fn unknown_or_missing_tokens_are_errors() {
        let json = include_str!("../themes/light.json");
        let extra = json.replacen("\"dark\": false,", "\"dark\": false, \"bogus\": 1,", 1);
        assert!(matches!(
            Theme::from_json(&extra),
            Err(ThemeError::Parse(_))
        ));
        let missing = json.replacen("\"caret\": \"#000000\",", "", 1);
        assert!(matches!(
            Theme::from_json(&missing),
            Err(ThemeError::Parse(_))
        ));
        let bad_color = json.replacen("#F2F2F2", "#F2F2", 1);
        assert!(matches!(
            Theme::from_json(&bad_color),
            Err(ThemeError::Parse(_))
        ));
        assert!(Theme::from_json("not json").is_err());
    }

    #[test]
    fn theme_kind_parses_names() {
        assert_eq!("darcula".parse::<ThemeKind>().unwrap(), ThemeKind::Darcula);
        assert_eq!("Dark".parse::<ThemeKind>().unwrap(), ThemeKind::Darcula);
        assert_eq!("LIGHT".parse::<ThemeKind>().unwrap(), ThemeKind::Light);
        assert!(matches!(
            "solarized".parse::<ThemeKind>(),
            Err(ThemeError::UnknownTheme(_))
        ));
    }

    #[test]
    fn syntax_theme_follows_theme_kind() {
        assert_eq!(ThemeKind::Darcula.syntax_theme().name(), "Darcula");
        assert_eq!(ThemeKind::Light.syntax_theme().name(), "Light");
    }
}
