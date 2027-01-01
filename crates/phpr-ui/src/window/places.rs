//! The navigation actions of the window: Go to Line, Back and Forward, Recent Locations, Last
//! Edit Location and bookmarks.

use std::path::Path;

use gpui_kit::gpui::{Context, Entity, Window};
use phpr_editor::TextChange;
use phpr_settings::Bookmark;

use super::MainWindow;
use crate::editor_view::EditorView;
use crate::places::{Place, shift_bookmarks, toggle_bookmark};
use crate::popup_list::PopupItem;

/// The name that stands for the row `Edit Configurations...` in the list of run configurations.
const EDIT_CONFIGURATIONS: &str = "\u{0}edit";

/// What the open popup chooses, if it is one of these.
pub(super) enum PlacePopup {
    /// `Go to Line:Column`.
    Line,
    /// The mnemonic of a new bookmark.
    Mnemonic,
    /// A list of places (recent locations, bookmarks); `shown` are the ones in the list.
    List {
        all: Vec<(Place, PopupItem)>,
        shown: Vec<Place>,
    },
    /// The run configurations (`Run...`); `shown` are the names of the ones in the list.
    Runs {
        all: Vec<(String, PopupItem)>,
        shown: Vec<String>,
        /// What choosing a row does.
        choice: super::running::RunChoice,
    },
    /// The project widget of the header: recent projects and the actions to open or create one;
    /// `shown` are the choices of the rows in the list.
    Projects {
        all: Vec<(ProjectChoice, PopupItem)>,
        shown: Vec<ProjectChoice>,
    },
    /// `New Scratch File`: the languages to choose from.
    Scratch {
        all: Vec<(super::scratch::ScratchLanguage, PopupItem)>,
        shown: Vec<super::scratch::ScratchLanguage>,
    },
}

/// What a row of the project popup does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ProjectChoice {
    /// Opens the recent project in this folder.
    Recent(String),
    /// `Open...`.
    Open,
    /// `New Project...`.
    New,
    /// `Clone Repository...`.
    Clone,
}

/// `line` or `line:column`, from 1.
fn parse_position(query: &str) -> Option<(usize, Option<usize>)> {
    let mut parts = query.trim().splitn(2, ':');
    let line = parts.next()?.trim().parse().ok()?;
    let column = parts.next().and_then(|c| c.trim().parse().ok());
    Some((line, column))
}

fn place_of(editor: &EditorView) -> Option<Place> {
    let position = editor.caret_position();
    Some(Place {
        path: editor.path()?.to_owned(),
        line: position.line,
        column: position.column,
    })
}

impl MainWindow {
    fn current_place(&self, cx: &Context<Self>) -> Option<Place> {
        place_of(self.active_editor()?.read(cx))
    }

    /// Follows the caret of the shown editor for the history.
    pub(super) fn track_place(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        if self.active_editor() == Some(editor)
            && let Some(place) = self.current_place(cx)
        {
            self.places.visit(place);
        }
        self.show_bookmarks_in(editor, cx);
        self.show_breakpoints_in(editor, cx);
    }

    /// Remembers where an editor was changed and moves its bookmarks along.
    pub(super) fn note_changes(
        &mut self,
        editor: &Entity<EditorView>,
        changes: &[TextChange],
        cx: &mut Context<Self>,
    ) {
        if changes.is_empty() {
            return;
        }
        // An edited preview tab is kept.
        if let Some((group, index)) = self.tabs.find(|open| open == editor)
            && let Some(tabs) = self.tabs.group_mut(group)
        {
            tabs.set_preview(index, false);
        }
        let Some(place) = place_of(editor.read(cx)) else {
            return;
        };
        let path = place.path.to_string_lossy().into_owned();
        self.places.edited(place);
        self.shift_breakpoints_of(&path, changes);
        let mut bookmarks = self.session.bookmarks().to_vec();
        for change in changes {
            shift_bookmarks(&mut bookmarks, &path, change);
        }
        if bookmarks != self.session.bookmarks() {
            self.session.set_bookmarks(bookmarks);
        }
    }

    /// Hands an editor the lines of its bookmarks for the gutter.
    fn show_bookmarks_in(&self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        let Some(path) = editor
            .read(cx)
            .path()
            .map(|p| p.to_string_lossy().into_owned())
        else {
            return;
        };
        let lines: Vec<usize> = self
            .session
            .bookmarks()
            .iter()
            .filter(|b| b.path == path)
            .map(|b| b.line)
            .collect();
        editor.update(cx, |editor, cx| editor.set_bookmarked_lines(lines, cx));
    }

    fn go_to_place(&mut self, place: &Place, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_goto = Some((place.path.clone(), place.line + 1, Some(place.column + 1)));
        self.open_file(&place.path, window, cx);
    }

