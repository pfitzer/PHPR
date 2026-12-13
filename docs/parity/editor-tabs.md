# Editor tabs

Ticket: #37.

## PhpStorm reference

- `Window | Editor Tabs`: Select Next/Previous Tab (`Alt+Right` / `Alt+Left`), Pin Tab, Close Tab
  (`Ctrl+F4`), Close Other/All/Unpinned Tabs, Close Tabs to the Left/Right.
- Switcher: `Ctrl+Tab` (`Ctrl+Shift+Tab` backwards); it stays open while `Ctrl` is held, releasing
  it opens the selection, `Backspace` closes the selected file.
- Pinned tabs survive "Close Other Tabs".
- *Settings | Editor | General | Editor Tabs*: tab limit (default 10), which tab is activated
  after closing one, scrolling/squeezing/multiple rows.
- PhpStorm saves automatically; closing a modified tab does not ask.

Sources: <https://www.jetbrains.com/help/phpstorm/using-code-editor.html>,
<https://www.jetbrains.com/help/phpstorm/settings-editor-tabs.html>. "The left tab is activated
after closing" is taken from knowledge of IntelliJ's defaults; the pages do not state it. Not
compared side by side with a running PhpStorm.

## Behavior in PHPR

- Opening a file adds a tab at the end and activates it; an open file is activated.
- The close button shows on the selected tab and on hover; middle click closes. A dot marks unsaved
  changes. Closing saves (no question); a file that also changed on disk keeps its tab.
- Closing the active tab activates its left neighbor.
- Pinned tabs are on the left and show a dot instead of the close button; clicking it unpins. The
  close actions except "Close All Tabs" leave them open.
- Tabs can be dragged to another position, within their group (pinned or not).
- Tabs that do not fit scroll sideways; the active tab is scrolled into view.
- Switcher: lists the open files, most recently used first, starting on the previous one; `Up`,
  `Down`, `Enter`, `Esc`, click, `Backspace`/`Delete`.

## Preview tab (#159)

- A file opened by a single click in the Project view (with `Open Files with Single Click` and
  `Enable Preview Tab`, see `project-view.md`) opens as the **preview tab**: its title is in
  italics. Another file opened that way **takes its place** (same position), so single clicks
  through the tree do not fill the tab bar.
- It becomes a regular tab when the file is **edited**, when the tab is **double clicked**, when
  the file is opened for good (double click or `Enter` in the tree, or any other way of opening
  it), when it is **pinned**, or with `Keep Tab Open` in the menu of the tab.
- There is at most one preview tab. A file that is open already is activated and keeps its kind.

## Tab context menu (#157)

Right click on a tab. Group `EditorTabPopupMenu` and the texts of `ActionsBundle` read from the
installed PhpStorm 2026.3; the entries seen in the maintainer's PhpStorm are the ones below. The
actions work on the tab under the mouse, not on the active one, and a right click does not
activate the tab.

| Entry | Action ID | Notes |
|---|---|---|
| Close | `CloseContent` | `Ctrl+F4`; closes the tab under the mouse |
| Close Other Tabs | `CloseAllEditorsButActive` | greyed out with one tab; pinned tabs stay |
| Close All Tabs | `CloseAllEditors` | also pinned ones |
| Close Unmodified Tabs | `CloseAllUnmodifiedEditors` | greyed out if all tabs are modified; pinned tabs stay |
| Copy Path/Reference... > Absolute Path | `CopyAbsolutePath` | |
| Copy Path/Reference... > File Name | `CopyFileName` | |
| Copy Path/Reference... > Path from Content Root | `CopyContentRootPath` | `/` separators; project root as content root |
| Copy Path/Reference... > Path in WSL | `PHPR.CopyWslPath` | only for a file in a WSL distribution (#156) |
| Pin Tab / Unpin Tab | `PinActiveEditorTab` | |
| Keep Tab Open | `KeepTabOpen` | greyed out unless the tab is the preview tab |
| Bookmarks > Show Bookmarks... | `ShowBookmarks` | |
| Open In > Explorer, Terminal | `RevealIn`, `Terminal.OpenInTerminal` | the terminal opens in the file's folder |
| Rename File... | `RenameFile` | the dialog of the Project view (see `project-view.md`, #155) |

## Known deviations

- The tab menu lacks `Split Right/Down` (no splits), `Open Tab in
  New Window`, `Configure Editor Tabs...`, `Override File Type`, `Run`/`Debug`, `Local History`,
  `Git` and plugin entries.
- `Copy Path/Reference...` is a submenu here; PhpStorm opens a chooser with more entries (`Path
  with Line Number`, `Path from Source Root`, URLs). `Bookmarks` has only `Show Bookmarks...`.
- The menu has not been compared on screen with a running PhpStorm.
- No tab limit.
- No overflow drop-down, only scrolling.
- The switcher lists only open files, no tool windows and no recently closed files.
- No `Reopen Closed Tab`, no split editors.
- The ticket asked to ask before closing a modified tab; PHPR follows PhpStorm and saves instead.

## Tests

- `crates/phpr-ui/src/tabs.rs`: closing, pinning, moving, neighbors, recent order, close actions
  (also around another tab than the active one) and random operations keeping the invariants.
- `crates/phpr-ui/src/window/ui_tests.rs`: the entries and their enabled state, `Close`/`Close
  Other Tabs`/`Close All Tabs` on the tab under the mouse, pin and unpin, `Close Unmodified Tabs`,
  and the three copy actions.
- Manual (Windows, Light theme): `Ctrl+Tab`, `Alt+Left`, the switcher with `Ctrl` held, dragging a
  tab. Not checked by hand: pinning, overflow scrolling, closing from the switcher.
