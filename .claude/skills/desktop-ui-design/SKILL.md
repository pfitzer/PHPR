---
name: desktop-ui-design
description: Build or change a PHPR dialog, tool window, form or popup so that it matches PhpStorm and does not repeat the mistakes found in review (click-to-focus, scrolling, keyboard, colors). Use whenever UI code in crates/phpr-ui is written or reviewed.
---

# desktop-ui-design

PHPR draws its own UI with GPUI (`crates/phpr-ui`); there are no native widgets. What the UI looks like
and how it behaves is decided by **PhpStorm**, not by general desktop guidelines: run the
`phpstorm-parity` skill first (texts, defaults, shortcuts, the installed PhpStorm's resources are
readable: `%LOCALAPPDATA%\Programs\PhpStorm`) and write the reference down in `docs/parity/`.

This skill is the checklist for the part that parity docs do not cover: how a dialog is built and
what a reviewer will test with the mouse and the keyboard.

## Before coding

1. Find the nearest existing dialog and copy its structure, not its look from memory:
   - modal dialogs with a backdrop: `settings_dialog.rs`, `run_config_dialog.rs`, `worktree_dialog.rs`,
     `clone_dialog.rs` (an `absolute()` + `occlude()` layer, the panel stops mouse-downs with
     `stop_propagation`, the keys are taken by a `*_key_down` method of `MainWindow`),
   - a dialog on top of a dialog: `settings_dialog/interpreters_ui.rs` (`CLI Interpreters`, `Configure
     Remote PHP Interpreter`),
   - context menus: `window/context_menu.rs` (actions are PhpStorm action IDs; texts with a name go
     into `named`).
2. Use the helpers: `settings_field` / `settings_input` (text field), `settings_button`, the radio and
   check box drawing next to them. Colors come from the theme tokens (`self.theme.ui.*`,
   `self.theme.editor.*`), never as literals, so that Darcula and Light both work.

## Checklist (each item was a bug that was reported)

- **Every text field takes the keyboard on a click**, not only with `Tab` (#496). Wrap it in a
  `mouse_down` handler that says which field has the keyboard (`settings_input` does it). A single
  field in a modal dialog has the keyboard anyway.
- **A pane that can be higher than its container scrolls** (`overflow_y_scroll()` with an `id`, and
  `min_h(px(0.0))` on a flex child), and `Tab` brings the field it reaches into view
  (`ScrollHandle::scroll_to_item`) (#488). Check at the smallest window (`metrics::WINDOW_MIN_SIZE`,
  760 x 480), not at the size of your screen. A fixed `h(px(..))` panel that grows with a feature is
  the usual cause.
- **Keys**: `Enter` is `OK`, `Escape` is `Cancel` (the top dialog first when dialogs are stacked),
  `Tab` and `Shift+Tab` go through the fields in the order they are drawn, text fields use the
  `TextField` type (caret, selection, `AltGr` text), and a modal dialog takes every key.
- **Buttons and labels** are the ones of PhpStorm: `OK`, `Cancel`, `Apply`, field labels with the
  colon (`Name:`), `...` for a chooser. Look the wording up in the installed PhpStorm.
- **File and folder choosers** start in the project folder (#497).
- **Areas of the same color need a line between them** (#490): a stripe, a header and a body that
  have the same background look like one piece with a part missing.
- **Master/detail views have a way back to the overview** (#492): a root row, `Escape`, or a button.
- **Every filter and mode has a visible state** (a pressed button, `Search: text` in the toolbar).
- **Nothing blocks the UI thread**: Docker, Git and file questions run in `cx.background_spawn`, and the
  dialog shows `Asking Docker...` or similar until the answer comes; an answer to an older question
  is ignored (a generation counter, see `load_remote_sources`).
- **Say what went wrong in words** (`DockerError`-style messages), in the dialog and not only in the
  log; an empty list says `None found.`, not nothing.
- Deviations from PhpStorm are written down in `docs/parity/<feature>.md` under "Known deviations".

## Tests (a UI change without them is not done)

UI tests are in `crates/phpr-ui/src/window/ui_tests.rs`. The helpers there:

- `Ui::start`, `ui.keys("tab enter")` (key events only) and `ui.type_text`,
- `draw(&mut ui)` draws a frame (a resize), then `ui.cx.debug_bounds("selector")` gives where
  something is: fields have `debug_selector("settings-field-<placeholder>")`; give your own element a
  selector when you need to click it,
- `click_field(&mut ui, selector)` clicks the middle of an element,
- test accessors (`#[cfg(test)]`) on the dialog for what the screen shows: which field has the
  keyboard, what is selected, the texts of the rows. Test the state, not pixels.

For every item above that your change touches write the test that fails without the fix: click a field
that is not first and type into it; make the content higher than the dialog and check that `Tab`
scrolls; open the dialog above another and press `Escape`.

You cannot see the result when no one gives the app input: say in the pull request that the change was
**not looked at on screen** and what to look at. A screenshot of the running window is possible
without focus (`PrintWindow` with `PW_RENDERFULLCONTENT`, window found by process id), but a dialog
has to be opened by input, which needs focus.

## Do not

- Do not add a toolkit, a widget crate or icons from JetBrains; icons are redrawn or from permissive sets.
- Do not invent a layout "in the spirit of platform guidelines": if PhpStorm does it differently,
  PhpStorm wins.
- Do not hard-code sizes that only fit your window.
