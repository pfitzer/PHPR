//! `Search Everywhere`: providers of results, their tabs and the ranking across them. Text search
//! plugs in as a further provider. See `docs/parity/search-everywhere.md`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use phpr_keymap::ActionId;
use phpr_lsp::{SymbolKind, WorkspaceSymbol};
use phpr_project::{FileIndex, Pattern};

use crate::popup_list::PopupItem;

/// The most results of one provider and of the list.
const LIMIT: usize = 100;

/// The tabs, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    All,
    Classes,
    Files,
    Symbols,
    Actions,
}

impl Tab {
    /// In the order of the discriminants: a tab is found by `tab as usize`.
    pub(crate) const ALL: [Tab; 5] = [
        Tab::All,
        Tab::Classes,
        Tab::Files,
        Tab::Symbols,
        Tab::Actions,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Tab::All => "All",
            Tab::Classes => "Classes",
            Tab::Files => "Files",
            Tab::Symbols => "Symbols",
            Tab::Actions => "Actions",
        }
    }
}

/// What choosing a result does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// Open a file, at a 1-based line and column if given.
    File(PathBuf, Option<usize>, Option<usize>),
    Action(ActionId),
}

/// One result.
#[derive(Debug, Clone)]
pub(crate) struct Found {
    /// Higher is better; comparable between providers.
    pub(crate) score: i32,
    pub(crate) item: PopupItem,
    pub(crate) target: Target,
}

/// A source of results.
pub(crate) trait Provider: Send + Sync {
    /// The tab that shows only this provider.
    fn tab(&self) -> Tab;

    /// Whether the results also show on the tab `All`.
    fn in_all(&self) -> bool {
        true
    }

    /// The best results for `query`, best first. An empty query gives what to show before
    /// anything is typed.
    fn search(&self, query: &str, limit: usize) -> Vec<Found>;
}

/// The results of a tab: those of its provider, or the best of all of them. Before anything is
/// typed, `All` only shows recent files.
pub(crate) fn search(providers: &[Box<dyn Provider>], tab: Tab, query: &str) -> Vec<Found> {
    let empty = Pattern::parse(query).is_empty();
    let mut found: Vec<Found> = providers
        .iter()
        .filter(|p| match tab {
            Tab::All => p.in_all() && (!empty || p.tab() == Tab::Files),
            tab => p.tab() == tab,
        })
        .flat_map(|p| p.search(query, LIMIT))
        .collect();
    if !empty {
        // Stable: among equal scores the order of the providers stays.
        found.sort_by_key(|f| std::cmp::Reverse(f.score));
    }
    found.truncate(LIMIT);
    found
}

/// The files of the project.
pub(crate) struct Files {
    pub(crate) index: Option<Arc<FileIndex>>,
    /// Most recent first.
    pub(crate) recent: Vec<PathBuf>,
    pub(crate) root: Option<PathBuf>,
}

impl Files {
    fn directory(&self, path: &Path) -> String {
        self.root
            .as_deref()
            .and_then(|root| path.parent()?.strip_prefix(root).ok())
            .map(|dir| dir.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default()
    }

    fn boost(&self, path: &Path) -> i32 {
        self.recent
            .iter()
            .position(|recent| recent == path)
            .map_or(0, |at| 60 - 5 * i32::try_from(at.min(10)).unwrap_or(10))
    }
}

impl Provider for Files {
    fn tab(&self) -> Tab {
        Tab::Files
    }

