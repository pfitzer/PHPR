//! Creating files and folders from templates (`New` in the Project view). Nothing that exists is
//! ever overwritten.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};

/// What can be created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Template {
    /// An empty file with the name as typed.
    File,
    /// A folder.
    Directory,
    /// A PHP script.
    PhpFile,
    /// A PHP class with its namespace.
    PhpClass,
    /// A JavaScript file.
    JavaScript,
    /// A TypeScript file.
    TypeScript,
    /// An HTML page.
    Html,
    /// A CSS stylesheet.
    Stylesheet,
    /// `composer.json`.
    ComposerJson,
    /// `.editorconfig`.
    EditorConfig,
    /// A Markdown document.
    Markdown,
}

impl Template {
    /// All templates in the order they are offered.
    pub const ALL: [Template; 11] = [
        Template::PhpFile,
        Template::PhpClass,
        Template::File,
        Template::Directory,
        Template::JavaScript,
        Template::TypeScript,
        Template::Html,
        Template::Stylesheet,
        Template::ComposerJson,
        Template::EditorConfig,
        Template::Markdown,
    ];

    /// PhpStorm's name of the entry.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Template::File => "File",
            Template::Directory => "Directory",
            Template::PhpFile => "PHP File",
            Template::PhpClass => "PHP Class",
            Template::JavaScript => "JavaScript File",
            Template::TypeScript => "TypeScript File",
            Template::Html => "HTML File",
            Template::Stylesheet => "Stylesheet",
            Template::ComposerJson => "composer.json File",
            Template::EditorConfig => "EditorConfig File",
            Template::Markdown => "Markdown File",
        }
    }

    /// The name of a file that is always called the same; the user is not asked for one.
    #[must_use]
    pub fn fixed_name(self) -> Option<&'static str> {
        match self {
            Template::ComposerJson => Some("composer.json"),
            Template::EditorConfig => Some(".editorconfig"),
            _ => None,
        }
    }

    /// The extension added to a name without it.
    #[must_use]
    pub fn extension(self) -> Option<&'static str> {
        match self {
            Template::PhpFile | Template::PhpClass => Some("php"),
            Template::JavaScript => Some("js"),
            Template::TypeScript => Some("ts"),
            Template::Html => Some("html"),
            Template::Stylesheet => Some("css"),
            Template::Markdown => Some("md"),
            _ => None,
        }
    }
}

/// Why nothing was created.
#[derive(Debug, thiserror::Error)]
pub enum CreateError {
    /// No name was given.
    #[error("Enter a name")]
    Empty,
    /// The name cannot be used.
    #[error("'{0}' is not a valid name")]
    Invalid(String),
    /// A PHP class needs a name PHP accepts.
    #[error("'{0}' is not a valid class name")]
    ClassName(String),
    /// Something with this name is already there.
    #[error("'{0}' already exists")]
    Exists(String),
    /// The file system refused.
    #[error("cannot create '{path}': {source}")]
    Io {
        /// What was to be created.
        path: String,
        /// Why not.
        source: io::Error,
    },
}

/// Whether a part of a path can be a file name on Windows and Linux alike. Windows also forbids
/// these in names inside WSL when they are created through the share.
fn valid_part(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.ends_with(['.', ' '])
        && !part.contains(['<', '>', ':', '"', '|', '?', '*', '\0'])
        && !part.chars().any(char::is_control)
}

/// The parts of a typed name like `sub/folder/Name`; `\` separates too.
fn parts(name: &str) -> Result<Vec<&str>, CreateError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CreateError::Empty);
    }
    let parts: Vec<&str> = name.split(['/', '\\']).collect();
    if parts.iter().all(|part| valid_part(part)) {
        Ok(parts)
    } else {
        Err(CreateError::Invalid(name.to_owned()))
    }
}

fn is_class_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric())
}

