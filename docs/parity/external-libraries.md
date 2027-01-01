# The `External Libraries` node

Reference: PhpStorm 2026.3, Project view. Ticket #472 (part 2).

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Node | `External Libraries` below the project files and above `Scratches and Consoles`, closed at first | same |
| Language level | A node `< PHP 8.3 >` for the interpreter, with the stubs of the PHP runtime | A leaf `< PHP <constraint> >` with the constraint of `require.php` in `composer.json`, if there is one. The stubs are not shown: PHPR has no bundled stubs |
| Composer packages | One node per package of the include path | One row `vendor/package` per folder two levels below `vendor` (`config.vendor-dir` is honored; `composer` and `bin` are no packages) |
| Opening a package | Expands the package and shows its files | Selects the package folder in the project tree (`vendor/...`), which shows its files. The rows of the node do not expand themselves: they are no files of the disk |
| Context menu and file actions | Actions of the library | None: rename, delete, cut/copy/paste and the menu do not apply to the rows of the node |
| Scan | Background | `composer.json` and `vendor` are read on a background thread when the project opens; the node appears when the scan is done |

Deviations: the include path cannot be managed (out of scope of the ticket), the node does not
follow changes of `vendor` after the project was opened (reopen the project or run
`Tools | Composer` again), and the PHP language level comes from `composer.json`, not from the
interpreter of the project.
