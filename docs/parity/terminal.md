# Terminal (#135, #90)

## Reference

Terminal tool window, `Alt+F12` (`ActivateTerminalToolWindow`), anchored at the bottom. Header:
title `Terminal`, tabs (the first one `Local`, with a close button), `+` and a menu of shells
(observed by the maintainer in PhpStorm with a WSL project). The shell starts in the project
directory (`Settings | Tools | Terminal | Start directory`).

The 16 console colors are those of PhpStorm's `Default` (used by IntelliJ Light) and `Darcula`
color schemes.

## Behavior in PHPR

- Opening the tool window starts a shell **in the project directory**, without a project in the
  home directory. Opening another project ends the shell; a visible terminal starts again there.
- A project inside WSL gets the user's login shell of **exactly that distribution**, in the
  project's Linux path. A configured Windows shell does not apply to it.
- Otherwise Windows PowerShell on Windows and `$SHELL` elsewhere. Another program can be set as
  `terminal.shell_path` in the settings file (no settings page yet).
- Hiding the tool window keeps the shell. Closing the tab `Local`, `exit`, or closing the
  application ends it.
- Keys go to the shell, except `Alt+F12`, `Ctrl+Shift+F12`, `Shift+Escape` and `Alt+<digit>`.
- `Ctrl+C` copies a selection and interrupts without one; `Ctrl+Shift+C` only copies. `Ctrl+V`
  and `Shift+Insert` paste. `Shift+PageUp`/`PageDown` and the mouse wheel scroll through up to
  10,000 lines.
- Dragging with the mouse selects text.

## Not there yet

- Several tabs (#136) and the shell menu (#137).
- Programs cannot use the mouse; no double click selection, search or clickable links.
- The wheel does not scroll inside full screen programs.
- No display of text being composed with an input method (#11).
- A shell that ends at once (for example a missing distribution) closes the tool window without
  showing its message.

## Not compared with PhpStorm

Which shortcuts stay active, where `Escape` goes (here: to the shell), fonts and spacing, the
context menu.
