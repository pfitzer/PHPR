//! The icons: a selection of Lucide (ISC license), embedded as SVG and tinted for the theme.
//! Which icon stands for what is recorded in `docs/parity/icons.md`.

use std::borrow::Cow;
use std::path::Path;

use gpui_kit::assets::{Assets, IconName, icon_assets};
use gpui_kit::gpui::{AssetSource, Result, Rgba, SharedString, Styled, Svg, px, rgb, svg};

icon_assets!(
    Selected,
    [
        ArrowDownToDot,
        ArrowDownToLine,
        ArrowRightToLine,
        ArrowUpFromDot,
        Bell,
        Braces,
        Bug,
        ChevronDown,
        ChevronRight,
        ChevronsDownUp,
        ChevronsUpDown,
        CircleAlert,
        CodeXml,
        Copy,
        Crosshair,
        Database,
        EllipsisVertical,
        File,
        FileBraces,
        FileCode,
        FileText,
        Folder,
        GitBranch,
        GitCommitHorizontal,
        Grid2x2,
        Hash,
        RotateCcwClock,
        ListTree,
        Minus,
        Play,
        Plus,
        RedoDot,
        Scan,
        Search,
        Square,
        SquareTerminal,
        Star,
        Tag,
        TextWrap,
        Trash,
        X,
        ZoomIn,
        ZoomOut,
    ]
);

/// The icons of PHPR together with the ones the widget library needs.
pub(crate) struct PhprAssets;

impl AssetSource for PhprAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Selected.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(Selected.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// Size of the icons in the tool window stripes.
pub(crate) const STRIPE_ICON_SIZE: f32 = 20.0;

/// Size of the icons in trees and tabs.
pub(crate) const SMALL_ICON_SIZE: f32 = 16.0;

/// An icon in one color.
pub(crate) fn icon(name: IconName, size: f32, color: Rgba) -> Svg {
    svg()
        .path(name.path())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// The icon of a tool window.
pub(crate) fn tool_window_icon(id: &str) -> IconName {
    match id {
        "Project" => IconName::Folder,
        "Commit" => IconName::GitCommitHorizontal,
        "Structure" => IconName::ListTree,
        "Terminal" => IconName::SquareTerminal,
        "Find" => IconName::Search,
        "Problems" => IconName::CircleAlert,
        "Git" => IconName::GitBranch,
        "Run" => IconName::Play,
        "Debug" => IconName::Bug,
        "Database" => IconName::Database,
        "Notifications" => IconName::Bell,
        _ => IconName::File,
    }
}

/// The file types that have an icon of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    Folder,
    Php,
    Html,
    Css,
    JavaScript,
    Json,
    Markdown,
    Other,
}

impl FileKind {
    /// The kind of a file, by its extension.
    pub(crate) fn of_file(path: &Path) -> FileKind {
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        match extension.as_deref() {
            Some("php" | "phtml") => FileKind::Php,
            Some("html" | "htm" | "xhtml") => FileKind::Html,
            Some("css" | "scss" | "sass" | "less") => FileKind::Css,
            Some("js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx") => FileKind::JavaScript,
            Some("json" | "lock") => FileKind::Json,
            Some("md" | "markdown") => FileKind::Markdown,
            _ => FileKind::Other,
        }
    }

    pub(crate) fn name(self) -> IconName {
        match self {
            FileKind::Folder => IconName::Folder,
            FileKind::Php => IconName::FileCode,
            FileKind::Html => IconName::CodeXml,
            FileKind::Css => IconName::Hash,
            FileKind::JavaScript => IconName::FileBraces,
            FileKind::Json => IconName::Braces,
            FileKind::Markdown => IconName::FileText,
            FileKind::Other => IconName::File,
        }
    }

    /// The tint, chosen for the background of a dark or a light theme.
    pub(crate) fn color(self, dark: bool) -> Rgba {
        let (on_dark, on_light) = match self {
            FileKind::Folder | FileKind::Other => (0x00AF_B1B3, 0x006E_6E6E),
            FileKind::Php => (0x00B0_9CE0, 0x0066_4DA8),
            FileKind::Html => (0x00E8_8D67, 0x00C2_5A2B),
            FileKind::Css => (0x0056_A8F5, 0x001F_6FC4),
            FileKind::JavaScript => (0x00E0_C24C, 0x0096_7A00),
            FileKind::Json => (0x00C9_A26D, 0x008A_6428),
            FileKind::Markdown => (0x006A_AB73, 0x003B_7D45),
        };
        rgb(if dark { on_dark } else { on_light })
    }

    /// The icon in a tree or tab.
    pub(crate) fn icon(self, dark: bool) -> Svg {
        icon(self.name(), SMALL_ICON_SIZE, self.color(dark))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [FileKind; 8] = [
        FileKind::Folder,
        FileKind::Php,
        FileKind::Html,
        FileKind::Css,
        FileKind::JavaScript,
        FileKind::Json,
        FileKind::Markdown,
        FileKind::Other,
    ];

    fn assert_embedded(name: IconName) {
        // From the own selection: the widget library's set may change.
        let bytes = Selected.load(&name.path()).expect("load");
        let bytes = bytes.unwrap_or_else(|| panic!("{} is not selected", name.path()));
        assert!(bytes.windows(4).any(|w| w == b"<svg"));
    }

    #[test]
    fn every_used_icon_is_embedded() {
        for kind in KINDS {
            assert_embedded(kind.name());
        }
        let windows = crate::tool_window::builtin(crate::tool_window::ToolWindowViews::default());
        for window in &windows {
            let name = tool_window_icon(window.id());
            assert_ne!(name.path(), IconName::File.path(), "{}", window.id());
            assert_embedded(name);
        }
        assert_embedded(IconName::ChevronDown);
        assert_embedded(IconName::ChevronRight);
        // The branch popup and the image viewer.
        for name in [
            IconName::ChevronsDownUp,
            IconName::Grid2x2,
            IconName::Plus,
            IconName::Scan,
            IconName::Star,
            IconName::Tag,
            IconName::ZoomIn,
            IconName::ZoomOut,
        ] {
            assert_embedded(name);
        }
    }

    #[test]
    fn file_kinds_follow_the_extension() {
        for (path, kind) in [
            ("a/index.PHP", FileKind::Php),
            ("a.blade.php", FileKind::Php),
            ("a.htm", FileKind::Html),
            ("a.scss", FileKind::Css),
            ("a.ts", FileKind::JavaScript),
            ("composer.json", FileKind::Json),
            ("composer.lock", FileKind::Json),
            ("README.md", FileKind::Markdown),
            ("Makefile", FileKind::Other),
            (".env", FileKind::Other),
        ] {
            assert_eq!(FileKind::of_file(Path::new(path)), kind, "{path}");
        }
    }
}
