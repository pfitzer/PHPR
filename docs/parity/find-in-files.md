# Find in Files and Replace in Files

Reference: PhpStorm 2026.3 `Edit | Find | Find in Files...` (`FindInPath`, `Ctrl+Shift+F`) and
`Replace in Files...` (`ReplaceInPath`, `Ctrl+Shift+R`), the Find tool window (`Alt+3`).
Implementation: `crates/phpr-project/src/search.rs` (engine), `find_dialog.rs`, `find_view.rs`
and `window.rs` in `crates/phpr-ui` (ticket #43).

## Behavior

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Dialog | Find, (Replace with), scope, file mask, options | Find, Replace with (replace mode), File mask, `Match case` (`Alt+C`), `Words` (`Alt+W`), `Regex` (`Alt+X`); `Tab`/`Shift+Tab` switch fields, `Enter` searches, `Escape` closes |
| Prefill | The selected text | The single-line selection of the editor, else the previous text; options and mask of the previous search are kept |
| Scope | Project, module, directory, custom | The whole project (every indexed file; `.gitignore`d files are not searched) |
| Search | Parallel, streamed, cancellable | Up to 8 threads over the file index, results stream in while the search runs, a new search or closing the application cancels the old one; stops after 10,000 matches (the header says so) |
| Files | Text files | Binary files (NUL in the first 8 KB), files above 20 MB and unreadable files are skipped; files are decoded with the encoding detection of file opening |
| Matching | Literal, case, whole word, regex, multi-line | Same options; `(?m)` semantics, so `^` and `$` match at line boundaries; a match is shown on the line where it starts |
| Results | Find tool window, grouped by file, preview pane | The Find tool window (bottom, `Alt+3`): files sorted by path with their match count, one row per matching line (`line:` and the text with the matches marked); a status line summarizes (`4 matches in 4 files (9 searched)`) |
| Navigation | `Enter`/`F4`, double click | Up/Down, Page Up/Down, Home/End select; `Enter` or double click opens the file at the match (line and column) |
| Replace | Preview, per-match exclusion, confirmation | The results are the preview; the header offers `Replace all with "..."` which is the confirmation. Open files are changed through their document as one undo step; other files are rewritten on disk in their encoding with their line endings (atomic) on a background thread. In regex mode `$1` groups are expanded |
| After a replace | Results update | The result list is replaced by `Replaced N occurrences in M files`; files that are open stay modified until saved |

## Gaps

- No preview pane, no scopes other than the project, no per-match or per-file exclusion before
  replacing, no "Find Next/Previous" through the results, no `F4`.
- Matches are listed per line, not per occurrence (a line with several matches is one row with all
  occurrences marked).
- Search and replace work on text as the files are on disk; unsaved changes in open editors are
  neither searched nor protected from the replacement of the on-disk version of other files.
- Multi-line regexes report only the first line of a match; the preview of very long lines is cut
  at 300 characters.
- The dialog uses key events for text input, so IME composition does not work in it.
- The Find window has no icon (placeholder letters).
