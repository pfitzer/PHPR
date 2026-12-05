# Find and Replace in the current file

Reference: PhpStorm's default keymap for the shortcuts; the behavior follows general knowledge of
the IntelliJ Platform editor and was **not compared side by side**.

| Shortcut | Action id | Behavior |
|----------|-----------|----------|
| Ctrl+F | `Find` | Opens the bar with the selected text, else the previous search. |
| Ctrl+R | `Replace` | The bar with a replacement field. |
| F3 / Shift+F3 | `FindNext` / `FindPrevious` | Next / previous match; opens the bar if there is none. |
| Enter / Shift+Enter | | In the find field: next / previous match. In the replace field Enter replaces. |
| Ctrl+Alt+Enter | | Replace All (one undo step). |
| Alt+C, Alt+W, Alt+X, Alt+E | | Match case, words, regex, in selection. |
| Up / Down | | Earlier searches (kept until PHPR closes). |
| Escape | | Closes the bar. |

Matches are highlighted and counted (up to 10,000) and follow edits. A selection of several lines
when opening restricts the search to it. In regex mode `$1` groups are expanded. The search engine
is the one of Find in Files (`phpr-project`).

## Known deviations

- No marks on the scrollbar.
- Escape only closes the bar while the bar has the focus.
- The text fields do not support input method composition.
- Alt+E for "In Selection" is PHPR's own choice.
- The whole file is searched again after every edit.
