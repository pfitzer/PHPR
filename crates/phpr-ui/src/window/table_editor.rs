//! The table editor in the main window: opening a table from the Database tool window and doing
//! what the editor asks for (read a page, count, write the changes, export) off the UI thread.

use std::io::BufWriter;
use std::sync::Arc;

use gpui_kit::gpui::{AppContext as _, Context, Entity, Window};
use phpr_db::{DbError, Page, TableDetails, TableQuery};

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
                    this.export_table(&editor, source.clone(), query.clone(), window, cx);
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

    /// `Export Data to File...` of a table or view in the tree: asks where to save, then writes
    /// every row in the format of the file's extension (`.csv`, `.tsv`, `.json`, `.sql`).
    pub(super) fn export_object(
        &mut self,
        source_id: &str,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.data_source_key(cx).and_then(|key| {
            self.session
                .data_sources(&key)
                .into_iter()
                .find(|known| known.id == source_id)
        }) else {
            return;
        };
        let query = TableQuery {
            schema: schema.to_owned(),
            table: table.to_owned(),
            ..TableQuery::default()
        };
        let directory = self
            .project_view
            .read(cx)
            .project_root()
            .unwrap_or_else(std::env::temp_dir);
        let chosen = cx.prompt_for_new_path(&directory, Some(&format!("{table}.csv")));
        let store = Arc::clone(&self.passwords);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            let outcome = cx
                .background_spawn(async move { export_to_file(&source, &store, &query, &path) })
                .await;
            this.update(cx, |this, cx| {
                let text = match outcome {
                    Ok(count) => format!("{} rows exported to {name}", crate::grid::grouped(count)),
                    Err(message) => format!("Export failed: {message}"),
                };
                this.show_message(text, cx);
            })
            .ok();
        })
        .detach();
    }

    /// `Export CSV`: asks where to save, then writes every row the query matches.
    fn export_table(
        &mut self,
        editor: &Entity<TableView>,
        source_id: String,
        query: TableQuery,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self.data_source_key(cx).and_then(|key| {
            self.session
                .data_sources(&key)
                .into_iter()
                .find(|known| known.id == source_id)
        });
        let Some(source) = found else {
            return;
        };
        let directory = self
            .project_view
            .read(cx)
            .project_root()
            .unwrap_or_else(std::env::temp_dir);
        let suggested = format!("{}.csv", query.table);
        let chosen = cx.prompt_for_new_path(&directory, Some(&suggested));
        let store = Arc::clone(&self.passwords);
        let editor = editor.clone();
        cx.spawn_in(window, async move |_this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            let name_for_format = name.clone();
            let outcome = cx
                .background_spawn(async move {
                    let password = if source.kind.is_server() {
                        store.load(&source.id).map_err(|err| err.to_string())?
                    } else {
                        None
                    };
                    let file = std::fs::File::create(&path)
                        .map_err(|err| format!("cannot create {}: {err}", path.display()))?;
                    let mut out = BufWriter::new(file);
                    let format = phpr_db::Format::of_file_name(&name_for_format);
                    let count =
                        phpr_db::export(&source, password.as_ref(), &query, format, &mut out)
                            .map_err(|err| err.to_string())?;
                    std::io::Write::flush(&mut out).map_err(|err| err.to_string())?;
                    Ok::<_, String>(count)
                })
                .await;
            editor.update(cx, |view, cx| {
                view.exported(outcome.map(|count| (count, name)), cx);
            });
        })
        .detach();
    }
}

/// Writes the rows of `query` to `path` in the format of its extension.
fn export_to_file(
    source: &phpr_db::DataSource,
    store: &Arc<dyn phpr_db::PasswordStore>,
    query: &TableQuery,
    path: &std::path::Path,
) -> Result<u64, String> {
    let password = if source.kind.is_server() {
        store.load(&source.id).map_err(|err| err.to_string())?
    } else {
        None
    };
    let file = std::fs::File::create(path)
        .map_err(|err| format!("cannot create {}: {err}", path.display()))?;
    let mut out = BufWriter::new(file);
    let format = phpr_db::Format::of_file_name(&path.to_string_lossy());
    let count = phpr_db::export(source, password.as_ref(), query, format, &mut out)
        .map_err(|err| err.to_string())?;
    std::io::Write::flush(&mut out).map_err(|err| err.to_string())?;
    Ok(count)
}
