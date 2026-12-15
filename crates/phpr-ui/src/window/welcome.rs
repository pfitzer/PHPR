//! PhpStorm's Welcome screen: shown while no project and no file is open. It lists the recent
//! projects (newest first, with a search field) and has the `Open` button. The list comes from
//! the settings; opening one starts the project in this window.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use phpr_project::WslPath;

use super::{MainWindow, color};
use crate::icons::{SMALL_ICON_SIZE, icon};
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
    /// The recent projects whose folder was not found. The folders are looked at off the UI
    /// thread (a drive in WSL or on the network can take long), so a project is not in here
    /// until the check is done.
    missing: HashSet<String>,
    /// The branch (or the abbreviated commit) of the projects that are in a repository, read off
    /// the UI thread like the check for missing folders.
    branches: HashMap<String, String>,
}

impl WelcomeState {
    /// Records the result of looking for the folder of `path`. Returns whether that changed
    /// what is shown.
    fn set_missing(&mut self, path: &str, missing: bool) -> bool {
        if missing {
            self.missing.insert(path.to_owned())
        } else {
            self.missing.remove(path)
        }
    }

    /// Records the branch found for `path` (`None`: it is no repository). Returns whether that
    /// changed what is shown.
    fn set_branch(&mut self, path: &str, branch: Option<String>) -> bool {
        match branch {
            Some(branch) => self.branches.insert(path.to_owned(), branch.clone()) != Some(branch),
            None => self.branches.remove(path).is_some(),
        }
    }

    #[cfg(test)]
    pub(super) fn branch(&self, path: &str) -> Option<&str> {
        self.branches.get(path).map(String::as_str)
    }

    #[cfg(test)]
    pub(super) fn is_missing(&self, path: &str) -> bool {
        self.missing.contains(path)
    }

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
    /// The WSL distribution of a project that lives in one.
    pub(super) wsl: Option<String>,
    /// The path as shown: the home folder is `~`.
    pub(super) shown_path: String,
    /// One or two capital letters for the icon.
    pub(super) initials: String,
    /// Index into the icon colors.
    pub(super) color: usize,
}

