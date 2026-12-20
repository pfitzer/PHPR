//! Windowing, theming, widgets and tool windows with PhpStorm look and feel, built on GPUI.
//!
//! Only this crate (and the binary) depend on the UI toolkit; the editor model and the syntax
//! layer stay UI-independent (see ADR 0001).

mod app;
mod auto_import;
mod clipboard;
mod commit_view;
mod completion;
mod console_view;
mod database_view;
mod debug_view;
mod desktop_entry;
mod diagram_view;
mod diff_view;
mod editor_groups;
mod editor_view;
mod evaluate_dialog;
mod file_clipboard;
mod file_dialog;
mod find_dialog;
mod find_view;
mod graph_view;
mod grid;
mod history_view;
mod icons;
mod incoming_dialog;
mod log_filters;
mod log_view;
mod mappings_dialog;
mod markdown;
mod media;
mod merge_view;
pub mod metrics;
mod navigation;
mod places;
mod popup_list;
mod problems_view;
mod project_view;
mod query_console;
mod run_output;
mod run_view;
mod search_bar;
mod search_everywhere;
mod session;
mod shortcuts;
mod shutdown;
mod stash_view;
mod table_view;
mod tabs;
mod terminal_links;
mod terminal_view;
mod text_field;
mod theme;
mod tool_window;
mod tree_selection;
mod window;
mod worktrees_view;

/// Name of this crate, used in diagnostics and log targets.
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

pub use app::{AppOptions, run};
pub use shortcuts::{Focus, Shortcuts, keystroke_from_gpui, newly_pressed};
pub use shutdown::is_closing;
pub use theme::{Color, EditorColors, Theme, ThemeError, ThemeKind, UiColors};
pub use tool_window::{
    Anchor, PlaceholderToolWindow, ProjectToolWindow, ToolWindow, ToolWindows,
    builtin as builtin_tool_windows,
};
pub use window::{EDITOR_FONT, MainWindow};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_matches_package() {
        assert_eq!(CRATE_NAME, "phpr-ui");
    }
}
