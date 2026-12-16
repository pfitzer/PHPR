# Search Everywhere and Find Action

Reference: PhpStorm's default keymap for the shortcuts (`SearchEverywhere` double Shift,
`GotoAction` Ctrl+Shift+A, also `Navigate | Search Everywhere`); the behavior follows general
knowledge of the IntelliJ Platform and was **not compared side by side**.

| Input | Behavior |
|-------|----------|
| Shift twice | Opens on the tab `All`. A mouse click in between does not count. |
| Ctrl+Shift+A | Opens on the tab `Actions` (Find Action). |
| Ctrl+N / Ctrl+Alt+Shift+N | Open on the tab `Classes` / `Symbols` ([go-to-class.md](go-to-class.md)). |
| Tab / Shift+Tab, click | Next / previous tab: All, Classes, Files, Symbols, Actions. |
| Up, Down, Page Up/Down, Enter, Escape | As in Go to File. |

- Files: the project's files, matched like Go to File, recently shown ones ranked higher;
  `name:line:column` jumps there. Before typing, the recent files.
- Actions: those that can run where the focus is, with menu group and shortcut.
- `All` ranks files and actions together by how well they match; before typing it shows the
  recent files.

Results come from providers (`search_everywhere.rs`); classes, symbols and text can be added as
further ones. `All` also lists classes and symbols, ranked with the files and actions.

## Known deviations

- No tab for Text yet.
- Only actions that PHPR implements and that are available are listed; PhpStorm also shows
  disabled ones.
- No preview, no "include non-project items", no history of queries.
- Pressing Shift twice again while the popup is open does nothing.
