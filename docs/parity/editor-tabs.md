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

## Known deviations

- No tab context menu; pinning is in `Window | Editor Tabs`.
- No preview tab for a single click in the Project view, no tab limit.
- No overflow drop-down, only scrolling.
- The switcher lists only open files, no tool windows and no recently closed files.
- No `Reopen Closed Tab`, no split editors.
- The ticket asked to ask before closing a modified tab; PHPR follows PhpStorm and saves instead.

## Tests

- `crates/phpr-ui/src/tabs.rs`: closing, pinning, moving, neighbors, recent order, close actions and
  random operations keeping the invariants.
- Manual (Windows, Light theme): `Ctrl+Tab`, `Alt+Left`, the switcher with `Ctrl` held, dragging a
  tab. Not checked by hand: pinning, overflow scrolling, closing from the switcher.
