//! The table editor in the main window: opening a table from the Database tool window and doing
//! what the editor asks for (read a page, count, write the changes, export) off the UI thread.

use std::sync::Arc;

use gpui_kit::gpui::{AppContext as _, Context, Entity, Window};
use phpr_db::{DbError, Page, TableDetails};

use super::{MainWindow, ToolWindows};
use crate::table_view::{TableEvent, TableRequest, TableView};

/// What a background read or write brought back.
enum Answer {
    Details(TableDetails),
    Page(Page),
    Count(u64),
    Written(u64),
}

impl MainWindow {
    /// Opens a table or view of a data source in the table editor, in place of the editor area.
    pub(super) fn open_table(
        &mut self,
        source: &str,
        schema: &str,
        table: &str,
        is_view: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(open) = &self.table
            && open.read(cx).target() == (source, schema, table)
        {
            self.sync_focus(window, cx);
            return;
        }
        let Some(key) = self.data_source_key(cx) else {
            return;
        };
        if !self.release_table(cx) {
            return;
        }
        let Some(found) = self
            .session
            .data_sources(&key)
            .into_iter()
            .find(|known| known.id == source)
        else {
            return;
        };
        let (theme, id, schema, table) = (
            self.theme.clone(),
            found.id.clone(),
            schema.to_owned(),
            table.to_owned(),
        );
        let view =
            cx.new(|cx| TableView::new(theme, id, found.name.clone(), schema, table, is_view, cx));
        let editor = view.clone();
        cx.subscribe_in(
            &view,
            window,
            move |this, _view, event, window, cx| match event {
                TableEvent::Close => this.close_table(window, cx),
                TableEvent::Load(request) => this.load_table(&editor, request.clone(), cx),
                TableEvent::Export { source, query } => {
                    this.open_export_dialog(source, query.clone(), Some(editor.clone()), cx);
                }
            },
        )
        .detach();
        view.update(cx, |view, cx| view.start(cx));
        self.diff = None;
        self.sql_console = None;
        self.diagram = None;
        self.table = Some(view);
        self.change_tool_windows(window, cx, ToolWindows::deactivate);
    }

    pub(super) fn close_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.table = None;
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// Reads or writes what the table editor asked for and gives the answer back to that editor
    /// (not to another one that was opened since).
    fn load_table(
        &mut self,
        editor: &Entity<TableView>,
        request: TableRequest,
        cx: &mut Context<Self>,
    ) {
        let source_id = match &request {
            TableRequest::Details { source, .. }
            | TableRequest::Page { source, .. }
            | TableRequest::Count { source, .. }
            | TableRequest::Submit { source, .. } => source.clone(),
        };
        let found = self.data_source_key(cx).and_then(|key| {
            self.session
                .data_sources(&key)
                .into_iter()
                .find(|known| known.id == source_id)
        });
        let editor = editor.clone();
        let Some(source) = found else {
            let text = "The data source is gone".to_owned();
            editor.update(cx, |view, cx| match request {
                TableRequest::Details { .. } => view.details_loaded(Err(text), cx),
                TableRequest::Page { generation, .. } => {
                    view.page_loaded(generation, Err(text), cx)
                }
                TableRequest::Count { generation, .. } => {
                    view.count_loaded(generation, Err(text), cx);
                }
                TableRequest::Submit { .. } => view.submitted(Err(text), cx),
            });
            return;
        };
        let store = Arc::clone(&self.passwords);
        cx.spawn(async move |_this, cx| {
            let wanted = request.clone();
            let outcome = cx
                .background_spawn(async move {
                    let password = if source.kind.is_server() {
                        store.load(&source.id)?
                    } else {
                        None
                    };
                    let password = password.as_ref();
                    Ok::<_, DbError>(match wanted {
                        TableRequest::Details { schema, table, .. } => Answer::Details(
                            phpr_db::table_details(&source, password, &schema, &table)?,
                        ),
                        TableRequest::Page { query, offset, .. } => {
                            Answer::Page(phpr_db::read_page(
                                &source,
                                password,
                                &query,
                                offset,
                                crate::table_view::PAGE_SIZE,
                            )?)
                        }
                        TableRequest::Count { query, .. } => {
                            Answer::Count(phpr_db::count_rows(&source, password, &query)?)
                        }
                        TableRequest::Submit {
                            schema,
                            table,
                            changes,
                            ..
                        } => Answer::Written(phpr_db::apply_changes(
                            &source, password, &schema, &table, &changes,
                        )?),
                    })
                })
                .await;
            editor.update(cx, |view, cx| {
                let outcome = outcome.map_err(|err| err.to_string());
                match (request, outcome) {
                    (TableRequest::Details { .. }, Ok(Answer::Details(found))) => {
                        view.details_loaded(Ok(found), cx);
                    }
                    (TableRequest::Details { .. }, Err(text)) => {
                        view.details_loaded(Err(text), cx);
                    }
                    (TableRequest::Page { generation, .. }, Ok(Answer::Page(page))) => {
                        view.page_loaded(generation, Ok(page), cx);
                    }
                    (TableRequest::Page { generation, .. }, Err(text)) => {
                        view.page_loaded(generation, Err(text), cx);
                    }
                    (TableRequest::Count { generation, .. }, Ok(Answer::Count(count))) => {
                        view.count_loaded(generation, Ok(count), cx);
                    }
                    (TableRequest::Count { generation, .. }, Err(text)) => {
                        view.count_loaded(generation, Err(text), cx);
                    }
                    (TableRequest::Submit { .. }, Ok(Answer::Written(count))) => {
                        view.submitted(Ok(count), cx);
                    }
                    (TableRequest::Submit { .. }, Err(text)) => {
                        view.submitted(Err(text), cx);
                    }
                    (request, Ok(_)) => {
                        tracing::warn!(?request, "the answer does not match the request");
                    }
                }
            });
        })
        .detach();
    }
}
