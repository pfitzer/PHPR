# Editor view

Reference: PhpStorm 2026.3 default settings and keymap (`keymaps/$default.xml`); the view is
`crates/phpr-ui/src/editor_view*` on top of `phpr_editor::Document` (ticket #6).

## Rendering

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Font | JetBrains Mono 13 | same (bundled font), monospace grid |
| Gutter | Line numbers, right aligned, caret row number emphasized | same; width follows the digit count (min. 2); number color from the scheme (`line_numbers`, `line_numbers_caret_row`) |
| Caret row | Highlighted while nothing is selected | same (`caret_row`) |
| Selection | Highlight; a selected line break shows an extra cell | same |
| Caret | 2 px bar, blinks every 500 ms, stays solid while typing | same; blinking restarts on every input |
| Tabs | Expanded to the tab size (4) | expanded on the grid (4 columns) |
| Scrolling | Mouse wheel, `Ctrl+Up/Down` (`EditorScrollUp/Down`), scrolls until the last line is at the top | same; `Shift`+wheel scrolls horizontally |
| Caret visibility | Scrolls to keep the caret in view after every move/edit | same (vertical and horizontal) |
| Long lines | Fine | Only the visible columns are shaped: a 1.3 MB single line scrolls and accepts typing |
| Large files | Fine; above 2.5 MB code insight (including highlighting) is reduced | Only the visible lines are shaped: a 19 MB file with 200,000 lines scrolls. Above the size limit (see below) there is no syntax tree |
| Syntax colors | Computed in the background | See "Syntax highlighting" |

## Syntax highlighting

- Text appears immediately as plain text; colors arrive asynchronously from `SyntaxWorker` (a
  thread per open file, `phpr-syntax`).
- The view asks for the colors of the visible lines plus 60 lines on each side whenever a visible
  line has none, and after every edit.
- Edits reach the worker as incremental byte edits: `Document` records every change of the text
  (`track_changes`/`take_changes`, byte offsets valid in sequence, including undo and redo), the
  view forwards them. Multi-byte text is covered by a property test that replays the changes on a
  copy of the text.
- Answers are matched to the text revision: an answer for an older text is dropped and the visible
  lines are requested again; a worker whose revision does not match (it rejected an edit) is
  restarted.
- Until the answer arrives the old colors stay: lines below an edit move with it, colors behind
  the caret in the edited line shift, and lines that were replaced show plain text.
- Size limit: files above 2.5 MB (PhpStorm's limit; `editor.highlight_limit_bytes` in
  `settings.json`) get no syntax tree and the status bar shows "Syntax highlighting off: file too
  large". The check runs on every change, so a file that grows past or shrinks below the limit
  switches the mode. A file below the limit but with a 1.3 MB single line is highlighted.
- A lexer-only highlighter for large files (the ticket's alternative) is not implemented.

## Navigation and editing (actions from the default keymap)

`EditorLeft/Right/Up/Down` (+ `WithSelection`), `EditorLineStart/End`, `EditorTextStart/End`
(`Ctrl+Home/End`), `EditorPreviousWord/NextWord` (`Ctrl+Left/Right`), `EditorPageUp/Down`,
`EditorBackSpace`, `$Delete`, `EditorEnter`, `EditorTab` / `EditorIndentSelection` (`Tab`, inserts
spaces up to the next tab stop), `EditorDeleteLine` (`Ctrl+Y`), `$Undo`, `$Redo`, `$SelectAll`,
`$Copy`/`$Cut`/`$Paste` (without a selection the whole line is copied or cut), `SaveAll`
(`Ctrl+S`).

- Vertical movement keeps the goal column through short lines.
- Left/Right over a selection collapse it to its start/end.
- A `\r\n` pair is one step for caret movement and deletion.
- Word movement uses three char classes (word, space, other).

## Mouse

Click places the caret, `Shift`+click extends the selection, drag selects, double click selects the
word, triple click the line. The click column is rounded to the nearest char boundary.

## Text input

The view registers a platform input handler, so typed text, dead keys and IME composition arrive
as text edits. The composed text is underlined, and the IME candidate window is placed at the
composed range (`bounds_for_range`). Offsets are converted between UTF-16 and chars with the
rope.

## Files

`phpr <file>` opens a UTF-8 file at startup; invalid UTF-8 and read errors are reported and the
sample is shown instead. `Ctrl+S` writes the file atomically (temporary file, then rename) on a
background thread. A dot in the tab marks unsaved changes. Encodings, line ending conversion,
Save As, opening from a project and reload on external changes belong to ticket #36.

## Known gaps

- Multi-line indent/unindent of a selection, soft wrap, code folding, whitespace display.
- Wide (CJK) and combining chars occupy one cell; grapheme-cluster aware caret movement.
- Scrollbar thumb is drawn but cannot be dragged; no scrollbar track, no error stripe.
- Mouse selection does not scroll when the pointer leaves the view.
- Multiple carets can be painted and edited, but there is no shortcut to add them yet.
- Double-width tab stops for mixed indentation, indent guides, current-line brace matching.
- Highlighting latency and the 4 ms/keystroke budget were not measured (benchmarks in #11 only cover
  the spike).
- Interim line height (20 px) and gutter paddings are placeholders (#38).
- Manual checks still open: IME composition (Japanese/Chinese), HiDPI scaling, screen reader
  (#11, #39).
