# Terminal (#135, #90, #136, #137, #256, #257)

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

## Shell menu

The chevron next to `+` (reference: the maintainer's PhpStorm with a WSL project).

- **WSL** (only for projects inside WSL): `bash`, `zsh` and `fish` from the distribution's
  `/etc/shells`, shown as `bash (/bin/bash)`. Started as login shells in the project directory.
- **Host**: Windows PowerShell, Command Prompt, PowerShell 7 and Git Bash if installed, and one
  entry per WSL distribution (without Docker's own). On other systems the shells of `/etc/shells`.
- **Docker** (#392, ADR 0010; only for a project with a container set in `Settings | Docker`):
  one entry, `Compose service php` / `Container x` / `Image y`, at the top of the menu. It opens a
  shell **in the container**, in the folder of the project there: `docker compose exec` for a
  running service, `compose run --rm` for a stopped one, `exec -it` for a running container,
  `run --rm -it -v <project>:<folder>` for an image; bash if the container has it, else `sh`. The
  tab is named after the service, container or image. The default `Local` tab stays the shell of
  the host (PhpStorm opens a container shell through its own menu entry too). Failures are named
  in the tab and the tab does not start a shell: the project is not trusted, Docker is not
  installed, the daemon does not run, the folder in the container is not set, a named container
  does not run. Not compared with PhpStorm; a project in WSL combined with Docker is not tested.
- The tab is named after the choice (`bash`, `Git Bash`, `bash (2)`); `+` still opens `Local`.
- Every shell starts in the project directory. Exception: a distribution **other** than the
  project's cannot see the project, its shell starts in the home directory there.
- **Command Prompt is not offered for projects in WSL.** `cmd.exe` cannot start in a share, and
  `pushd` maps a drive letter that stays after the tab is closed (measured).
- The shells are looked up when the menu opens; with a stopped distribution that takes a moment.

Deviations: no `Settings` entry (there is no settings page yet), no SSH entries, no Linux icon.
Tab names and the filter of `/etc/shells` have not been compared with PhpStorm.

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

## Scrolling (#257)

- A vertical scrollbar at the right edge shows the position in the scrollback (up to 10,000
  lines). Drag the thumb, or click the track to scroll a page towards the click. The text leaves
  its 10 px free. There is no bar on the alternate screen, which has no scrollback.
- The mouse wheel scrolls the scrollback in the shell. One notch is the system's number of lines
  (3 by default); a touchpad's small movements add up, none is lost.
- A full screen program (`less`, `vim`, `htop`: the alternate screen) gets the wheel as `Up` and
  `Down` keys, as in xterm's alternate scroll mode (application cursor keys if the program asked
  for them, nothing if it switched the mode off).
- New output while scrolled up keeps the view on the same lines; typing brings it back to the end.
- Dragging a selection above or below the terminal scrolls on every 50 ms, faster the further the
  mouse is away, and the selection grows with it. Releasing the button stops it.

Deviations: the scrollbar is always shown (no fade on hover) and uses the editor's thumb color, as
there are no IDE scrollbar colors in the theme yet. Programs that enabled mouse reporting get arrow
keys as well, not wheel reports (needs the mouse reporting ticket). Compared with PhpStorm only by
the reference above, not on screen.

## Context menu (#256)

Right click in the terminal opens `Terminal.ReworkedTerminalContextMenu`, read from the terminal
plugin of the installed PhpStorm 2026.3 (`plugin.xml`, `TerminalBundle.properties`). The menu opens
at the mouse; `Escape` or a click outside closes it. A right click keeps the selection.

| Entry | Action ID | Shortcut |
|---|---|---|
| New Tab | `Terminal.NewTab` | `Ctrl+Shift+T` |
| Close Tab | `Terminal.CloseTab` | `Ctrl+F4` |
| Copy (greyed out without a selection) | `Terminal.CopySelectedText` | `Ctrl+C`, `Ctrl+Insert` |
| Paste | `Terminal.Paste` | `Ctrl+V`, `Shift+Insert` |
| Select All | `Terminal.SelectAll` | none |
| Clear Terminal | `Terminal.ClearBuffer` | none |
| Page Up / Page Down | `Terminal.PageUp` / `Terminal.PageDown` | `Shift+PageUp` / `Shift+PageDown` |
| Line Up / Line Down | `Terminal.LineUp` / `Terminal.LineDown` | `Ctrl+Up` / `Ctrl+Down` |

- `Select All` selects the scrollback and the screen. `Clear Terminal` empties both and sends
  `Ctrl+L` so that the shell draws its prompt again (shells without that binding, such as
  `cmd.exe`, show no prompt until the next `Enter`).
- `Ctrl+Insert`, `Ctrl+Up` and `Ctrl+Down` are new; they are the terminal's, as in PhpStorm.
- The shortcut texts of `Copy`, `Paste` and `Close Tab` are those of `$Copy`, `$Paste` and
  `CloseContent`, which they share in PhpStorm; the actions are not bound a second time.

Deviations: `Find` (no terminal search yet), `Paste from History...` (the terminal does not use
the clipboard history) and the hyperlink entries (no clickable links) are not in the menu. The
menu has not been compared on screen with a running PhpStorm.

## Not there yet

- Reordering tabs, a tab context menu, and other entries in the Project view's context menu.
- `Find` and `Paste from History...` in the terminal menu.
- Programs cannot use the mouse; no double click selection, search or clickable links.
- No display of text being composed with an input method (#11).
- A shell that ends at once (for example a missing distribution) closes the tool window without
  showing its message.

## Not compared with PhpStorm

Which shortcuts stay active, where `Escape` goes (here: to the shell), fonts and spacing, the
look of the context menu and of the scrollbar.
