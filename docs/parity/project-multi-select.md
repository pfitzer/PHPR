# Multiple selection in the Project view

Reference: PhpStorm's Project tool window (default keymap), ticket #409.

## Selecting

| Input | PhpStorm | PHPR |
|---|---|---|
| `Ctrl+Click` | Adds the row to the selection or takes it out | Same |
| `Shift+Click` | Selects the rows from the anchor (the last row clicked without `Shift`) | Same; with `Ctrl` the range is added to what is selected |
| `Shift+Up` / `Shift+Down` | Extends or shrinks the selection from the anchor | Same |
| `Ctrl+A` | Selects the rows in the folder of the lead | Same |
| Plain click or arrow | One row again | Same; a plain click on a row of a multiple selection keeps the selection while the button is down (to drag it) and narrows it to that row when the button comes up |
| Look | All selected rows are highlighted, the lead has the caret | All selected rows use the selection colors (the tree has the focus) or the inactive selection color |

## Acting on the selection

- `Delete`: one question for all (`Delete N items and everything inside them?`) with the list of
  paths. The items are deleted one after the other; a failure does not stop the rest, and the
  dialog then lists what failed. Open tabs of deleted files close without being written.
- `Ctrl+X`, `Ctrl+C`: the whole selection goes on the clipboard (as a file list on Windows, so that
  Explorer can paste it). `Ctrl+V` pastes it into the selected folder, or the folder of the
  selected file; a name that is taken asks for another one, and a file that fails does not stop
  the others (the failures are shown together at the end).
- `Ctrl+Shift+C` and `Copy Path/Reference...`: one line for every item.
- Drag and drop: dragging a selected row takes the whole selection; the ghost says `N items`. A drop
  on a folder moves everything that is not in that folder already.
- Items inside another selected folder are handled once, with the folder.
- The context menu of a selection leaves out what needs one item: `Refactor | Rename...`, `New`,
  `Find in Files...`, `Replace in Files...`, `Git | Show History`, `Open In`.

## Differences

- Dropping several items, and `F6` with several items, do not open a `Move` dialog: a drop moves
  into the folder under the mouse at once (as a paste of a cut would), and `F6` says that `Move...`
  works on one item. A single item keeps its dialog.
- `Rename...` (`Shift+F6`) and `New` act on the lead row only.
- The selection is dropped when rows disappear (a folder is collapsed); PhpStorm keeps hidden nodes
  selected in some cases.
