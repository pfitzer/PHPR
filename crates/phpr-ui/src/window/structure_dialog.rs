//! `Drop...`, `Truncate...` and `Rename...` of an object of the Database tool window: a dialog that
//! names the object, shows the SQL that will run and asks. Nothing runs before the maintainer
//! presses the button; `Cancel` has the keyboard first for what destroys data.

use std::sync::Arc;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use phpr_db::{Kind, Object, StructureChange};

use super::{MainWindow, color};
use crate::database_view::StructureAction;
use crate::metrics;
use crate::text_field::{FieldKey, TextField, pointer, text_children};

/// Which control has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Name,
    Primary,
    Cancel,
}

/// The open dialog.
pub(super) struct StructureDialog {
    source_id: String,
    source_name: String,
    kind: Kind,
    action: StructureAction,
    object: Object,
    /// The new name (`Rename`).
    name: TextField,
    focus: Control,
    running: bool,
    error: Option<String>,
}

impl StructureDialog {
    /// What the dialog does with what is typed.
    fn change(&self) -> StructureChange {
        match self.action {
            StructureAction::Drop => StructureChange::Drop(self.object.clone()),
            StructureAction::Truncate => StructureChange::Truncate(self.object.clone()),
            StructureAction::Rename => {
                StructureChange::Rename(self.object.clone(), self.name.text().trim().to_owned())
            }
            StructureAction::Copy => {
                StructureChange::Copy(self.object.clone(), self.name.text().trim().to_owned())
            }
        }
    }

    /// The statements, or why there are none.
    fn statements(&self) -> Result<Vec<String>, String> {
        phpr_db::structure_statements(self.kind, &self.change()).map_err(|err| err.to_string())
    }

    /// Whether the dialog asks for a name.
    fn takes_name(&self) -> bool {
        matches!(self.action, StructureAction::Rename | StructureAction::Copy)
    }

    fn title(&self) -> String {
        let what = self.object.describe();
        match self.action {
            StructureAction::Drop => format!("Drop {what}?"),
            StructureAction::Truncate => format!("Truncate {what}?"),
            StructureAction::Rename => format!("Rename {what}"),
            StructureAction::Copy => format!("Copy {what}"),
        }
    }

    fn warning(&self) -> Option<&'static str> {
        match self.action {
            StructureAction::Drop => Some("This cannot be undone. The data of the object is lost."),
            StructureAction::Truncate => {
                Some("This removes all rows of the table and cannot be undone.")
            }
            StructureAction::Rename => None,
            StructureAction::Copy => Some(
                "The copy gets the columns and the rows; use schema.name to copy into another schema.",
            ),
        }
    }

    fn primary_label(&self) -> &'static str {
        match self.action {
            StructureAction::Drop => "Drop",
            StructureAction::Truncate => "Truncate",
            StructureAction::Rename => "Rename",
            StructureAction::Copy => "Copy",
        }
    }

    /// The controls in the order `Tab` goes through them.
    fn controls(&self) -> Vec<Control> {
        if self.takes_name() {
            vec![Control::Name, Control::Primary, Control::Cancel]
        } else {
            vec![Control::Primary, Control::Cancel]
        }
    }
}

impl MainWindow {
    /// The kind of database of a data source of the open project.
    pub(super) fn data_source_kind(&self, id: &str, cx: &gpui_kit::gpui::App) -> Option<Kind> {
        let key = self.data_source_key(cx)?;
        self.session
            .data_sources(&key)
            .into_iter()
            .find(|known| known.id == id)
            .map(|known| known.kind)
    }

    /// `Introspection Level` and `Diagnostics` of a data source. Returns whether `action` is one.
    pub(super) fn perform_database_setting(
        &mut self,
        id: &str,
        action: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let level = match action {
            "PHPR.DataSource.Level1" => Some(1),
            "PHPR.DataSource.Level2" => Some(2),
            "PHPR.DataSource.Level3" => Some(3),
            _ => None,
        };
        if let Some(number) = level {
            self.set_introspection_level(id, phpr_db::IntrospectionLevel::from_number(number), cx);
            return true;
        }
        match action {
            "PHPR.DataSource.Statistics" => {
                let text = self.database.read(cx).statistics(id);
                self.show_message(text, cx);
                true
            }
            "PHPR.DataSource.Errors" => {
                let errors = self.database.read(cx).errors(id);
                let text = if errors.is_empty() {
                    "No read failed".to_owned()
                } else {
                    errors.join("; ")
                };
                self.show_message(text, cx);
                true
            }
            _ => false,
        }
    }

