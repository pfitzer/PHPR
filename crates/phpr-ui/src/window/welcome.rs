//! PhpStorm's Welcome screen: shown while no project and no file is open. It lists the recent
//! projects (newest first, with a search field) and has the `Open` button. The list comes from
//! the settings; opening one starts the project in this window.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AnyElement, App, ClickEvent, Context, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use super::{MainWindow, color};
use crate::icons::{SMALL_ICON_SIZE, icon};
use crate::tabs::CloseSet;
use crate::text_field::{FieldKey, TextField};

/// Width of the `Projects` panel.
const PANEL_WIDTH: f32 = 420.0;

/// The colors of the project icons (white initials on them).
const ICON_COLORS: [u32; 8] = [
    0x6C71C4, 0x2AA198, 0xB58900, 0xCB4B16, 0xD33682, 0x268BD2, 0x859900, 0x9B59B6,
];

/// The state of the screen: what is typed into the search field and the selected row.
#[derive(Debug, Default)]
pub(super) struct WelcomeState {
    search: TextField,
    selected: usize,
}

impl WelcomeState {
    #[cfg(test)]
    pub(super) fn query(&self) -> String {
        self.search.text()
    }

    #[cfg(test)]
    pub(super) fn selected(&self) -> usize {
        self.selected
    }
}

/// A row of the recent projects list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    /// The project directory as stored.
    pub(super) path: String,
    /// The folder name.
    pub(super) name: String,
    /// The path as shown: the home folder is `~`.
    pub(super) shown_path: String,
    /// One or two capital letters for the icon.
    pub(super) initials: String,
    /// Index into the icon colors.
    pub(super) color: usize,
}

/// The folder name of a project path (the whole path for a root).
fn folder_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// The path with the home folder shortened to `~`.
pub(super) fn shorten_home(path: &str, home: Option<&Path>) -> String {
    let Some(home) = home else {
        return path.to_owned();
    };
    match Path::new(path).strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        Err(_) => path.to_owned(),
    }
}

/// The icon letters of a project: the first letters of its first two words (words are split at
/// separators and lower-to-upper case humps), one letter for a name of one word.
pub(super) fn initials(name: &str) -> String {
    let mut words: Vec<char> = Vec::new();
    let mut previous: Option<char> = None;
    for c in name.chars() {
        if !c.is_alphanumeric() {
            previous = None;
            continue;
        }
        let starts_word = match previous {
            None => true,
            Some(p) => p.is_lowercase() && c.is_uppercase(),
        };
        if starts_word {
            words.push(c);
        }
        previous = Some(c);
    }
    let letters: String = words
        .into_iter()
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    if letters.is_empty() {
        "?".to_owned()
    } else {
        letters
    }
}

/// A color for the project, the same one every time.
fn color_index(path: &str) -> usize {
    // FNV-1a: stable across runs, unlike the default hasher.
    let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    (hash % ICON_COLORS.len() as u64) as usize
}

/// The rows for `recent` (newest first) that match `query`: every word of it has to be in the
/// name or the path, ignoring case.
pub(super) fn entries(recent: &[String], home: Option<&Path>, query: &str) -> Vec<Entry> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    recent
        .iter()
        .filter_map(|path| {
            let name = folder_name(path);
            let haystack = format!("{name} {path}").to_lowercase();
            if !words.iter().all(|word| haystack.contains(word)) {
                return None;
            }
            Some(Entry {
                path: path.clone(),
                initials: initials(&name),
                color: color_index(path),
                shown_path: shorten_home(path, home),
                name,
            })
        })
        .collect()
}

/// The user's home folder.
fn home_dir() -> Option<PathBuf> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

impl MainWindow {
    /// Whether the Welcome screen is what the window shows.
    pub(super) fn welcome_visible(&self, cx: &App) -> bool {
        self.project_view.read(cx).project_root().is_none()
            && self.tabs.active().is_none()
            && self.diff.is_none()
    }

    /// The rows for the current search text.
    fn welcome_entries(&self) -> Vec<Entry> {
        entries(
            &self.session.recent_projects(),
            home_dir().as_deref(),
            &self.welcome.search.text(),
        )
    }

