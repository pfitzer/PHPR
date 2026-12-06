# Go to Declaration or Usages

Reference: PhpStorm 2026.3.
Sources: [Source code navigation](https://www.jetbrains.com/help/phpstorm/navigating-through-the-source-code.html),
[Navigate to declaration or type declaration](https://www.jetbrains.com/phpstorm/help/navigating-to-declaration-or-type-declaration-of-a-symbol.html),
the default keymap and `ActionsBundle` of the local installation.

## Where it lives

- Menu: `Navigate | Declaration or Usages` (action id `GotoDeclaration`, text "Go to Declaration or Usages").
- Shortcut: `Ctrl+B` (Windows/Linux), `Cmd+B` (macOS).
- Mouse: `Ctrl+click` (`Cmd+click` on macOS) on a symbol.

## Behavior in PhpStorm

- On a usage of a symbol, the caret jumps to its declaration; the file opens in a tab if needed.
- On a declaration, the action shows the usages instead (Show Usages popup).
- If a symbol has several declarations, a "Choose Declaration" popup lists them; Enter or a click
  picks one, Esc closes it.
- `Ctrl+click` navigates like `Ctrl+B` for the clicked symbol without first moving the caret.
- Holding `Ctrl` over a symbol turns it into a link (underlined) and shows its declaration in a
  tooltip.
- If there is nothing to go to, a balloon says "Cannot find declaration to go to".

## PHPR

- `GotoDeclaration` and `Ctrl+B` are wired to `textDocument/definition` of the language server
  (ADR 0002, `phpr-lsp`). The request runs on the language server thread; the UI is never blocked.
  Pending edits are sent to the server before the request, so it answers for the current text.
- Positions are converted between the editor's chars and the protocol's UTF-16 columns
  (`navigation.rs`), so lines with non-ASCII text or emoji land on the right column.
- One target: the file opens in a tab (or is activated) and the caret goes to the declaration,
  centered in the editor.
- Several targets: a "Choose Declaration" popup lists `File.php:line` and the directory relative to
  the project. Typing filters the list; Enter picks, Esc closes.
- `Ctrl+click` (`Cmd+click` on macOS) navigates without moving the caret.
- Messages appear in the status bar for six seconds (PhpStorm uses a balloon):
  `Cannot find declaration to go to`, `PHP intelligence is not available`, errors of the server.
- While the server has not answered, the status bar says after one second "Waiting for the language
  server (it may still be indexing the project)..."; the message goes away with the answer. The wait
  ends after 120 s with an error. The first answer on a big project or a network share can take
  about 45 s (measured on a WSL project). Closing the project or the window gives up a waiting
  request instead of waiting for it.
- Only PHP files (`.php`, `.phtml`, `.inc`, `.php3`-`.php7`, `.phps`) are sent to the PHP server,
  and JavaScript, TypeScript and TSX files (`.js`, `.jsx`, `.mjs`, `.cjs`, `.ts`, `.mts`, `.cts`,
  `.tsx`) to the TypeScript server (see [docs/typescript.md](../typescript.md)), and only while a
  project is open; the servers are started when the project opens. Other files have no server.

## Known deviations

- On a declaration PhpStorm shows the usages. PHPR has no Find Usages yet, so it shows the status
  message "This is the declaration; showing usages is not supported yet".
- No link underline and tooltip while `Ctrl` is held over a symbol.
- The chooser has the plain list of the Go to File popup (no icons, no symbol names or containing
  class); the server's answer only has file positions.
- Go to Declaration does not record a position for Back/Forward yet.
- PhpStorm shows an indexing progress in the status bar; `phpantom_lsp` reports no progress, so
  PHPR can only say that it is waiting, not how far the server is.
- For classes the caret lands where the server reports the declaration (the start of the
  `interface`/`class` line in the tested case), PhpStorm puts it on the name; methods land on the
  method name.
- Result quality is that of the backend (`phpantom_lsp`); see ADR 0002 for what was measured and what
  was not (no comparison against PhpStorm).

## Tests

- `crates/phpr-ui/src/navigation.rs`: identifier at a column, UTF-16 conversion, dropping the
  target that is the symbol itself, chooser texts, PHP file detection.
- `crates/phpr-lsp`: parsing of `Location`/`LocationLink` answers, change/request ordering through
  the handle (fake server), `definition` through a fake server; with `PHPR_TEST_LSP_BACKEND` a test
  against the real backend.
- Manual (Windows, Light theme, `phpantom_lsp` 1.1.0): `Ctrl+B` on `$x->bar()` and on `new Foo()`
  opens the declaration at the right column (also behind `$größe`); on the declaration the status
  message appears; on a keyword the "Cannot find declaration" message appears.
- Manual, Symfony monorepo at `253d8ab` (6,219 files) opened as the project: `Ctrl+B` on
  `PasswordHasherInterface` in `SodiumPasswordHasher.php` opens `PasswordHasherInterface.php`; on
  the inherited `$this->filterSchemaChanges()` in
  `RememberMeTokenProviderDoctrineSchemaListener.php` it opens `AbstractSchemaListener.php` on the
  method name. The chooser popup
  and `Ctrl+click` were not exercised by hand: the backend answered with one target in the test
  project, and the harness has no modifier-click.
