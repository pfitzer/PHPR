//! The dialog of a data source of the Database tool window: its settings, `Test Connection` and
//! the password (kept in the system keychain, never in the settings file). The connection test
//! runs off the UI thread.

use std::sync::Arc;

use gpui_kit::gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use phpr_db::{DataSource, DbError, Kind, Password};

use super::{MainWindow, color};
use crate::database_view::SchemaRequest;
use crate::metrics;
use crate::text_field::{FieldKey, TextField};

/// What a background read of the database found.
enum Loaded {
    Schemas(Vec<String>),
    Tables(Vec<phpr_db::TableEntry>),
    Details(phpr_db::TableDetails),
}

/// The key context of the window while the dialog is open.
pub(crate) const KEY_CONTEXT: &str = "DataSourceDialog";

/// The fields of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Host,
    Port,
    User,
    Password,
    Database,
}

impl Field {
    /// The label in front of the field.
    fn label(self, kind: Kind) -> &'static str {
        match (self, kind) {
            (Field::Name, _) => "Name:",
            (Field::Host, _) => "Host:",
            (Field::Port, _) => "Port:",
            (Field::User, _) => "User:",
            (Field::Password, _) => "Password:",
            (Field::Database, Kind::Sqlite) => "File:",
            (Field::Database, _) => "Database:",
        }
    }
}

/// The fields a kind of data source has, in the order Tab goes through them.
fn fields_of(kind: Kind) -> &'static [Field] {
    if kind.is_server() {
        &[
            Field::Name,
            Field::Host,
            Field::Port,
            Field::User,
            Field::Password,
            Field::Database,
        ]
    } else {
        &[Field::Name, Field::Database]
    }
}

/// The open dialog.
pub(super) struct DataSourceDialog {
    /// The id of the data source; for a new one it is the id it will have.
    id: String,
    /// Editing an existing data source (else a new one).
    editing: bool,
    kind: Kind,
    name: TextField,
    host: TextField,
    port: TextField,
    user: TextField,
    password: TextField,
    database: TextField,
    focused: Field,
    /// The WSL distribution of the project: the data source is one in it.
    wsl_distribution: Option<String>,
    /// The password was typed; else the keychain's is kept.
    password_touched: bool,
    testing: bool,
    /// What `Test Connection` found: the server, or why not.
    result: Option<Result<String, String>>,
    problem: Option<String>,
}

impl DataSourceDialog {
    fn field_mut(&mut self, field: Field) -> &mut TextField {
        match field {
            Field::Name => &mut self.name,
            Field::Host => &mut self.host,
            Field::Port => &mut self.port,
            Field::User => &mut self.user,
            Field::Password => &mut self.password,
            Field::Database => &mut self.database,
        }
    }

    fn field(&self, field: Field) -> &TextField {
        match field {
            Field::Name => &self.name,
            Field::Host => &self.host,
            Field::Port => &self.port,
            Field::User => &self.user,
            Field::Password => &self.password,
            Field::Database => &self.database,
        }
    }

    /// The settings the fields describe.
    ///
    /// # Errors
    /// The first thing that is wrong.
    fn source(&self) -> Result<DataSource, DbError> {
        let port = self.port.text();
        let port = if self.kind.is_server() {
            port.trim().parse::<u16>().map_err(|_| DbError::Invalid {
                message: "The port is not a number from 1 to 65535".to_owned(),
            })?
        } else {
            0
        };
        let source = DataSource {
            id: self.id.clone(),
            name: self.name.text().trim().to_owned(),
            kind: self.kind,
            host: self.host.text().trim().to_owned(),
            port,
            user: self.user.text().trim().to_owned(),
            database: self.database.text().trim().to_owned(),
            wsl_distribution: self
                .wsl_distribution
                .clone()
                .filter(|_| self.kind.is_server()),
        };
        source.validate()?;
        Ok(source)
    }

    #[cfg(test)]
    pub(super) fn set(&mut self, field: &str, text: &str) {
        let target = match field {
            "name" => &mut self.name,
            "host" => &mut self.host,
            "port" => &mut self.port,
            "user" => &mut self.user,
            "password" => {
                self.password_touched = true;
                &mut self.password
            }
            _ => &mut self.database,
        };
        *target = TextField::with_text(text);
    }