/// The namespace PSR-4 of `composer.json` gives the folder, if one of its entries covers it.
#[must_use]
pub fn namespace_of(root: &Path, folder: &Path) -> Option<String> {
    let composer = fs::read_to_string(root.join("composer.json")).ok()?;
    let composer: serde_json::Value = serde_json::from_str(&composer).ok()?;
    let relative: Vec<String> = folder
        .strip_prefix(root)
        .ok()?
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let mut best: Option<(usize, String)> = None;
    for section in ["autoload", "autoload-dev"] {
        let Some(map) = composer[section]["psr-4"].as_object() else {
            continue;
        };
        for (prefix, folders) in map {
            let folders = match folders {
                serde_json::Value::String(one) => vec![one.as_str()],
                serde_json::Value::Array(many) => many.iter().filter_map(|f| f.as_str()).collect(),
                _ => continue,
            };
            for mapped in folders {
                let mapped: Vec<&str> = mapped
                    .split(['/', '\\'])
                    .filter(|part| !part.is_empty() && *part != ".")
                    .collect();
                let covers = mapped.len() <= relative.len()
                    && mapped.iter().zip(&relative).all(|(a, b)| a == b);
                // The most specific mapping wins.
                if covers
                    && best
                        .as_ref()
                        .is_none_or(|(length, _)| mapped.len() > *length)
                {
                    let namespace: Vec<&str> = prefix
                        .split('\\')
                        .filter(|part| !part.is_empty())
                        .chain(relative[mapped.len()..].iter().map(String::as_str))
                        .collect();
                    best = Some((mapped.len(), namespace.join("\\")));
                }
            }
        }
    }
    best.map(|(_, namespace)| namespace)
        .filter(|namespace| !namespace.is_empty())
}

/// The content of a new file at `path`.
fn content(template: Template, root: &Path, path: &Path) -> String {
    match template {
        Template::PhpFile => "<?php\n\n".to_owned(),
        Template::PhpClass => {
            let class = path
                .file_stem()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let namespace = path
                .parent()
                .and_then(|folder| namespace_of(root, folder))
                .map_or_else(String::new, |n| format!("namespace {n};\n\n"));
            format!("<?php\n\n{namespace}class {class}\n{{\n\n}}\n")
        }
        Template::Html => "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n    <meta charset=\"UTF-8\">\n    <title>Title</title>\n</head>\n<body>\n\n</body>\n</html>\n".to_owned(),
        Template::ComposerJson => "{\n    \"name\": \"vendor/project\",\n    \"type\": \"project\",\n    \"require\": {}\n}\n".to_owned(),
        Template::EditorConfig => "root = true\n\n[*]\ncharset = utf-8\nend_of_line = lf\nindent_size = 4\nindent_style = space\ninsert_final_newline = true\ntrim_trailing_whitespace = true\n".to_owned(),
        _ => String::new(),
    }
}

