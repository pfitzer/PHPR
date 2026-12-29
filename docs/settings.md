# Settings storage

Implemented in `crates/phpr-settings` (ticket #24). PHPR uses its own format and never reads or writes
JetBrains files (PhpStorm keeps global settings in `options/*.xml` and project settings in `.idea/`).

## Location

| Platform | Directory |
|---|---|
| Windows | `%APPDATA%\PHPR` |
| macOS | `~/Library/Application Support/PHPR` |
| Linux | `$XDG_CONFIG_HOME/phpr`, else `~/.config/phpr` |

`PHPR_CONFIG_DIR` overrides the directory on every platform (useful for tests and portable installs).
The file is `settings.json`.

## Log files

| Platform | Directory |
|---|---|
| Windows | `%LOCALAPPDATA%\PHPR\logs` |
| macOS | `~/Library/Logs/PHPR` |
| Linux | `$XDG_STATE_HOME/phpr/logs`, else `~/.local/state/phpr/logs` |

`PHPR_LOG_DIR` overrides the directory; with `PHPR_CONFIG_DIR` set, the logs are in its `logs`
folder. `Help | Show Log in File Manager` opens it. There is one file per day (UTC),
`phpr-YYYY-MM-DD.log`, continued in `.2.log` and so on above 10 MB. Files older than 14 days are
deleted, and the oldest ones when all together exceed 50 MB. `PHPR_LOG` filters the console and
the files alike. A panic is logged with its location and a backtrace. Logs stay on this machine;
they can contain paths of your projects.

## Content (format version 1)

```json
{
  "version": 1,
  "theme": "light",
  "window": { "x": 640.0, "y": 296.0, "width": 1280.0, "height": 800.0, "maximized": false },
  "layout": {
    "tool_windows": { "Project": { "visible": true, "size": 260.0 }, "Terminal": { "visible": false, "size": null } },
    "status_bar": true
  },
  "recent_projects": [{ "path": "/work/app", "last_opened": 1796000000 }]
}
```

- Unknown fields are ignored and missing fields use defaults.
- `editor.highlight_limit_bytes` (default 2,500,000): files above this size are shown without syntax highlighting.
- `editor.save_on_frame_deactivation` (default `true`): modified files are saved when the window loses the focus.
- `code_style.tab_size`, `code_style.indent_size` (default 4, limited to 1..16) and `code_style.use_tab_character` (default `false`): tab width and indentation (see `docs/parity/smart-typing.md`).
- `git.path` (default none) and `git.wsl_paths` (distribution to path): the git executable per system; without them `git` from the `PATH` of that system (ADR 0004).
- `git_log.tree_visible` (default `true`), `git_log.tree_width` (default 230, limited to 120..600) and `git_log.details_share` (default 0.5, limited to 0.2..0.8): the tree and the details of the `Log` tab, for all projects (see `docs/parity/git.md`).
- `trusted_projects` (default empty): folders in which git may run, subfolders included.
- `terminal.shell_path` (default none): the program the Terminal tool window runs. Without it Windows PowerShell on Windows, `$SHELL` elsewhere; projects in WSL always use the shell of their distribution.
- `project_view.preview_tab` (default `false`), `project_view.open_files_with_single_click` (default `false`), `project_view.open_directories_with_single_click` (default `false`) and `project_view.always_select_opened_file` (default `false`): the `Behavior` options of the Project view (see `docs/parity/project-view.md`). They are in the `⋮` menu of the Project view, too.
- `project_view.sort_by` (`name` default, `type`, `modified_newest_first`, `modified_oldest_first`), `project_view.folders_always_on_top` (default `true`) and `project_view.show_file_details` (default `false`): `Sort By` and `Appearance | File Details` of that menu.
- `intelligence.backend` (`phpantom` default, or `custom`): the language server that provides PHP intelligence (ADR 0002). `phpantom` is the bundled `phpantom_lsp` next to the `phpr` executable.
- `intelligence.command` (default empty): program and arguments of a `custom` backend that speaks LSP over stdio, e.g. `["node", "server.js", "--stdio"]`. For a project in WSL the command runs inside the distribution.
- `intelligence.typescript_command` (default empty): program and arguments of the server for JavaScript, TypeScript and TSX files, e.g. `["node", "server.js", "--stdio"]`. Empty: the project's TypeScript 7 or the bundled one is used (see `docs/typescript.md`). Started only in trusted projects.
- `layout.tool_windows` holds `visible` and `size` (width, or height for bottom windows) per tool window id; a window that is not listed uses its defaults.
- `theme`: set when the theme is chosen explicitly (`--theme` / `PHPR_THEME`); otherwise the saved
  value, then Darcula.
- `window`: logical pixels; for a maximized window the restore bounds. A rectangle that is tiny, not
  finite, or not reachable on any current display (for example a disconnected monitor) is ignored and
  the window opens centered.
- `recent_projects`: newest first, no duplicates, at most 50 entries. API: `Settings::add_recent_project`,
  `remove_recent_project`, `recent_projects` (used by the welcome screen later).

## Behavior

- **Saving is atomic:** write to `settings.json.tmp`, `fsync`, rename over the old file.
- **Loading never fails.** A missing file gives defaults. A file that is not valid, has the wrong shape, is
  unreadable, or was written by a newer format version is moved to `settings.json.corrupt-<unix time>`
  (never overwritten) and defaults are used; a warning is logged.
- **Migration hook:** `MIGRATIONS` is the list of functions that upgrade format version `n` to `n + 1`
  (empty while the format is at version 1). To change the format, bump `CURRENT_VERSION` and append a
  migration; tests cover the chain.
- **When the UI saves:** when the layout changes (tool windows, their sizes, status bar), on window moves and
  resizes (at most once per second) and when the window closes or Exit runs.