    /// The text of a field (`host`, `user`, ...), and the one that has the focus.
    #[cfg(test)]
    pub(super) fn text_of(&self, field: &str) -> String {
        match field {
            "name" => self.name.text(),
            "host" => self.host.text(),
            "port" => self.port.text(),
            "user" => self.user.text(),
            "password" => self.password.text(),
            _ => self.database.text(),
        }
    }

    #[cfg(test)]
    pub(super) fn focused_field(&self) -> String {
        format!("{:?}", self.focused)
    }

    #[cfg(test)]
    pub(super) fn tested(&self) -> Option<&Result<String, String>> {
        self.result.as_ref()
    }

    #[cfg(test)]
    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// The name a data source gets if none was typed: where it points to.
fn default_name(source: &DataSource) -> String {
    if source.kind == Kind::Sqlite {
        std::path::Path::new(&source.database)
            .file_name()
            .map_or_else(
                || source.kind.label().to_owned(),
                |name| name.to_string_lossy().into_owned(),
            )
    } else {
        format!("@{}", source.host)
    }
}

/// `\u{2022}` for every character of a password.
fn masked(text: &str) -> String {
    "\u{2022}".repeat(text.chars().count())
}

impl MainWindow {
    /// The key of the open project in the settings.
    pub(super) fn data_source_key(&self, cx: &App) -> Option<String> {
        let root = self.project_view.read(cx).project_root()?;
        Some(phpr_project::project_key(&root))
    }

    /// Shows the data sources of the open project in the Database tool window.
    pub(super) fn refresh_data_sources(&mut self, cx: &mut Context<Self>) {
        let sources = self
            .data_source_key(cx)
            .map(|key| self.session.data_sources(&key))
            .unwrap_or_default();
        self.database
            .update(cx, |view, cx| view.set_sources(sources, cx));
    }

    /// Opens the dialog for a data source that was found, with its password in the field.
    pub(super) fn open_data_source_dialog_with(
        &mut self,
        source: &DataSource,
        password: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_data_source_dialog(source, false, window, cx);
        if let Some(dialog) = &mut self.data_source_dialog
            && !password.is_empty()
        {
            dialog.password = TextField::with_text(password);
            dialog.password_touched = true;
        }
    }

