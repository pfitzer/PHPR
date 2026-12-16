# Go to Class and Go to Symbol

Reference: PhpStorm's default keymap (`GotoClass` `Ctrl+N`, `GotoSymbol` `Ctrl+Alt+Shift+N`, both in
`Navigate`) and the tabs `Classes` and `Symbols` of Search Everywhere. The behavior follows general
knowledge of the IntelliJ Platform and was **not compared side by side**. Implementation:
`crates/phpr-lsp/src/symbols.rs` (the request and its answer), `crates/phpr-ui/src/search_everywhere.rs`
(the provider) and `window/search_everywhere.rs`, ticket #344.

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Opening | `Ctrl+N` / `Ctrl+Alt+Shift+N` | same; the popup of Search Everywhere on the tab `Classes` / `Symbols` |
| Classes | Classes, interfaces, traits, enums | the same kinds |
| Symbols | Also functions, methods, constants, fields | classes, functions, methods, properties and constants |
| Row | Icon, name, container, file | kind letter (C, I, E, T, f, m, p, c), name with the matched characters, then the namespace or class and the file relative to the project |
| Matching | Camel humps, `*` | as Go to File (characters in order, word starts score higher); `*` is ignored, `Namespace\Name` narrows by container |
| Opening a result | Caret at the declaration | the file opens at the line and column of the declaration |
| Tab `All` | Classes, files, symbols, actions | the symbols (classes ranked first), files and actions |

## How it works

`workspace/symbol` of the language server, asked off the UI thread while typing. The bundled backend
(`phpantom_lsp` 1.1.0) reports names fully qualified (`App\Shop::place`) and finds names that contain
the query (checked 2026-12-16), so the name is split into container and name here, and for a query that
no name contains (camel humps such as `SO`) all names with its first letter are asked for and matched
by PHPR. A newer query makes the handle drop the older one, even while it is waiting for the server
(`ServerHandle::workspace_symbols`); the window also drops answers of older queries.
Vendor classes are found as far as the backend indexes them.

## Known deviations

- The kind is a colored letter, not PhpStorm's icon.
- The ordering of equal matches is by name; PhpStorm also weighs recent use.
- A query that no name contains and that starts with a very common letter can be slow in big
  projects, because the backend then returns many names.
- No "include non-project items" option.
