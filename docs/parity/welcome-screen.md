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
| Missing folder | Entry is greyed | A click or `Enter` shows a message; the entry stays in the list (not greyed yet, no remove action yet) |
| `File | Close Project` | Closes the project, shows the Welcome screen; the next start shows it too | same: tabs, terminals, Git, index and language server end; a tab in conflict with the file on disk keeps the project open |
| Command line | `phpr <path>` | `phpr <folder or file>` opens it (existing); without arguments the last project |

## Not there yet

- `New`, `Clone Repository` (needs the Git tickets), `Connect to Remote`, plugin and theme
  shortcuts on the right side, the header with the home drop down.
- The setting "reopen the last project on start" (PHPR always does).
- `File | Open Recent`.
