# Problems: errors and warnings of the language server

Reference: PhpStorm's `Problems` tool window (`Alt+6`, tabs `Current File` and `Project Errors`), the
underlines and the error stripe of the editor, `Navigate | Next Highlighted Error` (`F2`) and
`Previous Highlighted Error` (`Shift+F2`). The behavior follows general knowledge of the
IntelliJ Platform and was **not compared side by side**. Implementation:
`crates/phpr-lsp/src/diagnostics.rs` (the requests and their answers),
`crates/phpr-ui/src/editor_view/problems.rs` (underlines, stripe, hover, `F2`),
`crates/phpr-ui/src/problems_view.rs` (the tool window) and `window/problems.rs` (asking for them),
ticket #345.

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Source | Inspections of the IDE | `textDocument/diagnostic` of the language server (pull diagnostics) for the file, `workspace/diagnostic` for the project |
| When | While typing | 700 ms after the last edit of a PHP file, and after a PHP file is opened; the project list when its tab is chosen and after a file was checked |
| Underline | Wavy, by severity | A straight line under the range, red for errors, yellow for warnings, gray for information; hints are not drawn |
| Error stripe | Marks by severity | A mark per problem at the right edge, the more serious on top; a click goes to the line |
| Message | Popup on hover | A tooltip after the mouse rested 350 ms on the range: the message and the code of the rule in parentheses |
| `F2` / `Shift+F2` | Next / previous problem | The same; errors, warnings and information are visited, hints are not; at the end of the file it wraps around; "No errors or warnings in this file" if there are none |
| Status bar | Inspection widget in the editor | `1 error, 2 warnings` for the active file in the status bar; a click opens `Problems` |
| `Problems` | Tabs `Current File`, `Project Errors` | The same tabs; `Current File` lists the problems of the active file by position, `Project Errors` the files with their problems; a double click or Enter goes to the place; a colored dot shows the severity |

## What the bundled backend reports

`phpantom_lsp` 1.1.0 reports `diagnosticProvider` with `workspaceDiagnostics` and finds unknown
classes, functions and members (`unknown_class`, `unknown_function`, `unknown_member`; checked
2026-12-16 with a fixture). It does not report type errors such as returning an `int` from a
function declared to return `string`, and no undefined variables. PhpStorm's inspections find more.

## Known deviations

- Running PHPStan or PHP_CodeSniffer is not part of this (own ticket).
- The ranges of the problems are those of the last answer: while typing, until the next answer,
  they do not move with the text.
- The project list gives the column as the server counts it (UTF-16 units), not as chars.
- No quick fixes, no severity settings, no "Show problems" filter and no grouping by kind.
- The tooltip shows only the message, without the source of the problem.