    /// `File | Close Project`: closes the tabs and everything that belongs to the project, and
    /// shows the Welcome screen. A tab with a conflict with the file on disk stays open, and then
    /// so does the project.
    pub(super) fn close_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project_view.read(cx).project_root().is_none() {
            return;
        }
        self.close_tabs(CloseSet::All, window, cx);
        if self.tabs.active().is_some() {
            self.show_message(
                "The project stays open: a file changed on disk".to_owned(),
                cx,
            );
            return;
        }
        self.popup = None;
        self.find_dialog = None;
        self.diff = None;
        self.file_index = None;
        self.stop_intelligence();
        self.close_all_terminals(cx);
        self.reset_git(cx);
        self.project_view
            .update(cx, |view, cx| view.clear_project(cx));
        self.welcome = WelcomeState::default();
        self.session.set_project_closed(true);
        self.session.save();
        self.sync_terminal(window, cx);
        self.sync_focus(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }

    /// Opens the project of a row. A folder that cannot be found stays in the list (it may be on
    /// a drive that is not there at the moment); the user is told.
    pub(super) fn open_recent(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !Path::new(path).is_dir() {
            self.show_message(format!("Project directory '{path}' does not exist"), cx);
            cx.notify();
            return;
        }
        self.open_project(Path::new(path), window, cx);
    }

