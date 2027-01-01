//! `New Scratch File` (`Ctrl+Alt+Shift+Insert`): choose a language, then a scratch file of that
//! language is created in the `Scratches` folder of `Scratches and Consoles` and opened
//! (`docs/parity/scratches.md`).

use gpui_kit::gpui::{Context, Window};

use super::MainWindow;
use super::places::PlacePopup;
use crate::popup_list::PopupItem;

/// A language a scratch file can be created in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ScratchLanguage {
    /// The name in the list.
    pub(super) name: &'static str,
    /// The file extension, without the dot.
    pub(super) extension: &'static str,
    /// What a new file contains.
    content: &'static str,
}

/// The languages of the list, the order in which they are shown.
pub(super) const LANGUAGES: [ScratchLanguage; 11] = [
    ScratchLanguage {
        name: "PHP",
        extension: "php",
        content: "<?php\n\n",
    },
    ScratchLanguage {
        name: "Plain text",
        extension: "txt",
        content: "",
    },
    ScratchLanguage {
        name: "HTML",
        extension: "html",
        content: "",
    },
    ScratchLanguage {
        name: "JavaScript",
        extension: "js",
        content: "",
    },
    ScratchLanguage {
        name: "TypeScript",
        extension: "ts",
        content: "",
    },
    ScratchLanguage {
        name: "JSON",
        extension: "json",
        content: "",
    },
    ScratchLanguage {
        name: "CSS",
        extension: "css",
        content: "",
    },
    ScratchLanguage {
        name: "Markdown",
        extension: "md",
        content: "",
    },
    ScratchLanguage {
        name: "XML",
        extension: "xml",
        content: "",
    },
    ScratchLanguage {
        name: "YAML",
        extension: "yml",
        content: "",
    },
    ScratchLanguage {
        name: "SQL",
        extension: "sql",
        content: "",
    },
];

/// The first free file name: `scratch.php`, then `scratch_1.php`, `scratch_2.php` and so on.
/// `taken` says whether a name is in use.
pub(super) fn free_name(extension: &str, taken: impl Fn(&str) -> bool) -> String {
    let first = format!("scratch.{extension}");
    if !taken(&first) {
        return first;
    }
    (1..)
        .map(|number| format!("scratch_{number}.{extension}"))
        .find(|name| !taken(name))
        .unwrap_or(first)
}

impl MainWindow {
    /// `New Scratch File`: the list of languages.
    pub(super) fn open_new_scratch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project_view.read(cx).scratch_files_dir().is_none() {
            self.show_message("Scratch files need an open project".to_owned(), cx);
            return;
        }
        let all = LANGUAGES
            .iter()
            .map(|language| {
                (
                    *language,
                    PopupItem {
                        title: language.name.to_owned(),
                        detail: format!(".{}", language.extension),
                        highlights: Vec::new(),
                        badge: None,
                    },
                )
            })
            .collect();
        let kind = PlacePopup::Scratch {
            all,
            shown: Vec::new(),
        };
        self.open_place_popup(kind, "New Scratch File", window, cx);
    }

    /// Creates the scratch file and opens it.
    pub(super) fn create_scratch(
        &mut self,
        language: ScratchLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.project_view.read(cx).scratch_files_dir() else {
            return;
        };
        let name = free_name(language.extension, |name| folder.join(name).exists());
        let file = folder.join(name);
        if let Err(err) =
            std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&file, language.content))
        {
            tracing::warn!(%err, "cannot create the scratch file");
            self.show_message(format!("Cannot create the scratch file: {err}"), cx);
            return;
        }
        self.project_view
            .update(cx, |view, cx| view.scratch_added(&file, cx));
        self.open_file(&file, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_free_name_is_taken() {
        assert_eq!(free_name("php", |_| false), "scratch.php");
        assert_eq!(free_name("php", |n| n == "scratch.php"), "scratch_1.php");
        assert_eq!(
            free_name("php", |n| n == "scratch.php" || n == "scratch_1.php"),
            "scratch_2.php"
        );
        // Another extension has its own numbering.
        assert_eq!(free_name("js", |n| n == "scratch.php"), "scratch.js");
    }

    #[test]
    fn a_new_php_scratch_file_starts_with_the_open_tag() {
        assert_eq!(LANGUAGES[0].extension, "php");
        assert_eq!(LANGUAGES[0].content, "<?php\n\n");
    }
}
