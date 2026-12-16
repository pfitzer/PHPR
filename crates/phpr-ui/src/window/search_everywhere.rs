//! Opening `Search Everywhere` and `Find Action` and carrying out what is chosen.

use std::sync::Arc;

use gpui_kit::gpui::{AppContext as _, Context, Window};
use phpr_lsp::ServerKind;

use super::MainWindow;
use crate::search_everywhere::{
    Actions, Files, Provider, SymbolSource, Symbols, Tab, Target, search,
};

/// How long a search waits for the server; the first answer of a big project waits for its index.
const SYMBOL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// The state of the open popup.
pub(super) struct Everywhere {
    pub(super) tab: Tab,
    providers: Arc<Vec<Box<dyn Provider>>>,
    /// The targets of the rows shown.
    shown: Vec<Target>,
}

impl MainWindow {
    pub(super) fn open_search_everywhere(
        &mut self,
        tab: Tab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.is_some() || self.find_dialog.is_some() {
            return;
        }
        // The actions that can run where the focus is now, before the popup takes it.
        let actions = Actions(
            self.shortcuts
                .available_actions(self.active_editor().is_some()),
        );
        let files = Files {
            index: self.file_index.clone(),
            recent: self.recent_files.clone(),
            root: self.project_view.read(cx).project_root(),
        };
        let root = self.project_view.read(cx).project_root();
        let source = self.symbol_source();
        let symbols = |classes_only| Symbols {
            source: source.clone(),
            root: root.clone(),
            classes_only,
        };
        self.everywhere = Some(Everywhere {
            tab,
            providers: Arc::new(vec![
                Box::new(symbols(true)),
                Box::new(files),
                Box::new(symbols(false)),
                Box::new(actions),
            ]),
            shown: Vec::new(),
        });
        self.show_popup("Search Everywhere", window, cx);
    }

    /// Where the popup gets the symbols of the project: the PHP server, asked on the background
    /// thread of the search. A newer query makes the server drop the older one.
    fn symbol_source(&self) -> Option<SymbolSource> {
        let requester = self.intelligence.symbol_requester(ServerKind::Php)?;
        Some(Arc::new(move |query| {
            requester
                .request(query)
                .recv_timeout(SYMBOL_TIMEOUT)
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default()
        }))
    }

    /// Searches on a background thread and shows what matches.
    pub(super) fn refresh_search_everywhere(&mut self, cx: &mut Context<Self>) {
        let (Some(popup), Some(state)) = (self.popup.clone(), &self.everywhere) else {
            return;
        };
        let (tab, providers) = (state.tab, Arc::clone(&state.providers));
        let query = popup.read(cx).query();
        self.search_seq += 1;
        let seq = self.search_seq;
        popup.update(cx, |popup, cx| {
            popup.set_tabs(Tab::ALL.map(Tab::title).to_vec(), tab as usize, cx);
        });
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move { search(&providers, tab, &query) })
                .await;
            this.update(cx, |this, cx| {
                if this.search_seq != seq {
                    return;
                }
                let (Some(popup), Some(state)) = (this.popup.clone(), &mut this.everywhere) else {
                    return;
                };
                state.shown = found.iter().map(|f| f.target.clone()).collect();
                let items = found.into_iter().map(|f| f.item).collect();
                popup.update(cx, |popup, cx| {
                    popup.set_status(Some("Nothing found".to_owned()), cx);
                    popup.set_items(items, cx);
                });
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn select_search_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if let (Some(state), Some(&tab)) = (&mut self.everywhere, Tab::ALL.get(index)) {
            state.tab = tab;
            self.refresh_search_everywhere(cx);
        }
    }

    pub(super) fn confirm_search_everywhere(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self
            .everywhere
            .as_ref()
            .and_then(|state| state.shown.get(index).cloned());
        let Some(target) = target else {
            return;
        };
        // Close first: an action runs with the focus back where it was.
        self.close_popup(window, cx);
        match target {
            Target::File(path, line, column) => {
                self.pending_goto = line.map(|line| (path.clone(), line, column));
                self.open_file(&path, window, cx);
            }
            Target::Action(action) => self.perform(&action, window, cx),
        }
    }
}
