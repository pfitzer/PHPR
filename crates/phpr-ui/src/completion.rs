//! Basic code completion: which part of the line is being completed, which suggestions match it
//! and what the list of the popup holds. The editor view owns the state and applies the choice.

use phpr_lsp::CompletionItem;

/// Rows the popup shows at once.
pub(crate) const VISIBLE_ROWS: usize = 11;

/// Whether a char belongs to the word that is completed.
pub(crate) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || !c.is_ascii()
}

/// The char column where the word that ends at `column` starts; a `$` in front belongs to it.
pub(crate) fn word_start(line: &str, column: usize) -> usize {
    let chars: Vec<char> = line.chars().take(column).collect();
    let mut start = chars.len();
    while start > 0 && chars.get(start - 1).copied().is_some_and(is_word_char) {
        start -= 1;
    }
    if start > 0 && chars.get(start - 1) == Some(&'$') {
        start -= 1;
    }
    start
}

/// Whether `typed` can still be the beginning of a completion.
pub(crate) fn is_prefix_text(typed: &str) -> bool {
    typed
        .chars()
        .enumerate()
        .all(|(index, c)| is_word_char(c) || (index == 0 && c == '$'))
}

/// How well `typed` matches `text`, ignoring case: 0 for a prefix, 1 for chars in order that
/// begin with the same char, `None` otherwise.
fn rank(text: &str, typed: &str) -> Option<u8> {
    let text: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let typed: Vec<char> = typed.chars().flat_map(char::to_lowercase).collect();
    if text.starts_with(&typed) {
        return Some(0);
    }
    if text.first() != typed.first() {
        return None;
    }
    let mut rest = text.iter();
    typed.iter().all(|c| rest.any(|t| t == c)).then_some(1)
}

/// Orders the members of an object (the answer after `->`) as PhpStorm lists them: the members of
/// the class that comes first stay first, then those of the next class or trait, and within one
/// class by name, whether property or method (so the members of PHPDoc `@method` and `@property`
/// stand among the others). The server puts properties before methods.
///
/// Measured in PhpStorm 2026.3 on one case (`docs/parity/php-intelligence.md`): `creator()`,
/// `owner`, then `greet()` of a trait; the rule is derived from it.
fn order_members(items: Vec<CompletionItem>) -> Vec<CompletionItem> {
    let mut origins: Vec<String> = Vec::new();
    for item in &items {
        if !origins.contains(&item.origin) {
            origins.push(item.origin.clone());
        }
    }
    let mut keyed: Vec<(usize, String, CompletionItem)> = items
        .into_iter()
        .map(|item| {
            let group = origins.iter().position(|o| *o == item.origin).unwrap_or(0);
            let name = if item.filter_text.is_empty() {
                &item.label
            } else {
                &item.filter_text
            };
            (group, name.to_lowercase(), item)
        })
        .collect();
    // Stable: equal names keep the order of the server.
    keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    keyed.into_iter().map(|(_, _, item)| item).collect()
}

/// Whether an item is a magic method (`__call`, `__get`, ...), which `->` does not offer.
fn is_magic(item: &CompletionItem) -> bool {
    item.filter_text.starts_with("__") || item.label.starts_with("__")
}

/// An open completion list.
#[derive(Debug, Clone)]
pub(crate) struct Completion {
    items: Vec<CompletionItem>,
    /// The members of an object (after `->`): magic methods only show for what starts with `_`.
    members: bool,
    /// Indexes of the matching items, best first.
    visible: Vec<usize>,
    selected: usize,
    /// The line being completed.
    pub(crate) line: usize,
    /// The char column where the replaced text starts.
    pub(crate) start: usize,
    /// The server cut the list off.
    pub(crate) incomplete: bool,
}

impl Completion {
    /// A list for the text starting at `start`, filtered by what is `typed` so far.
    pub(crate) fn new(
        items: Vec<CompletionItem>,
        incomplete: bool,
        line: usize,
        start: usize,
        typed: &str,
    ) -> Completion {
        let mut completion = Completion {
            items,
            members: false,
            visible: Vec::new(),
            selected: 0,
            line,
            start,
            incomplete,
        };
        completion.filter(typed);
        completion
    }

