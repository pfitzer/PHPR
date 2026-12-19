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
- The listener binds `127.0.0.1:9003`; for a project in WSL or with a Docker target `0.0.0.0:9003`,
  because WSL 2 in its default network mode cannot reach the loopback address of Windows (ADR 0007)
  and a container on Linux reaches only the bridge of the host, not its loopback address (#460). `PHPR_DEBUG_ADDR`
  (`host:port`) overrides it. Connections from public addresses are closed; local, private and
  link-local networks (containers, WSL, a LAN) are allowed.
- When Xdebug connects, a saved path mapping that covers the entry script starts the session at
  once. Otherwise `Incoming Connection From Xdebug` asks (see below). One session at a time;
  another connection is closed. A connection with no project open is closed.
- The breakpoints are sent, the script runs and stops on the first breakpoint: the file opens at
  that line, which is highlighted in the execution color; the status bar shows `Debugging: file:line`.
- `F9` runs on to the next breakpoint or to the end; `Ctrl+F2` ends the session (the script runs on
  without a debugger). Setting or removing a breakpoint while stopped reaches Xdebug at once.

## Starting a script with the debugger (#369)

`Debug` (`Shift+F9`), `Debug Current File` (`Ctrl+Shift+F9`) and `Debug...` (`Alt+Shift+F9`) start a
run configuration with Xdebug options that connect to PHPR, so that no `php.ini` or browser
extension is needed; see [run.md](run.md#debug-369).

## Xdebug in a container (#459)

Reference: PhpStorm 2026.3 resources (`PhpBundle.properties` of the PHP plugin). PhpStorm says
`Xdebug extension is not installed` (a notification) and has `Validate Debugger Configuration on
Web Server` (`php.web.server.validation.*`), which lists `xdebug.client_host` (Xdebug 3) and says
that the value must be reachable from the server. Not compared on screen with a running PhpStorm.

- For a project with a Docker target, `Debug` first asks PHP in the container whether the
  extension is loaded (`php -r "echo extension_loaded('xdebug') ..."`, off the UI thread). A clear
  `no` stops the start and the Run window says `Xdebug extension is not installed in the compose
  service web: ...` (PhpStorm only warns; PHPR does not start a script that cannot be debugged,
  and `Run` is not affected). An answer that is not a clear `no` lets the run go on.
- If Xdebug is loaded but no connection arrived five seconds after the start, the Run window lists
  what to check: `xdebug.mode=debug` and `xdebug.client_host=host.docker.internal` (which PHPR
  passes), `extra_hosts` for Linux, the port and the address PHPR listens on, and on Linux the
  rule `sudo ufw allow from 172.16.0.0/12 to any port 9003 proto tcp` for a firewall. The status
  bar message points to the Run window. No hint is given if a connection came, if another run was
  started, or if the run did not start.
- PHPR does not install Xdebug.

## `Incoming Connection From Xdebug` (#243)

Layout and texts are from a screenshot of PhpStorm 2026.3 (Darcula).

- Shown when a script connects and no saved mapping covers its file. The script waits for the answer.
- `Server name:`, `Server port:`, `Request URI:` (from `$_SERVER` of the script, empty for a
  script on the command line) and `File path on server:` (the entry script as Xdebug reports it).
- `Configure Local File Path` with the radio buttons `Import mappings from deployment` (greyed out)
  and `Manually choose local file or project`. Below, `Select a project or a file to debug`: the
  files of the project with the name of the file on the server, the one that shares most of its path
  first. `Up` and `Down` choose, a double click or `Enter` accepts.
- `Accept` (default button) saves the mapping and starts the session: the chosen file and the
  server's file are the same, so what lies above their common tail is the mapping
  (`/app/public/index.php` and `C:\shop\public\index.php` give `/app` = `C:\shop`). When the file
  names differ the two files are mapped to each other. `Ignore` (`Esc`) lets the script run without
  the debugger, this once. `Disable Debug Listening` does that and stops listening.
- Saved mappings are used for every later connection; `Run | Debug Path Mappings...` lists and removes
  them.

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
- Xdebug evaluates code in the innermost frame only. A plain variable path (`$a`, `$this->items`,
  `$a['x']`, `$_SESSION['cart']`) is not run but read, from the chosen frame, with `property_get`;
  such a value has an expression of its own, so its children can be opened and loaded in pages.
  Any other expression runs in the innermost frame and shows only the children that came with it.
  A variable that is not defined says so (Xdebug cannot tell that from a failure).
- **The evaluate bar** (#248) is the line above the variables: `Evaluate expression (Enter) or add
  a watch (Ctrl+Shift+Enter)`, the text of PhpStorm 2026.3 (checked on a screenshot). Click it to
  type. `Enter` evaluates; the result is the first line of the list, named `result`, and can be
  opened. `Ctrl+Shift+Enter` adds the text as a watch and empties the bar; `Esc` leaves the bar.
- **Watches** are the third pane of the Debug window. They are trees like the variables: a watch of
  an object or array opens, `... more` loads the next page. `+` asks for an expression (the dialog in
  its `Add Watch` form), `x` removes one, `Delete` removes the chosen one, a double click edits it
  in place (`Enter` saves, `Esc` cancels). The values are asked for again at every stop and when
  another frame is chosen. The expressions are saved per project folder in the settings.
- **Context menu of a variable** (right click, in the variables, the result and the watches): `Add
  to Watches` (for a value that has an expression), `Copy Value` (the value without its `{type}`,
  a string without its quotes) and, on a watch, `Remove Watch`.
- With the script stopped, resting the mouse on a variable in the editor for 0.4 s shows its value
  in a popup (`$this->items` for the word `items` of `$this->items`); it goes when the mouse moves
  on or leaves the editor. Only variables and property chains are shown: nothing that calls a
  function or method is ever run by hovering.

## Known deviations

- No `Settings | PHP | Servers` page: the mappings are saved per project and can be looked at and
  removed in `Run | Debug Path Mappings...` (a PHPR action, `PhprDebugPathMappings`); they are not
  edited, only added when a connection is accepted and removed there.
- `Incoming Connection From Xdebug` shows the server, port and request URI read from `$_SERVER`
  and cannot change them (PhpStorm creates a named server from them). The server name, port and
  URI are shown for information; the mapping is what is saved.
- The dialog lists only the files of the project that have the name of the file on the server
  (PhpStorm shows the project tree). `Import mappings from deployment` is shown greyed out: PHPR
  has no deployment configurations.
- No toolbar button (PHPR has no main toolbar yet), no `View Breakpoints` dialog, no conditional,
  exception or temporary breakpoints, no disabled breakpoints, no breakpoint tooltip.
- A breakpoint changed while the script runs reaches Xdebug at the next stop.
- A stopped script is shown only when its file is in the project.
- The Debug window has no `Console` tab, no `Threads` or `Watches` panes, no `Force Step Into`,
  `Smart Step Into`, `Pause Program`, `Mute Breakpoints` or `Rerun`, and no inline values in the
  editor. (The `Watches` pane is a pane of its own, not a part of the variables list.)
  The user-defined constants of Xdebug's third context are not shown, and the empty
  superglobals cannot be shown (PhpStorm's `Hide Empty Superglobals` toggle is not offered; they are
  always hidden, which is PhpStorm's default). The variables have no type icons, and PhpStorm's
  `{string[3]}` form for a list of strings is shown as a plain array.
- The buttons use Lucide icons, not PhpStorm's.
- No `Set Value` (out of scope of #189), no `Quick Evaluate Expression` (`Ctrl+Alt+F8`), no code
  fragment mode in the dialog, no completion in the expression field.
- Watches cannot be added from the editor's context menu or by dragging, and are not reordered.
  The result of an expression that is not a variable path (a call, a calculation) shows only the
  children that came with it, one level, because Xdebug gives such a value no expression to ask for
  more. The bar has no completion and no history.
- The context menu has fewer items than PhpStorm's (no `Set Value`, `Jump to Source`, `Mark
  Object`, ...); the items were not read from the installation, only the names `Add to Watches` and
  `Copy Value` follow PhpStorm.
- The value on hover is a plain list of lines, not a tree, and does not follow `Ctrl+hover`
  (PhpStorm's `Quick Evaluate` selection) or an editor selection.
