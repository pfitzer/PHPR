# Find Usages

Reference: PhpStorm 2026.3 (keymap and action ids of the default keymap; the behavior below is
what is known, not yet compared in the running PhpStorm).

## Where it lives

- Action `FindUsages`, shortcut `Alt+F7` (`docs/parity/keymap.md`).
- `ShowUsages` (`Ctrl+Alt+F7`, popup) and `HighlightUsagesInFile` (`Ctrl+Shift+F7`); also in
  `Edit | Find`. `FindUsagesInFile` (`Ctrl+F7`) is not there yet.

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

- `Ctrl+Alt+F7` (`Show Usages`) asks the same question as `Find Usages` and lists the lines in a
  popup titled `Usages of Name`: the line without its leading whitespace with the name marked, and
  `File.php:12` after it. Typing narrows the list by text or file, `Up`/`Down`, `Enter` or a click
  go to the place, `Escape` closes. With no usages the status bar says so.
- `Ctrl+Shift+F7` (`Highlight Usages in File`) asks for `textDocument/documentHighlight` at the
  caret and marks the places in the editor (light green in Darcula, light blue in Light) until
  `Escape` or the next edit. PhpStorm also marks them in the error stripe and tells reads from
  writes; PHPR marks all places the same way and not in the stripe.

## Not there yet

Grouping by kind and the usage preview, `Find Usages` on a declaration from the mouse, the
`Show Usages` popup with a preview and a way to move it to the Find window, `Find Usages in File`
(`Ctrl+F7`), highlighting of the symbol under the caret while it moves.