    /// The list holds the members of an object: ordered as PhpStorm does, without the magic
    /// methods unless the typed text starts with an underscore.
    pub(crate) fn for_members(mut self, typed: &str) -> Completion {
        self.items = order_members(std::mem::take(&mut self.items));
        self.members = true;
        self.filter(typed);
        self
    }

    /// Keeps the items matching `typed`: prefix matches first, then the looser ones, each in the
    /// order of the server. The selection goes back to the first.
    pub(crate) fn filter(&mut self, typed: &str) {
        let mut ranked: Vec<(u8, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| !(self.members && !typed.starts_with('_') && is_magic(item)))
            .filter_map(|(index, item)| Some((rank(&item.filter_text, typed)?, index)))
            .collect();
        ranked.sort_by_key(|&(rank, _)| rank);
        self.visible = ranked.into_iter().map(|(_, index)| index).collect();
        self.selected = 0;
    }

    /// The number of matching items.
    pub(crate) fn len(&self) -> usize {
        self.visible.len()
    }

    /// The chosen item.
    pub(crate) fn selected_item(&self) -> Option<&CompletionItem> {
        self.visible
            .get(self.selected)
            .and_then(|&index| self.items.get(index))
    }

    /// Selects the item at a row of [`Self::rows`].
    pub(crate) fn select(&mut self, index: usize) {
        if index < self.visible.len() {
            self.selected = index;
        }
    }

    /// Moves the selection by one, wrapping around as PhpStorm does.
    pub(crate) fn step(&mut self, down: bool) {
        let len = self.visible.len();
        if len > 0 {
            self.selected = (self.selected + if down { 1 } else { len - 1 }) % len;
        }
    }

    /// Moves the selection by a page, stopping at the ends.
    pub(crate) fn page(&mut self, down: bool) {
        let last = self.visible.len().saturating_sub(1);
        self.selected = if down {
            (self.selected + VISIBLE_ROWS).min(last)
        } else {
            self.selected.saturating_sub(VISIBLE_ROWS)
        };
    }

    /// The rows on screen: `(row index, item, selected)`.
    pub(crate) fn rows(&self) -> impl Iterator<Item = (usize, &CompletionItem, bool)> {
        let first = self.selected.saturating_sub(VISIBLE_ROWS - 1);
        self.visible
            .iter()
            .enumerate()
            .skip(first)
            .take(VISIBLE_ROWS)
            .filter_map(|(row, &index)| Some((row, self.items.get(index)?, row == self.selected)))
    }
}