    pub(super) fn navigate_history(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = if forward {
            self.places.forward()
        } else {
            self.places.back()
        };
        if let Some(place) = target {
            self.go_to_place(&place, window, cx);
        }
    }

    pub(super) fn go_to_last_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(place) = self.places.last_edit() {
            self.go_to_place(&place, window, cx);
        }
    }

    pub(super) fn open_place_popup(
        &mut self,
        kind: PlacePopup,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.is_some() {
            return;
        }
        self.place_popup = Some(kind);
        self.show_popup(title, window, cx);
    }

    pub(super) fn open_go_to_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_editor().is_some() {
            self.open_place_popup(PlacePopup::Line, "Go to Line:Column", window, cx);
        }
    }

    /// The name of a file relative to the project.
    fn short_path(&self, path: &Path, cx: &Context<Self>) -> String {
        let root = self.project_view.read(cx).project_root();
        root.and_then(|root| path.strip_prefix(root).ok().map(Path::to_owned))
            .unwrap_or_else(|| path.to_owned())
            .to_string_lossy()
            .replace('\\', "/")
    }

    /// The text of a line of an open file.
    fn line_of(&self, place: &Place, cx: &Context<Self>) -> String {
        self.tabs
            .all()
            .map(|e| e.read(cx))
            .find(|e| e.path() == Some(place.path.as_path()))
            .and_then(|e| e.document().buffer().line_text(place.line).ok())
            .map(|text| text.trim().chars().take(60).collect())
            .unwrap_or_default()
    }

    fn place_item(&self, place: &Place, mnemonic: Option<char>, cx: &Context<Self>) -> PopupItem {
        let mark = mnemonic.map_or_else(String::new, |m| format!("[{m}] "));
        PopupItem {
            title: format!(
                "{mark}{}:{}",
                self.short_path(&place.path, cx),
                place.line + 1
            ),
            detail: self.line_of(place, cx),
            highlights: Vec::new(),
            badge: None,
        }
    }

    /// The popup of `Show Usages`: one row per line with usages.
    pub(super) fn open_usages_popup(
        &mut self,
        title: &str,
        rows: Vec<crate::navigation::UsageRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let all = rows
            .into_iter()
            .map(|row| {
                let place = Place {
                    path: row.path,
                    line: row.line,
                    column: row.column,
                };
                let item = PopupItem {
                    title: row.text,
                    detail: format!("{}:{}", row.display, row.line + 1),
                    highlights: row.highlights,
                    badge: None,
                };
                (place, item)
            })
            .collect();
        let kind = PlacePopup::List {
            all,
            shown: Vec::new(),
        };
        self.open_place_popup(kind, title, window, cx);
    }

    /// `Run...` (`Alt+Shift+F10`): the run configurations of the project to choose from.
    pub(super) fn open_run_chooser(
        &mut self,
        choice: super::running::RunChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let configurations = self.run_configurations_here(cx);
        let all = configurations
            .configurations
            .iter()
            .map(|configuration| {
                let mut detail = configuration.script.clone();
                if !configuration.arguments.trim().is_empty() {
                    detail.push(' ');
                    detail.push_str(configuration.arguments.trim());
                }
                let item = PopupItem {
                    title: configuration.name.clone(),
                    detail,
                    highlights: Vec::new(),
                    badge: Some(('>', 0x62B543)),
                };
                (configuration.name.clone(), item)
            })
            .collect();
        let mut all: Vec<(String, PopupItem)> = all;
        all.push((
            EDIT_CONFIGURATIONS.to_owned(),
            PopupItem {
                title: "Edit Configurations...".to_owned(),
                detail: String::new(),
                highlights: Vec::new(),
                badge: None,
            },
        ));
        let title = match choice {
            super::running::RunChoice::Run => "Run",
            super::running::RunChoice::Debug => "Debug",
            super::running::RunChoice::Select => "Run/Debug Configurations",
        };
        let kind = PlacePopup::Runs {
            all,
            shown: Vec::new(),
            choice,
        };
        self.open_place_popup(kind, title, window, cx);
    }

    pub(super) fn open_recent_locations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let all = self
            .places
            .recent()
            .into_iter()
            .map(|place| {
                let item = self.place_item(&place, None, cx);
                (place, item)
            })
            .collect();
        let kind = PlacePopup::List {
            all,
            shown: Vec::new(),
        };
        self.open_place_popup(kind, "Recent Locations", window, cx);
    }

    /// The popup of the project widget: the recent projects (the open one marked), then `Open...`,
    /// `New Project...` and `Clone Repository...`.
    pub(super) fn open_project_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.project_view.read(cx).project_root();
        let mut all: Vec<(ProjectChoice, PopupItem)> = self
            .session
            .recent_projects()
            .into_iter()
            .map(|path| {
                let is_current = current.as_deref() == Some(Path::new(&path));
                let item = project_item(&path, is_current);
                (ProjectChoice::Recent(path), item)
            })
            .collect();
        let action = |title: &str| PopupItem {
            title: title.to_owned(),
            detail: String::new(),
            highlights: Vec::new(),
            badge: None,
        };
        all.push((ProjectChoice::Open, action("Open...")));
        all.push((ProjectChoice::New, action("New Project...")));
        all.push((ProjectChoice::Clone, action("Clone Repository...")));
        let kind = PlacePopup::Projects {
            all,
            shown: Vec::new(),
        };
        self.open_place_popup(kind, "Projects", window, cx);
    }

    /// The bookmarks of the open project, or all of them without a project.
    fn project_bookmarks(&self, cx: &Context<Self>) -> Vec<Bookmark> {
        let root = self.project_view.read(cx).project_root();
        self.session
            .bookmarks()
            .iter()
            .filter(|b| {
                root.as_ref()
                    .is_none_or(|root| Path::new(&b.path).starts_with(root))
            })
            .cloned()
            .collect()
    }

    pub(super) fn open_bookmarks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let all = self
            .project_bookmarks(cx)
            .into_iter()
            .map(|b| {
                let place = Place {
                    path: b.path.clone().into(),
                    line: b.line,
                    column: 0,
                };
                let item = self.place_item(&place, b.mnemonic, cx);
                (place, item)
            })
            .collect();
        let kind = PlacePopup::List {
            all,
            shown: Vec::new(),
        };
        self.open_place_popup(kind, "Bookmarks", window, cx);
    }

    /// `Toggle Bookmark` on the caret line.
    pub(super) fn toggle_bookmark_here(&mut self, mnemonic: Option<char>, cx: &mut Context<Self>) {
        let (Some(place), Some(editor)) = (self.current_place(cx), self.active_editor().cloned())
        else {
            return;
        };
        let path = place.path.to_string_lossy().into_owned();
        let mut bookmarks = self.session.bookmarks().to_vec();
        toggle_bookmark(&mut bookmarks, &path, place.line, mnemonic);
        self.session.set_bookmarks(bookmarks);
        self.session.save();
        self.show_bookmarks_in(&editor, cx);
    }

    pub(super) fn choose_mnemonic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_editor().is_some() {
            self.open_place_popup(
                PlacePopup::Mnemonic,
                "Bookmark Mnemonic (0-9, A-Z)",
                window,
                cx,
            );
        }
    }

    /// `Go to Bookmark 0` to `9`.
    pub(super) fn go_to_mnemonic(
        &mut self,
        mnemonic: char,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self
            .project_bookmarks(cx)
            .into_iter()
            .find(|b| b.mnemonic == Some(mnemonic));
        if let Some(bookmark) = found {
            let place = Place {
                path: bookmark.path.into(),
                line: bookmark.line,
                column: 0,
            };
            self.go_to_place(&place, window, cx);
        }
    }

    /// Fills one of these popups for its query.
    pub(super) fn refresh_place_popup(&mut self, cx: &mut Context<Self>) {
        let Some(popup) = self.popup.clone() else {
            return;
        };
        let query = popup.read(cx).query();
        let single = |title: String| {
            vec![PopupItem {
                title,
                detail: String::new(),
                highlights: Vec::new(),
                badge: None,
            }]
        };
        let (items, status) = match &mut self.place_popup {
            Some(PlacePopup::Line) => {
                let items = parse_position(&query).map_or_else(Vec::new, |(line, column)| {
                    let column = column.map_or_else(String::new, |c| format!(", column {c}"));
                    single(format!("Go to line {line}{column}"))
                });
                (items, "Type line or line:column")
            }
            Some(PlacePopup::Mnemonic) => {
                let items = mnemonic_of(&query)
                    .map_or_else(Vec::new, |m| single(format!("Set bookmark {m}")));
                (items, "Type a digit or letter")
            }
            Some(PlacePopup::List { all, shown }) => {
                let query = query.to_lowercase();
                let (places, items): (Vec<Place>, Vec<PopupItem>) = all
                    .iter()
                    .filter(|(_, item)| {
                        item.title.to_lowercase().contains(&query)
                            || item.detail.to_lowercase().contains(&query)
                    })
                    .cloned()
                    .unzip();
                *shown = places;
                (items, "Nothing to show")
            }
            Some(PlacePopup::Runs { all, shown, .. }) => {
                let query = query.to_lowercase();
                let (names, items): (Vec<String>, Vec<PopupItem>) = all
                    .iter()
                    .filter(|(_, item)| {
                        item.title.to_lowercase().contains(&query)
                            || item.detail.to_lowercase().contains(&query)
                    })
                    .cloned()
                    .unzip();
                *shown = names;
                (
                    items,
                    "No run configurations: run a file with Ctrl+Shift+F10",
                )
            }
            Some(PlacePopup::Projects { all, shown }) => {
                let query = query.to_lowercase();
                let (choices, items): (Vec<ProjectChoice>, Vec<PopupItem>) = all
                    .iter()
                    .filter(|(_, item)| {
                        item.title.to_lowercase().contains(&query)
                            || item.detail.to_lowercase().contains(&query)
                    })
                    .cloned()
                    .unzip();
                *shown = choices;
                (items, "Nothing to show")
            }
            Some(PlacePopup::Scratch { all, shown }) => {
                let query = query.to_lowercase();
                let (languages, items): (Vec<_>, Vec<PopupItem>) = all
                    .iter()
                    .filter(|(_, item)| item.title.to_lowercase().contains(&query))
                    .cloned()
                    .unzip();
                *shown = languages;
                (items, "Nothing to show")
            }
            None => return,
        };
        popup.update(cx, |popup, cx| {
            popup.set_status(Some(status.to_owned()), cx);
            popup.set_items(items, cx);
        });
    }

    pub(super) fn confirm_place_popup(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self
            .popup
            .as_ref()
            .map(|popup| popup.read(cx).query())
            .unwrap_or_default();
        let kind = self.place_popup.take();
        self.close_popup(window, cx);
        match kind {
            Some(PlacePopup::Line) => {
                if let (Some((line, column)), Some(editor)) =
                    (parse_position(&query), self.active_editor().cloned())
                {
                    editor.update(cx, |editor, cx| editor.goto(line, column, cx));
                }
            }
            Some(PlacePopup::Mnemonic) => {
                if let Some(mnemonic) = mnemonic_of(&query) {
                    self.toggle_bookmark_here(Some(mnemonic), cx);
                }
            }
            Some(PlacePopup::List { shown, .. }) => {
                if let Some(place) = shown.get(index) {
                    self.go_to_place(place, window, cx);
                }
            }
            Some(PlacePopup::Runs { shown, choice, .. }) => {
                use super::running::{RunChoice, RunMode};
                if let Some(name) = shown.get(index) {
                    if name == EDIT_CONFIGURATIONS {
                        self.open_run_config_dialog(window, cx);
                    } else {
                        match choice {
                            RunChoice::Run => self.run_named(name, RunMode::Run, window, cx),
                            RunChoice::Debug => self.run_named(name, RunMode::Debug, window, cx),
                            RunChoice::Select => self.select_named(name, cx),
                        }
                    }
                }
            }
            Some(PlacePopup::Projects { shown, .. }) => match shown.get(index) {
                Some(ProjectChoice::Recent(path)) => self.open_recent(path, window, cx),
                Some(ProjectChoice::Open) => self.open_dialog(window, cx),
                Some(ProjectChoice::New) => self.open_new_project_dialog(window, cx),
                Some(ProjectChoice::Clone) => self.open_clone_dialog(window, cx),
                None => {}
            },
            Some(PlacePopup::Scratch { shown, .. }) => {
                if let Some(language) = shown.get(index).copied() {
                    self.create_scratch(language, window, cx);
                }
            }
            None => {}
        }
    }
}

