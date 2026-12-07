# Desktop integration (Linux)

Parity reference for ticket #147. Implementation: `crates/phpr-ui/src/desktop_entry.rs` (application
ID, entry text, installation), the window options in `crates/phpr-ui/src/app.rs`, and the shipped
entry `packaging/linux/io.github.pfitzer.PHPR.desktop`.

## Reference

- Product: IntelliJ platform (PhpStorm 2026.3), Linux.
- Docs: [Install IntelliJ IDEA – Create a desktop entry](https://www.jetbrains.com/help/idea/installation-guide.html)
  ("In the main menu, go to Tools | Create Desktop Entry").
- Source (read, not copied): `CreateDesktopEntryAction.java`, the template `platform-resources/src/entry.desktop`,
  `PlatformActions.xml` (`ToolsMenu`), and the texts in `ActionsBundle.properties`,
  `ApplicationBundle.properties`, `IdeBundle.properties` of
  [intellij-community](https://github.com/JetBrains/intellij-community).

## Application ID

| Item | Value |
|---|---|
| Application ID | `io.github.pfitzer.PHPR` (reverse DNS, decided by the maintainer for #147) |
| Wayland | `xdg_toplevel.set_app_id` |
| X11 | `WM_CLASS` instance and class |
| Desktop entry | `io.github.pfitzer.PHPR.desktop`, `StartupWMClass=io.github.pfitzer.PHPR` |
| Icon name | `io.github.pfitzer.PHPR` (hicolor theme, scalable SVG) |

GNOME matches a Wayland window to the desktop entry whose file name equals the application ID, and
an X11 window by `StartupWMClass`; the dock and the application switcher then show its name and
icon.

## Tools | Create Desktop Entry

| Property | PhpStorm | PHPR |
|---|---|---|
| Menu path | Tools \| Create Desktop Entry… | same |
| Action ID | `CreateDesktopEntry` | same |
| Text | `Create Desktop Entry…` | same |
| Description | `Create a desktop entry for integration with a system application menu` | same |
| Shortcut | none | none |
| Platforms | Linux and other Unix except macOS (`OS.isGenericUnix()`), only with `xdg-desktop-menu` on the `PATH` | Linux and other Unix except macOS; no external tool needed. Elsewhere the item is left out of the menu and the action is never offered |
| Dialog | "Create Desktop Entry": "You can create a desktop entry for easier access to {product} from the system menu and better desktop integration.", checkbox "Create the entry for all users (requires superuser privileges)", OK / Cancel | none (see deviations) |
| Written by | `xdg-desktop-menu install --mode user` | PHPR itself, off the UI thread |
| Entry location | user applications directory of `xdg-desktop-menu` | `$XDG_DATA_HOME/applications/io.github.pfitzer.PHPR.desktop` (`~/.local/share` when unset or relative) |
| Icon | absolute path into the installation | `$XDG_DATA_HOME/icons/hicolor/scalable/apps/io.github.pfitzer.PHPR.svg`, referenced by name |
| Exec | quoted launcher script, `%f` | the running program (quoted and escaped per the Desktop Entry Specification), `%f` |
| Repeated use | replaces the entry | replaces the entry and the icon |
| Success | notification "Desktop entry created": "You may now exit {product} and start it from the system menu. If a new menu entry is not shown, restart your login session." | message in the status area with the same text |
| Failure | notification "Desktop entry creation failed" with the cause | message "Desktop entry creation failed: {cause}" |

### Entry

PhpStorm's template keys, with the values PHPR writes:

```
[Desktop Entry]
Version=1.0
Type=Application
Name=PHPR
GenericName=PHP IDE
Comment=Develop PHP applications
Icon=io.github.pfitzer.PHPR
Exec=<program> %f
Categories=Development;IDE;
Terminal=false
StartupWMClass=io.github.pfitzer.PHPR
StartupNotify=true
```

`packaging/linux/io.github.pfitzer.PHPR.desktop` is the same entry with `Exec=phpr %f`, for packages
that install `phpr` on the `PATH`. Packages install it to `share/applications/` and
`crates/phpr-ui/assets/icons/io.github.pfitzer.PHPR.svg` to `share/icons/hicolor/scalable/apps/`.
A unit test keeps the shipped file equal to the generated entry.

## Icon

The application icon `crates/phpr-ui/assets/icons/io.github.pfitzer.PHPR.svg` is original work of
the PHPR project under the project license (Apache-2.0): a rounded square with a blue-to-teal
gradient and a white `<?` (the PHP opening tag). No JetBrains artwork is used.

## Known deviations

- No dialog and no system-wide entry: PHPR always creates the entry for the current user and does
  not ask for superuser privileges. A system-wide installation is left to packages.
- PHPR writes the files itself instead of calling `xdg-desktop-menu`, so the action is also
  available without `xdg-utils`, and it installs its own icon into the user's icon theme.
- `Name` is `PHPR`; PhpStorm uses the product name with edition and its motto as `Comment`.
- The outcome is shown as a status message, not as a balloon notification (PHPR has no
  notification system yet).

## Manual verification

1. `cargo run`, then Tools | Create Desktop Entry… — the success message appears.
2. Check `~/.local/share/applications/io.github.pfitzer.PHPR.desktop` and the icon below
   `~/.local/share/icons/hicolor/scalable/apps/`.
3. Press Super and search for "PHPR": the entry with the icon is listed.
4. Start PHPR from there (or keep the running one): the dock and Alt+Tab show "PHPR" with the icon,
   on Wayland and on X11 (`WAYLAND_DISPLAY= cargo run`; `xprop WM_CLASS` shows
   `"io.github.pfitzer.PHPR", "io.github.pfitzer.PHPR"`).