/// The WSL distribution a project path lies in (a path of the `wsl.localhost` share).
pub(super) fn wsl_distro(path: &str) -> Option<String> {
    WslPath::parse(Path::new(path)).map(|wsl| wsl.distro().to_owned())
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
                wsl: wsl_distro(path),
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
        // Closing the tabs on purpose does not forget them: the project comes back as it was.
        self.write_editor_state(cx);
        self.keep_editor_state = true;
        self.close_all_groups(window, cx);
        self.keep_editor_state = false;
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
        self.check_recent_projects(cx);
        self.session.set_project_closed(true);
        self.session.save();
        self.sync_terminal(window, cx);
        self.sync_focus(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }

    /// Looks for the folders of the recent projects, each on its own background task, so that
    /// one slow drive does not hold up the others. Missing ones are shown greyed.
    pub(super) fn check_recent_projects(&mut self, cx: &mut Context<Self>) {
        for path in self.session.recent_projects() {
            cx.spawn(async move |this, cx| {
                let looked_at = path.clone();
                let (found, branch) = cx
                    .background_spawn(async move {
                        let folder = Path::new(&looked_at);
                        let branch =
                            phpr_vcs::read_head(folder).map(|head| head.label().to_owned());
                        (folder.is_dir(), branch)
                    })
                    .await;
                this.update(cx, |this, cx| {
                    let missing = this.welcome.set_missing(&path, !found);
                    let branch = this.welcome.set_branch(&path, branch);
                    if missing || branch {
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    /// `Remove from Welcome Screen`: takes the project off the list; the list is saved.
    fn remove_recent_project(&mut self, path: &str, cx: &mut Context<Self>) {
        self.session.remove_recent_project(path);
        self.session.save();
        self.welcome.missing.remove(path);
        self.welcome.branches.remove(path);
        self.refresh_recent_menu();
        let count = self.welcome_entries().len();
        self.welcome.selected = self.welcome.selected.min(count.saturating_sub(1));
        cx.notify();
    }

    /// An entry of the context menu of a recent project was chosen.
    pub(super) fn perform_recent_project_entry(
        &mut self,
        path: &str,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            crate::shortcuts::WELCOME_OPEN => self.open_recent(path, window, cx),
            crate::shortcuts::WELCOME_REMOVE => self.remove_recent_project(path, cx),
            "RevealIn" => cx.reveal_path(Path::new(path)),
            other => tracing::debug!(action = other, "Welcome screen menu entry without behavior"),
        }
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
            || self.clone_dialog.is_some()
            || self.new_project_dialog.is_some()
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
            "delete" if count > 0 => {
                let entries = self.welcome_entries();
                if let Some(entry) = entries.get(self.welcome.selected) {
                    self.remove_recent_project(&entry.path, cx);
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
        let new_project = div()
            .id("welcome-new-project")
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
                this.open_new_project_dialog(window, cx);
            }))
            .child(icon(
                IconName::FileCode,
                SMALL_ICON_SIZE,
                color(ui.foreground),
            ))
            .child("New Project");
        let clone = div()
            .id("welcome-clone")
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
                this.open_clone_dialog(window, cx);
            }))
            .child(icon(
                IconName::GitBranch,
                SMALL_ICON_SIZE,
                color(ui.foreground),
            ))
            .child("Clone Repository");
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
            let menu_path = entry.path.clone();
            let missing = self.welcome.missing.contains(&entry.path);
            let branch = self.welcome.branches.get(&entry.path).cloned();
            let mut row = div()
                .id(("welcome-project", index))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .h(px(if branch.is_some() { 72.0 } else { 56.0 }))
                .px(px(12.0))
                .rounded(px(6.0))
                .on_click(cx.listener(move |this, _event: &ClickEvent, window, cx| {
                    this.open_recent(&path, window, cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                        let missing = this.welcome.missing.contains(&menu_path);
                        this.open_recent_project_menu(
                            menu_path.clone(),
                            missing,
                            event.position,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                );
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
            // A project that is not there is greyed out, selected or not.
            if missing && index != selected {
                row = row.text_color(muted);
            }
            let icon_color = if missing {
                rgb(0x6F7377)
            } else {
                rgb(ICON_COLORS[entry.color])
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
                        .bg(icon_color)
                        .text_color(rgb(0xFFFFFF))
                        .child(SharedString::from(entry.initials)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(4.0))
                                .truncate()
                                .child(SharedString::from(entry.name))
                                .children(entry.wsl.map(|distro| {
                                    div()
                                        .text_color(path_color)
                                        .child(SharedString::from(format!("(WSL: {distro})")))
                                })),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.0))
                                .text_color(path_color)
                                .child(SharedString::from(entry.shown_path)),
                        )
                        .children(branch.map(|branch| {
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .text_size(px(11.0))
                                .text_color(path_color)
                                .child(icon(IconName::GitBranch, 12.0, path_color))
                                .child(div().truncate().child(SharedString::from(branch)))
                        })),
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
                    .gap(px(8.0))
                    .px(px(12.0))
                    .pb(px(12.0))
                    .child(new_project)
                    .child(open)
                    .child(clone),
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
    fn a_missing_project_is_noted_once() {
        let mut state = WelcomeState::default();
        assert!(!state.set_missing("/a", false));
        assert!(state.set_missing("/a", true));
        assert!(!state.set_missing("/a", true));
        assert!(state.is_missing("/a"));
        // It came back (a drive was plugged in).
        assert!(state.set_missing("/a", false));
        assert!(!state.is_missing("/a"));
    }

    #[test]
    fn a_wsl_project_names_its_distribution() {
        assert_eq!(
            wsl_distro("\\\\wsl.localhost\\Ubuntu-24.04\\home\\me\\code\\app"),
            Some("Ubuntu-24.04".to_owned())
        );
        assert_eq!(wsl_distro("C:\\work\\app"), None);
        let found = entries(
            &["\\\\wsl.localhost\\Debian\\home\\me\\app".to_owned()],
            None,
            "",
        );
        assert_eq!(found[0].wsl.as_deref(), Some("Debian"));
        // Only Windows splits a path at backslashes; elsewhere such a path does not occur.
        if cfg!(windows) {
            assert_eq!(found[0].name, "app");
        }
    }

    #[test]
    fn a_branch_is_noted_when_it_changes() {
        let mut state = WelcomeState::default();
        assert!(!state.set_branch("/a", None));
        assert!(state.set_branch("/a", Some("main".to_owned())));
        assert!(!state.set_branch("/a", Some("main".to_owned())));
        assert!(state.set_branch("/a", Some("dev".to_owned())));
        assert_eq!(state.branch("/a"), Some("dev"));
        assert!(state.set_branch("/a", None));
        assert_eq!(state.branch("/a"), None);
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