/// Creates `name` inside `folder` of the project at `root`; folders on the way are created too.
/// Returns what was created.
///
/// # Errors
/// If the name cannot be used, it exists already or the file system refuses.
pub fn create(
    template: Template,
    root: &Path,
    folder: &Path,
    name: &str,
) -> Result<PathBuf, CreateError> {
    let name = template.fixed_name().unwrap_or(name);
    let mut parts = parts(name)?;
    let last = parts.pop().ok_or(CreateError::Empty)?;
    let file_name = match template.extension() {
        Some(extension)
            if !Path::new(last)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(extension)) =>
        {
            format!("{last}.{extension}")
        }
        _ => last.to_owned(),
    };
    if template == Template::PhpClass {
        let class = Path::new(&file_name)
            .file_stem()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if !is_class_name(&class) {
            return Err(CreateError::ClassName(class));
        }
    }
    let mut parent = folder.to_owned();
    parent.extend(parts);
    let path = parent.join(&file_name);
    let io = |source: io::Error| {
        if source.kind() == io::ErrorKind::AlreadyExists {
            CreateError::Exists(file_name.clone())
        } else {
            CreateError::Io {
                path: path.display().to_string(),
                source,
            }
        }
    };
    if template == Template::Directory {
        fs::create_dir_all(&parent).map_err(io)?;
        fs::create_dir(&path).map_err(io)?;
        return Ok(path);
    }
    fs::create_dir_all(&parent).map_err(io)?;
    // Fails if anything has this name, so that nothing is overwritten.
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(io)?;
    file.write_all(content(template, root, &path).as_bytes())
        .map_err(io)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("phpr-new-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap_or_default();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn a_php_class_gets_the_namespace_of_its_folder() {
        let root = Folder::new("class");
        let composer = r#"{"autoload": {"psr-4": {"App\\": "src/", "App\\Special\\": ["src/special"]}},
            "autoload-dev": {"psr-4": {"Tests\\": "tests"}}}"#;
        fs::write(root.0.join("composer.json"), composer).unwrap_or_default();
        let src = root.0.join("src");
        let namespace = |folder: &str| namespace_of(&root.0, &root.0.join(folder));
        assert_eq!(namespace("src").as_deref(), Some("App"));
        assert_eq!(
            namespace("src/Model/User").as_deref(),
            Some("App\\Model\\User")
        );
        assert_eq!(
            namespace("src/special/A").as_deref(),
            Some("App\\Special\\A")
        );
        assert_eq!(namespace("tests/Unit").as_deref(), Some("Tests\\Unit"));
        assert_eq!(namespace("lib"), None);

        let created = create(Template::PhpClass, &root.0, &src, "Model\\User");
        let created = created.unwrap_or_default();
        assert_eq!(created, src.join("Model").join("User.php"));
        assert_eq!(
            read(&created),
            "<?php\n\nnamespace App\\Model;\n\nclass User\n{\n\n}\n"
        );
        // Without a mapping there is no namespace.
        let plain = create(Template::PhpClass, &root.0, &root.0, "Plain.php").unwrap_or_default();
        assert_eq!(read(&plain), "<?php\n\nclass Plain\n{\n\n}\n");
    }

    #[test]
    fn nothing_that_exists_is_overwritten() {
        let root = Folder::new("exists");
        fs::write(root.0.join("a.php"), "keep").unwrap_or_default();
        for template in [Template::PhpFile, Template::PhpClass] {
            let result = create(template, &root.0, &root.0, "a");
            assert!(matches!(result, Err(CreateError::Exists(_))), "{result:?}");
        }
        assert_eq!(read(&root.0.join("a.php")), "keep");
        let dir = create(Template::Directory, &root.0, &root.0, "x/y");
        assert_eq!(dir.unwrap_or_default(), root.0.join("x").join("y"));
        let again = create(Template::Directory, &root.0, &root.0, "x/y");
        assert!(matches!(again, Err(CreateError::Exists(_))));
    }

    #[test]
    fn names_cannot_leave_the_folder() {
        let root = Folder::new("names");
        for name in [
            "",
            "  ",
            "..",
            "../x",
            "a/../../x",
            "/x",
            "a//b",
            "C:\\x",
            "a?",
            "x.",
        ] {
            let result = create(Template::File, &root.0, &root.0, name);
            assert!(result.is_err(), "{name:?} gave {result:?}");
        }
        let bad = create(Template::PhpClass, &root.0, &root.0, "1abc");
        assert!(matches!(bad, Err(CreateError::ClassName(_))));
    }

    #[test]
    fn extensions_and_fixed_names() {
        let root = Folder::new("fixed");
        let name = |template, typed: &str| {
            let path = create(template, &root.0, &root.0, typed).unwrap_or_default();
            path.file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
        };
        assert_eq!(name(Template::JavaScript, "app"), "app.js");
        assert_eq!(name(Template::Markdown, "read.md"), "read.md");
        assert_eq!(name(Template::File, ".env"), ".env");
        assert_eq!(name(Template::ComposerJson, "ignored"), "composer.json");
        assert_eq!(name(Template::EditorConfig, ""), ".editorconfig");
    }
}
