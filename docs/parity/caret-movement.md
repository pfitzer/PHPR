# Caret movement and selection

Ticket: #29.

## PhpStorm reference

Arrows, `Ctrl+Left/Right` (CamelHumps off by default), `Home`/`End` (smart Home), `Ctrl+Home/End`,
`PageUp/Down`, `Shift` variants, `Ctrl+A`, `Ctrl+W` / `Ctrl+Shift+W` (Extend/Shrink Selection),
double click selects a word, triple click a line.

The rules below follow knowledge of IntelliJ's default behavior. They were **not** checked against
a running PhpStorm; see "To compare".

## Behavior in PHPR

- `Left`/`Right` step over grapheme clusters (accented letters, flags, emoji sequences); a line
  break (including CRLF) is one step.
- Words are runs of letters, digits and `_`; other non-blank chars form their own runs (so `$` is
  separate from the variable name).
- `Ctrl+Right` goes to the start of the next word, `Ctrl+Left` to the start of the previous one.
  Line ends are stops: from the end of a line `Ctrl+Right` goes to the first non-blank of the next
  line, from the start of a line `Ctrl+Left` to the end of the previous one.
- `Home` goes to the first non-blank; from there to column 0, and back. A blank line has only
  column 0.
- Vertical movement keeps the visual column (tabs count as four), also across shorter lines; the
  first and last line do not move.
- `Ctrl+W` grows each selection: word, line text without indentation, whole line, document.
  `Ctrl+Shift+W` goes back through those steps while the selection was not changed otherwise.
- Click sets the caret, `Shift`+click and dragging extend, double click selects a run of one class,
  triple click the line with its break.

## Known deviations

- Extend Selection does not use the syntax tree (no strings, brackets, statements, blocks).
- No CamelHumps option.
- Dragging after a double or triple click extends by characters, not by words or lines.

## To compare in PhpStorm

1. `Ctrl+Right` through `    $user->name();` and across the line end: where does the caret stop?
2. Double click on `$user`: is the `$` selected?
3. `Ctrl+W` steps on `$user->name();` (without the syntax-aware steps).

## Tests

- `crates/phpr-editor/src/movement.rs`: graphemes, smart Home, word stops, visual goal column,
  extension steps.
- `crates/phpr-editor/tests/properties.rs`: movements stay inside the text, move in their direction
  and never split a CRLF; extension grows up to the whole document.
- Manual (Windows): `Ctrl+W`, `Ctrl+Shift+W`, `Home`.
