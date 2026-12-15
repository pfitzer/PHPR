# Go to File

Reference: PhpStorm 2026.3 `Navigate | Go to File...` (`GotoFile`, `Ctrl+Shift+N`). Implementation:
`crates/phpr-project` (`FileIndex`, `Pattern`), `crates/phpr-ui/src/popup_list.rs` (the popup) and
`window.rs` (wiring), ticket #41.

## Behavior

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Opening | `Ctrl+Shift+N` opens a popup with a text field and a result list | same (`GotoFile` through the keymap and the Navigate menu) |
| Empty query | Recent files | The files shown in tabs, most recent first ("No recent files" if none; the list is not saved across starts) |
| Matching | Camel humps, word starts, subsequences, case-insensitive | A query matches when its characters occur in the file name in order. Matches at the start of the name or a word (after `_ - .`, space, camel hump, digit), consecutive characters and an exact or prefix name match score higher; gaps and long names score lower |
| Paths | `app/models/User` narrows by directory | Parts before the last `/` or `\` must match directory names in order (subsequence per directory) |
| `:line[:column]` | Opens the file at that position | same; the caret goes there and the line is shown in the middle of the view |
| Ordering | Best match first, recent files boosted | best score first, recently shown files get a bonus, then shorter directory path, then path |
| Highlighting | Matched characters emphasized | Matched characters of the name are bold and colored |
| Keys | Up/Down, Page Up/Down, Enter, Escape | same; `Ctrl+Backspace`, `Ctrl+Left`, Home/End, `Ctrl+V`/`Ctrl+C`/`Ctrl+A` in the field; a click on a row opens it, a click outside closes the popup |
| Files | All project files, non-project items on request | All files of the open project below the root that no `.gitignore` rule ignores (`.git` is never indexed) |
| Index | Built in the background, kept current | Scanned on a background thread when the project opens ("Indexing the project..." until done); a file watcher updates the index (new, removed and renamed files and directories). It watches the directories that are not ignored one by one and the ones that appear later, so `node_modules`, `vendor` (if ignored) and the like use no watches of the platform. When the platform cannot watch more directories (Linux: `fs.inotify.max_user_watches`), the status bar says so (#146); PhpStorm shows a notification with a link to instructions |

## Performance

`cargo bench -p phpr-project` (release, 100,000 generated paths, one query over all of them):
13 to 16 ms for names, directory queries and misses on the development machine of ticket #11. The
search runs on a background thread; answers for older queries are dropped.

## Popup widget

`PopupList` is generic: a title, a text field, a list of `PopupItem` (title with highlighted
characters and a muted detail) and a status line. The owner receives `QueryChanged`, `Confirmed(i)`
and `Dismissed` events and supplies the items. Go to File is the first user; Search Everywhere,
Recent Files and similar popups can reuse it. While it is open the keymap context is
`modal_dialog`, so editor shortcuts do not apply.

## Gaps

- No "Include non-project items" checkbox and no preview of the match.
- Text input comes from key events: input method composition (IME) does not work in the popup yet.
- No file type icons (placeholder text only), no scroll bar, no mouse hover highlight.
- Directories excluded in PhpStorm's project structure and global ignore files are not considered.
- A matcher with a case-sensitive mode and `*` wildcards is not implemented; names with
  characters whose lowercase has another length are compared as written.
- The recent files are not persisted.
