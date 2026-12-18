# Main window

Parity reference for ticket #5. Implementation: `crates/phpr-ui` (`MainWindow`, `Theme`,
`metrics`), started by `phpr-app`.

```
cargo run -p phpr-app                      # Darcula
cargo run -p phpr-app -- --theme light     # IntelliJ Light   (or PHPR_THEME=light)
```

| Darcula | Light |
|---|---|
| ![Darcula](images/main-window-darcula.png) | ![Light](images/main-window-light.png) |

## Reference

- Product: PhpStorm 2026.3 (build 263.7307.352), Windows, and RustRover 2026.3
  (same JetBrains platform UI) for measuring the layout of the running window.
- Colors: the theme resources shipped with the product, read locally (same method as
  `php-highlighting.md`): `themes/darcula.theme.json`, `themes/Light.theme.json` with its parent
  `themes/intellijlaf.theme.json`, and the editor schemes `Darcula`, `IntelliJ Light`
  (`themes/Light.xml`, parent `Default`). Per ticket #5 and the maintainer's decision (2026-12-02)
  PHPR uses these classic **Darcula** and **IntelliJ Light** themes, not the New UI `Dark`/`Light`
  schemes. Only color and metric values were taken, no code, icons or fonts of JetBrains.
- Metrics: *measured* = pixel measurement of a running RustRover window at 100 % scale
  (2560x1440 display, 96 DPI) along columns without text; *theme* = value in
  `darcula.theme.json`; *placeholder* = not verified yet.

## Layout

```
+--------------------------------------------------------------------------+
| File Edit View Navigate Code Refactor Run Tools Git Window Help          | menu bar 40
+----+-----------------+---------------------------------------------+----+
| S  | Project (header)| [index.php] composer.json                   | S  | tab bar 40
| t  |-----------------+---------------------------------------------+ t  |
| r  | v PHPR          |  1  <?php                                   | r  |
| i  |   v src         |  ...                                        | i  |
| p  |     index.php   |                                             | p  |
| e  |   composer.json |                                             | e  |
| 40 |  width 260      |  editor (gutter 56)                         | 40 |
+----+-----------------+---------------------------------------------+----+
| PHPR > src > index.php                          9:17  LF  UTF-8  4 spaces | status bar 32
+--------------------------------------------------------------------------+
```

| Element | Value (logical px) | Source |
|---|---|---|
| Menu bar height | 40 (43 incl. window frame) | measured |
| Tool window stripe width | 40 | measured |
| Tool window header height | 40 | measured |
| Editor tab bar height | 40 | measured |
| Selected tab underline | 3 | theme (`EditorTabs.underlineHeight.compact`) |
| Status bar height | 32 | measured |
| UI font size | 13 | placeholder (JetBrains default) |
| Editor font | JetBrains Mono 13 | PhpStorm default |
| Stripe button size, project panel width, tree row height (24), editor line height (20), gutter width | see `metrics.rs` | placeholder |

Main menu: File, Edit, View, Navigate, Code, Refactor, Run, Tools, Git, Window, Help (the Laravel
menu only exists for Laravel projects and is not part of the skeleton; RustRover's additional
"Build" menu is not in PhpStorm).

## Color tokens

Token file: `crates/phpr-ui/themes/darcula.json` and `light.json` (embedded, validated by tests).
`derived` marks values for which the theme files define no entry; they reuse the closest verified
color and must be checked against PhpStorm.

