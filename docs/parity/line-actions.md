# Line and block editing actions

Reference: PhpStorm's default keymap for the action ids and shortcuts. The behavior below follows
general knowledge of the IntelliJ Platform editor; it was **neither checked against the online
documentation nor compared side by side** with PhpStorm.

| Action id               | Shortcut             | macOS                |
|-------------------------|----------------------|----------------------|
| `EditorDuplicate`       | Ctrl+D               | Cmd+D                |
| `EditorDeleteLine`      | Ctrl+Y               | Cmd+Backspace        |
| `MoveLineUp`/`Down`     | Alt+Shift+Up/Down    | Option+Shift+Up/Down |
| `MoveStatementUp`/`Down`| Ctrl+Shift+Up/Down   | Cmd+Shift+Up/Down    |
| `EditorJoinLines`       | Ctrl+Shift+J         | Ctrl+Shift+J         |
| `EditorSplitLine`       | Ctrl+Enter           | Cmd+Enter            |
| `EditorStartNewLine`    | Shift+Enter          | Shift+Enter          |
| `CommentByLineComment`  | Ctrl+/               | Cmd+/                |
| `CommentByBlockComment` | Ctrl+Shift+/         | Cmd+Option+/         |
| `EditorToggleCase`      | Ctrl+Shift+U         | Cmd+Shift+U          |

PHPR ships the Windows/Linux keymap only so far.

## Behavior

All actions work on every caret and are one undo step. A selection that ends at the start of a
line does not include that line.

- **Duplicate:** a selection is copied behind itself and the copy is selected; a caret copies its
  line below and moves into the copy.
- **Delete Line:** removes all touched lines; the caret keeps its column on the following line.
- **Move Line:** touched lines change places with their neighbor; nothing happens at the edge.
- **Move Statement:** in PHP files the statement or member at the caret changes places with its
  neighbor in the same block, including the comment directly above it. In other files, outside of
  PHP code and in files above 512 KiB it moves lines.
- **Join Lines:** one space between the parts; none after `(`/`[`, before `)`, `]`, `,`, `;` and
  `->`. Joining two `//` comments drops the second `//`.
- **Split Line:** breaks at the caret, which stays on the first line.
- **Start New Line:** indented line below; one level deeper after `{`, `(`, `[`.
- **Line comment:** markers go to the first column without a space (PHP default code style). If
  all non-blank lines are comments they are uncommented. Without a selection the caret moves down.
- **Block comment:** removes the comment around the selection or caret, else wraps the selection;
  a plain caret gets an empty comment with the caret inside.
- **Comment style:** by file extension; HTML parts of PHP files use `<!-- -->`.
- **Toggle Case:** selection or word at the caret; to upper case, or to lower case if it already is.

## Known deviations

- Move Statement does not move a statement into or out of a block; it jumps over a neighbor block
  as a whole and stops at the edge of its own block.
- Move Statement follows the primary caret only.
- Join Lines and Split Line do not join or split string literals.
- Comment toggling in `<script>` and `<style>` parts uses HTML comments.
- Code style settings (comment at first column, added space) do not exist yet.

## To compare with PhpStorm

1. Ctrl+/ on an indented PHP line: where does `//` go, where does the caret end up?
2. Ctrl+Shift+Down on an `if` block followed by another statement, and on the last statement of a
   method.
3. Ctrl+D with a selection over several lines.
4. On a German keyboard: which keys trigger line comment in PhpStorm, and do they work in PHPR?
