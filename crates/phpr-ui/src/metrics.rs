//! Layout metrics in logical pixels (GPUI scales them with the display).
//!
//! Sources are listed in `docs/parity/main-window.md`: values marked *measured* were taken from
//! a running RustRover 2026.3 (same platform UI as PhpStorm) at 100 % scale; values marked
//! *theme* come from `darcula.theme.json`; the others are placeholders until verified.

/// Height of the menu bar row (measured: 40 px, 43 px including the window frame).
pub const MENU_BAR_HEIGHT: f32 = 40.0;
/// Width of a tool window stripe (measured).
pub const STRIPE_WIDTH: f32 = 40.0;
/// Size of a stripe button (placeholder).
pub const STRIPE_BUTTON_SIZE: f32 = 32.0;
/// Width of the Project tool window (placeholder).
pub const PROJECT_PANEL_WIDTH: f32 = 260.0;
/// Height of a tool window header (measured: 40 px).
pub const TOOL_WINDOW_HEADER_HEIGHT: f32 = 40.0;
/// Height of the editor tab bar (measured: 40 px).
pub const TAB_BAR_HEIGHT: f32 = 40.0;
/// Height of the underline of the selected tab (theme: `EditorTabs.underlineHeight.compact` 3).
pub const TAB_UNDERLINE_HEIGHT: f32 = 3.0;
/// Height of the status bar (measured: 32 px).
pub const STATUS_BAR_HEIGHT: f32 = 32.0;
/// Height of a tree row (placeholder; the theme says 20 for the classic UI).
pub const TREE_ROW_HEIGHT: f32 = 24.0;
/// Font size of the UI text (placeholder, JetBrains default 13).
pub const UI_FONT_SIZE: f32 = 13.0;
/// Font size of the editor text (PhpStorm default 13).
pub const EDITOR_FONT_SIZE: f32 = 13.0;
/// Line height of the editor (placeholder; verify in the editor view ticket).
pub const EDITOR_LINE_HEIGHT: f32 = 20.0;
/// Width of the editor gutter (placeholder).
pub const GUTTER_WIDTH: f32 = 56.0;
