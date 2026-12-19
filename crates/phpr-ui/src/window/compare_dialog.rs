//! `Compare Schema Structure` (`Ctrl+D` on a schema): choose a second schema of the data source,
//! see which tables, columns, keys and indexes differ, and copy the migration script that makes the
//! second schema like the first.

use std::sync::Arc;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, ClipboardItem, Context, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_db::{DataSource, Kind};

use super::{MainWindow, color};
use crate::metrics;

/// What the dialog shows.
enum State {
    /// Reading the schemas of the server.
    Loading,
    /// The schemas to compare with.
    Choose(Vec<String>),
    /// Reading both schemas.
    Comparing,
    /// The result.
    Done {
        lines: Vec<String>,
        script: String,
    },
    Failed(String),
}

/// The open dialog.
pub(super) struct CompareDialog {
    source_id: String,
    source_name: String,
    schema: String,
    state: State,
    cursor: usize,
}

impl MainWindow {
    /// Opens the dialog for `schema` of a data source: lists the other schemas.
    pub(super) fn open_compare_dialog(
        &mut self,
        source_id: &str,
        schema: &str,
        cx: &mut Context<Self>,
    ) {
        if self.compare_dialog.is_some() {
            return;
        }
        let Some(source) = self.data_source_key(cx).and_then(|key| {
            self.session
                .data_sources(&key)
                .into_iter()
                .find(|known| known.id == source_id)
        }) else {
            return;
        };
        if source.kind == Kind::Sqlite {
            self.show_message(
                "SQLite has one schema: there is nothing to compare with".to_owned(),
                cx,
            );
            return;
        }
        self.popup = None;
        let schema = schema.to_owned();
        self.compare_dialog = Some(CompareDialog {
            source_id: source.id.clone(),
            source_name: source.name.clone(),
            schema: schema.clone(),
            state: State::Loading,
            cursor: 0,
        });
        cx.notify();
        let store = Arc::clone(&self.passwords);
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    let password = store.load(&source.id).map_err(|err| err.to_string())?;
                    phpr_db::server_schemas(&source, password.as_ref())
                        .map_err(|err| err.to_string())
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some(dialog) = &mut this.compare_dialog {
                    dialog.state = match outcome {
                        Ok(all) => {
                            let others: Vec<String> =
                                all.into_iter().filter(|name| *name != schema).collect();
                            if others.is_empty() {
                                State::Failed("There is no other schema to compare with".to_owned())
                            } else {
                                State::Choose(others)
                            }
                        }
                        Err(message) => State::Failed(message),
                    };
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn close_compare_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.compare_dialog.take().is_some() {
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// Reads both schemas and compares them, off the UI thread.
    fn run_compare(&mut self, other: String, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.compare_dialog else {
            return;
        };
        let (source_id, left_schema) = (dialog.source_id.clone(), dialog.schema.clone());
        dialog.state = State::Comparing;
        cx.notify();
        let Some(source) = self.data_source_key(cx).and_then(|key| {
            self.session
                .data_sources(&key)
                .into_iter()
                .find(|known| known.id == source_id)
        }) else {
            return;
        };
        let store = Arc::clone(&self.passwords);
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(
                    async move { compare_schemas(&source, &store, &left_schema, &other) },
                )
                .await;
            this.update(cx, |this, cx| {
                if let Some(dialog) = &mut this.compare_dialog {
                    dialog.state = match outcome {
                        Ok((lines, script)) => State::Done { lines, script },
                        Err(message) => State::Failed(message),
                    };
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn copy_migration(&self, cx: &mut Context<Self>) {
        if let Some(CompareDialog {
            state: State::Done { script, .. },
            ..
        }) = &self.compare_dialog
        {
            cx.write_to_clipboard(ClipboardItem::new_string(script.clone()));
        }
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn compare_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.compare_dialog else {
            return false;
        };
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        match (&dialog.state, key) {
            (_, "escape") => self.close_compare_dialog(window, cx),
            (State::Choose(_), "up") => dialog.cursor = dialog.cursor.saturating_sub(1),
            (State::Choose(names), "down") => {
                dialog.cursor = (dialog.cursor + 1).min(names.len().saturating_sub(1));
            }
            (State::Choose(names), "enter" | "space") => {
                if let Some(name) = names.get(dialog.cursor).cloned() {
                    self.run_compare(name, cx);
                }
            }
            (State::Done { .. }, "c") if modifiers.control => self.copy_migration(cx),
            (State::Done { .. } | State::Failed(_), "enter") => {
                self.close_compare_dialog(window, cx);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn compare_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.compare_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let muted = color(ui.menu_disabled_foreground);
        let mut panel = div()
            .id("compare-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(760.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(div().text_size(px(15.0)).child(SharedString::from(format!(
                "Compare {} with\u{2026}",
                dialog.schema
            ))))
            .child(div().text_color(muted).child(SharedString::from(format!(
                "Data source: {}",
                dialog.source_name
            ))));
        let mut copy_enabled = false;
        panel = match &dialog.state {
            State::Loading => panel.child(div().text_color(muted).child("Loading\u{2026}")),
            State::Comparing => panel.child(
                div()
                    .text_color(muted)
                    .child("Reading and comparing\u{2026}"),
            ),
            State::Failed(message) => panel.child(
                div()
                    .text_color(color(self.theme.editor.console_error))
                    .child(SharedString::from(message.clone())),
            ),
            State::Choose(names) => {
                let mut list = div()
                    .id("compare-schemas")
                    .flex()
                    .flex_col()
                    .max_h(px(280.0))
                    .overflow_y_scroll()
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(color(ui.popup_border));
                for (index, name) in names.iter().enumerate() {
                    let mut line = div()
                        .id(SharedString::from(format!("compare-schema-{index}")))
                        .h(px(metrics::TREE_ROW_HEIGHT))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .hover(move |style| style.bg(hover))
                        .on_mouse_down(MouseButton::Left, {
                            let name = name.clone();
                            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                                this.run_compare(name.clone(), cx);
                            })
                        })
                        .child(SharedString::from(name.clone()));
                    if index == dialog.cursor {
                        line = line.bg(color(ui.selection_background));
                    }
                    list = list.child(line);
                }
                panel.child(list)
            }
            State::Done { lines, script } => {
                copy_enabled = true;
                let mut differences = div()
                    .id("compare-differences")
                    .flex()
                    .flex_col()
                    .h(px(200.0))
                    .overflow_y_scroll()
                    .p(px(8.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(color(ui.popup_border))
                    .bg(color(ui.tree_background))
                    .font_family("JetBrains Mono");
                if lines.is_empty() {
                    differences = differences
                        .child(div().text_color(muted).child("The structure is the same."));
                }
                for line in lines {
                    differences = differences.child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .child(SharedString::from(line.clone())),
                    );
                }
                let mut migration = div()
                    .id("compare-script")
                    .flex()
                    .flex_col()
                    .h(px(160.0))
                    .overflow_y_scroll()
                    .p(px(8.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(color(ui.popup_border))
                    .bg(color(ui.tree_background))
                    .font_family("JetBrains Mono");
                for line in script.lines() {
                    migration = migration.child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .child(SharedString::from(line.to_owned())),
                    );
                }
                panel
                    .child(div().text_color(muted).child(
                        "+ only in the first schema, - only in the second, ~ differs",
                    ))
                    .child(differences)
                    .child(div().text_color(muted).child(
                        "Migration (makes the second schema like the first; what destroys data is commented out)",
                    ))
                    .child(migration)
            }
        };
        let button = |id: &'static str, label: &'static str, enabled: bool| {
            let mut button = div()
                .id(id)
                .px(px(14.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .child(label);
            button = if enabled {
                button.hover(move |style| style.bg(hover))
            } else {
                button.text_color(muted)
            };
            button
        };
        let mut copy = button("compare-copy", "Copy Migration", copy_enabled);
        if copy_enabled {
            copy = copy.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.copy_migration(cx);
            }));
        }
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(div().flex_1())
                .child(copy)
                .child(button("compare-close", "Close", true).on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| this.close_compare_dialog(window, cx),
                ))),
        );
        Some(
            div()
                .id("compare-backdrop")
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
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }

    /// Whether the dialog is open, for the tests.
    #[cfg(test)]
    pub(super) fn compare_dialog_open(&self) -> bool {
        self.compare_dialog.is_some()
    }

    /// The schemas the dialog offers, for the tests.
    #[cfg(test)]
    pub(super) fn compare_choices(&self) -> Option<Vec<String>> {
        match &self.compare_dialog.as_ref()?.state {
            State::Choose(names) => Some(names.clone()),
            _ => None,
        }
    }

    /// The difference lines and the migration, once compared, for the tests.
    #[cfg(test)]
    pub(super) fn compare_result(&self) -> Option<(Vec<String>, String)> {
        match &self.compare_dialog.as_ref()?.state {
            State::Done { lines, script } => Some((lines.clone(), script.clone())),
            _ => None,
        }
    }

    /// Shows the dialog as if the server had listed these schemas (a server is not at hand in
    /// the tests), for the tests.
    #[cfg(test)]
    pub(super) fn compare_offer(
        &mut self,
        source_id: &str,
        schema: &str,
        choices: &[&str],
        cx: &mut Context<Self>,
    ) {
        self.compare_dialog = Some(CompareDialog {
            source_id: source_id.to_owned(),
            source_name: "Test".to_owned(),
            schema: schema.to_owned(),
            state: State::Choose(choices.iter().map(|name| (*name).to_owned()).collect()),
            cursor: 0,
        });
        cx.notify();
    }
}

/// The differences (as lines) and the migration (as text) between two schemas of a data source.
fn compare_schemas(
    source: &DataSource,
    store: &Arc<dyn phpr_db::PasswordStore>,
    left: &str,
    right: &str,
) -> Result<(Vec<String>, String), String> {
    let password = if source.kind.is_server() {
        store.load(&source.id).map_err(|err| err.to_string())?
    } else {
        None
    };
    let first =
        phpr_db::schema_snapshot(source, password.as_ref(), left).map_err(|err| err.to_string())?;
    let second = phpr_db::schema_snapshot(source, password.as_ref(), right)
        .map_err(|err| err.to_string())?;
    let differences = phpr_db::compare_schemas(&first, &second);
    let lines = differences
        .iter()
        .map(phpr_db::Difference::describe)
        .collect();
    let script = phpr_db::migration_script(source.kind, right, &first, &differences).join("\n");
    Ok((lines, script))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_schema_has_no_differences_and_an_empty_migration() {
        let path =
            std::env::temp_dir().join(format!("phpr compare dialog {}.sqlite", std::process::id()));
        std::fs::remove_file(&path).ok();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT); CREATE INDEX t_name ON t (name);")
            .unwrap();
        let source = DataSource::sqlite("Test", path.to_str().unwrap());
        let store: Arc<dyn phpr_db::PasswordStore> = Arc::new(phpr_db::MemoryStore::default());
        let (lines, script) = compare_schemas(&source, &store, "main", "main").unwrap();
        assert!(lines.is_empty() && script.is_empty());
        std::fs::remove_file(path).unwrap();
    }
}
