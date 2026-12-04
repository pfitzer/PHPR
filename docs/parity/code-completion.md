# Basic code completion

Ticket: #68. Backend: the language server (ADR 0002).

## PhpStorm reference

- Menu: `Code | Code Completion | Basic`; action id `CodeCompletion`; shortcut `Ctrl+Space`
  (also on macOS).
- The popup opens by itself while typing by default; `Ctrl+Space` opens it by hand.
- A single suggestion is inserted right away (*Settings | Editor | General | Code Completion*,
  "Automatically insert single suggestions").
- `Enter` inserts the suggestion; `Tab` inserts it and replaces the rest of the word behind the
  caret.

Sources: <https://www.jetbrains.com/help/phpstorm/auto-completing-code.html>,
<https://www.jetbrains.com/help/phpstorm/2016.1/insert-delete-and-navigation-keys.html> (the
current pages do not spell out `Tab`; this is the older description). Not compared side by side
with a running PhpStorm.

## Behavior in PHPR

- `Ctrl+Space` asks the server; the popup opens under the start of the completed word and does not
  take the focus, so typing goes on in the editor.
- Typing narrows the list (ignoring case): prefix matches first, then names containing the typed
  chars in order and starting with the same one. The server's order is kept within both groups. A
  list the server cut off is asked for again while typing.
- `Up`/`Down` (wrapping), `PageUp`/`PageDown`, `Enter`, `Tab`, a click, `Esc`. Moving the caret,
  clicking into the text or leaving the word closes the list.
- Each row: a kind letter, the name, the namespace or class, and the type.
- Inserting is one undo step. Snippets of the server become plain text with the caret at the first
  placeholder (inside the parentheses of a method with parameters). Additional edits of the server
  (a `use` import) are applied with it.
- "No suggestions" appears in the status bar if there is nothing to offer.
- A Ctrl shortcut (without Alt) that PHPR uses no longer types a character as well.

## Imports

- The server sends the `use` import for most classes, with an alias if the name is taken.
- It omits it when the class is in a **sub-namespace of the file's namespace** (observed with
  `phpantom_lsp` 1.1.0; #81 corrects the wider claim made in #68). PHPR adds it then: sorted among
  the `use` lines, or below the `namespace`. If another import already has the name, the fully
  qualified name is inserted instead.

## Known deviations

- No popup while typing; only `Ctrl+Space`.
- Imports: no setting for it, no choice between `use` and a fully qualified name, and the import is
  placed alphabetically without regard to PhpStorm's sorting settings.
- No documentation preview next to the list.
- Letters instead of icons; no emphasis of the matched characters.
- No camel-hump ranking like PhpStorm's; no second `Ctrl+Space` for more results.
- Multiple carets: only the primary one is completed.

## Tests

- `crates/phpr-lsp/src/completion.rs`: reading answers, order, edits, imports, snippets.
- `crates/phpr-ui/src/completion.rs`: start of the word, filtering, selection.
- `crates/phpr-ui/src/auto_import.rs`: placement, duplicates, same namespace, trait uses, clashes.
- ADR 0002 class-name benchmark against the bundled server (Symfony, 60 queries): 59 in the
  top 20.
- Manual (Windows, Light theme): `Ctrl+Space` after `$h->`, narrowing by typing, accepting with
  `Enter` and `Tab`. Not checked by hand: clicking a row, `Esc`, an import being added.
