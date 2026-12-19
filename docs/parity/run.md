# Run: PHP scripts, run configurations and the Run tool window

Reference: PhpStorm's `Run` menu and the `Run` tool window (`Alt+4`): `Run` (`Shift+F10`),
`Run Current File` (`Ctrl+Shift+F10`), `Rerun` (`Ctrl+F5`), `Run...` (`Alt+Shift+F10`), `Stop`
(`Ctrl+F2`) and the configurations of type `PHP Script`. The behavior follows general knowledge of
the IntelliJ Platform and was **not compared side by side**. Implementation:
`crates/phpr-project/src/run.rs` (the process), `crates/phpr-settings` (`RunConfiguration`),
`crates/phpr-ui/src/run_view.rs` and `run_output.rs` (the window, the links),
`window/running.rs` (starting), ticket #352.

| Aspect | PhpStorm | PHPR |
|---|---|---|
| `Ctrl+Shift+F10` | Runs the file in the editor | The same; the run becomes a configuration named after the file (script relative to the project) that `Run` starts next time; the configuration of the same file keeps its settings |
| `Shift+F10` | Runs the selected configuration | The same; without one it runs the current file, which creates the first configuration |
| `Ctrl+F5` | Runs again (ends the running one) | The same, with the configuration as it is saved now; the button in the window does it too |
| `Alt+Shift+F10` | Popup with the configurations | A popup `Run` with the names and `script arguments`; typing narrows it, `Enter` runs the choice and selects it |
| `Ctrl+F2` | Stops the process | Stops the script that runs in the Run window, else the debug session (as before) |
| Run window | Output, buttons, exit code | A toolbar with `Rerun` and `Stop`, the name of the configuration and the state (`Running...`, `Exit code 2`, `Stopped`); the first line is the command, the last `Process finished with exit code N` |
| Output | stdout and stderr, colored | The text as it is written, in the editor font; standard error in the error color, messages of PHPR gray; follows the end of the output; the last 50,000 lines are kept |
| Paths in the output | Links | `/app/a.php on line 3`, `a.php:12:5`, `#0 /app/b.php(34): f()` and Windows paths are links; a click opens the file at the line. In a WSL project the Linux paths are translated to `\wsl.localhost\...` first |
| Interpreter | The CLI interpreter of the project | `PhpInterpreter` (Settings | PHP, ADR 0003): the one of the system, or in a WSL project the `php` of the distribution found through the login shell and `direnv` (also a Nix PHP, #329); the script runs in the project folder |
| Docker (#393, ADR 0010) | A Docker or Docker Compose CLI interpreter | A project with a container (`Settings | Docker`) runs scripts, PHPUnit and Pest in it: `compose exec` / `exec` in a running service or container, `compose run --rm` / `run --rm` otherwise, in the folder of the working folder inside the container. The path of the script is given as the path in the container, paths in the output are translated back to files of the project and are links. Docker is asked first (off the UI thread); not trusted, Docker missing, daemon not running, and PHP missing in the container are named in the Run window |
| Environment | Variables of the configuration | `NAME=value` pairs added to the environment |
| `Shift+F9` | Debugs the selected configuration | The same: see "Debug" below |
| `Ctrl+Shift+F9` | Debugs the file in the editor | The same, as `Ctrl+Shift+F10` |
| `Alt+Shift+F9` | Popup with the configurations to debug | The popup `Debug`, as `Alt+Shift+F10` |
| Where configurations live | In the project (`.idea`) | In the user's settings per project, not in the repository: a project cannot choose what PHPR starts |
| Trust | | Only a trusted project runs scripts; otherwise the status bar says so |

## Debug (#369)

**In a container (#393):** `Debug` starts PHP with `xdebug.client_host=host.docker.internal` (shown
in the first line of the Run window) and the project folder maps to its folder in the container
(`/app` <-> the project), the same mapping Run uses. The listener binds `127.0.0.1`, which Docker
Desktop reaches (ADR 0007). PHPR does not change the user's Compose file: on Linux the container
needs `extra_hosts: ["host.docker.internal:host-gateway"]` itself. Not verified with a real Xdebug
in a container; the options and the mapping are tested against a stand-in `docker`.


`Shift+F9` does what `Shift+F10` does, and also:

- PHPR starts listening for Xdebug if it does not yet (the same listener as `Start Listening for
  PHP Debug Connections`, port 9003), and the status bar says so.
- `php` gets the options `-dxdebug.mode=debug -dxdebug.start_with_request=yes
  -dxdebug.discover_client_host=0 -dxdebug.client_host=<host> -dxdebug.client_port=<port>` in front
  of the script, so the `php.ini` of the machine does not matter for this run. `<host>` is
  `127.0.0.1`; for a project in WSL it is the address of the Windows host as the distribution
  sees it (its default gateway in the default NAT network mode), asked for before the start.
- The project folder (and the folder of a script outside it) map to themselves, in WSL to their
  Linux paths, for this run: the connection of the script is accepted without the question
  `Incoming Connection From Xdebug` and without saving a mapping. A mapping that is saved still
  comes first.
- The script stops on the breakpoints of the project; the Debug window shows; the output of the
  script goes to the Run window, which shows again with `Alt+4`. `Ctrl+F2` ends the script and
  with it the session. `Ctrl+F5` runs the last configuration again in the same mode.

Needs Xdebug 3 in the `php` that runs the script. For a project in WSL the Windows firewall must
let the distribution reach port 9003 (ADR 0007); under mirrored networking the address of the
gateway may be that of the router and `client_host` has to be set in the `php.ini`.

## Configurations

A configuration is saved in `settings.json` under `run_configurations["<project folder>"]`:
`name`, `script` (absolute or relative to the working folder; empty to run the arguments alone,
`-r 'echo 1;'`), `arguments` (separated by spaces, `'...'` and `"..."` keep them together),
`working_directory` (empty: the project folder) and `environment` (a list of `name`/`value`).
`selected` is the one that `Shift+F10` starts.

## The run widget (#368)

In the header, to the left of the window buttons (not shown without a project), from left to
right, as in PhpStorm 2026.3 (New UI, from a screenshot of the maintainer):

- the bug with the signal: **start / stop listening** for debug connections (green while it
  listens),
- the selected configuration with a drop-down arrow, `Current File` while none is selected: a
  click lists the configurations and `Edit Configurations...`; choosing one only **selects** it,
- the green **Run** button (a red **Stop** button while the script runs) and the green **Debug**
  button, which do what `Shift+F10` and `Shift+F9` do.

## Edit Configurations

`Run | Edit Configurations...` (also the last row of the drop-down) opens `Run/Debug
Configurations`: at the left the list with `+` (a new configuration), `-` and `Copy`, the one
that `Run` starts marked with a play sign; at the right the fields of the chosen one:
`Name:`, `File:` (with `...`, the file chooser; a file in the project is written relative to it),
`Arguments:`, `Working directory:` (with `...`, the folder chooser) and `Environment
variables:` as `NAME=value;OTHER=value`. `Tab` and `Shift+Tab` move between the fields, a click on
a row chooses it, `Enter` is `OK`, `Escape` cancels; nothing is saved before `OK` or `Apply`. The
configuration that is shown when `OK` is pressed is the one that `Run` starts next.

`OK` and `Apply` refuse an empty or repeated name, a working directory that does not exist and a
file that does not exist, and say which. The configurations are kept in the user's settings,
not in the project (see above).

## Known deviations

- The widget has no `⋮` menu, and the drop-down offers no `Current File` row (it is what `Run` does
  when nothing is selected) and no folders of configurations.
- Environment variables are one field, separated by `;`: a value cannot contain `;`. PhpStorm has
  a table in a dialog of its own. No `Interpreter options` and no `Before launch` list.
- Keys: no arrows in the list of the dialog; a click chooses.
- PhpStorm shows the output of a debugged script in a `Console` tab of the Debug window; here it is
  in the Run window.
- No run widget in the header, no `PHP Built-in Web Server` configuration, no console input (the
  script gets an empty standard input), no colors from ANSI escapes, no search in the output.
- Output on standard error is painted in the console's `Error output` color (Darcula `#FF6B68`,
  IntelliJ Light `#7F0000`, from PhpStorm's `Console | Error output`), not the editor's error color,
  and so is the Git console's failed commands. PhpStorm paints the console on the editor background
  (`#2B2B2B` in Darcula); PHPR keeps the tool window background (`#3C3F41`), which is why the color
  is checked for contrast there.
- Stop ends the process; for a project in WSL it ends `wsl.exe`, which ends the process of the
  distribution as long as it has not detached itself.
- A configuration that is running is ended by a new run, without asking.
