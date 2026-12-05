# Multiple carets and column selection

Reference: the default keymap (`keymaps/$default.xml`) of the locally installed PhpStorm, read for
the shortcuts and action ids. The behavior follows general knowledge of the IntelliJ Platform
editor and was **not compared side by side**.

| Input | Action id | Behavior |
|-------|-----------|----------|
| Alt+Shift+Click | `EditorAddOrRemoveCaret` | Adds a caret, or removes the one clicked (never the last). |
| Alt+drag, middle button drag | `EditorCreateRectangularSelectionOnMouseDrag` | Column selection. |
| Ctrl+Alt+Shift+drag | `EditorAddRectangularSelectionOnMouseDrag` | A further column selection. |
| Alt+Shift+middle click | `EditorCreateRectangularSelection` | Column selection from the caret to the click. |
| Alt+Shift+Insert | `EditorToggleColumnMode` | Column mode: dragging with the left button selects a rectangle. |
| Alt+J | `SelectNextOccurrence` | Selects the word, then one more occurrence per press. |
| Alt+Shift+J | `UnselectPreviousOccurrence` | Drops the occurrence added last. |
| Ctrl+Alt+Shift+J | `SelectAllOccurrences` | Selects all occurrences. |
| Alt+Shift+G | `EditorAddCaretPerSelectedLine` | A caret at the end of every selected line. |
| Escape | `EditorEscape` | One caret; a second press drops the selection. |

- Virtual space is off: lines shorter than a column selection get a caret at their end.
- Occurrences are matched exactly (case-sensitive). A search that started from a word at a caret
  matches whole words only.
- Typing, deleting, moving, line actions and the clipboard act on all carets. Copying without a
  selection takes the lines of all carets. Pasting text with as many lines as there are carets
  gives each caret one line.

## Known deviations

- No cloning of carets with the keyboard (press Ctrl twice and hold, then arrows).
- Column mode only changes mouse dragging, not Shift+arrows, and is not shown in the status bar.
- Code completion is not offered with several carets.
- No case-insensitive occurrence search.
