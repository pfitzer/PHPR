//! The filters of the `Log` tab: the text, the user, the dates and the paths above the list, and
//! the branch or tag chosen in the tree at its left. Which field has the keyboard is kept here as
//! well.

use phpr_vcs::LogFilter;

use crate::text_field::TextField;

/// Where typing goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    /// `Text or hash`.
    Search,
    /// `User`.
    User,
    /// The first day of `Date`.
    Since,
    /// The last day of `Date`.
    Until,
    /// `Paths`.
    Paths,
    /// `Branch or tag` of the tree.
    Branch,
}

/// The fields in the order `Tab` goes through them.
const ORDER: [Field; 6] = [
    Field::Search,
    Field::User,
    Field::Since,
    Field::Until,
    Field::Paths,
    Field::Branch,
];

/// What the list is limited to by the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Revision {
    /// `HEAD (Current Branch)`.
    Head,
    /// A local branch.
    Branch(String),
    /// A branch of a remote (`origin/main`).
    Remote(String),
    /// A tag.
    Tag(String),
}

impl Revision {
    /// The name git knows it by.
    pub(crate) fn git_name(&self) -> String {
        match self {
            Revision::Head => "HEAD".to_owned(),
            Revision::Branch(name) => format!("refs/heads/{name}"),
            Revision::Remote(name) => format!("refs/remotes/{name}"),
            Revision::Tag(name) => format!("refs/tags/{name}"),
        }
    }
}

/// The paths of the field: separated by commas, without empty ones.
pub(crate) fn split_paths(text: &str) -> Vec<String> {
    text.split(',')
        .map(|path| path.trim().trim_matches('"').trim())
        .filter(|path| !path.is_empty())
        .map(|path| path.replace('\\', "/"))
        .collect()
}

/// All filters and which field has the keyboard.
pub(crate) struct Filters {
    pub(crate) search: TextField,
    pub(crate) user: TextField,
    pub(crate) since: TextField,
    pub(crate) until: TextField,
    pub(crate) paths: TextField,
    /// The search of the tree; it narrows the tree, not the list.
    pub(crate) branch: TextField,
    /// `.*`: the text and the user are regular expressions.
    pub(crate) regex: bool,
    /// `Cc`: the case counts.
    pub(crate) case_sensitive: bool,
    /// The branch or tag chosen in the tree.
    pub(crate) revision: Option<Revision>,
    pub(crate) focused: Field,
}

impl Filters {
    pub(crate) fn new() -> Filters {
        Filters {
            search: TextField::new(),
            user: TextField::new(),
            since: TextField::new(),
            until: TextField::new(),
            paths: TextField::new(),
            branch: TextField::new(),
            regex: false,
            case_sensitive: false,
            revision: None,
            focused: Field::Search,
        }
    }

    /// What goes to git.
    pub(crate) fn log_filter(&self) -> LogFilter {
        LogFilter {
            text: self.search.text(),
            regex: self.regex,
            case_sensitive: self.case_sensitive,
            revisions: self.revision.iter().map(Revision::git_name).collect(),
            user: self.user.text(),
            since: self.since.text(),
            until: self.until.text(),
            paths: split_paths(&self.paths.text()),
        }
    }

    pub(crate) fn field(&self, field: Field) -> &TextField {
        match field {
            Field::Search => &self.search,
            Field::User => &self.user,
            Field::Since => &self.since,
            Field::Until => &self.until,
            Field::Paths => &self.paths,
            Field::Branch => &self.branch,
        }
    }

    pub(crate) fn field_mut(&mut self, field: Field) -> &mut TextField {
        match field {
            Field::Search => &mut self.search,
            Field::User => &mut self.user,
            Field::Since => &mut self.since,
            Field::Until => &mut self.until,
            Field::Paths => &mut self.paths,
            Field::Branch => &mut self.branch,
        }
    }

