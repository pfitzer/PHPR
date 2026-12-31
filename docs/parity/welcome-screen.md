# Welcome screen and recent projects

Reference: PhpStorm 2026.3 Welcome window (project management view, dark theme, shown by the
maintainer for ticket #40). Implementation: `crates/phpr-ui/src/window/welcome.rs`; the list
itself is stored by `phpr-settings` (`Settings::recent_projects`, ticket #24).

## Behavior

| Aspect | PhpStorm | PHPR |
|---|---|---|
| When it shows | No project open | No project, no file and no diff open. Without arguments PHPR reopens the most recent project that still exists, so the screen shows on a first start or when none of the recent folders exists |
| Recent projects | Newest first; a colored square with one or two initials, the name, the path below it | same. The color is derived from the path (stable), the home folder is shortened to `~` |
| Search | `Search projects` field | Typing filters; every word has to occur in the name or the path (case-insensitive); `Escape` clears it |
| Keyboard | `Up`/`Down`, `Enter` | same; the first row is selected, a new search selects the first match |
| Open | `Open` button, native folder picker | `Open` button runs `File | Open...` |
| Messages | Not compared | The screen has no status bar; it shows for a few seconds while there is a message, for example that the folder picker could not be opened |
| Missing folder | Entry is greyed; the context menu has `Remove from Welcome Screen` | The folders are looked at on background tasks (one per project, so a slow drive does not hold up the rest); missing ones are greyed (icon, name, path). A click or `Enter` still shows a message and keeps the entry |
| Branch line | A branch icon and the branch name under the path | same, read from `.git/HEAD` (the folder or a parent, also a worktree's `.git` file) on the background task of the entry; no git is run, so it works for projects that are not trusted. A detached `HEAD` shows the first 8 digits of the commit. No line for a folder that is no repository |
| WSL projects | `(WSL: Ubuntu-24.04)` after the name, the `\\wsl.localhost\...` path | same; the distribution comes from the path |
| Context menu of an entry | `Open`, `Remove from Welcome Screen`, `Show in Explorer` | same (`Show in Files` / `Reveal in Finder` on other systems); `Open` and the file manager entry are greyed for a missing folder. `Delete` removes the selected entry. The list is saved |
| `File | Close Project` | Closes the project, shows the Welcome screen; the next start shows it too | same: tabs, terminals, Git, index and language server end; a tab in conflict with the file on disk keeps the project open |
| `File | Recent Projects` (`$LRU`; the ticket called it "Open Recent") | The recent projects with their paths, newest first, then `Clear List` and `Manage Projects…` | same, up to 10 entries, worded with the path; `Clear List` empties the list; `Manage Projects…` is not implemented |
| Reopen at start | `Reopen projects on startup` (default on) | `reopen_last_project` in the settings file (default `true`); with it off the Welcome screen shows at start. No settings dialog yet |
| `Clone Repository` | Dialog with `URL` and `Directory`; clones in the background, then opens the project | Button on the Welcome screen. `Directory` starts as `~/PhpstormProjects` and follows the repository name of the URL until it is edited; the `…` button picks the parent folder. `Enter` clones, `Escape` closes (while cloning it cancels), `Tab` changes the field. The progress line of git is shown, a failure shows what git said, a cancelled or failed clone leaves no folder behind. The clone opens as the project (the trust question comes first). Credentials come from the user's credential helper, nothing is asked on a terminal |
| `New Project` | Dialog that asks where the code runs (local, WSL, ...) | Button on the Welcome screen, see [new-project.md](new-project.md) |
| Command line | `phpr <path>` | `phpr <folder or file>` opens it (existing); without arguments the last project |

## Not there yet

- `Connect to Remote`, plugin and theme
  shortcuts on the right side, the header with the home drop down.
- "Reopen the last project on start" is in the Settings dialog (#330), see [settings.md](settings.md).
- `Manage Projects…`.