    fn search(&self, query: &str, limit: usize) -> Vec<Found> {
        let pattern = Pattern::parse(query);
        let found = |path: &Path, name: String, directory: String, highlights, score| Found {
            score,
            item: PopupItem {
                title: name,
                detail: directory,
                highlights,
                badge: None,
            },
            target: Target::File(path.to_owned(), pattern.line, pattern.column),
        };
        if pattern.is_empty() {
            return self
                .recent
                .iter()
                .take(limit)
                .map(|path| {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    found(path, name, self.directory(path), Vec::new(), 0)
                })
                .collect();
        }
        let Some(index) = &self.index else {
            return Vec::new();
        };
        index
            .search(query, limit, |path| self.boost(path))
            .into_iter()
            .map(|hit| {
                let score = hit.matched.score + self.boost(&hit.file.path);
                found(
                    &hit.file.path,
                    hit.file.name,
                    hit.file.directory,
                    hit.matched.positions,
                    score,
                )
            })
            .collect()
    }
}

/// Asks the language server for the symbols that contain a text in their name; blocks until the
/// answer is there, so it runs on a background thread only. Empty if there is no answer.
pub(crate) type SymbolSource = Arc<dyn Fn(String) -> Vec<WorkspaceSymbol> + Send + Sync>;

/// The classes (`Go to Class`) or all symbols (`Go to Symbol`) of the project, from the language
/// server.
pub(crate) struct Symbols {
    pub(crate) source: Option<SymbolSource>,
    pub(crate) root: Option<PathBuf>,
    /// Only classes, interfaces, traits and enums; the provider of the tab `Classes`.
    pub(crate) classes_only: bool,
}

/// What a class gains over other symbols of the same match.
const CLASS_BONUS: i32 = 8;

impl Symbols {
    fn badge(kind: SymbolKind) -> (char, u32) {
        match kind {
            SymbolKind::Class => ('C', 0x40B6E0),
            SymbolKind::Interface => ('I', 0x62B543),
            SymbolKind::Enum => ('E', 0xE7A748),
            SymbolKind::Trait => ('T', 0xB67FD3),
            SymbolKind::Function => ('f', 0x9876AA),
            SymbolKind::Method => ('m', 0xF0A732),
            SymbolKind::Property => ('p', 0x6C9EF8),
            SymbolKind::Constant => ('c', 0xCC7832),
            SymbolKind::Namespace => ('N', 0x808080),
            SymbolKind::Other => ('?', 0x808080),
        }
    }

    /// The symbols that the query can mean. The server finds names that contain a text; a query
    /// of camel humps (`SO` for `ShopOrder`) is no such text, so if nothing contains it, all
    /// names with its first letter are asked for and matched here.
    fn candidates(&self, source: &SymbolSource, pattern: &Pattern) -> Vec<WorkspaceSymbol> {
        let name = pattern.name_text();
        let mut symbols = if name.is_empty() {
            Vec::new()
        } else {
            source(name.clone())
        };
        if symbols.is_empty() && name.chars().count() > 1 {
            symbols = source(name.chars().take(1).collect());
        }
        symbols
    }
}

impl Provider for Symbols {
    fn tab(&self) -> Tab {
        if self.classes_only {
            Tab::Classes
        } else {
            Tab::Symbols
        }
    }

    /// The tab `All` shows the classes among the symbols, so only one of the two asks.
    fn in_all(&self) -> bool {
        !self.classes_only
    }

    fn search(&self, query: &str, limit: usize) -> Vec<Found> {
        // `*` stands for any text, which the matching of the name covers anyway.
        let pattern = Pattern::parse(&query.replace('*', ""));
        let Some(source) = &self.source else {
            return Vec::new();
        };
        if pattern.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<Found> = self
            .candidates(source, &pattern)
            .into_iter()
            .filter(|symbol| !self.classes_only || symbol.kind.is_class_like())
            .filter_map(|symbol| {
                let container = symbol.container.replace('\\', "/");
                let matched = pattern.matches(&container, &symbol.name)?;
                let class_bonus = if symbol.kind.is_class_like() {
                    CLASS_BONUS
                } else {
                    0
                };
                let file = match &self.root {
                    Some(root) => symbol.path.strip_prefix(root).unwrap_or(&symbol.path),
                    None => &symbol.path,
                };
                let file = file.to_string_lossy().replace('\\', "/");
                let detail = if symbol.container.is_empty() {
                    file
                } else {
                    format!("{}  {file}", symbol.container)
                };
                Some(Found {
                    score: matched.score + class_bonus,
                    item: PopupItem {
                        title: symbol.name.clone(),
                        detail,
                        highlights: matched.positions,
                        badge: Some(Self::badge(symbol.kind)),
                    },
                    // The server counts from zero; the column is in UTF-16 units, which equals
                    // the characters of a declaration line in practice.
                    target: Target::File(
                        symbol.path,
                        Some(symbol.line as usize + 1),
                        Some(symbol.character as usize + 1),
                    ),
                })
            })
            .collect();
        found.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.item.title.cmp(&b.item.title))
                .then_with(|| a.item.detail.cmp(&b.item.detail))
        });
        found.truncate(limit);
        found
    }
}

