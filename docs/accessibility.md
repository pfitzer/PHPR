# Accessibility

## Editor

The editor view is published through GPUI's AccessKit integration as a multiline text input named
`Editor for <file>`. Its children are text runs for the shown lines (folded lines are left out),
and the node carries the caret and selection of the primary cursor. On Windows this appears in UI
Automation as an `Edit` control with the text pattern.

Checked on Windows with a UI Automation client: name, control type, text and selection are there.

## Not done yet

- **Not tried with Narrator** or another screen reader, including what is announced when the caret
  moves.
- Only the shown lines are published, so a screen reader cannot read the whole file at once.
- Assistive technology cannot set the selection or text (no action handlers).
- Only the primary of several carets is reported; no character bounds.
- Popups, tool windows and the search bar are not covered.