/// The letter that marks the kind of an item (LSP `CompletionItemKind`).
pub(crate) fn kind_letter(kind: u32) -> &'static str {
    match kind {
        2 | 4 => "m",
        3 => "f",
        5 | 10 => "p",
        6 => "v",
        7 => "C",
        8 => "I",
        9 => "N",
        13 | 20 => "E",
        14 => "k",
        21 => "c",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> CompletionItem {
        CompletionItem {
            label: name.to_owned(),
            type_text: String::new(),
            origin: String::new(),
            kind: 0,
            filter_text: name.to_owned(),
            start: None,
            insert: name.to_owned(),
            caret: name.chars().count(),
            additional: Vec::new(),
        }
    }

    fn labels(completion: &Completion) -> Vec<String> {
        completion
            .rows()
            .map(|(_, item, _)| item.label.clone())
            .collect()
    }

    #[test]
    fn finds_the_start_of_the_word() {
        assert_eq!(word_start("new Pass", 8), 4);
        assert_eq!(word_start("$va", 3), 0);
        assert_eq!(word_start("$a->na", 6), 4);
        assert_eq!(word_start("$a->", 4), 4);
        assert_eq!(word_start("größe", 5), 0);
        assert!(is_prefix_text("$va"));
        assert!(is_prefix_text(""));
        assert!(!is_prefix_text("a b"));
        assert!(!is_prefix_text("a$"));
    }

    #[test]
    fn filters_prefixes_before_looser_matches() {
        let items = vec![item("str_replace"), item("sprintf"), item("StrictMode")];
        let mut completion = Completion::new(items, false, 0, 0, "str");
        assert_eq!(labels(&completion), ["str_replace", "StrictMode"]);
        completion.filter("spf");
        assert_eq!(labels(&completion), ["sprintf"]);
        completion.filter("x");
        assert_eq!(completion.len(), 0);
        assert!(completion.selected_item().is_none());
    }

    /// An item as `phpantom_lsp` answers after `$model->`.
    fn member(label: &str, filter: &str, kind: u32, origin: &str) -> CompletionItem {
        CompletionItem {
            kind,
            origin: origin.to_owned(),
            filter_text: filter.to_owned(),
            ..item(label)
        }
    }

    /// The answer of the server for the `Model` of the fixture: properties first, then methods,
    /// the magic ones last.
    fn model_members() -> Vec<CompletionItem> {
        vec![
            member("owner", "owner", 10, "Model"),
            member("creator()", "creator", 2, "Model"),
            member("greet()", "greet", 2, "Greets"),
            member("__call($name, $arguments)", "__call", 2, "Model"),
            member("__get($name)", "__get", 2, "Model"),
        ]
    }

    #[test]
    fn members_are_listed_as_phpstorm_does() {
        let completion = Completion::new(model_members(), false, 0, 0, "").for_members("");
        // PhpStorm 2026.3: `creator()`, `owner`, `greet()`; no magic methods.
        assert_eq!(labels(&completion), ["creator()", "owner", "greet()"]);
    }

    #[test]
    fn magic_methods_show_for_an_underscore() {
        let completion = Completion::new(model_members(), false, 0, 0, "_").for_members("_");
        assert_eq!(
            labels(&completion),
            ["__call($name, $arguments)", "__get($name)"]
        );
        // Narrowing keeps working on the same list.
        let mut completion = Completion::new(model_members(), false, 0, 0, "").for_members("");
        completion.filter("gr");
        assert_eq!(labels(&completion), ["greet()"]);
        completion.filter("__g");
        assert_eq!(labels(&completion), ["__get($name)"]);
    }

    #[test]
    fn other_lists_keep_the_order_of_the_server() {
        let completion = Completion::new(model_members(), false, 0, 0, "");
        assert_eq!(labels(&completion).len(), 5);
        assert_eq!(labels(&completion)[0], "owner");
    }

    #[test]
    fn members_of_one_class_are_ordered_by_name_ignoring_case_and_kind() {
        let items = vec![
            member("zeta()", "zeta", 2, "A"),
            member("Beta", "Beta", 10, "A"),
            member("alpha()", "alpha", 2, "A"),
            member("parentOne()", "parentOne", 2, "Base"),
            member("aa()", "aa", 2, "Base"),
        ];
        let completion = Completion::new(items, false, 0, 0, "").for_members("");
        assert_eq!(
            labels(&completion),
            ["alpha()", "Beta", "zeta()", "aa()", "parentOne()"]
        );
    }

    #[test]
    fn selection_wraps_and_the_window_follows() {
        let items = (0..20).map(|n| item(&format!("a{n:02}"))).collect();
        let mut completion = Completion::new(items, false, 0, 0, "");
        completion.step(false);
        assert_eq!(
            completion.selected_item().map(|i| i.label.as_str()),
            Some("a19")
        );
        assert_eq!(labels(&completion).first().map(String::as_str), Some("a09"));
        completion.step(true);
        assert_eq!(
            completion.selected_item().map(|i| i.label.as_str()),
            Some("a00")
        );
        completion.page(true);
        assert_eq!(
            completion.selected_item().map(|i| i.label.as_str()),
            Some("a11")
        );
    }
}
