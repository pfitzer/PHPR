# Go to Line, history and bookmarks

Reference: PhpStorm's default keymap for the shortcuts; the behavior follows general knowledge of
the IntelliJ Platform and was **not compared side by side**.

| Shortcut | Action id | Behavior |
|----------|-----------|----------|
| Ctrl+G | `GotoLine` | Popup; type `line` or `line:column`, Enter. |
| Ctrl+Alt+Left / Right | `Back` / `Forward` | Through the places the caret jumped from. |
| Ctrl+Shift+Backspace | `JumpToLastChange` | To the last edit; again for older ones. |
| Ctrl+Shift+E | `RecentLocations` | List of visited places, filtered by typing. |
| F11 | `ToggleBookmark` | Bookmark on the caret line, marked in the gutter. |
| Ctrl+F11 | `ToggleBookmarkWithMnemonic` | Asks for a digit or letter. |
| Ctrl+0 … Ctrl+9 | `GotoBookmark0` … | Jumps to the bookmark with that digit. |
| Shift+F11 | `ShowBookmarks` | Bookmarks of the project, filtered by typing. |

A move of more than five lines or into another file counts as a jump. Bookmarks move with their
lines while editing and are saved in the settings file (`bookmarks`).

## Known deviations

- Page Up/Down and large mouse selections also count as jumps.
- Places in the history do not move with edits; bookmarks do not follow changes made outside PHPR.
- Recent Locations shows one line per place and the text only for open files.
- No Bookmarks tool window, no bookmark lists or descriptions, no mnemonic shown in the gutter.
- The history is kept until PHPR closes.
