//! Search in the open file: the matches the editor highlights, moving between them and
//! replacing them. The fields are in [`crate::search_bar`].

use std::ops::Range;
use std::path::Path;

use gpui_kit::gpui::Context;
use phpr_editor::{Buffer, Selection, Selections};
use phpr_project::{CompiledQuery, SearchQuery};

use super::EditorView;

/// The most matches that are highlighted and counted.
pub(crate) const MAX_MATCHES: usize = 10_000;

/// The active search of an editor.
pub(crate) struct SearchState {
    query: CompiledQuery,
    /// Only matches inside are found (`In Selection`).
    scope: Option<Range<usize>>,
    /// The matches in char offsets, in order.
    matches: Vec<Range<usize>>,
}

/// What the search bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SearchStatus {
    /// The number of the selected match, from 1; `None` if no match is selected.
    pub(crate) current: Option<usize>,
    pub(crate) total: usize,
}

/// Every match with its replacement, in char offsets, limited to `scope`.
fn find(
    buffer: &Buffer,
    query: &CompiledQuery,
    replacement: &str,
    scope: Option<&Range<usize>>,
) -> Vec<(Range<usize>, String)> {
    query
        .replacements(&buffer.text(), replacement)
        .into_iter()
        .map(|(bytes, text)| {
            let range = buffer.byte_to_char(bytes.start)..buffer.byte_to_char(bytes.end);
            (range, text)
        })
        .filter(|(range, _)| scope.is_none_or(|s| s.start <= range.start && range.end <= s.end))
        .collect()
}

/// The match to go to from the offset `from`, wrapping around: the first one that starts there
/// or later, or the last one that ends there or earlier.
fn step(matches: &[Range<usize>], from: usize, forward: bool) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(if forward {
        matches.iter().position(|m| m.start >= from).unwrap_or(0)
    } else {
        matches
            .iter()
            .rposition(|m| m.end <= from)
            .unwrap_or(matches.len() - 1)
    })
}

impl EditorView {
    /// Searches for `query`, or ends the search. `scope` limits the matches. Returns an error
    /// text for an invalid pattern.
    pub(crate) fn set_search(
        &mut self,
        query: Option<&SearchQuery>,
        scope: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        cx.notify();
        let Some(query) = query.filter(|q| !q.text.is_empty()) else {
            self.search = None;
            return None;
        };
        match query.compile(Path::new(".")) {
            Ok(query) => {
                self.search = Some(SearchState {
                    query,
                    scope,
                    matches: Vec::new(),
                });
                self.refresh_search();
                None
            }
            Err(err) => {
                self.search = None;
                Some(err.to_string())
            }
        }
    }

    /// Finds the matches again after the text changed.
    pub(super) fn refresh_search(&mut self) {
        let Some(search) = &mut self.search else {
            return;
        };
        let buffer = self.document.buffer();
        let end = buffer.len_chars();
        if let Some(scope) = &mut search.scope {
            *scope = scope.start.min(end)..scope.end.min(end);
        }
        search.matches = find(buffer, &search.query, "", search.scope.as_ref())
            .into_iter()
            .map(|(range, _)| range)
            .take(MAX_MATCHES)
            .collect();
    }

    /// The matches that overlap the char range of a line.
    pub(crate) fn matches_in(&self, line: &Range<usize>) -> &[Range<usize>] {
        let Some(search) = &self.search else {
            return &[];
        };
        let from = search.matches.partition_point(|m| m.end <= line.start);
        let to = search.matches.partition_point(|m| m.start <= line.end);
        &search.matches[from..to.max(from)]
    }

    pub(crate) fn search_status(&self) -> Option<SearchStatus> {
        let search = self.search.as_ref()?;
        let selection = self.document.selections().primary().range();
        Some(SearchStatus {
            current: search
                .matches
                .iter()
                .position(|m| *m == selection)
                .map(|index| index + 1),
            total: search.matches.len(),
        })
    }

