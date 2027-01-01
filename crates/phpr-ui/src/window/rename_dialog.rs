//! `Rename...` (`Shift+F6`) and `Move...` (`F6`, drag and drop in the Project view) of a file or
//! folder: a small dialog, then the work off the UI thread. Open tabs, bookmarks and breakpoints
//! follow the new path. Nothing that exists is overwritten, and no references are updated.

use std::path::{Path, PathBuf};

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, Entity, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use phpr_project::{MoveError, Transfer, move_into, moved_path, rename, transfer};
use phpr_settings::{Bookmark, Breakpoint};

use super::{MainWindow, color};
use crate::editor_view::EditorView;
use crate::metrics;
use crate::text_field::{FieldKey, TextField, pointer};

/// What the dialog does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Operation {
    /// Gives the file another name.
    Rename,
    /// Moves it into another folder.
    Move,
    /// A paste found the name taken: asks for another one for the copy (or the move, if cut).
    Paste {
        /// Where it goes.
        folder: PathBuf,
        /// `Cut`, not `Copy`.
        cut: bool,
    },
    /// Renames the PHP symbol at a position of the file (`window/symbol_rename.rs`).
    Symbol {
        /// Zero-based line of the symbol.
        line: u32,
        /// Zero-based UTF-16 column of the symbol.
        character: u32,
        /// The name as shown, without a `$`.
        name: String,
        /// The symbol is a variable or property: its name has a `$` that the server keeps.
        #[allow(dead_code, reason = "recorded for the message of the dialog")]
        dollar: bool,
    },
}

/// The open dialog.
pub(super) struct FileOpDialog {
    operation: Operation,
    path: PathBuf,
    directory: bool,
    field: TextField,
    /// The work is running; the dialog cannot be left meanwhile.
    working: bool,
    problem: Option<String>,
}

impl FileOpDialog {
    /// The dialog that asks for the new name of a symbol in `path`.
    pub(super) fn for_symbol(operation: Operation, path: PathBuf, field: TextField) -> Self {
        FileOpDialog {
            operation,
            path,
            directory: false,
            field,
            working: false,
            problem: None,
        }
    }

    pub(super) fn is_working(&self) -> bool {
        self.working
    }

    /// The file, the typed name, the position and the old name of a symbol rename.
    pub(super) fn symbol_request(&self) -> Option<(PathBuf, String, u32, u32, String)> {
        match &self.operation {
            Operation::Symbol {
                line,
                character,
                name,
                ..
            } => Some((
                self.path.clone(),
                self.field.text(),
                *line,
                *character,
                name.clone(),
            )),
            _ => None,
        }
    }

    pub(super) fn set_problem(&mut self, problem: String) {
        self.problem = Some(problem);
    }

    pub(super) fn start_working(&mut self) {
        self.working = true;
        self.problem = None;
    }

    pub(super) fn stop_working(&mut self, problem: String) {
        self.working = false;
        self.problem = Some(problem);
    }

    fn name(&self) -> String {
        self.path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    }

    fn kind(&self) -> &'static str {
        if self.directory { "directory" } else { "file" }
    }

    #[cfg(test)]
    pub(super) fn operation(&self) -> Operation {
        self.operation.clone()
    }

    #[cfg(test)]
    pub(super) fn field(&self) -> &TextField {
        &self.field
    }

    #[cfg(test)]
    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// How many chars of `name` `Rename` selects: the name without its extension, as PhpStorm does.
/// A name that only starts with a dot (`.gitignore`) has no extension.
fn base_len(name: &str, directory: bool) -> usize {
    let total = name.chars().count();
    if directory {
        return total;
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].chars().count(),
        _ => total,
    }
}

/// The folder a typed `Move` target means: absolute, or relative to the project.
fn target_folder(root: &Path, typed: &str) -> PathBuf {
    let typed = typed.trim();
    let path = Path::new(typed);
    if path.is_absolute() {
        path.to_owned()
    } else {
        root.join(path)
    }
}

/// The paths of `old` and everything below it that `from` moved to `to`.
fn follow(path: &str, from: &Path, to: &Path) -> Option<String> {
    moved_path(Path::new(path), from, to).map(|moved| moved.to_string_lossy().into_owned())
}

