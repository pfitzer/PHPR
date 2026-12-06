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

Regions per language (ticket #211; the first line stays, the closing line stays visible):

- JavaScript, TypeScript, TSX: blocks, classes, objects, arrays, `switch`, enums, interfaces,
  object types, named imports, JSX elements, multi-line comments, consecutive imports.
- CSS: rule and at-rule blocks, multi-line comments.
- HTML: elements (also `<script>` and `<style>`, whose code folds by its own language) and
  comments; a start tag whose attributes span lines stays visible as a whole.
- YAML: mapping pairs, sequence items and block scalars (`|`, `>`).
- PHP: bracket blocks of classes, functions, statements, `switch`, `match` and arrays,
multi-line comments and consecutive `use` imports. The first line stays, followed by `...`; the
closing bracket stays visible. The caret skips folded lines; jumping, searching or undoing into
one opens it. Folded regions are remembered per file (`folds` in the settings).

Syntax errors on the error stripe come from the same parse for these languages. A file larger
than the highlighting limit has no folds and no errors. Unverified against PhpStorm: which YAML
and HTML nodes it folds exactly, and whether it reports errors for HTML and YAML as strictly.

## Known deviations

- PhpStorm shows `{...}` on one line; PHPR keeps the closing bracket on its own line.
- The gutter marks are `+` and `-` and always visible.
- The `...` cannot be clicked.
- Only the gutter mark and the actions above: no folding of a selection, levels or recursion.
- Remembered regions are saved when folding changes, so later edits above them can shift them.
