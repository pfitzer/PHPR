# New Project: where the code runs

Reference: the behavior wanted by the maintainer (ADR 0003, ticket #88). It was **not** checked
against a running PhpStorm yet; the points below that differ from PhpStorm's dialog are listed
under "Differences".

Implementation: `crates/phpr-ui/src/window/new_project_dialog.rs` (dialog),
`crates/phpr-project/src/wsl_distros.rs` (distributions, folders).

## Behavior

| Aspect | PHPR |
|---|---|
| Open | `New Project` button on the Welcome screen |
| Target | `Runs on:` with `Local` and `WSL`; `Tab` switches. `Local` starts in the home folder |
| Distributions | `WSL` lists the running distributions (`wsl.exe --list --running --quiet`, Docker Desktop's own ones left out) and shows the home folder of the first one. A click on a name switches. Without one: `No running WSL distribution found.` |
| Browsing | The subfolders of the shown folder, sorted without regard to case, in the file system of the distribution (`\\wsl.localhost\<distro>\...`). `Up`/`Down` select, `Right` or a double click goes into the folder, `Left`, `Backspace` or the arrow button goes up (not above the root of a distribution) |
| Open | `Open` or `Enter` opens the selected folder, or the shown one when nothing is selected, as the project (trust question first). A WSL path makes it a WSL project (ADR 0003) |
| Close | `Escape` or `Cancel` |
| Listing | Runs on a background task; an answer to an older request is dropped. A folder that cannot be read shows the error |

## Differences

- Only existing folders can be opened; creating a new project folder, project templates and a
  `Docker` target are not there yet.
- Stopped distributions are not listed (as asked in the ticket); opening a `\\wsl.localhost\...`
  path by hand still works.