    /// Keys of the Welcome screen: typing searches, `Up`/`Down` choose, `Enter` opens and
    /// `Escape` clears the search. Other keys (shortcuts) are left to the window.
    pub(super) fn welcome_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let overlay = self.popup.is_some()
            || self.find_dialog.is_some()
            || self.evaluate_dialog.is_some()
            || self.incoming_dialog.is_some()
            || self.mappings_dialog.is_some()
            || self.trust_dialog.is_some()
            || self.context_menu.is_some();
        if overlay || !self.welcome_visible(cx) {
            return false;
        }
        let count = self.welcome_entries().len();
        match event.keystroke.key.as_str() {
            "down" if count > 0 => {
                self.welcome.selected = (self.welcome.selected + 1) % count;
            }
            "up" if count > 0 => {
                self.welcome.selected = (self.welcome.selected + count - 1) % count;
            }
            "enter" => {
                let entries = self.welcome_entries();
                if let Some(entry) = entries.get(self.welcome.selected) {
                    self.open_recent(&entry.path, window, cx);
                }
            }
            "escape" if self.welcome.search.text().is_empty() => return false,
            "escape" => {
                self.welcome.search = TextField::new();
                self.welcome.selected = 0;
            }
            _ => {
                if self.welcome.search.handle_key(event, cx) == FieldKey::Ignored {
                    return false;
                }
                self.welcome.selected = 0;
            }
        }
        cx.notify();
        true
    }

    /// The Welcome screen: the `Projects` panel at the left, the name at the right.
    pub(super) fn welcome_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = &self.theme.ui;
        let muted = color(ui.menu_disabled_foreground);
        let entries = self.welcome_entries();
        let selected = self.welcome.selected.min(entries.len().saturating_sub(1));
        let (before, after) = self.welcome.search.split();
        let mut search = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .h(px(40.0))
            .px(px(12.0))
            .border_t_1()
            .border_b_1()
            .border_color(color(ui.border))
            .child(icon(IconName::Search, SMALL_ICON_SIZE, muted));
        if before.is_empty() && after.is_empty() {
            search = search
                .child(div().w(px(1.0)).h(px(16.0)).bg(color(ui.foreground)))
                .child(div().text_color(muted).child("Search projects"));
        } else {
            search = search
                .child(before)
                .child(div().w(px(1.0)).h(px(16.0)).bg(color(ui.foreground)))
                .child(after);
        }
        let open = div()
            .id("welcome-open")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .h(px(34.0))
            .px(px(12.0))
            .rounded(px(6.0))
            .bg(color(ui.hover_background))
            .hover(|style| style.bg(color(ui.pressed_background)))
            .on_click(cx.listener(|this, _event: &ClickEvent, window, cx| {
                this.open_dialog(window, cx);
            }))
            .child(icon(
                IconName::Folder,
                SMALL_ICON_SIZE,
                color(ui.foreground),
            ))
            .child("Open");
        let mut list = div()
            .id("welcome-projects")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .px(px(4.0))
            .pt(px(8.0))
            .overflow_y_scroll();
        if entries.is_empty() {
            let text = if self.welcome.search.text().is_empty() {
                "No recent projects"
            } else {
                "Nothing found"
            };
            list = list.child(div().p(px(8.0)).text_color(muted).child(text));
        }
        for (index, entry) in entries.into_iter().enumerate() {
            let path = entry.path.clone();
            let mut row = div()
                .id(("welcome-project", index))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .h(px(56.0))
                .px(px(12.0))
                .rounded(px(6.0))
                .on_click(cx.listener(move |this, _event: &ClickEvent, window, cx| {
                    this.open_recent(&path, window, cx);
                }));
            row = if index == selected {
                row.bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
            } else {
                row.hover(|style| style.bg(color(ui.hover_background)))
            };
            let path_color = if index == selected {
                color(ui.selection_foreground)
            } else {
                muted
            };
            list = list.child(
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_none()
                        .w(px(34.0))
                        .h(px(34.0))
                        .rounded(px(7.0))
                        .bg(rgb(ICON_COLORS[entry.color]))
                        .text_color(rgb(0xFFFFFF))
                        .child(SharedString::from(entry.initials)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w(px(0.0))
                        .child(div().truncate().child(SharedString::from(entry.name)))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.0))
                                .text_color(path_color)
                                .child(SharedString::from(entry.shown_path)),
                        ),
                ),
            );
        }
        let panel = div()
            .flex()
            .flex_col()
            .w(px(PANEL_WIDTH))
            .flex_none()
            .border_r_1()
            .border_color(color(ui.border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(40.0))
                    .px(px(12.0))
                    .child("Projects and Files"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(12.0))
                    .pb(px(12.0))
                    .child(open),
            )
            .child(search)
            .child(list);
        div()
            .id("welcome")
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .bg(color(ui.tool_window_background))
            .child(panel)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .text_size(px(28.0))
                    .text_color(muted)
                    .child("Welcome to PHPR"),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_folder_is_shortened() {
        let home = Path::new("/home/me");
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(shorten_home("/home/me", Some(home)), "~");
        let app = home.join("work").join("app");
        assert_eq!(
            shorten_home(&app.to_string_lossy(), Some(home)),
            format!("~{sep}work{sep}app")
        );
        assert_eq!(shorten_home("/srv/app", Some(home)), "/srv/app");
        assert_eq!(shorten_home("/home/mean", Some(home)), "/home/mean");
        assert_eq!(shorten_home("/srv/app", None), "/srv/app");
    }

    #[test]
    fn initials_are_one_or_two_letters() {
        assert_eq!(initials("PHPR"), "P");
        assert_eq!(initials("my-shop"), "MS");
        assert_eq!(initials("MyShop"), "MS");
        assert_eq!(initials("my_cool_shop"), "MC");
        assert_eq!(initials("shop"), "S");
        assert_eq!(initials("..."), "?");
    }

    #[test]
    fn the_color_of_a_project_is_stable() {
        assert_eq!(color_index("/a/b"), color_index("/a/b"));
        assert!(color_index("/a/b") < ICON_COLORS.len());
    }

    #[test]
    fn the_search_matches_name_and_path_and_keeps_the_order() {
        let recent = vec![
            "/work/shop".to_owned(),
            "/work/blog".to_owned(),
            "/play/Shop-Tools".to_owned(),
        ];
        let all = entries(&recent, None, "");
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].name, "shop");
        let found = entries(&recent, None, "SHOP");
        let names: Vec<_> = found.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["shop", "Shop-Tools"]);
        // Every word has to match, in the path or the name.
        assert_eq!(entries(&recent, None, "play shop").len(), 1);
        assert!(entries(&recent, None, "nothing").is_empty());
    }
}
