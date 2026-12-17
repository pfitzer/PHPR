# Reformat Code and Optimize Imports (PHP)

Reference: PhpStorm's `Code | Reformat Code` (`ReformatCode`, `Ctrl+Alt+L`) and
`Code | Optimize Imports` (`OptimizeImports`, `Ctrl+Alt+O`). The behavior follows general knowledge
of the IntelliJ Platform and was **not compared side by side**. Implementation:
`crates/phpr-lsp/src/format.rs` (the requests and their answers), `window/reformat.rs` (asking,
applying), `phpr-editor/src/reformat.rs` (replacing the text while the carets stay), ticket #347.

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Reformat | The file, or the selection if there is one | `textDocument/formatting`, or `textDocument/rangeFormatting` for a selection |
| Style | The code style of the project (`Settings | Editor | Code Style | PHP`, PSR-12 as a scheme) | What the server decides; PHPR only passes the indent of its code style (`tabSize`, `insertSpaces`) |
| Undo | One step | One step (`Ctrl+Z`) |
| Caret, folds | Kept | Only the lines that differ are replaced (line diff), so the carets, selections and folds move with the text around them; a caret inside a changed line stays at the same distance from its start as far as the new line reaches |
| Optimize Imports | Removes unused `use` statements and sorts the rest | The code actions of kind `source.organizeImports` |
| Result | A hint in the status bar | `Code reformatted` / `No lines changed`; `Imports optimized` / `No unused imports found, the imports are in order` |
| Other files | Only the current file | The same; an action that touches another file or asks for file operations is skipped |

## What the bundled backend does

`phpantom_lsp` 1.1.0 reports `documentFormattingProvider`, `documentRangeFormattingProvider` and a
`codeActionProvider` with `source.organizeImports` and `source.addMissingImports` (checked
2026-12-17; `real_backend_formats_and_organizes_imports`).

- It formats the whole file in one text edit, in a PSR-12 like style: four spaces, the opening brace
  of a class or function on its own line, a blank line after `<?php` and the namespace, `use`
  statements sorted, `$a, $b` spaced. It takes no settings from PHPR beyond the indent in the
  request; there is no way to configure the style, and the code style of PHPR beyond the indent
  does not reach it.
- `source.organizeImports` comes as **two actions on the same text**: `Remove all unused imports`
  and `Sort use statements`; their edits overlap. PHPR applies the first one, syncs the document
  and asks again (up to three rounds), so one `Ctrl+Alt+O` removes and sorts. Each round is one
  undo step, so removing and sorting need `Ctrl+Z` twice.

## Known deviations

- No `Reformat File...` dialog (`ShowReformatFileDialog`), no options (optimize imports, rearrange
  entries, only changed text), no reformatting of a folder and no reformat on save.
- Only PHP files; the style cannot be changed, and `php-cs-fixer` and `phpcbf` are not used (own
  ticket if wanted).
- `Add missing imports` (`source.addMissingImports`) is not bound; completion already adds the
  `use` statements it needs.
- The answer is applied only if the text did not change while the server was working; otherwise a
  message says so and nothing changes.
