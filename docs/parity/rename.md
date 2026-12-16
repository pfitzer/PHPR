# Rename (PHP symbols)

Reference: PhpStorm's `Refactor | Rename...` (`RenameElement`, `Shift+F6`). The behavior follows
general knowledge of the IntelliJ Platform and was **not compared side by side**. Renaming files
and folders in the Project view is described in `files.md`. Implementation:
`crates/phpr-lsp/src/rename.rs` (the requests and the changes), `window/symbol_rename.rs`
(asking, applying), `window/rename_dialog.rs` (the dialog), ticket #346.

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Start | `Shift+F6` in the editor, `Refactor | Rename...` | the same, in a PHP file with the caret on a name |
| Can it be renamed? | The element is checked first | `textDocument/prepareRename`; if the symbol cannot be renamed, the status bar says so (with the reason of the server if it gives one) |
| Asking | Inline popup at the symbol or a dialog, the name selected | A dialog `Rename 'Foo' to:` with the old name selected; a variable or property is shown without its `$` (the server adds it back) |
| Name | Checked by the language | One word, not empty; the server refuses names it does not like and its message is shown in the dialog |
| Changes | Declaration and all usages in the project | What the server answers with: the declaration and the usages in all files, classes, functions, methods, properties, constants and variables |
| Open files | Edited in the editor | Edited in their documents as **one undo step per file** (`Ctrl+Z` in each file takes it back) |
| Other files | Edited | Written to disk off the UI thread, keeping their encoding and line endings; a file that is read-only, that has bytes that cannot be kept, or that changed while it was being written is left alone and named in the message |
| Result | | `Renamed 5 usages in 2 files` in the status bar, with `; not changed: B.php (...)` for files that were left alone |
| `Enter` / `Escape` | Applies / cancels | The same; the dialog stays open with the reason if the server refuses |

## What the bundled backend does

`phpantom_lsp` 1.1.0 reports `renameProvider` with `prepareProvider` and renames classes, methods,
properties (the declaration gets the `$`), constants and variables across the files it knows
(checked 2026-12-16 on a two-file fixture; `real_backend_renames_a_class_a_method_and_a_variable`).
It answers `null` on something that is not a symbol.

## Known deviations

- No options for comments, strings and text occurrences, no preview of the changes, no renaming of
  the file of a class when the class is renamed, no renaming of the symbol under the mouse.
- Undo is one step per open file, not one for the whole rename: PHPR's documents have their own
  history. Files that were not open are changed on disk and are not undone.
- The language server does not learn of the files that were changed on disk until it reads them
  again; the problems and the open files of the project follow the next time they are checked.
- A rename that asks for creating, renaming or deleting files (not what the backend does) is
  refused with a message.
- Usages the server does not know (files it has not indexed, other languages, `vendor/` outside
  the index) are not renamed.
