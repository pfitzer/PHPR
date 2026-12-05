# Terminal (#135, #90, #136)

## Reference

Terminal tool window, `Alt+F12` (`ActivateTerminalToolWindow`), anchored at the bottom. Header:
title `Terminal`, tabs (the first one `Local`, with a close button), `+` and a menu of shells
(observed by the maintainer in PhpStorm with a WSL project). The shell starts in the project
directory (`Settings | Tools | Terminal | Start directory`).

The 16 console colors are those of PhpStorm's `Default` (used by IntelliJ Light) and `Darcula`
color schemes.

From the installed PhpStorm: `Terminal.NewTab` is `Ctrl+Shift+T`, `Terminal.CloseTab` uses the
shortcut of `CloseContent` (`Ctrl+F4`), a local tab is named `Local`, and the actions are called
`Rename Session` and `Open in Terminal`.

## Tabs

- `+` or `Ctrl+Shift+T` opens another shell **in the project directory**. Names are `Local`,
  `Local (2)` and so on; a closed tab's name is used again.
- `x` or `Ctrl+F4` closes a tab; the last one closes the tool window. `exit` closes its own tab.
- Click a tab to switch, or `Alt+Left`/`Alt+Right` (with one tab these keys go to the shell).
- Double click renames a tab: typing replaces the name, `Enter` keeps it, `Escape` does not.
- Right click in the Project view, `Open in Terminal`: a new tab in that folder, for a file in
  its folder. In WSL projects in the distribution's shell.
- Opening another project closes all tabs.

## Behavior in PHPR

- Opening the tool window starts a shell **in the project directory**, without a project in the
  home directory. Opening another project ends the shell; a visible terminal starts again there.
- A project inside WSL gets the user's login shell of **exactly that distribution**, in the
  project's Linux path. A configured Windows shell does not apply to it.
- Otherwise Windows PowerShell on Windows and `$SHELL` elsewhere. Another program can be set as
  `terminal.shell_path` in the settings file (no settings page yet).
- Hiding the tool window keeps the shell. Closing its tab, `exit`, or closing the
  application ends it.
- Keys go to the shell, except the tab shortcuts above, `Alt+F12`, `Ctrl+Shift+F12`, `Shift+Escape` and `Alt+<digit>`.
- `Ctrl+C` copies a selection and interrupts without one; `Ctrl+Shift+C` only copies. `Ctrl+V`
  and `Shift+Insert` paste. `Shift+PageUp`/`PageDown` and the mouse wheel scroll through up to
  10,000 lines.
- Dragging with the mouse selects text.

## Not there yet

- The shell menu (#137).
- Reordering tabs, a tab context menu, and other entries in the Project view's context menu.
- Programs cannot use the mouse; no double click selection, search or clickable links.
- The wheel does not scroll inside full screen programs.
- No display of text being composed with an input method (#11).
- A shell that ends at once (for example a missing distribution) closes the tool window without
  showing its message.

## Not compared with PhpStorm

Which shortcuts stay active, where `Escape` goes (here: to the shell), fonts and spacing, the
context menu.
