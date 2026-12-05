# Code folding

Reference: PhpStorm's default keymap for the shortcuts; the behavior follows general knowledge of
the IntelliJ Platform and was **not compared side by side**.

| Input | Action id | Behavior |
|-------|-----------|----------|
| Ctrl+- / Ctrl+NumPad- | `CollapseRegion` | Folds the innermost region around the caret. |
| Ctrl+= / Ctrl+NumPad+ | `ExpandRegion` | Unfolds the region of the caret line. |
| Ctrl+Shift+- | `CollapseAllRegions` | |
| Ctrl+Shift+= | `ExpandAllRegions` | |
| Click on the gutter mark | | Toggles the region of the line. |

PHP files only: bracket blocks of classes, functions, statements, `switch`, `match` and arrays,
multi-line comments and consecutive `use` imports. The first line stays, followed by `...`; the
closing bracket stays visible. The caret skips folded lines; jumping, searching or undoing into
one opens it. Folded regions are remembered per file (`folds` in the settings).

## Known deviations

- PhpStorm shows `{...}` on one line; PHPR keeps the closing bracket on its own line.
- The gutter marks are `+` and `-` and always visible.
- The `...` cannot be clicked.
- Only the gutter mark and the actions above: no folding of a selection, levels or recursion.
- Remembered regions are saved when folding changes, so later edits above them can shift them.
