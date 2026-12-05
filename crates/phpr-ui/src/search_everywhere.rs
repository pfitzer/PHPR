//! `Search Everywhere`: providers of results, their tabs and the ranking across them. Symbols and
//! text search plug in as further providers. See `docs/parity/search-everywhere.md`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use phpr_keymap::ActionId;
use phpr_project::{FileIndex, Pattern};

use crate::popup_list::PopupItem;

/// The most results of one provider and of the list.
const LIMIT: usize = 100;

/// The tabs, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    All,
    Files,
    Actions,
}

impl Tab {
    pub(crate) const ALL: [Tab; 3] = [Tab::All, Tab::Files, Tab::Actions];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Tab::All => "All",
            Tab::Files => "Files",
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
            Tab::All => !empty || p.tab() == Tab::Files,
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
