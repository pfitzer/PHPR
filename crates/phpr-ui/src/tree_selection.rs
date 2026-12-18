//! The multiple selection of the Project view, as plain functions over the visible rows: ranges
//! (`Shift`), siblings (`Ctrl+A`) and the items an action takes (nothing twice that lies in a
//! selected folder).

use std::collections::HashSet;
use std::path::PathBuf;

use phpr_project::Row;

/// The paths of the rows from `from` to `to` (both included, in either order). Empty if one of
/// them is not among the rows.
pub(crate) fn range(rows: &[Row], from: &std::path::Path, to: &std::path::Path) -> Vec<PathBuf> {
    let position = |path: &std::path::Path| rows.iter().position(|row| row.path == path);
    let (Some(a), Some(b)) = (position(from), position(to)) else {
        return Vec::new();
    };
    let (first, last) = (a.min(b), a.max(b));
    rows[first..=last]
        .iter()
        .map(|row| row.path.clone())
        .collect()
}

/// The paths of the rows that lie in the same folder as `lead`: what `Ctrl+A` selects first.
pub(crate) fn siblings(rows: &[Row], lead: &std::path::Path) -> Vec<PathBuf> {
    let Some(parent) = lead.parent() else {
        return vec![lead.to_owned()];
    };
    rows.iter()
        .filter(|row| row.path.parent() == Some(parent))
        .map(|row| row.path.clone())
        .collect()
}

/// What an action takes of a selection, in the order of the rows: a file or folder that lies in
/// another selected folder is left out, as it is handled with that folder.
pub(crate) fn top_most(rows: &[Row], marked: &HashSet<PathBuf>) -> Vec<PathBuf> {
    rows.iter()
        .map(|row| &row.path)
        .filter(|path| marked.contains(*path))
        .filter(|path| {
            !path
                .ancestors()
                .skip(1)
                .any(|ancestor| marked.contains(ancestor))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use phpr_project::EntryKind;

    use super::*;

    fn rows(paths: &[&str]) -> Vec<Row> {
        paths
            .iter()
            .map(|path| Row {
                path: PathBuf::from(path),
                name: (*path).to_owned(),
                depth: path.matches('/').count().saturating_sub(1),
                kind: EntryKind::File,
                expanded: false,
                ignored: false,
                error: None,
                size: 0,
                modified: None,
            })
            .collect()
    }

    fn set(paths: &[&str]) -> HashSet<PathBuf> {
        paths.iter().map(PathBuf::from).collect()
    }

    fn names(paths: Vec<PathBuf>) -> Vec<String> {
        paths
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_range_runs_between_two_rows_in_either_direction() {
        let rows = rows(&["/p/a", "/p/b", "/p/c", "/p/d"]);
        let down = range(&rows, "/p/b".as_ref(), "/p/d".as_ref());
        assert_eq!(names(down), ["/p/b", "/p/c", "/p/d"]);
        let up = range(&rows, "/p/c".as_ref(), "/p/a".as_ref());
        assert_eq!(names(up), ["/p/a", "/p/b", "/p/c"]);
        assert_eq!(
            names(range(&rows, "/p/b".as_ref(), "/p/b".as_ref())),
            ["/p/b"]
        );
        assert!(range(&rows, "/p/b".as_ref(), "/q/x".as_ref()).is_empty());
    }

    #[test]
    fn siblings_share_the_folder_of_the_lead() {
        let rows = rows(&[
            "/p/src",
            "/p/src/a.php",
            "/p/src/b.php",
            "/p/tests",
            "/p/README",
        ]);
        assert_eq!(
            names(siblings(&rows, "/p/src/b.php".as_ref())),
            ["/p/src/a.php", "/p/src/b.php"]
        );
        assert_eq!(
            names(siblings(&rows, "/p/tests".as_ref())),
            ["/p/src", "/p/tests", "/p/README"]
        );
    }

    #[test]
    fn what_lies_in_a_selected_folder_is_left_out() {
        let rows = rows(&[
            "/p/src",
            "/p/src/a.php",
            "/p/src/deep",
            "/p/src/deep/x.php",
            "/p/b",
        ]);
        let marked = set(&["/p/src", "/p/src/a.php", "/p/src/deep/x.php", "/p/b"]);
        assert_eq!(names(top_most(&rows, &marked)), ["/p/src", "/p/b"]);
        // Without the folder its files stay, in the order of the rows.
        let marked = set(&["/p/src/deep/x.php", "/p/src/a.php"]);
        assert_eq!(
            names(top_most(&rows, &marked)),
            ["/p/src/a.php", "/p/src/deep/x.php"]
        );
    }

    #[test]
    fn a_path_that_is_not_shown_is_not_taken() {
        let rows = rows(&["/p/a"]);
        assert!(top_most(&rows, &set(&["/p/hidden"])).is_empty());
    }
}
