# Debugging with Xdebug: breakpoints and listening

Tickets: #186 (decision, [ADR 0007](../adr/0007-xdebug-debugging.md)), #187 (this part). Stepping and
the Debug tool window are #188, expressions #189.

## PhpStorm reference

Read from the PhpStorm 2026.3 installation (action IDs, texts, keymap, color schemes) and the
documentation, <https://www.jetbrains.com/help/phpstorm/debugging-with-php-debug.html>. Not compared
side by side with a running PhpStorm.

| Action ID | Text | Shortcut (Windows/Linux) | Where |
|---|---|---|---|
| `ToggleLineBreakpoint` | Toggle Line Breakpoint | `Ctrl+F8` | Run menu, gutter click |
| `Resume` | Resume Program | `F9` | Run menu |
| `Stop` | Stop | `Ctrl+F2` | Run menu |
| `PhpListenDebugAction` | Start Listening for PHP Debug Connections (`Stop Listening ...` while it listens) | none | Run menu (after a separator, last), toolbar |
| `ViewBreakpoints` | View Breakpoints... | `Ctrl+Shift+F8` | not in PHPR yet |

Colors (from the color schemes of the installation): the line of a breakpoint is `#3A2323` in
Darcula and `#FAEAE6` in IntelliJ Light; the line where the script stands is `#2D6099` in Darcula
and `#2154A6` with white text in IntelliJ Light. The red mark in the gutter is redrawn (a filled
circle), not PhpStorm's icon.

## Behavior in PHPR

- A click in the first 16 px of the gutter, or `Ctrl+F8`, sets or removes a breakpoint on the line:
  a red circle and a tinted line. Breakpoints are saved in the settings file per file path and move
  with their text when the file is edited; two that end up on one line become one.
- `Run | Start Listening for PHP Debug Connections` starts listening, the same item stops it. The
  status bar says `Listening for PHP debug connections on port 9003`. Nothing listens until it is
  asked to, and a project must be trusted to be opened at all.
- The listener binds `127.0.0.1:9003`; for a project in WSL `0.0.0.0:9003`, because WSL 2 in its
  default network mode cannot reach the loopback address of Windows (ADR 0007). `PHPR_DEBUG_ADDR`
  (`host:port`) overrides it. Connections from public addresses are closed; local, private and
  link-local networks (containers, WSL, a LAN) are allowed.
- When Xdebug connects, PHPR looks for the entry script's path in the project: the longest tail
  of it that exists below the project root gives the path mapping (`/app/public/index.php` and
  `public/index.php` give `/app` = the project root). Without a match the connection is closed and
  the status bar says why. One session at a time; another connection is closed.
- The breakpoints are sent, the script runs and stops on the first breakpoint: the file opens at
  that line, which is highlighted in the execution color; the status bar shows `Debugging: file:line`.
- `F9` runs on to the next breakpoint or to the end; `Ctrl+F2` ends the session (the script runs on
  without a debugger). Setting or removing a breakpoint while stopped reaches Xdebug at once.

## Known deviations

- No `Incoming Connection From Xdebug` dialog and no `Settings | PHP | Servers` page: the mapping is
  derived, not configured. ADR 0007 planned a prompt; it is left for a later ticket together with
  configurable mappings and a list of known peers.
- No toolbar button (PHPR has no main toolbar yet), no `View Breakpoints` dialog, no conditional,
  exception or temporary breakpoints, no disabled breakpoints, no breakpoint tooltip.
- A breakpoint changed while the script runs reaches Xdebug at the next stop.
- A stopped script is shown only when its file is in the project.
