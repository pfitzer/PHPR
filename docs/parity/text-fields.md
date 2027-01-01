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

Done: Data Source dialog. Open: the other dialog fields that draw a `TextField` (#439).