    fn open_data_source_dialog(
        &mut self,
        source: &DataSource,
        editing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data_source_dialog.is_some() {
            return;
        }
        self.popup = None;
        self.find_dialog = None;
        let port = if source.kind.is_server() {
            source.port.to_string()
        } else {
            String::new()
        };
        self.data_source_dialog = Some(DataSourceDialog {
            id: source.id.clone(),
            editing,
            kind: source.kind,
            name: TextField::with_text(&source.name),
            host: TextField::with_text(&source.host),
            port: TextField::with_text(&port),
            user: TextField::with_text(&source.user),
            password: TextField::new(),
            database: TextField::with_text(&source.database),
            focused: Field::Name,
            wsl_distribution: self.project_wsl_distribution(cx),
            password_touched: false,
            testing: false,
            result: None,
            problem: None,
        });
        if editing && source.kind.is_server() {
            self.load_saved_password(source.id.clone(), cx);
        }
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// Reads schemas, tables or the details of a table off the UI thread and hands the result to
    /// the Database view, which drops it if nobody waits for it any more.
    pub(super) fn load_schema(&mut self, request: SchemaRequest, cx: &mut Context<Self>) {
        let source_id = match &request {
            SchemaRequest::Schemas { source }
            | SchemaRequest::Tables { source, .. }
            | SchemaRequest::Details { source, .. } => source.clone(),
        };
        let source = self.data_source_key(cx).and_then(|key| {
            self.session
                .data_sources(&key)
                .into_iter()
                .find(|source| source.id == source_id)
        });
        let Some(source) = source else {
            return;
        };
        let store = Arc::clone(&self.passwords);
        cx.spawn(async move |this, cx| {
            let wanted = request.clone();
            let outcome = cx
                .background_spawn(async move {
                    let password = if source.kind.is_server() {
                        store.load(&source.id)?
                    } else {
                        None
                    };
                    let password = password.as_ref();
                    Ok::<_, phpr_db::DbError>(match wanted {
                        SchemaRequest::Schemas { .. } => {
                            Loaded::Schemas(phpr_db::schemas(&source, password)?)
                        }
                        SchemaRequest::Tables { schema, .. } => {
                            Loaded::Tables(phpr_db::tables(&source, password, &schema)?)
                        }
                        SchemaRequest::Details { schema, table, .. } => Loaded::Details(
                            phpr_db::table_details(&source, password, &schema, &table)?,
                        ),
                    })
                })
                .await;
            this.update(cx, |this, cx| {
                let database = this.database.clone();
                database.update(cx, |view, cx| match (request, outcome) {
                    (SchemaRequest::Schemas { source }, Ok(Loaded::Schemas(found))) => {
                        view.schemas_loaded(&source, Ok(found), cx);
                    }
                    (SchemaRequest::Tables { source, schema }, Ok(Loaded::Tables(found))) => {
                        view.tables_loaded(&source, &schema, Ok(found), cx);
                    }
                    (
                        SchemaRequest::Details {
                            source,
                            schema,
                            table,
                        },
                        Ok(Loaded::Details(found)),
                    ) => view.details_loaded(&source, &schema, &table, Ok(found), cx),
                    (request, Err(err)) => {
                        let text = err.to_string();
                        match request {
                            SchemaRequest::Schemas { source } => {
                                view.schemas_loaded(&source, Err(text), cx);
                            }
                            SchemaRequest::Tables { source, schema } => {
                                view.tables_loaded(&source, &schema, Err(text), cx);
                            }
                            SchemaRequest::Details {
                                source,
                                schema,
                                table,
                            } => view.details_loaded(&source, &schema, &table, Err(text), cx),
                        }
                    }
                    (request, Ok(_)) => {
                        tracing::warn!(?request, "the answer does not match the request");
                    }
                });
            })
            .ok();
        })
        .detach();
    }

    /// Fills the password field from the keychain, unless the user has typed one meanwhile.
    fn load_saved_password(&mut self, id: String, cx: &mut Context<Self>) {
        let store = Arc::clone(&self.passwords);
        cx.spawn(async move |this, cx| {
            let wanted = id.clone();
            let saved = cx
                .background_spawn(async move { store.load(&wanted) })
                .await;
            this.update(cx, |this, cx| {
                let Some(dialog) = &mut this.data_source_dialog else {
                    return;
                };
                if dialog.id != id || dialog.password_touched {
                    return;
                }
                match saved {
                    Ok(Some(password)) => {
                        dialog.password = TextField::with_text(password.expose());
                    }
                    Ok(None) => {}
                    Err(err) => dialog.problem = Some(err.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// `+ | Data Source | <kind>`: a new data source.
    pub(super) fn new_data_source(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = if kind.is_server() {
            DataSource::server(kind, "")
        } else {
            DataSource::sqlite("", "")
        };
        self.open_data_source_dialog(&source, false, window, cx);
    }

    /// `Properties`: edits an existing data source.
    pub(super) fn edit_data_source(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.data_source_key(cx) else {
            return;
        };
        let Some(source) = self
            .session
            .data_sources(&key)
            .into_iter()
            .find(|source| source.id == id)
        else {
            return;
        };
        self.open_data_source_dialog(&source, true, window, cx);
    }

    /// Removes a data source and its password.
    pub(super) fn remove_data_source(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(key) = self.data_source_key(cx) else {
            return;
        };
        let mut sources = self.session.data_sources(&key);
        sources.retain(|source| source.id != id);
        self.session.set_data_sources(key, &sources);
        self.session.save();
        self.refresh_data_sources(cx);
        let (store, id) = (Arc::clone(&self.passwords), id.to_owned());
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { store.delete(&id) }).await;
            if let Err(err) = result {
                this.update(cx, |this, cx| {
                    this.show_message(format!("The password stays in the keychain: {err}"), cx);
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    fn close_data_source_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data_source_dialog.is_some() {
            self.data_source_dialog = None;
            self.sync_focus(window, cx);
            cx.notify();
        }
    }

    /// `Test Connection`: connects with the typed settings, off the UI thread.
    pub(super) fn test_data_source(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.data_source_dialog else {
            return;
        };
        if dialog.testing {
            return;
        }
        let source = match dialog.source() {
            Ok(source) => source,
            Err(err) => {
                dialog.problem = Some(err.to_string());
                dialog.result = None;
                cx.notify();
                return;
            }
        };
        let typed = dialog.password.text();
        dialog.testing = true;
        dialog.problem = None;
        dialog.result = None;
        let id = dialog.id.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    phpr_db::test_connection(
                        &source,
                        (!typed.is_empty()).then(|| Password::new(typed)).as_ref(),
                    )
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some(dialog) = &mut this.data_source_dialog
                    && dialog.id == id
                {
                    dialog.testing = false;
                    dialog.result = Some(match outcome {
                        Ok(info) => Ok(format!("Succeeded: {} {}", info.product, info.version)),
                        Err(err) => Err(err.to_string()),
                    });
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// `OK`: keeps the data source in the settings and its password in the keychain.
    pub(super) fn save_data_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(key), Some(dialog)) = (self.data_source_key(cx), &mut self.data_source_dialog)
        else {
            return;
        };
        let mut source = match dialog.source() {
            Ok(source) => source,
            Err(err) => {
                dialog.problem = Some(err.to_string());
                cx.notify();
                return;
            }
        };
        if source.name.is_empty() {
            source.name = default_name(&source);
        }
        // A password is changed when it was typed, or when the field was cleared on purpose.
        let password = dialog.password.text();
        let change_password = source.kind.is_server() && dialog.password_touched;
        let mut sources = self.session.data_sources(&key);
        match sources.iter_mut().find(|known| known.id == source.id) {
            Some(known) => *known = source.clone(),
            None => sources.push(source.clone()),
        }
        self.session.set_data_sources(key, &sources);
        self.session.save();
        self.refresh_data_sources(cx);
        self.database.update(cx, |view, cx| {
            // The settings may point somewhere else now.
            view.refresh(&source.id, cx);
            view.select(&source.id, cx);
        });
        self.close_data_source_dialog(window, cx);
        if !change_password {
            return;
        }
        let store = Arc::clone(&self.passwords);
        let id = source.id;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if password.is_empty() {
                        store.delete(&id)
                    } else {
                        store.save(&id, &Password::new(password))
                    }
                })
                .await;
            if let Err(err) = result {
                this.update(cx, |this, cx| {
                    this.show_message(format!("The password was not saved: {err}"), cx);
                })
                .ok();
            }
        })
        .detach();
    }

    /// The dialog is modal and takes every key. Returns whether it is open.
    pub(super) fn data_source_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.data_source_dialog else {
            return false;
        };
        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "escape" => self.close_data_source_dialog(window, cx),
            "enter" if !event.is_held => self.save_data_source(window, cx),
            "tab" => {
                let order = fields_of(dialog.kind);
                let at = order.iter().position(|f| *f == dialog.focused).unwrap_or(0);
                let next = if modifiers.shift {
                    (at + order.len() - 1) % order.len()
                } else {
                    (at + 1) % order.len()
                };
                dialog.focused = order[next];
            }
            _ => {
                let focused = dialog.focused;
                let field = dialog.field_mut(focused);
                let changed = match event
                    .keystroke
                    .key_char
                    .as_deref()
                    .filter(|_| modifiers.control && modifiers.alt)
                {
                    Some(text) => field.insert(text),
                    None => field.handle_key(event, cx) == FieldKey::Changed,
                };
                if changed {
                    dialog.problem = None;
                    dialog.result = None;
                    if focused == Field::Password {
                        dialog.password_touched = true;
                    }
                }
            }
        }
        cx.notify();
        true
    }

    fn data_source_field(
        &self,
        dialog: &DataSourceDialog,
        field: Field,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.theme.ui;
        let focused = dialog.focused == field;
        let (before, selected, after) = dialog.field(field).split3();
        let hide = |text: String| {
            if field == Field::Password {
                masked(&text)
            } else {
                text
            }
        };
        let mut input = div()
            .id(SharedString::from(format!("data-source-field-{field:?}")))
            .debug_selector(move || format!("data-source-field-{field:?}"))
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w(px(0.0))
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(if focused {
                ui.tab_selected_underline
            } else {
                ui.popup_border
            }))
            // A click moves the focus here, as `Tab` does.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _window, cx| {
                    if let Some(dialog) = &mut this.data_source_dialog
                        && !dialog.testing
                    {
                        dialog.focused = field;
                        cx.notify();
                    }
                }),
            )
            .child(SharedString::from(hide(before)));
        if !selected.is_empty() {
            input = input.child(
                div()
                    .bg(color(ui.selection_background))
                    .text_color(color(ui.selection_foreground))
                    .child(SharedString::from(hide(selected))),
            );
        }
        if focused {
            input = input.child(div().w(px(1.0)).h(px(15.0)).bg(color(ui.foreground)));
        }
        input = input.child(SharedString::from(hide(after)));
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .w(px(76.0))
                    .text_color(color(ui.menu_disabled_foreground))
                    .child(field.label(dialog.kind)),
            )
            .child(input)
            .into_any_element()
    }

