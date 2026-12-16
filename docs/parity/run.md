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
| Environment | Variables of the configuration | `NAME=value` pairs added to the environment |
| Where configurations live | In the project (`.idea`) | In the user's settings per project, not in the repository: a project cannot choose what PHPR starts |
| Trust | | Only a trusted project runs scripts; otherwise the status bar says so |

## Configurations

A configuration is saved in `settings.json` under `run_configurations["<project folder>"]`:
`name`, `script` (absolute or relative to the working folder; empty to run the arguments alone,
`-r 'echo 1;'`), `arguments` (separated by spaces, `'...'` and `"..."` keep them together),
`working_directory` (empty: the project folder) and `environment` (a list of `name`/`value`).
`selected` is the one that `Shift+F10` starts.

## Known deviations

- No `Edit Configurations...` dialog yet (#368): configurations are made by `Run Current File`
  and changed in the settings file.
- The debugger does not start a configuration yet (`Shift+F9`, #369); `Run | Start Listening for
  PHP Debug Connections` still waits for an Xdebug client.
- No run widget in the header, no `PHP Built-in Web Server` configuration, no console input (the
  script gets an empty standard input), no colors from ANSI escapes, no search in the output.
- Stop ends the process; for a project in WSL it ends `wsl.exe`, which ends the process of the
  distribution as long as it has not detached itself.
- A configuration that is running is ended by a new run, without asking.
