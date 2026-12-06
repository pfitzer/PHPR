# Debugging with Xdebug: breakpoints, listening, stepping and the Debug window

Tickets: #186 (decision, [ADR 0007](../adr/0007-xdebug-debugging.md)), #187 (breakpoints and
listening), #188 (stepping and the Debug tool window), #189 (expressions, watches, value on hover).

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
| `StepOver` | Step Over | `F8` | Run menu, Debug window |
| `StepInto` | Step Into | `F7` | Run menu, Debug window |
| `StepOut` | Step Out | `Shift+F8` | Run menu, Debug window |
| `RunToCursor` | Run to Cursor | `Alt+F9` | Run menu, Debug window |
| `ShowExecutionPoint` | Show Execution Point | `Alt+F10` | Run menu, Debug window |
| `ActivateDebugToolWindow` | Debug | `Alt+5` | Window menu, stripe |
| `EvaluateExpression` | Evaluate Expression... | `Alt+F8` | Run menu |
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

## The Debug tool window (#188)

- `Alt+5` or the Debug button on the bottom stripe; it also opens when a script stops. Without a
  session it says that nothing is being debugged.
- Left, a column with `Resume Program` and `Stop`. Above the two lists a row with `Show Execution
  Point`, `Step Over`, `Step Into`, `Step Out` and `Run to Cursor`. The buttons that run the script are
  greyed while it runs.
- **Frames:** the call stack, innermost first, as `function  File.php:line`. A click shows the
  frame's file and line (the execution line moves there) and its variables.
- **Variables:** a tree like PhpStorm's (checked against a screenshot of PhpStorm 2026.3):
  `$sku = "KB-100"` (a string by its quotes alone), `$quantity = {int} 1`, `$items = {array[3]}`,
  `$this = {App\Cart}`, `$c = null`. A variable with children opens on a click; its children are
  loaded then and in pages of 32 (`... more` loads the next page).
- **Superglobals** (`$_COOKIE`, `$_SERVER`, `$_SESSION`, ...) follow the locals in the same list, as
  in PhpStorm, and empty ones (`$_GET`, `$_POST` without data) are left out. Xdebug lists them in its
  own context and leaves out `$_SESSION`, so PHPR asks for `$_SESSION` by name.
- **Colors:** the `{type}` tag and counts are grey, strings green, numbers blue, `true`, `false` and
  `null` like built-in constants. PhpStorm's color scheme has no keys for the debugger's values, so
  PHPR takes the syntax colors of the theme (Darcula and IntelliJ Light) for them. The same colors
  are used in the Watches pane, the Evaluate dialog and the value on hover.
- `Run to Cursor` sets a temporary breakpoint on the caret line of the active editor and runs.
- Stepping on a frame whose file is not in the project keeps the stop but shows no line.

## Expressions, watches and the value on hover (#189)

- `Alt+F8` opens `Evaluate` while the script is stopped; it starts with the selected text. `Enter` runs
  the expression in the script, the value (and its children, as far as they came with it) is shown
  below; an error of the expression, such as a syntax error or an exception, is shown in red and the
  session goes on. `Add to Watches` under a result watches it; `Esc` closes. **Evaluating runs
  code in the debugged program**, with its side effects.
- Xdebug evaluates in the innermost frame only. For a chosen outer frame a plain variable path
  (`$a`, `$this->items`, `$a['x']`) is read from that frame; any other expression still runs in the
  innermost frame.
- `Watches` is a third pane of the Debug window. `+` asks for an expression (the dialog in its
  `Add Watch` form), `x` removes one. The values are asked for again at every stop and when another
  frame is chosen. The expressions are saved per project folder in the settings.
- With the script stopped, resting the mouse on a variable in the editor for 0.4 s shows its value
  in a popup (`$this->items` for the word `items` of `$this->items`); it goes when the mouse moves
  on or leaves the editor. Only variables and property chains are shown: nothing that calls a
  function or method is ever run by hovering.

## Known deviations

- No `Incoming Connection From Xdebug` dialog and no `Settings | PHP | Servers` page: the mapping is
  derived, not configured. ADR 0007 planned a prompt; it is left for a later ticket together with
  configurable mappings and a list of known peers.
- No toolbar button (PHPR has no main toolbar yet), no `View Breakpoints` dialog, no conditional,
  exception or temporary breakpoints, no disabled breakpoints, no breakpoint tooltip.
- A breakpoint changed while the script runs reaches Xdebug at the next stop.
- A stopped script is shown only when its file is in the project.
- The Debug window has no `Console` tab, no `Threads` or `Watches` panes, no `Force Step Into`,
  `Smart Step Into`, `Pause Program`, `Mute Breakpoints` or `Rerun`, and no inline values in the
  editor. The user-defined constants of Xdebug's third context are not shown, and the empty
  superglobals cannot be shown (PhpStorm's `Hide Empty Superglobals` toggle is not offered; they are
  always hidden, which is PhpStorm's default). The variables have no type icons, and PhpStorm's
  `{string[3]}` form for a list of strings is shown as a plain array.
- PhpStorm has an evaluate bar above the variables (`Evaluate expression (Enter) or add a watch
  (Ctrl+Shift+Enter)`); PHPR uses the `Alt+F8` dialog and the `+` of the Watches pane instead.
- The buttons use Lucide icons, not PhpStorm's.
- No `Set Value` (out of scope of #189), no `Quick Evaluate Expression` (`Ctrl+Alt+F8`), no code
  fragment mode in the dialog, no completion in the expression field.
- Watches cannot be edited (remove and add again), are not trees (one line each), cannot be
  added from the editor's context menu and are not reordered. The result of an evaluation shows only the
  children that came with it, one level, because Xdebug gives such a value no expression to ask
  for more.
- The value on hover is a plain list of lines, not a tree, and does not follow `Ctrl+hover`
  (PhpStorm's `Quick Evaluate` selection) or an editor selection.
