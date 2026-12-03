# Opening, saving and reloading files

Reference: PhpStorm 2026.3 (`File | Open`, `Save All`, `Synchronize`, file encoding and line
separator widgets, automatic save). Implementation: `crates/phpr-project/src/file.rs` (file IO),
`crates/phpr-editor` (dirty tracking) and `crates/phpr-ui/src/editor_view.rs` (ticket #36).

## Behavior

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Opening | Reads and shows the file | Reading and decoding run on a background thread; the tab appears when done |
| Encoding | BOM, else UTF-8, else a guess; shown in the status bar | BOM (UTF-8, UTF-16 LE/BE), else UTF-8 if valid, else a detector (`chardetng`); the status bar shows the name (`UTF-8`, `UTF-8 BOM`, `windows-1252`) |
| Saving | Writes in the file's encoding; BOM kept | same; the temporary file is written next to the target (permissions copied), flushed and renamed over it; a symbolic link stays a link |
| Line endings | Kept as in the file | Text is stored exactly as read; mixed endings survive a save; the status bar shows `LF`/`CRLF`/`CR` |
| Characters the encoding cannot hold | Warning | The save fails with a message in the status bar and the file is left alone |
| `Ctrl+S` | `SaveAll` | Saves all modified files (explicit save also overwrites a file that changed on disk) |
| Automatic save | When the frame loses the focus | same (`editor.save_on_frame_deactivation`); a file that changed on disk is not overwritten automatically |
| Closing a tab / exiting | Changes are saved | same; a tab whose file changed on disk stays open |
| Modified marker | Tab shows it | A dot in the tab; undoing back to the saved text clears it; edits made while a save runs stay modified |
| External change | Silent reload if unmodified, a conflict dialog otherwise | Unmodified: reloaded silently within 1 s (keeps the caret). Modified: status bar note "File changed on disk: Ctrl+Alt+Y reloads it". Deleted: note "File deleted on disk" |
| `Synchronize` (`Ctrl+Alt+Y`) | Reloads from disk | Reloads the active file; the reload is an undo step, so it can be undone after a conflict |
| Read-only files | Editing is refused | Edits are ignored and the status bar says "Read-only file"; saving reports the error |

## Dirty tracking

`Document::is_modified` compares the history state with the one recorded by `mark_saved` or
`save_point`/`mark_saved_at` (a background save records the state it wrote). Every undo step has an
id, so undoing back to the saved text is unmodified again, while a different edit at the same depth
is not. Converting line endings clears the history and always marks the document modified.

## Gaps

- No streaming load or memory mapping: the file is read as bytes, decoded to a string and loaded
  into the rope (three copies; a 19 MB file opens without blocking the UI thread, 1 GB files are
  not supported).
- Changes on disk are found by checking size and modification time of open files once a second
  rather than by a watcher.
- No dialogs: a conflict is a status bar note, `Synchronize` replaces the text without asking
  (undoable); no encoding or line separator pop-ups (the widgets only display), no "Save As", no
  "Reload with encoding", no binary file detection.
- Unsaved changes are lost on exit if the file changed on disk meanwhile (logged).
- Files that are not valid in the detected encoding are marked ("Some bytes could not be
  decoded") but saving still writes the replacement characters.
