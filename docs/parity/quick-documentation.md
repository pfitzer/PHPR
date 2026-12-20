# Quick Documentation and Parameter Info (PHP)

Reference: PhpStorm's `View | Quick Documentation` (`QuickJavaDoc`, `Ctrl+Q`, and on hover) and
`View | Parameter Info` (`ParameterInfo`, `Ctrl+P`, and while typing the arguments of a call). The
behavior follows general knowledge of the IntelliJ Platform and was **not compared side by side**,
and neither was the place of the two entries in the `View` menu. Implementation:
`crates/phpr-lsp/src/hover.rs` (the requests and their answers), `markdown.rs` (the Markdown of the
server), `window/quick_doc.rs` (asking, the popups), `editor_view/documenting.rs` (the mouse and
the caret), ticket #348.

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Quick documentation | `Ctrl+Q` at the caret opens a popup with the declaration and the description | `Ctrl+Q` asks `textDocument/hover` at the caret and shows its Markdown below the caret |
| On hover | After a delay (default 500 ms) the popup opens under the mouse and stays while the mouse is in it | The same delay; the popup goes when the mouse moves to another name (it cannot be entered) |
| Contents | Declaration, description, `@param`, `@return`, the class | What the server writes: the description, one line per `@param` and `@return`, and the declaration in the editor font |
| Closing | `Escape`, a click, typing | `Escape`, a click in the text, typing, moving the caret |
| Parameter info | `Ctrl+P`, or while typing `(` and `,`; the current parameter in bold; closes at `)` | `textDocument/signatureHelp` at the caret; opens after a typed `(` or `,`, follows the caret and the commas, closes when the server says the caret left the call; the hint is a line above the caret with the current parameter in bold |
| Menu | `View | Quick Documentation`, `View | Parameter Info` | The same entries after `Recent Locations` |
| Problems | The tooltip of a problem shows the message and the documentation | A problem under the mouse shows its message only; the documentation hover waits for the mouse to rest on a name that has no problem |

## What the bundled backend does

`phpantom_lsp` 1.1.0 reports `hoverProvider` and `signatureHelpProvider` (triggers `(` and `,`,
retriggers `,` and `)`), checked 2026-12-17 on a fixture with a documented method
(`real_backend_documents_a_method_and_its_parameters`):

- Hover on a method gives Markdown: the description, then `**$name** The name` for each `@param`,
  `**return** The greeting`, then a ```` ```php ```` block that starts with `<?php` and holds the
  class with the method declaration. PHPR drops the `<?php` line of the code.
- Hover on a variable gives its type as code (`$g = Greeter`).
- Signature help gives the label `(string $name, int $times = 1, bool $loud = false): string`,
  the parameters as offset pairs into it (UTF-16 units) with their `@param` text, and the active
  parameter (`0`..`2` while the caret goes through `greet("a", 2, true)`).

## Without a docblock (#456)

The server answers for a use of a symbol (`$p->run()`, `helper()`, `new Plain`, `$p->count`) with
its declaration even without a docblock, but says nothing for the name in the declaration itself
(checked 2026-12-20, `real_backend_declares_uses_but_not_declarations_without_a_docblock`). Where it
has nothing, PHPR reads the declaration from the text of the file (`phpr_syntax::declaration_at`):
the namespace, the class that owns a method, property or constant, and the signature with its
types, followed by the file and line. That covers classes, interfaces, traits, enums, functions,
methods, properties, constants and enum cases. Where there is no name of a declaration either, a
message says `No documentation found`.

## Known deviations

- Links in the documentation are shown in the link color but cannot be clicked; there are no
  links to symbols and no `Edit Source` / `Show in Project` buttons.
- The popup of a hover cannot be entered or scrolled; one that is taller than 420 px is cut. The
  Markdown is reduced to paragraphs, bold, italic, code, links, lists, rules and code blocks
  (no tables, images or syntax colors in the code).
- No overload list: only the signature the server marks as active is shown, and `Ctrl+P` does not
  cycle through the overloads. The documentation of the active parameter is not shown.
- No `Quick Definition` (`Ctrl+Shift+I`), `Type Info` or `Show Implementations`; those are other
  tickets.