    /// `Tab` and `Shift+Tab`.
    pub(crate) fn focus_next(&mut self, backwards: bool) {
        let at = ORDER.iter().position(|&f| f == self.focused).unwrap_or(0);
        let next = if backwards {
            at + ORDER.len() - 1
        } else {
            at + 1
        };
        self.focused = ORDER[next % ORDER.len()];
    }

    /// Whether anything narrows the list.
    pub(crate) fn narrows(&self) -> bool {
        !self.log_filter().is_empty()
    }

    /// Empties the field that has the keyboard (the chosen branch with the tree's search, or the
    /// branch if the search is empty). Returns whether the list has to be read again.
    pub(crate) fn clear_focused(&mut self) -> bool {
        match self.focused {
            Field::Branch if self.branch.text().is_empty() => self.revision.take().is_some(),
            field => {
                let had = !self.field(field).text().is_empty();
                *self.field_mut(field) = TextField::new();
                had && field != Field::Branch
            }
        }
    }

    /// Empties everything; whether the list has to be read again.
    pub(crate) fn clear_all(&mut self) -> bool {
        let narrowed = self.narrows();
        let focused = self.focused;
        *self = Filters::new();
        self.focused = focused;
        narrowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paths_are_split_at_commas_and_written_with_slashes() {
        assert_eq!(
            split_paths(r#" src\a.php, "docs" ,, "#),
            ["src/a.php", "docs"]
        );
        assert!(split_paths("  ").is_empty());
    }

    #[test]
    fn the_filters_become_the_filter_of_git() {
        let mut filters = Filters::new();
        assert!(!filters.narrows());
        assert_eq!(filters.log_filter(), LogFilter::default());
        filters.search = TextField::with_text("fix");
        filters.user = TextField::with_text("ann");
        filters.since = TextField::with_text("2026-01-01");
        filters.paths = TextField::with_text("src, docs");
        filters.regex = true;
        filters.revision = Some(Revision::Branch("topic/x".to_owned()));
        let filter = filters.log_filter();
        assert_eq!(filter.text, "fix");
        assert!(filter.regex && !filter.case_sensitive);
        assert_eq!(filter.revisions, ["refs/heads/topic/x"]);
        assert_eq!(filter.paths, ["src", "docs"]);
        assert!(filters.narrows());
        // The search of the tree does not narrow the list.
        let mut tree_only = Filters::new();
        tree_only.branch = TextField::with_text("main");
        assert!(!tree_only.narrows());
    }

    #[test]
    fn the_revisions_are_named_as_git_knows_them() {
        assert_eq!(Revision::Head.git_name(), "HEAD");
        assert_eq!(
            Revision::Remote("origin/main".to_owned()).git_name(),
            "refs/remotes/origin/main"
        );
        assert_eq!(Revision::Tag("v1".to_owned()).git_name(), "refs/tags/v1");
    }

    #[test]
    fn tab_goes_through_the_fields_and_wraps() {
        let mut filters = Filters::new();
        let mut seen = vec![filters.focused];
        for _ in 0..6 {
            filters.focus_next(false);
            seen.push(filters.focused);
        }
        assert_eq!(seen[0], Field::Search);
        assert_eq!(seen[1], Field::User);
        assert_eq!(seen[5], Field::Branch);
        assert_eq!(seen[6], Field::Search, "wraps");
        filters.focus_next(true);
        assert_eq!(filters.focused, Field::Branch);
    }

    #[test]
    fn escape_empties_the_field_then_the_chosen_branch() {
        let mut filters = Filters::new();
        filters.user = TextField::with_text("ann");
        filters.focused = Field::User;
        assert!(filters.clear_focused(), "the list changes");
        assert!(!filters.clear_focused(), "nothing left");
        filters.revision = Some(Revision::Head);
        filters.branch = TextField::with_text("ma");
        filters.focused = Field::Branch;
        // The tree's search goes first, and does not change the list.
        assert!(!filters.clear_focused());
        assert!(filters.revision.is_some());
        assert!(filters.clear_focused());
        assert!(filters.revision.is_none());
        filters.search = TextField::with_text("x");
        assert!(filters.clear_all());
        assert!(!filters.clear_all());
    }
}