/// An action as it can be found.
#[derive(Debug, Clone)]
pub(crate) struct ActionEntry {
    pub(crate) id: ActionId,
    pub(crate) text: String,
    pub(crate) group: String,
    pub(crate) shortcut: Option<String>,
}

/// The actions that can run now (`Find Action`).
pub(crate) struct Actions(pub(crate) Vec<ActionEntry>);

impl Provider for Actions {
    fn tab(&self) -> Tab {
        Tab::Actions
    }

    fn search(&self, query: &str, limit: usize) -> Vec<Found> {
        let pattern = Pattern::parse(query);
        let mut found: Vec<Found> = self
            .0
            .iter()
            .filter_map(|action| {
                let matched = if pattern.is_empty() {
                    None
                } else {
                    Some(pattern.matches("", &action.text)?)
                };
                let (score, highlights) =
                    matched.map_or((0, Vec::new()), |m| (m.score, m.positions));
                let detail = match &action.shortcut {
                    Some(shortcut) => format!("{}  {shortcut}", action.group),
                    None => action.group.clone(),
                };
                Some(Found {
                    score,
                    item: PopupItem {
                        title: action.text.clone(),
                        detail,
                        highlights,
                        badge: None,
                    },
                    target: Target::Action(action.id.clone()),
                })
            })
            .collect();
        found.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.item.title.cmp(&b.item.title))
        });
        found.truncate(limit);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions(names: &[&str]) -> Box<dyn Provider> {
        Box::new(Actions(
            names
                .iter()
                .map(|name| ActionEntry {
                    id: ActionId::new(name),
                    text: (*name).to_owned(),
                    group: "Edit".to_owned(),
                    shortcut: None,
                })
                .collect(),
        ))
    }

    fn files(recent: &[&str]) -> Box<dyn Provider> {
        Box::new(Files {
            index: None,
            recent: recent.iter().map(PathBuf::from).collect(),
            root: None,
        })
    }

    fn titles(found: &[Found]) -> Vec<&str> {
        found.iter().map(|f| f.item.title.as_str()).collect()
    }

    #[test]
    fn before_typing_all_shows_recent_files_and_actions_are_sorted() {
        let providers = [files(&["b.php", "a.php"]), actions(&["Undo", "Copy"])];
        assert_eq!(
            titles(&search(&providers, Tab::All, "")),
            ["b.php", "a.php"]
        );
        assert_eq!(
            titles(&search(&providers, Tab::Actions, "")),
            ["Copy", "Undo"]
        );
    }

    fn symbol(name: &str, kind: SymbolKind, container: &str) -> WorkspaceSymbol {
        WorkspaceSymbol {
            name: name.to_owned(),
            kind,
            container: container.to_owned(),
            path: PathBuf::from("/p/src/A.php"),
            line: 4,
            character: 6,
        }
    }

    /// A server that returns the symbols whose name contains the query (as the backend does) and
    /// remembers what it was asked.
    fn server(symbols: Vec<WorkspaceSymbol>) -> (SymbolSource, Arc<std::sync::Mutex<Vec<String>>>) {
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = Arc::clone(&asked);
        let source: SymbolSource = Arc::new(move |query: String| {
            if let Ok(mut asked) = log.lock() {
                asked.push(query.clone());
            }
            symbols
                .iter()
                .filter(|s| s.name.to_lowercase().contains(&query.to_lowercase()))
                .cloned()
                .collect()
        });
        (source, asked)
    }

    fn symbols(source: SymbolSource, classes_only: bool) -> Symbols {
        Symbols {
            source: Some(source),
            root: Some(PathBuf::from("/p")),
            classes_only,
        }
    }

    fn project() -> Vec<WorkspaceSymbol> {
        vec![
            symbol("placeOrder", SymbolKind::Method, "App\\ShopOrder"),
            symbol("ShopOrder", SymbolKind::Class, "App"),
            symbol("MAX_ITEMS", SymbolKind::Constant, "App\\ShopOrder"),
            symbol("Orderable", SymbolKind::Interface, "App\\Contracts"),
        ]
    }

    #[test]
    fn classes_lists_only_class_like_symbols_best_match_first() {
        let (source, _) = server(project());
        let found = symbols(source, true).search("order", 10);
        assert_eq!(titles(&found), ["Orderable", "ShopOrder"]);
        assert_eq!(found[0].item.badge, Some(('I', 0x62B543)));
    }

    #[test]
    fn symbols_lists_methods_constants_and_classes_and_opens_at_the_declaration() {
        let (source, _) = server(project());
        let found = symbols(source, false).search("order", 10);
        assert_eq!(titles(&found), ["Orderable", "ShopOrder", "placeOrder"]);
        let found = symbols(server(project()).0, false).search("max", 10);
        assert_eq!(titles(&found), ["MAX_ITEMS"]);
        // One-based, and relative to the project in the detail.
        assert_eq!(
            found[0].target,
            Target::File(PathBuf::from("/p/src/A.php"), Some(5), Some(7))
        );
        assert_eq!(found[0].item.detail, "App\\ShopOrder  src/A.php");
    }

    #[test]
    fn camel_humps_fall_back_to_the_first_letter() {
        let (source, asked) = server(project());
        let found = symbols(source, true).search("SO", 10);
        assert_eq!(titles(&found), ["ShopOrder"]);
        assert_eq!(*asked.lock().unwrap(), ["SO", "S"]);
    }

    #[test]
    fn a_wildcard_and_a_namespace_narrow_the_match() {
        let (source, _) = server(project());
        let provider = symbols(source, false);
        assert_eq!(titles(&provider.search("Shop*Order", 10)), ["ShopOrder"]);
        assert_eq!(
            titles(&provider.search("Contracts\\Order", 10)),
            ["Orderable"]
        );
    }

    #[test]
    fn an_empty_query_or_no_server_finds_nothing() {
        let (source, asked) = server(project());
        let provider = symbols(source, true);
        assert!(provider.search("", 10).is_empty());
        assert!(provider.search(" *", 10).is_empty());
        assert!(asked.lock().unwrap().is_empty());
        let without = Symbols {
            source: None,
            root: None,
            classes_only: true,
        };
        assert!(without.search("order", 10).is_empty());
    }

    #[test]
    fn all_asks_the_server_once_and_ranks_classes_ahead() {
        let (source, asked) = server(project());
        let providers: Vec<Box<dyn Provider>> = vec![
            Box::new(symbols(Arc::clone(&source), true)),
            Box::new(symbols(source, false)),
        ];
        let found = search(&providers, Tab::All, "order");
        assert_eq!(titles(&found), ["Orderable", "ShopOrder", "placeOrder"]);
        assert_eq!(asked.lock().unwrap().len(), 1);
        assert_eq!(
            titles(&search(&providers, Tab::Classes, "order")),
            ["Orderable", "ShopOrder"]
        );
    }

    #[test]
    fn typing_ranks_the_matches_of_the_providers() {
        let providers = [actions(&["Toggle Case", "Close All"]), actions(&["Close"])];
        assert_eq!(
            titles(&search(&providers, Tab::All, "close")),
            ["Close", "Close All"]
        );
        assert!(search(&providers, Tab::Files, "close").is_empty());
    }
}
