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
        Container,
        Copy,
        Crosshair,
        Database,
        EllipsisVertical,
        File,
        FileArchive,
        FileBraces,
        FileCode,
        FileCog,
        FileImage,
        FileKey,
        FileLock,
        FileTerminal,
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
    TypeScript,
    Yaml,
    Xml,
    Sql,
    Docker,
    /// `.gitignore`, `.gitattributes` and the like.
    Git,
    /// `.env` and `.env.*`.
    Env,
    Image,
    /// `composer.lock`, `package-lock.json`, `*.lock`.
    Lock,
    /// `.ini`, `.toml`, `.conf`, `.editorconfig`, `Caddyfile`.
    Config,
    Shell,
    Archive,
    Other,
}

impl FileKind {
    /// The kind of a file, by its name and extension.
    pub(crate) fn of_file(path: &Path) -> FileKind {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        // Files that are known by their name.
        if name == ".env" || name.starts_with(".env.") || name.ends_with(".env") {
            return FileKind::Env;
        }
        if name.starts_with("dockerfile")
            || name.ends_with(".dockerfile")
            || name == ".dockerignore"
            || name.starts_with("docker-compose.")
            || name.starts_with("compose.") && matches!(extension.as_deref(), Some("yml" | "yaml"))
        {
            return FileKind::Docker;
        }
        if matches!(
            name.as_str(),
            ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitkeep" | ".mailmap"
        ) {
            return FileKind::Git;
        }
        if matches!(
            name.as_str(),
            "package-lock.json" | "npm-shrinkwrap.json" | "pnpm-lock.yaml" | "yarn.lock"
        ) {
            return FileKind::Lock;
        }
        if matches!(name.as_str(), "caddyfile" | ".editorconfig") {
            return FileKind::Config;
        }
        match extension.as_deref() {
            Some("php" | "phtml") => FileKind::Php,
            Some("html" | "htm" | "xhtml") => FileKind::Html,
            Some("css" | "scss" | "sass" | "less") => FileKind::Css,
            Some("js" | "jsx" | "mjs" | "cjs") => FileKind::JavaScript,
            Some("ts" | "tsx" | "mts" | "cts") => FileKind::TypeScript,
            Some("json" | "jsonc" | "json5") => FileKind::Json,
            Some("lock") => FileKind::Lock,
            Some("md" | "markdown") => FileKind::Markdown,
            Some("yml" | "yaml") => FileKind::Yaml,
            Some("xml" | "xsd" | "xsl" | "xslt" | "dist" | "wsdl") => FileKind::Xml,
            Some("sql") => FileKind::Sql,
            Some("png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "ico" | "bmp" | "avif") => {
                FileKind::Image
            }
            Some("ini" | "toml" | "conf" | "cfg" | "properties") => FileKind::Config,
            Some("sh" | "bash" | "zsh" | "fish" | "bat" | "cmd" | "ps1") => FileKind::Shell,
            Some("zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "phar") => {
                FileKind::Archive
            }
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
            FileKind::TypeScript => IconName::FileBraces,
            FileKind::Yaml | FileKind::Config => IconName::FileCog,
            FileKind::Xml => IconName::FileCode,
            FileKind::Sql => IconName::Database,
            FileKind::Docker => IconName::Container,
            FileKind::Git => IconName::GitBranch,
            FileKind::Env => IconName::FileKey,
            FileKind::Image => IconName::FileImage,
            FileKind::Lock => IconName::FileLock,
            FileKind::Shell => IconName::FileTerminal,
            FileKind::Archive => IconName::FileArchive,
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
            FileKind::TypeScript => (0x004A_9CE6, 0x0020_6FB8),
            FileKind::Yaml | FileKind::Config => (0x00B3_B8A1, 0x0074_7A5C),
            FileKind::Xml => (0x0079_B8A5, 0x002F_7F6B),
            FileKind::Sql => (0x00D0_8AC0, 0x009A_4E8A),
            FileKind::Docker => (0x0040_9EE6, 0x0018_6CB8),
            FileKind::Git => (0x00E0_6C55, 0x00B8_3A25),
            FileKind::Env => (0x00D4_B05A, 0x008F_7320),
            FileKind::Image => (0x0094_C46C, 0x0052_8A2E),
            FileKind::Lock => (0x00C9_A26D, 0x008A_6428),
            FileKind::Shell => (0x0088_C078, 0x0048_8A3C),
            FileKind::Archive => (0x00C2_8B5C, 0x0085_5520),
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

    const KINDS: [FileKind; 20] = [
        FileKind::Folder,
        FileKind::Php,
        FileKind::Html,
        FileKind::Css,
        FileKind::JavaScript,
        FileKind::Json,
        FileKind::Markdown,
        FileKind::TypeScript,
        FileKind::Yaml,
        FileKind::Xml,
        FileKind::Sql,
        FileKind::Docker,
        FileKind::Git,
        FileKind::Env,
        FileKind::Image,
        FileKind::Lock,
        FileKind::Config,
        FileKind::Shell,
        FileKind::Archive,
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
            ("a.js", FileKind::JavaScript),
            ("a.ts", FileKind::TypeScript),
            ("composer.json", FileKind::Json),
            ("composer.lock", FileKind::Lock),
            ("package-lock.json", FileKind::Lock),
            ("README.md", FileKind::Markdown),
            ("Makefile", FileKind::Other),
            (".env", FileKind::Env),
            (".env.local", FileKind::Env),
            ("config.yml", FileKind::Yaml),
            ("phpunit.xml.dist", FileKind::Xml),
            ("schema.SQL", FileKind::Sql),
            ("Dockerfile", FileKind::Docker),
            ("docker-compose.yml", FileKind::Docker),
            (".dockerignore", FileKind::Docker),
            (".gitignore", FileKind::Git),
            ("logo.PNG", FileKind::Image),
            ("Caddyfile", FileKind::Config),
            ("php.ini", FileKind::Config),
            ("deploy.sh", FileKind::Shell),
            ("a/b.zip", FileKind::Archive),
        ] {
            assert_eq!(FileKind::of_file(Path::new(path)), kind, "{path}");
        }
    }
}