    /// Selects the next or previous match. With `from` the search starts there instead of at the
    /// selection (while the text is being typed).
    pub(crate) fn search_step(
        &mut self,
        forward: bool,
        from: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(search) = &self.search else {
            return;
        };
        let selection = self.document.selections().primary();
        let from = from.unwrap_or(if forward {
            selection.end()
        } else {
            selection.start()
        });
        let Some(index) = step(&search.matches, from, forward) else {
            return;
        };
        let found = search.matches[index].clone();
        self.document
            .set_selections(Selections::single(Selection::new(found.start, found.end)));
        self.activity(cx);
    }

    /// Replaces the selected match and goes to the next one. Without a selected match only goes
    /// to the next one.
    pub(crate) fn replace_current(&mut self, replacement: &str, cx: &mut Context<Self>) {
        let Some(search) = &self.search else {
            return;
        };
        let selection = self.document.selections().primary().range();
        let found = find(
            self.document.buffer(),
            &search.query,
            replacement,
            search.scope.as_ref(),
        )
        .into_iter()
        .find(|(range, _)| *range == selection);
        if let Some((range, text)) = found.filter(|_| !self.read_only) {
            let removed = range.len();
            let added = text.chars().count();
            let result = self.document.replace_ranges(vec![(range, text)]);
            if let Some(scope) = self.search.as_mut().and_then(|s| s.scope.as_mut()) {
                scope.end = (scope.end + added).saturating_sub(removed);
            }
            self.edited(result, cx);
        }
        self.search_step(true, None, cx);
    }

    /// Replaces every match as one undo step.
    pub(crate) fn replace_all_matches(&mut self, replacement: &str, cx: &mut Context<Self>) {
        let Some(search) = &self.search else {
            return;
        };
        if self.read_only {
            return;
        }
        let edits = find(
            self.document.buffer(),
            &search.query,
            replacement,
            search.scope.as_ref(),
        );
        if edits.is_empty() {
            return;
        }
        let removed: usize = edits.iter().map(|(range, _)| range.len()).sum();
        let added: usize = edits.iter().map(|(_, text)| text.chars().count()).sum();
        let result = self.document.replace_ranges(edits);
        if let Some(scope) = self.search.as_mut().and_then(|s| s.scope.as_mut()) {
            scope.end = (scope.end + added).saturating_sub(removed);
        }
        self.edited(result, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(text: &str, regex: bool) -> CompiledQuery {
        let query = SearchQuery {
            text: text.to_owned(),
            regex,
            ..SearchQuery::default()
        };
        query.compile(Path::new(".")).expect("valid")
    }

    #[test]
    fn finds_matches_in_chars_and_in_a_scope() {
        let buffer = Buffer::from_text("ä Ab ab\r\nab");
        let ranges = |scope: Option<Range<usize>>| {
            find(&buffer, &query("ab", false), "", scope.as_ref())
                .into_iter()
                .map(|(range, _)| range)
                .collect::<Vec<_>>()
        };
        assert_eq!(ranges(None), [2..4, 5..7, 9..11]);
        assert_eq!(ranges(Some(3..9)), vec![5..7]);
    }

    #[test]
    fn expands_groups_in_the_replacement() {
        let buffer = Buffer::from_text("$ab");
        let found = find(&buffer, &query(r"\$(\w+)", true), "$1()", None);
        assert_eq!(found, [(0..3, "ab()".to_owned())]);
    }

    #[test]
    fn steps_through_the_matches_and_wraps() {
        let matches = [2..4, 8..10];
        assert_eq!(step(&matches, 0, true), Some(0));
        assert_eq!(step(&matches, 4, true), Some(1));
        assert_eq!(step(&matches, 10, true), Some(0));
        assert_eq!(step(&matches, 8, false), Some(0));
        assert_eq!(step(&matches, 2, false), Some(1));
        assert_eq!(step(&[], 0, true), None);
    }
}
