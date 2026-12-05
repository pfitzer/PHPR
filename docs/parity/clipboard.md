# Clipboard

Reference: PhpStorm's default keymap for the shortcuts; the behavior follows general knowledge of
the IntelliJ Platform editor and was **not compared side by side**.

| Shortcut | Action id | Behavior |
|----------|-----------|----------|
| Ctrl+C / Ctrl+X | `$Copy` / `$Cut` | Without a selection the whole line(s) of the caret(s). |
| Ctrl+V | `$Paste` | Whole lines go above the caret line; see below. |
| Ctrl+Shift+V | `PasteMultiple` | Chooser of copied texts: Up/Down, Enter or click pastes, Delete forgets, Escape closes. |
| Ctrl+Alt+Shift+V | `EditorPasteSimple` | Same as Ctrl+V, PHPR only pastes plain text. |

- Line breaks are converted to those of the document.
- With several carets and as many lines in the clipboard, each caret gets one line.
- The history holds up to 100 texts and 16 MB, without duplicates, and is not saved.

## Known deviations

- The history only contains what was copied or cut in the editor, not text copied elsewhere.
- The chooser has no preview of the whole entry and no number keys.
- Whether copied text consists of whole lines is only known for copies made in PHPR.
- No reformatting or import adding on paste.
