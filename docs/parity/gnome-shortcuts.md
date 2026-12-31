# Shortcuts that GNOME takes

GNOME handles its own shortcuts before a program sees the key. Where it uses the same keys as
PhpStorm's default keymap (`keymap.md`), the action in PHPR does not run. PhpStorm has the same
problem; PHPR keeps its shortcuts, as PhpStorm does.

## Reference

- PhpStorm: [Troubleshooting problems with keyboard shortcuts](https://www.jetbrains.com/help/phpstorm/keyboard-shortcuts-troubleshooting.html)
  names conflicts on Ubuntu and says that no predefined keymap is free of them. The advice there is
  to reassign shortcuts. A notification of the IDE about them is not mentioned.
- GNOME: the defaults in the settings schemas of
  [gsettings-desktop-schemas](https://gitlab.gnome.org/GNOME/gsettings-desktop-schemas) (50.0, as
  packaged by Ubuntu) and of [mutter](https://gitlab.gnome.org/GNOME/mutter) (development version of
  December 2026). The defaults of
  [gnome-shell](https://gitlab.gnome.org/GNOME/gnome-shell) and
  [gnome-settings-daemon](https://gitlab.gnome.org/GNOME/gnome-settings-daemon) were compared too
  and have no conflict.

The lists come from comparing these defaults with the keymap of PHPR, not from trying the keys on a
GNOME desktop. Other versions, distributions and extensions can have other defaults.

## Conflicts with the defaults of GNOME

The keys are in `org.gnome.desktop.wm.keybindings`, except `switch-to-session-7`, which is in
`org.gnome.mutter.wayland.keybindings`.

| Shortcut | Actions in PHPR | GNOME setting | What GNOME does |
|---|---|---|---|
| `ctrl alt LEFT` | `Back` | `switch-to-workspace-left` | Switch to the workspace on the left |
| `ctrl alt RIGHT` | `Forward` | `switch-to-workspace-right` | Switch to the workspace on the right |
| `ctrl alt UP` | `PreviousOccurence` | `switch-to-workspace-up` | Switch to the workspace above |
| `ctrl alt DOWN` | `NextOccurence` | `switch-to-workspace-down` | Switch to the workspace below |
| `ctrl alt shift LEFT` | `MoveElementLeft`, `ResizeToolWindowLeft` | `move-to-workspace-left` | Move the window one workspace to the left |
| `ctrl alt shift RIGHT` | `MoveElementRight`, `ResizeToolWindowRight` | `move-to-workspace-right` | Move the window one workspace to the right |
| `ctrl alt shift UP` | `VcsShowPrevChangeMarker`, `ResizeToolWindowUp` | `move-to-workspace-up` | Move the window one workspace up |
| `ctrl alt shift DOWN` | `VcsShowNextChangeMarker`, `ResizeToolWindowDown` | `move-to-workspace-down` | Move the window one workspace down |
| `alt F7` | `FindUsages` | `begin-move` | Move the window |
| `alt F8` | `EvaluateExpression` | `begin-resize` | Resize the window |
| `alt F10` | `ShowExecutionPoint` | `toggle-maximized` | Maximize or restore the window |
| `ctrl alt F7` | `ShowUsages` | `switch-to-session-7` | Switch to virtual terminal 7 (Wayland) |

## Conflicts on Ubuntu named by JetBrains

These are not in the schemas above, so they depend on the Ubuntu version; the setting that causes
them was not looked up. `Settings | Keyboard | View and Customize Shortcuts` shows whether they are
in use.

| Shortcut | Actions in PHPR | What Ubuntu does |
|---|---|---|
| `ctrl alt S` | `ShowSettings` | Shade the window |
| `ctrl alt L` | `ReformatCode` | Lock the screen |
| `ctrl alt T` | `SurroundWith` | Open a terminal |

## How to free a shortcut

- `Settings | Keyboard | View and Customize Shortcuts`: choose the entry and press `Backspace` to
  disable it, or press other keys. Not every setting above is listed there.
- Or in a terminal. This shows the keys of a setting, disables it, and sets it back to the default:

  ```
  gsettings get org.gnome.desktop.wm.keybindings begin-move
  gsettings set org.gnome.desktop.wm.keybindings begin-move "[]"
  gsettings reset org.gnome.desktop.wm.keybindings begin-move
  ```

- A setting can have several shortcuts. To keep the others, set the list without the one that is in
  the way, for example:

  ```
  gsettings set org.gnome.desktop.wm.keybindings switch-to-workspace-left "['<Super>Page_Up', '<Super><Alt>Left']"
  ```

## No hint in the program

PHPR does not show a hint about these conflicts: the documentation of PhpStorm mentions none, and
PHPR never receives the keys, so it could only guess from the settings of the desktop.
