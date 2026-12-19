# Context actions (`Alt+Enter`), quick fixes and Extract refactorings

Reference: PhpStorm's `Show Context Actions` (`ShowIntentionActions`, `Alt+Enter`), `Refactor |
Extract Method...` (`ExtractMethod`, `Ctrl+Alt+M`) and `Introduce Variable...`
(`IntroduceVariable`, `Ctrl+Alt+V`). The behavior follows general knowledge of the IntelliJ
Platform and was **not compared side by side**. Implementation: `crates/phpr-lsp/src/intentions.rs`
(the request, the actions, `codeAction/resolve`), `window/intentions.rs` (the list, applying),
`window/symbol_rename.rs` (`apply_workspace_edit`, shared with Rename), ticket #349.

| Aspect | PhpStorm | PHPR |
|---|---|---|
| `Alt+Enter` | A popup with the quick fixes for the problem at the caret and the intentions of the code | A popup `Context Actions` with what the language server answers for the caret (or the selection) with `textDocument/codeAction` |
| Order | Fixes first | Quick fixes first, the ones the server prefers (`isPreferred`) leading; then the refactorings, as the server sent them |
| Rows | An icon by kind | A letter by kind in front of the title: `!` quick fix (red), `R` refactoring (blue), `S` other (grey) |
| Keys | Arrows, `Enter` | The same; typing narrows the list; `Escape` closes it |
| Nothing there | No popup | The status bar says `No context actions available at this location` |
| Choosing | Applies the action | The changes the server sent, or, for an action that came without them, the answer of `codeAction/resolve`; open documents are edited in **one undo step per document**, other files are written on a thread (as in `rename.md`) |
| `Ctrl+Alt+M` | Extract Method dialog | Applies the server's `Extract function` for the selection at once; `Cannot extract a method from this selection` if there is none |
| `Ctrl+Alt+V` | Introduce Variable (name, occurrences) | Applies the server's extract-variable action for the selection; `Cannot introduce a variable for this selection` if there is none |
| Result | | `<action>: changed A.php` in the status bar, or `; not changed: ...` for files that were left alone |

## What the bundled backend offers

Checked on 2026-12-19 with `phpantom_lsp` 1.1.0 (`real_backend_offers_a_quick_fix_and_an_extract`):

- Quick fixes come as `quickfix` actions without changes and with `data`; `codeAction/resolve` gives
  their `edit` (for example `Remove unused import Foo\Unused`, preferred).
- `refactor.rewrite` actions come with their `edit` at once (`Alias \`Unused\` as \`FooUnused\``).
- For a selected statement it offers `Extract function` (`refactor.extract`), `Inline variable $y`
  and `Convert $y to instance variable`. It offers **no** extract-variable action, so `Ctrl+Alt+V`
  says so until a server has one. The server needs no diagnostics in the request: it finds the
  problems at the range itself.
- Source actions (`Remove all unused imports`, `Sort use statements`) are listed like the rest.

## Deviations (intentional)

- No dialog for `Extract Method` (name, visibility) and none for `Introduce Variable`: the server
  chooses the name (`computeY`); rename it with `Shift+F6` afterwards.
- No icons, no `Edit inspection settings` or `Disable inspection` rows, no preview, no light bulb
  in the gutter (the ticket's optional item).
- Actions that are commands without changes are left out (PHPR does not run server commands
  yet); actions with `disabled` are left out.
- The popup is the list of `Go to File` (a text field with filter), not PhpStorm's bare list.
- Tool findings of PHPStan, PHP_CodeSniffer and PHP CS Fixer (#355) are not actions here: the
  fix of PHP CS Fixer stays `Code | PHP CS Fixer: fix the whole file`.