    pub(super) fn data_source_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.data_source_dialog.as_ref()?;
        let ui = &self.theme.ui;
        let hover = color(ui.hover_background);
        let title = if dialog.editing {
            format!("Data Source: {}", dialog.kind.label())
        } else {
            format!("New Data Source: {}", dialog.kind.label())
        };
        let mut panel = div()
            .id("data-source-dialog")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(520.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ui.popup_border))
            .bg(color(ui.popup_background))
            .text_color(color(ui.foreground))
            .child(div().text_size(px(15.0)).child(SharedString::from(title)));
        for field in fields_of(dialog.kind) {
            panel = panel.child(self.data_source_field(dialog, *field, cx));
        }
        if dialog.testing {
            panel = panel.child(
                div()
                    .text_color(color(ui.menu_disabled_foreground))
                    .child("Connecting\u{2026}"),
            );
        }
        match &dialog.result {
            Some(Ok(text)) => panel = panel.child(SharedString::from(text.clone())),
            Some(Err(text)) => {
                panel = panel.child(
                    div()
                        .text_color(color(self.theme.editor.error))
                        .child(SharedString::from(text.clone())),
                );
            }
            None => {}
        }
        if let Some(problem) = &dialog.problem {
            panel = panel.child(
                div()
                    .text_color(color(self.theme.editor.error))
                    .child(SharedString::from(problem.clone())),
            );
        }
        let button = |id: &'static str, text: &'static str, primary: bool| {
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
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(
                    button("data-source-test", "Test Connection", false).on_click(cx.listener(
                        |this, _: &ClickEvent, _, cx| {
                            this.test_data_source(cx);
                        },
                    )),
                )
                .child(div().flex_1())
                .child(
                    button("data-source-cancel", "Cancel", false).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.close_data_source_dialog(window, cx);
                        },
                    )),
                )
                .child(button("data-source-ok", "OK", true).on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| this.save_data_source(window, cx),
                ))),
        );
        Some(
            div()
                .id("data-source-backdrop")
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_data_source_without_a_name_is_named_after_where_it_points_to() {
        let mut server = DataSource::server(Kind::MariaDb, "");
        server.host = "db.example.com".to_owned();
        assert_eq!(default_name(&server), "@db.example.com");
        let file = DataSource::sqlite("", "/data/app.sqlite");
        assert_eq!(default_name(&file), "app.sqlite");
    }

    #[test]
    fn a_password_is_shown_as_dots() {
        assert_eq!(masked("abc"), "\u{2022}\u{2022}\u{2022}");
        assert_eq!(masked(""), "");
    }

    #[test]
    fn files_have_two_fields_and_servers_six() {
        assert_eq!(fields_of(Kind::Sqlite), [Field::Name, Field::Database]);
        assert_eq!(fields_of(Kind::MySql).len(), 6);
        assert_eq!(Field::Database.label(Kind::Sqlite), "File:");
    }
}
