# Links in the Terminal

Reference: PhpStorm Terminal tool window (`ActivateTerminalToolWindow`, `Alt+F12`), ticket #422.

## Behavior

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Hover | While `Ctrl` (`Cmd` on macOS) is held, a link under the mouse is underlined and the pointer becomes a hand | Same; the underline uses the hyperlink color of the theme (`#5394EC` Darcula, `#2470B3` Light) |
| `Ctrl+Click` on a URL | Opens it in the default browser | Same (`http://`, `https://`, `file://`) |
| `Ctrl+Click` on a file path | Opens the file in the editor, at `:line[:column]` if the text has one | Same; also `(line)` and ` on line N` after absolute paths, as in the Run window |
| Plain click | Selects text, no link is followed | Same |
| Paths | Only paths of existing files are links | Same; relative paths start in the folder the shell was started in |
| Wrapped lines | A link that the terminal wrapped is one link | Same, up to 8 lines |
| WSL | Linux paths of a WSL shell open the file of the distribution | Linux paths are mapped to `\wsl.localhost\<distro>\...` for a shell started in a distribution |

## Not covered

- OSC 8 hyperlinks written by programs.
- `cd` inside the shell: relative paths keep resolving against the folder the tab was started in.
- The exact hyperlink colors are taken from the editor color schemes, not measured in PhpStorm.