    /// Chooses how much of a data source the tree reads, and reads it again.
    fn set_introspection_level(
        &mut self,
        id: &str,
        level: phpr_db::IntrospectionLevel,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.data_source_key(cx) else {
            return;
        };
        let mut sources = self.session.data_sources(&key);
        let Some(source) = sources.iter_mut().find(|known| known.id == id) else {
            return;
        };
        if source.introspection == level {
            return;
        }
        source.introspection = level;
        self.session.set_data_sources(key, &sources);
        self.session.save();
        self.refresh_data_sources(cx);
        self.database.update(cx, |view, cx| view.refresh(id, cx));
    }

    /// Opens the dialog for `action` on `object` of a data source.
    pub(super) fn open_structure_dialog(
        &mut self,
        source_id: &str,
        action: StructureAction,
        object: Object,
        cx: &mut Context<Self>,
    ) {
        if self.structure_dialog.is_some() {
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
        if action == StructureAction::Rename && !phpr_db::can_rename(source.kind, &object) {
            self.show_message(
                format!(
                    "{} cannot rename {}",
                    source.kind.label(),
                    object.describe()
                ),
                cx,
            );
            return;
        }
        if matches!(action, StructureAction::Truncate | StructureAction::Copy)
            && !matches!(object, Object::Table { .. })
        {
            return;
        }
        self.popup = None;
        let rename = matches!(action, StructureAction::Rename | StructureAction::Copy);
        self.structure_dialog = Some(StructureDialog {
            source_id: source.id,
            source_name: source.name,
            kind: source.kind,
            action,
            name: if rename {
                let start = if action == StructureAction::Copy {
                    format!("{}_copy", object.name())
                } else {
                    object.name().to_owned()
                };
                let mut field = TextField::with_text(&start);
                let length = start.chars().count();
                field.select(0, length);
                field
            } else {
                TextField::new()
            },
            object,
            // What destroys data starts on `Cancel`.
            focus: if rename {
                Control::Name
            } else {
                Control::Cancel
            },
            running: false,
            error: None,
        });
        cx.notify();
    }

    fn close_structure_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.structure_dialog.take().is_some() {
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// The button: runs the statements off the UI thread; on success the tree is read again.
    fn run_structure_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.structure_dialog else {
            return;
        };
        if dialog.running {
            return;
        }
        let change = dialog.change();
        if let Err(message) = dialog.statements() {
            dialog.error = Some(message);
            cx.notify();
            return;
        }
        dialog.running = true;
        dialog.error = None;
        let (source_id, description) = (dialog.source_id.clone(), dialog.title());
        let Some(source) = self.data_source_key(cx).and_then(|key| {
            self.session
                .data_sources(&key)
                .into_iter()
                .find(|known| known.id == source_id)
        }) else {
            return;
        };
        let store = Arc::clone(&self.passwords);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    let password = if source.kind.is_server() {
                        store.load(&source.id)?
                    } else {
                        None
                    };
                    phpr_db::apply_structure(&source, password.as_ref(), &change)
                })
                .await;
            this.update_in(cx, |this, window, cx| match outcome {
                Ok(()) => {
                    this.structure_dialog = None;
                    let database = this.database.clone();
                    database.update(cx, |view, cx| view.refresh(&source_id, cx));
                    this.show_message(description.trim_end_matches('?').to_owned() + ": done", cx);
                    this.sync_focus(window, cx);
                    cx.notify();
                }
                Err(err) => {
                    if let Some(dialog) = &mut this.structure_dialog {
                        dialog.running = false;
                        dialog.error = Some(err.to_string());
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn structure_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.structure_dialog else {
            return false;
        };
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let order = dialog.controls();
        let at = order.iter().position(|c| *c == dialog.focus).unwrap_or(0);
        match key {
            "escape" => self.close_structure_dialog(window, cx),
            "tab" | "right" | "left" if dialog.focus != Control::Name || key == "tab" => {
                let backwards = modifiers.shift || key == "left";
                let next = if backwards {
                    (at + order.len() - 1) % order.len()
                } else {
                    (at + 1) % order.len()
                };
                dialog.focus = order[next];
            }
            "enter" | "space" if dialog.focus == Control::Cancel => {
                self.close_structure_dialog(window, cx);
            }
            "enter" => self.run_structure_change(window, cx),
            "space" if dialog.focus == Control::Primary => self.run_structure_change(window, cx),
            _ if dialog.focus == Control::Name
                && dialog.name.handle_key(event, cx) == FieldKey::Changed =>
            {
                dialog.error = None;
            }
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn structure_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.structure_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let mut panel =
            div()
                .id("structure-dialog")
                .flex()
                .flex_col()
                .gap(px(10.0))
                .w(px(560.0))
                .p(px(14.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(color(ui.popup_border))
                .bg(color(ui.popup_background))
                .text_color(color(ui.foreground))
                .child(
                    div()
                        .text_size(px(15.0))
                        .child(SharedString::from(dialog.title())),
                )
                .child(div().text_color(color(ui.menu_disabled_foreground)).child(
                    SharedString::from(format!("Data source: {}", dialog.source_name)),
                ));
        if let Some(warning) = dialog.warning() {
            panel = panel.child(div().child(warning));
        }
        if dialog.takes_name() {
            let focused = dialog.focus == Control::Name;
            panel = panel.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(76.0))
                            .text_color(color(ui.menu_disabled_foreground))
                            .child(if dialog.action == StructureAction::Copy {
                                "Copy as:"
                            } else {
                                "New name:"
                            }),
                    )
                    .child(text_children(
                        pointer(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .flex_1()
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(color(if focused {
                                    ui.tab_selected_underline
                                } else {
                                    ui.popup_border
                                }))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                        if let Some(dialog) = &mut this.structure_dialog {
                                            dialog.focus = Control::Name;
                                            cx.notify();
                                        }
                                    }),
                                ),
                            &dialog.name,
                            dialog.name.text(),
                            cx,
                            |this| {
                                this.structure_dialog
                                    .as_mut()
                                    .map(|dialog| &mut dialog.name)
                            },
                        ),
                        &dialog.name,
                        ui,
                        Some(px(15.0)),
                    )),
            );
        }
        // The SQL that will run.
        let mut sql = div()
            .flex()
            .flex_col()
            .p(px(8.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.tree_background))
            .font_family("JetBrains Mono");
        match dialog.statements() {
            Ok(lines) => {
                for line in lines {
                    sql = sql.child(SharedString::from(format!("{line};")));
                }
            }
            Err(message) => {
                sql = sql.child(
                    div()
                        .text_color(color(ui.menu_disabled_foreground))
                        .child(SharedString::from(message)),
                );
            }
        }
        panel = panel.child(sql);
        if dialog.running {
            panel = panel.child(
                div()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("Running\u{2026}"),
            );
        }
        if let Some(error) = &dialog.error {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.console_error))
                    .child(SharedString::from(error.clone())),
            );
        }
        let button = |id: &'static str, label: &'static str, focused: bool| {
            div()
                .id(id)
                .px(px(14.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(color(if focused {
                    ui.tab_selected_underline
                } else {
                    ui.popup_border
                }))
                .hover(move |style| style.bg(hover))
                .child(label)
        };
        let primary = button(
            "structure-primary",
            dialog.primary_label(),
            dialog.focus == Control::Primary,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
            this.run_structure_change(window, cx);
        }));
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(div().flex_1())
                .child(primary)
                .child(
                    button(
                        "structure-cancel",
                        "Cancel",
                        dialog.focus == Control::Cancel,
                    )
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.close_structure_dialog(window, cx);
                        },
                    )),
                ),
        );
        Some(
            div()
                .id("structure-backdrop")
                .absolute()
                .top(px(metrics::MENU_BAR_HEIGHT))
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(80.0))
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }

    /// The statements the open dialog would run, for the tests.
    #[cfg(test)]
    pub(super) fn structure_statements_text(&self) -> Option<Vec<String>> {
        self.structure_dialog.as_ref()?.statements().ok()
    }

    /// Types a new name, for the tests.
    #[cfg(test)]
    pub(super) fn structure_type_name(&mut self, name: &str) {
        if let Some(dialog) = &mut self.structure_dialog {
            dialog.name = TextField::with_text(name);
        }
    }

    /// Whether the dialog is open, for the tests.
    #[cfg(test)]
    pub(super) fn structure_dialog_open(&self) -> bool {
        self.structure_dialog.is_some()
    }

    /// Presses the primary button, for the tests.
    #[cfg(test)]
    pub(super) fn structure_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_structure_change(window, cx);
    }

    /// Whether a change is running, for the tests.
    #[cfg(test)]
    pub(super) fn structure_running(&self) -> bool {
        self.structure_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.running)
    }

    /// The control that has the keyboard, for the tests: `name`, `primary` or `cancel`.
    #[cfg(test)]
    pub(super) fn structure_focus(&self) -> Option<&'static str> {
        Some(match self.structure_dialog.as_ref()?.focus {
            Control::Name => "name",
            Control::Primary => "primary",
            Control::Cancel => "cancel",
        })
    }
}
