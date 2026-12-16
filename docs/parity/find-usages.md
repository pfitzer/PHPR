# Find Usages

Reference: PhpStorm 2026.3 (keymap and action ids of the default keymap; the behavior below is
what is known, not yet compared in the running PhpStorm).

## Where it lives

- Action `FindUsages`, shortcut `Alt+F7` (`docs/parity/keymap.md`).
- Related actions, not there yet: `ShowUsages` (`Ctrl+Alt+F7`, popup), `HighlightUsagesInFile`
  (`Ctrl+Shift+F7`), `FindUsagesInFile`.

## PHPR

- `Alt+F7` asks the language server for `textDocument/references` at the caret (without the
  declaration) and lists the usages in the `Find` tool window, grouped by file, one entry per
  line with the name marked. `Enter` or a double click opens the place (the same view as
  Find in Files).
- The request runs on the language server thread; pending edits are sent first. The lines are
  read from disk off the UI thread, so a line shows the saved text of a file that has unsaved
  changes.
- Without a name at the caret the status bar says so; without a server for the file type it
  says that the intelligence is not available.
- Status line: `N usages of "Name" in M files`, or `No usages of "Name" found`.

## Not there yet

Tracked in #343 / follow-up tickets: the `Show Usages` popup, `Highlight Usages in File`, grouping
by kind and the usage preview, `Find Usages` on a declaration from the mouse.
