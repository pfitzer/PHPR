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

## Editor groups (#160)

Reference: the group `EditorTabPopupMenu` and the texts of `ActionsBundle` read from the installed
PhpStorm 2026.3 (action ids `SplitVertically`, `SplitHorizontally`, `MoveTabRight`, `MoveTabDown`,
`NextSplitter`, `PrevSplitter`); the entries seen in the maintainer's PhpStorm (`Split Right`,
`Split Down`). Not compared on screen with a running PhpStorm.

- The tab menu has `Split Right`, `Split and Move Right`, `Split Down` and `Split and Move Down`
  after `Copy Path/Reference...`, as PhpStorm orders them. The same entries are in `Window | Editor
  Tabs`. They act on the tab the menu was opened for.
- `Split Right`/`Split Down` open the file of the tab in a new group to the right of or below the
  group. The new group is active. Splits nest (a group can be split again, in either direction); the
  groups share the space equally, with a 1 px divider.
- `Split and Move ...` moves the tab itself to the new group, and is greyed out when the group has
  only that tab.
- Each group has its own tab bar and tabs (pinning, preview, closing, scrolling, drag to reorder
  within the group). The search bar, the status bar and the window title follow the active group.
  A click in a group makes it active; `Go to Next Splitter` and `Go to Previous Splitter` step
  through the groups (wrapping around).
- Closing the last tab of a group removes the group and gives its space to the neighbor. The last
  group stays and shows the empty hint.
- Opening a file that is open in another group shows it there instead of opening a second tab.
- **One file in two groups:** each view has its own caret, scroll position and folds. A change made
  in one is applied to the other at once (the same edit; the carets of the other view keep their
  place in the text; folds, bookmark and breakpoint marks in the gutter of the other view were not
  checked); the
  view that was edited is the one that saves. The language server sees one document. The other view
  is not marked as unsaved, so the dot shows on the tab that was edited. Undo is per view: undoing
  in the second view undoes what the first one typed too, as a change of the text, which the first
  one follows. PhpStorm shares one document and one undo history.

- `Unsplit` (`Unsplit` in the tab menu and `Window | Editor Tabs`, #325): the group that has the focus
  goes and gives its space to the group next to it. Its tabs are appended there (pinned ones stay
  pinned), except files that are open there already, which are not opened twice; the tab that was
  shown stays shown. `Unsplit All` does this for all groups: one group, the tabs of the first
  group first, the shown tab unchanged. `Change Splitter Orientation` turns the split the group
  that has the focus is part of: side by side becomes one above the other, and back. All three are
  greyed out in the tab menu with one group.

Not there yet: `Stretch Editor to ...` (needs the sizes of #326), `Move to Opposite Group`, `Open in
Opposite Group`, dragging tabs between groups or to the edge of the editor area, resizing groups
with the divider, and a shared undo history.

## Restoring the tabs and groups (#324)

PhpStorm reopens the files and splitters of a project as they were when it was closed; the entries
below are what PHPR does, not compared with a running PhpStorm.

- The open files of every group, their order, which are pinned, the active tab of each group, the
  group that had the focus, the arrangement of the groups (side by side or one above the other,
  also nested), and the caret and the scroll position of each tab are kept per project in the
  settings file (`editors`, keyed like `git.projects`). They are written when a tab is opened,
  closed, activated or pinned, or the focus goes to another group (at most every few seconds), and
  when PHPR ends.
- They are restored when the project is opened (also at start, with the last project): the files
  are read off the UI thread, then the groups and tabs are made. A file that is gone is skipped, a
  group whose files are all gone is dropped. Nothing is restored if a tab is open already (a file
  named on the command line).
- `File | Close Project` keeps the state: the tabs close, and opening the project brings them
  back. Opening another project closes the tabs of the first one the same way.
- Tabs of the preview kind come back as regular tabs. A tab without a file is not saved.
- Closing the tabs of a project closes those of **all** groups (before, `Close Project` closed
  those of the active group only).
- The sizes of the groups are not saved (they are all equal); folds were saved before.

## Known deviations

- The tab menu lacks `Open Tab in
  New Window`, `Configure Editor Tabs...`, `Override File Type`, `Run`/`Debug`, `Local History`,
  `Git` and plugin entries.
- `Copy Path/Reference...` is a submenu here; PhpStorm opens a chooser with more entries (`Path
  with Line Number`, `Path from Source Root`, URLs). `Bookmarks` has only `Show Bookmarks...`.
- The menu has not been compared on screen with a running PhpStorm.
- No tab limit.
- No overflow drop-down, only scrolling.
- The switcher lists only open files, no tool windows and no recently closed files.
- No `Reopen Closed Tab`.
- The ticket asked to ask before closing a modified tab; PHPR follows PhpStorm and saves instead.

## Tests

- `crates/phpr-ui/src/tabs.rs`: closing, pinning, moving, neighbors, recent order, close actions
  (also around another tab than the active one) and random operations keeping the invariants.
- `crates/phpr-ui/src/window/ui_tests.rs`: the entries and their enabled state, `Close`/`Close
  Other Tabs`/`Close All Tabs` on the tab under the mouse, pin and unpin, `Close Unmodified Tabs`,
  and the three copy actions.
- Manual (Windows, Light theme): `Ctrl+Tab`, `Alt+Left`, the switcher with `Ctrl` held, dragging a
  tab. Not checked by hand: pinning, overflow scrolling, closing from the switcher.
