//! The diagram of a schema or a table in the main window: reading the structure off the UI thread,
//! showing the view in place of the editor area and the export as SVG.

use std::sync::Arc;

use gpui_kit::gpui::{AppContext as _, Context, Window};

use super::{MainWindow, ToolWindows};
use crate::diagram_view::{DiagramEvent, DiagramView};

impl MainWindow {
    /// `Diagrams | Show Diagram`: the tables of a schema, or one table and the tables it is linked
    /// with, as boxes and lines.
    pub(super) fn show_diagram(
        &mut self,
        source_id: &str,
        schema: &str,
        focus: Option<String>,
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
        let schema = schema.to_owned();
        let title = match &focus {
            Some(table) => format!("{} \u{203a} {schema} \u{203a} {table}", source.name),
            None => format!("{} \u{203a} {schema}", source.name),
        };
        let store = Arc::clone(&self.passwords);
        self.show_message("Reading the structure\u{2026}".to_owned(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let wanted = schema.clone();
            let outcome = cx
                .background_spawn(async move {
                    let password = if source.kind.is_server() {
                        store.load(&source.id).map_err(|err| err.to_string())?
                    } else {
                        None
                    };
                    let snapshot = phpr_db::schema_snapshot(&source, password.as_ref(), &wanted)
                        .map_err(|err| err.to_string())?;
                    Ok::<_, String>(phpr_db::diagram_layout(&snapshot, focus.as_deref()))
                })
                .await;
            this.update_in(cx, |this, window, cx| match outcome {
                Ok(diagram) if diagram.boxes.is_empty() => {
                    this.show_message("There is nothing to draw".to_owned(), cx);
                }
                Ok(diagram) => this.open_diagram(title, diagram, window, cx),
                Err(message) => this.show_message(message, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Shows a laid out diagram in place of the editor area.
    pub(super) fn open_diagram(
        &mut self,
        title: String,
        diagram: phpr_db::Diagram,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.release_table(cx) {
            return;
        }
        let theme = self.theme.clone();
        let view = cx.new(|cx| DiagramView::new(theme, title, diagram, cx));
        cx.subscribe_in(&view, window, |this, view, event, window, cx| match event {
            DiagramEvent::Close => this.close_diagram(window, cx),
            DiagramEvent::Export => this.export_diagram(view, window, cx),
        })
        .detach();
        self.diff = None;
        self.sql_console = None;
        self.diagram = Some(view);
        self.change_tool_windows(window, cx, ToolWindows::deactivate);
        cx.notify();
    }

    pub(super) fn close_diagram(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.diagram = None;
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// `Export SVG`: asks where to save and writes the image.
    fn export_diagram(
        &mut self,
        view: &gpui_kit::gpui::Entity<DiagramView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (svg, title) = {
            let view = view.read(cx);
            (
                phpr_db::diagram_svg(view.diagram(), view.title()),
                view.title().to_owned(),
            )
        };
        let directory = self
            .project_view
            .read(cx)
            .project_root()
            .unwrap_or_else(std::env::temp_dir);
        let suggested = format!(
            "{}.svg",
            title.rsplit('\u{203a}').next().map_or("diagram", str::trim)
        );
        let chosen = cx.prompt_for_new_path(&directory, Some(&suggested));
        let view = view.clone();
        cx.spawn_in(window, async move |this, cx| {
            let chosen = crate::file_dialog::chosen_new(chosen.await);
            let Ok(Some(path)) = this.update(cx, |this, cx| this.chosen_path(chosen, cx)) else {
                return;
            };
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            let outcome = cx
                .background_spawn(async move {
                    std::fs::write(&path, svg)
                        .map_err(|err| format!("cannot write {}: {err}", path.display()))
                })
                .await;
            view.update(cx, |view, cx| {
                view.say(
                    match outcome {
                        Ok(()) => format!("Saved {name}"),
                        Err(message) => format!("Export failed: {message}"),
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    /// The view of the open diagram, for the tests.
    #[cfg(test)]
    pub(super) fn diagram_view(&self) -> Option<gpui_kit::gpui::Entity<DiagramView>> {
        self.diagram.clone()
    }
}