| Token | Darcula | Light | Source key |
|---|---|---|---|
| `ui.background` | `#3C3F41` | `#F2F2F2` | `*.background` / `panel` (Light: `grey15`) |
| `ui.foreground` | `#BBBBBB` | `#000000` | `*.foreground` |
| `ui.selection_background` | `#4B6EAF` | `#2675BF` | `*.selectionBackground` (Darcula: `os.windows`) |
| `ui.selection_foreground` | `#DEDEDE` | `#FFFFFF` | `*.selectionForeground` |
| `ui.border`, `menu_bar_border`, `tab_border` | `#515151` | `#D1D1D1` | `MenuBar.borderColor`, `Separator.separatorColor` (Light: `grey09`, `EditorTabs.borderColor`) |
| `ui.popup_background` | `#3C3F41` | `#FFFFFF` | `PopupMenu.translucentBackground` / `Popup.background` |
| `ui.popup_border` | `#616161` | `#ABABAB` | `Popup.borderColor` (Light: `grey05`) |
| `ui.menu_separator` | `#515151` | `#D9D9D9` | `Menu.separatorColor` (Light: `lightBorder` = `grey11`) |
| `ui.menu_accelerator_foreground` | `#BCBCBC` | `#808080` | `MenuItem.acceleratorForeground` (Light: `grey02`) |
| `ui.menu_disabled_foreground` | `#777777` | `#8C8C8C` | `MenuItem.disabledForeground` (Light: `disabledForeground` = `grey03`) |
| `ui.hover_background` | `#4C5052` | `#DFDFDF` | `ActionButton.hoverBackground` |
| `ui.pressed_background` | `#5C6164` | `#D1D1D1` | `ActionButton.pressedBackground` |
| `ui.stripe_button_hover_background` | `#4C5052` (derived) | `#55555528` | Light: `ToolWindow.Button.hoverBackground` |
| `ui.stripe_button_selected_background` | `#5C6164` (derived) | `#55555555` | Light: `ToolWindow.Button.selectedBackground` |
| `ui.tool_window_background` | `#3C3F41` | `#FFFFFF` | Light: `ToolWindow.background` (IntelliJ Light override) |
| `ui.tool_window_header_background` | `#3B4754` | `#E2E6EC` | `ToolWindow.Header.background` |
| `ui.tool_window_header_inactive_background` | `#3C3F41` | `#F2F2F2` | `ToolWindow.Header.inactiveBackground` |
| `ui.tab_bar_background` | `#3C3F41` | `#F2F2F2` | `EditorTabs.background` |
| `ui.tab_selected_background` | `#4E5254` | `#FFFFFF` | `EditorTabs.underlinedTabBackground` |
| `ui.tab_selected_underline` | `#4A88C7` | `#4083C9` | Darcula: `TabbedPane.underlineColor`; Light: `EditorTabs.underlineColor` |
| `ui.tab_hover_background` | `#4C5052` (derived) | `#00000019` | Light: `EditorTabs.hoverBackground` |
| `ui.status_bar_background` | `#3C3F41` | `#F2F2F2` | `StatusBar.background` |
| `ui.status_bar_border` | `#464646` | `#D1D1D1` | `StatusBar.borderColor` |
| `ui.status_bar_hover_background` | `#4C5052` | `#DFDFDF` | `StatusBar.hoverBackground` |
| `ui.tree_background` | `#3C3F41` | `#FFFFFF` | `Tree.background` |
| `editor.background` | `#2B2B2B` | `#FFFFFF` | scheme `TEXT` background |
| `editor.foreground` | `#A9B7C6` | `#080808` | scheme `TEXT` foreground |
| `editor.caret` | `#BBBBBB` | `#000000` | `CARET_COLOR` |
| `editor.caret_row` | `#323232` | `#FCFAED` | `CARET_ROW_COLOR` |
| `editor.gutter_background` | `#313335` | `#F2F2F2` | `GUTTER_BACKGROUND` |
| `editor.line_numbers` | `#606366` | `#ADADAD` | `LINE_NUMBERS_COLOR` |
| `editor.line_numbers_caret_row` | `#A4A3A3` | `#ADADAD` | `LINE_NUMBER_ON_CARET_ROW_COLOR` (Light: falls back to `LINE_NUMBERS_COLOR`) |
| `editor.selection_background` | `#214283` | `#A6D2FF` | `SELECTION_BACKGROUND` |
| `editor.indent_guide` | `#373737` | `#E6E6E6` | `INDENT_GUIDE` (Light: inherited from `Default`) |

Syntax colors are in `php-highlighting.md` (`phpr-syntax`).

## Fonts

- Editor: **JetBrains Mono** v2.304 (Regular, Bold, Italic, Bold Italic), SIL Open Font License 1.1,
  bundled in `crates/phpr-ui/assets/fonts/` with `OFL.txt`, registered at start-up.
- UI text: the platform default font of GPUI. PhpStorm uses the system font in the classic UI and
  Inter in the New UI; which one PHPR bundles is an open decision (Inter is also OFL).

## HiDPI

All sizes are logical pixels; GPUI scales them with the display's scale factor. Verified at 100 %
(scale factor 1.0) only; 125/150/200 % and multi-monitor changes are in the manual checklist of
`docs/benchmarks/editor-performance.md`.

## Not yet implemented / known gaps

- Window header: on Windows, and on Linux without server-side decorations (GNOME on Wayland), the
  menu bar is the title bar, with window buttons, drag to move, double-click to maximize and a
  window menu on right-click. Linux follows the desktop's button layout. Elsewhere the native title
  bar stays. Modelled on the PhpStorm New UI header from the descriptions in #140 and #27; button
  sizes and the Windows close colors are placeholders, not measured. After the menus the header shows the project widget (letter tile, name, drop-down arrow) and,
  in a Git repository, the branch widget, which opens the branch popup (#27; PhpStorm New UI shows
  no window title there, the system title stays `Project – file`). The project widget opens a
  popup (#420) that lists the recent projects (folder name, path muted, the open project marked
  with a check mark) followed by `Open...`, `New Project...` and `Clone Repository...`; typing
  filters, `Enter` or a click chooses, `Escape` closes. Choosing a project opens it in this window
  (the "Confirm Window to Open Project in" setting does not exist yet).
- Placeholders: stripe buttons and the tree use letters instead of icons (see `project-view.md`
  and `editor-view.md`), the
  most menu items do nothing yet, there is no toolbar/navigation bar row, only the Project tool window has content (see
  `tool-windows.md`).
- Tokens marked `derived` and the metrics marked *placeholder* are unverified.
- Only the 13 px UI font size is used; fractional scaling of text is up to GPUI.