impl MainWindow {
    fn open_file_op(
        &mut self,
        operation: Operation,
        path: PathBuf,
        text: String,
        select: (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_op_dialog.is_some() {
            return;
        }
        let Some(root) = self.project_view.read(cx).project_root() else {
            return;
        };
        if path == root {
            let what = if operation == Operation::Rename {
                "renamed"
            } else {
                "moved"
            };
            self.show_message(format!("The project folder cannot be {what} here"), cx);
            self.cancel_paste();
            return;
        }
        let directory = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
        let mut field = TextField::with_text(&text);
        field.select(select.0, select.1);
        self.popup = None;
        self.find_dialog = None;
        self.file_op_dialog = Some(FileOpDialog {
            operation,
            path,
            directory,
            field,
            working: false,
            problem: None,
        });
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// `Rename...`: the name of `path` is the text, without its extension selected.
    pub(super) fn ask_rename(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let directory = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
        let selected = base_len(&name, directory);
        self.open_file_op(Operation::Rename, path, name, (0, selected), window, cx);
    }

    /// `Move...` and a drop of the selection on a folder. One item opens the dialog; several are
    /// moved into the folder they were dropped on, as a paste of a cut would (a name that is taken
    /// asks for another one). Without a folder there is nothing to ask for them all.
    pub(super) fn ask_move_many(
        &mut self,
        mut paths: Vec<PathBuf>,
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (paths.len(), folder) {
            (0, _) => {}
            (1, folder) => {
                if let Some(path) = paths.pop() {
                    self.ask_move(path, folder, window, cx);
                }
            }
            (_, Some(folder)) => self.move_into_folder(paths, folder, window, cx),
            (_, None) => self.show_message(
                "Move... works on one item: drag the items onto a folder, or cut and paste them"
                    .to_owned(),
                cx,
            ),
        }
    }

    /// `Move...`: the text is the folder to move into, `folder` or the one it is in now.
    pub(super) fn ask_move(
        &mut self,
        path: PathBuf,
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = folder.or_else(|| path.parent().map(Path::to_owned));
        let text = folder.map_or_else(String::new, |folder| folder.display().to_string());
        let length = text.chars().count();
        self.open_file_op(Operation::Move, path, text, (0, length), window, cx);
    }

    /// A paste found the name `source` has taken in `folder`: asks for another one, `suggestion`
    /// first, with the name without its extension selected.
    pub(super) fn ask_paste_name(
        &mut self,
        source: PathBuf,
        folder: PathBuf,
        cut: bool,
        suggestion: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = std::fs::symlink_metadata(&source).is_ok_and(|m| m.is_dir());
        let selected = base_len(&suggestion, directory);
        self.open_file_op(
            Operation::Paste { folder, cut },
            source,
            suggestion,
            (0, selected),
            window,
            cx,
        );
        // Nothing opened (another dialog is in the way): the paste cannot go on.
        if !matches!(
            self.file_op_dialog.as_ref().map(|d| &d.operation),
            Some(Operation::Paste { .. })
        ) {
            self.cancel_paste();
        }
    }

    fn close_file_op(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What is running cannot be called back.
        if self.file_op_dialog.as_ref().is_some_and(|d| !d.working) {
            // Leaving the question of a paste leaves the rest of the paste undone.
            if self
                .file_op_dialog
                .as_ref()
                .is_some_and(|d| matches!(d.operation, Operation::Paste { .. }))
            {
                self.cancel_paste();
            }
            self.file_op_dialog = None;
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// `Refactor`: does what was typed.
    pub(super) fn run_file_op(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .file_op_dialog
            .as_ref()
            .is_some_and(|dialog| matches!(dialog.operation, Operation::Symbol { .. }))
        {
            self.run_symbol_rename(window, cx);
            return;
        }
        let root = self.project_view.read(cx).project_root();
        let (Some(root), Some(dialog)) = (root, &mut self.file_op_dialog) else {
            return;
        };
        if dialog.working {
            return;
        }
        let (operation, path, typed) = (
            dialog.operation.clone(),
            dialog.path.clone(),
            dialog.field.text(),
        );
        // Validate the name first, so that a typo does not touch the files.
        if matches!(operation, Operation::Rename | Operation::Paste { .. })
            && let Err(err) = phpr_project::check_name(&typed)
        {
            dialog.problem = Some(err.to_string());
            cx.notify();
            return;
        }
        dialog.working = true;
        dialog.problem = None;
        // What is written to the new place should be what the editors show (a copy is of the file).
        for editor in self.tabs.all().cloned().collect::<Vec<_>>() {
            if editor.read(cx).path().is_some_and(|p| p.starts_with(&path)) {
                editor.update(cx, |editor, _cx| editor.save_now());
            }
        }
        let paste = match &operation {
            Operation::Paste { cut, .. } => Some(*cut),
            _ => None,
        };
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let from = path.clone();
            let result = cx
                .background_spawn(async move {
                    match operation {
                        Operation::Rename => rename(&root, &from, typed.trim()),
                        Operation::Move => move_into(&root, &from, &target_folder(&root, &typed)),
                        Operation::Paste { folder, cut } => {
                            let mode = if cut { Transfer::Move } else { Transfer::Copy };
                            transfer(&root, &from, &folder, typed.trim(), mode)
                        }
                        // Handled by `run_symbol_rename` before.
                        Operation::Symbol { .. } => Ok(from),
                    }
                })
                .await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(new_path) => {
                    this.file_op_dialog = None;
                    match paste {
                        Some(cut) => this.paste_item_done(&path, &new_path, cut, window, cx),
                        None => this.after_move(&path, &new_path, window, cx),
                    }
                }
                Err(err) => {
                    if let Some(dialog) = &mut this.file_op_dialog {
                        dialog.working = false;
                        dialog.problem = Some(problem_text(&err));
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Lets everything that knows `from` follow it to `to`: open tabs and the language server,
    /// bookmarks, breakpoints and the Project view.
    pub(super) fn after_move(
        &mut self,
        from: &Path,
        to: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let moved: Vec<(Entity<EditorView>, PathBuf, PathBuf)> = self
            .tabs
            .iter()
            .filter_map(|editor| {
                let old = editor.read(cx).path()?.to_owned();
                let new = moved_path(&old, from, to)?;
                Some((editor.clone(), old, new))
            })
            .collect();
        for (editor, old, new) in &moved {
            self.sync_close(old, cx);
            editor.update(cx, |editor, cx| editor.set_path(new.clone(), cx));
            self.sync_open(editor, cx);
        }
        let bookmarks: Vec<Bookmark> = self
            .session
            .bookmarks()
            .iter()
            .map(|b| Bookmark {
                path: follow(&b.path, from, to).unwrap_or_else(|| b.path.clone()),
                ..b.clone()
            })
            .collect();
        if bookmarks != self.session.bookmarks() {
            self.session.set_bookmarks(bookmarks);
        }
        let breakpoints: Vec<Breakpoint> = self
            .session
            .breakpoints()
            .iter()
            .map(|b| Breakpoint {
                path: follow(&b.path, from, to).unwrap_or_else(|| b.path.clone()),
                ..b.clone()
            })
            .collect();
        if breakpoints != self.session.breakpoints() {
            self.session.set_breakpoints(breakpoints);
        }
        self.session.save();
        // The gutters read the bookmarks and breakpoints of the new path.
        for (editor, _, _) in &moved {
            self.track_place(editor, cx);
        }
        self.project_view.update(cx, |view, cx| {
            if let Some(folder) = from.parent() {
                view.reload(folder, cx);
            }
            if let Some(folder) = to.parent() {
                view.reload(folder, cx);
            }
            view.reveal(to, cx);
        });
        self.update_window_title(window, cx);
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn file_op_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.file_op_dialog else {
            return false;
        };
        match event.keystroke.key.as_str() {
            "escape" => self.close_file_op(window, cx),
            "enter" => self.run_file_op(window, cx),
            _ if dialog.working => {}
            _ => {
                // AltGr (Control and Alt) types characters such as `\` on many layouts.
                let text = event.keystroke.key_char.as_deref();
                let modifiers = event.keystroke.modifiers;
                match text.filter(|_| modifiers.control && modifiers.alt) {
                    Some(text) => {
                        dialog.field.insert(text);
                        dialog.problem = None;
                    }
                    None => {
                        if dialog.field.handle_key(event, cx) == FieldKey::Changed {
                            dialog.problem = None;
                        }
                    }
                }
                cx.notify();
            }
        }
        true
    }

    pub(super) fn file_op_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.file_op_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let name = dialog.name();
        let (title, label) = match &dialog.operation {
            Operation::Rename => (
                "Rename".to_owned(),
                format!("Rename {} '{name}' to:", dialog.kind()),
            ),
            Operation::Symbol { name, .. } => ("Rename".to_owned(), format!("Rename '{name}' to:")),
            Operation::Move => (
                format!(
                    "Move {}",
                    if dialog.directory {
                        "Directory"
                    } else {
                        "File"
                    }
                ),
                format!("Move {} '{name}' to directory:", dialog.kind()),
            ),
            Operation::Paste { cut, .. } => (
                format!(
                    "{} {}",
                    if *cut { "Move" } else { "Copy" },
                    if dialog.directory {
                        "Directory"
                    } else {
                        "File"
                    }
                ),
                format!(
                    "A {} named '{name}' is in the folder already. New name:",
                    dialog.kind()
                ),
            ),
        };
        let (before, selected, after) = dialog.field.split3();
        let mut input = div()
            .flex()
            .flex_row()
            .items_center()
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.tab_selected_underline));
        input = pointer(input, &dialog.field, dialog.field.text(), cx, |this| {
            this.file_op_dialog.as_mut().map(|d| &mut d.field)
        })
        .child(SharedString::from(before));
        if !selected.is_empty() {
            input = input.child(
                div()
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
                    .child(SharedString::from(selected)),
            );
        }
        input = input
            .child(div().w(px(1.0)).h(px(15.0)).bg(color(ui.foreground)))
            .child(SharedString::from(after));
        let button = |id: &'static str, text: &'static str, primary: bool| {
            let hover = color(ui.hover_background);
            let mut button = div()
                .id(id)
                .px(px(14.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .hover(move |style| style.bg(hover))
                .child(text);
            if primary {
                button = button
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground));
            }
            button
        };
        let mut panel = div()
            .id("file-op-dialog")
            .flex()
            .flex_col()
            .gap(px(8.0))
            .w(px(460.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(SharedString::from(title))
            .child(SharedString::from(label))
            .child(input);
        if let Some(problem) = &dialog.problem {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(8.0))
                .child(button("file-op-cancel", "Cancel", false).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.close_file_op(window, cx)),
                ))
                .child(button("file-op-run", "Refactor", true).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.run_file_op(window, cx)),
                )),
        );
        Some(
            div()
                .id("file-op-backdrop")
                .absolute()
                .top(px(metrics::MENU_BAR_HEIGHT))
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(60.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_file_op(window, cx)),
                )
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }
}

fn problem_text(err: &MoveError) -> String {
    err.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_without_its_extension_is_selected() {
        assert_eq!(base_len("index.php", false), 5);
        assert_eq!(base_len("archive.tar.gz", false), 11);
        assert_eq!(base_len("Makefile", false), 8);
        assert_eq!(base_len(".gitignore", false), 10);
        assert_eq!(base_len("v1.2", true), 4, "a folder is selected whole");
        assert_eq!(base_len("\u{e4}\u{f6}.php", false), 2);
    }

    #[test]
    fn a_typed_folder_is_absolute_or_relative_to_the_project() {
        let root = Path::new("/p");
        assert_eq!(target_folder(root, "src/lib"), Path::new("/p/src/lib"));
        assert_eq!(target_folder(root, " src "), Path::new("/p/src"));
        let absolute = std::env::temp_dir();
        assert_eq!(
            target_folder(root, &absolute.display().to_string()),
            absolute
        );
    }

    #[test]
    fn what_is_below_a_moved_path_follows() {
        let (from, to) = (Path::new("/p/src"), Path::new("/p/lib"));
        assert_eq!(
            follow("/p/src/a.php", from, to).as_deref().map(Path::new),
            Some(Path::new("/p/lib/a.php"))
        );
        assert_eq!(follow("/p/other/a.php", from, to), None);
    }
}
