# Tool windows

Reference: PhpStorm 2026.3 (New UI arrangement of the stripes), action ids and shortcuts from
`keymaps/$default.xml`.

## Behavior

| Behavior | PhpStorm | PHPR |
|---|---|---|
| Stripe buttons | Left stripe: left-anchored windows on top, bottom-anchored below; right stripe: right-anchored windows | same (letters instead of icons) |
| Click on a button | Shows and focuses a hidden window; hides a visible one | Hidden: show + focus. Visible and focused: hide. Visible without focus: focus |
| One window per anchor | Showing a window replaces the one at the same anchor (docked mode) | same |
| `Alt+1` ... | `ActivateProjectToolWindow`, `ActivateCommitToolWindow`, `ActivateStructureToolWindow`, `ActivateTerminalToolWindow` (`Alt+F12`), `ActivateProblemsViewToolWindow`, `ActivateVersionControlToolWindow` toggle like the stripe button | same actions, same shortcuts (default keymap) |
| `Shift+Escape` | `HideActiveWindow` hides the focused tool window | same |
| `Ctrl+Shift+F12` | `HideAllWindows` hides all tool windows; a second call brings them back | same |
| Resize | Drag the edge between the window and the editor; sizes are remembered | same; min 120 px, as large as the space leaves 100 px for the rest. The bottom window spans the whole width between the stripes, the side windows end above it (PhpStorm without `Widescreen tool window layout`, as seen by the maintainer) |
| Header | Title and options (Hide, ...) | Title and a Hide button (`–`); the header of the focused window uses the active header color |
| Focus | Clicking a panel focuses it, clicking the editor returns the focus | same; the focus switches the keymap context (`tool_window_focused`, `project_view_focused`) |

## Registered windows

`Project` (left, shown by default, shows the file tree, see `project-view.md`), `Commit`, `Structure` (left), `Terminal`, `Find` (search results, see `find-in-files.md`), `Problems`, `Git`
(bottom), `Database`, `Notifications` (right, no activate action). The others show
their title until their own tickets.

## Persistence

`layout.tool_windows` in `settings.json` stores `visible` and `size` per window id (see
`docs/settings.md`). Windows missing from the file use their defaults; if the file shows several
windows at one anchor, the first registered one wins.

## Gaps

- Floating/window mode, undock/dock modes and drag-and-drop between stripes (out of scope).
- Stripe tooltips with the shortcut, the options menu (gear) and the maximize action.
- Several windows at one anchor at the same time (split mode), the `Jump to Last Tool Window`
  action and `Alt+<n>` shortcuts for windows without activate action.
- The restore after `Hide All Tool Windows` is not persisted across restarts.
- Placeholder letters instead of icons; header and handle metrics are unverified.