/// The row of a recent project: its folder name, the path muted, a check mark on the open one.
fn project_item(path: &str, is_current: bool) -> PopupItem {
    let name = Path::new(path).file_name().map_or_else(
        || path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    PopupItem {
        title: name,
        detail: path.to_owned(),
        highlights: Vec::new(),
        badge: is_current.then_some(('\u{2713}', 0x0035_74F0)),
    }
}

/// A single digit or letter.
fn mnemonic_of(query: &str) -> Option<char> {
    let mut chars = query.trim().chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Some(c.to_ascii_uppercase()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_row_shows_the_folder_name_and_marks_the_open_project() {
        let item = project_item("/home/me/shop", true);
        assert_eq!(item.title, "shop");
        assert_eq!(item.detail, "/home/me/shop");
        assert!(item.badge.is_some());
        assert!(project_item("/home/me/shop", false).badge.is_none());
    }

    #[test]
    fn parses_positions_and_mnemonics() {
        assert_eq!(parse_position(" 12 "), Some((12, None)));
        assert_eq!(parse_position("12:3"), Some((12, Some(3))));
        assert_eq!(parse_position("12:"), Some((12, None)));
        assert_eq!(parse_position(":3"), None);
        assert_eq!(mnemonic_of("a"), Some('A'));
        assert_eq!(mnemonic_of("ab"), None);
        assert_eq!(mnemonic_of("!"), None);
    }
}
