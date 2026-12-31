//! Keeps `docs/parity/gnome-shortcuts.md` in line with the default keymap.

use phpr_keymap::{ActionId, Keymap, Shortcut};

const DOC: &str = include_str!("../../../docs/parity/gnome-shortcuts.md");

/// The texts in backticks in a cell of a table.
fn code(cell: &str) -> Vec<&str> {
    cell.split('`').skip(1).step_by(2).collect()
}

#[test]
fn the_documented_conflicts_are_shortcuts_of_the_default_keymap() {
    let keymap = Keymap::default_keymap().expect("keymap");
    let mut rows = 0;
    for line in DOC.lines().filter(|line| line.starts_with("| `")) {
        let cells: Vec<&str> = line.split('|').collect();
        let shortcut: Shortcut = code(cells[1])[0].parse().expect("a shortcut");
        let mut documented: Vec<ActionId> = code(cells[2]).into_iter().map(ActionId::new).collect();
        let mut bound: Vec<ActionId> = keymap
            .bindings()
            .iter()
            .filter(|binding| binding.shortcut == shortcut)
            .map(|binding| binding.action.clone())
            .collect();
        documented.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        bound.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        assert_eq!(documented, bound, "{line}");
        rows += 1;
    }
    assert_eq!(rows, 15);
}
