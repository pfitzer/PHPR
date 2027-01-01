# Text fields in dialogs

Reference: the standard Swing/IntelliJ single-line text field (to be re-checked against a running
PhpStorm, see #439).

| Input | Behavior |
|---|---|
| Click | Focuses the field and puts the caret at the char boundary nearest to the pointer |
| Double click | Selects the word under the pointer (a run of punctuation or spaces if there is no word) |
| Triple click | Selects the whole text |
| Drag | Selects from the press position to the pointer |
| `Shift+Click` | Extends the selection from the caret to the pointer |

Implementation: `TextField::probe` records the x of each char boundary while the field is drawn,
`TextField::index_at` maps the pointer to a char, `press`/`drag_to` change caret and selection. The
probe measures the text as drawn, so a password field (dots) works too.

Done: Data Source, Clone Repository, Rename/Move/Copy, Stash, Composer, New Worktree and the text
fields of Settings (via `text_field::pointer`). Open: the fields that only split the text at the caret
(`split()`: Find, Evaluate, Create, Remote path, Tool, branch menu, table and log filters, ...).
