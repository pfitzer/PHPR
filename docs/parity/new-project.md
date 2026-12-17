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
| Target | `Runs on:` with `Local`, `WSL` and `Docker`; `Tab` switches. `Local` and `Docker` start in the home folder |
| Distributions | `WSL` lists the running distributions (`wsl.exe --list --running --quiet`, Docker Desktop's own ones left out) and shows the home folder of the first one. A click on a name switches. Without one: `No running WSL distribution found.` |
| Browsing | The subfolders of the shown folder, sorted without regard to case, in the file system of the distribution (`\\wsl.localhost\<distro>\...`). `Up`/`Down` select, `Right` or a double click goes into the folder, `Left`, `Backspace` or the arrow button goes up (not above the root of a distribution) |
| Docker | The folder is one of this system (ADR 0010). `Tools in:` chooses a Compose service (listed with `docker compose config --services` in the shown folder), a container (all of the daemon, stopped ones marked) or an image. The line below says where the container sees the folder (`Folder in the container: /app`, read from the bind mounts of the service or container; an image gets the folder mounted at `/app` per command). A folder the container does not mount is refused. A volume over a folder inside it (`/app/vendor`) is a warning: what the container has there is not in the folder, so it is not indexed. `Open` saves the choice with the project (in the user's settings, never in a project file). Failures are named: Docker not installed, daemon not running, no Compose file |
| Open | `Open` or `Enter` opens the selected folder, or the shown one when nothing is selected, as the project (trust question first). A WSL path makes it a WSL project (ADR 0003) |
| Close | `Escape` or `Cancel` |
| Listing | Runs on a background task; an answer to an older request is dropped. A folder that cannot be read shows the error |

## Differences

- Only existing folders can be opened; creating a new project folder and project templates are not there yet. A
  project in a WSL distribution cannot be combined with Docker yet. PhpStorm configures Docker as
  a CLI interpreter in `Settings | PHP`, not in a dialog for new projects; the container is
  also changed later in the Settings dialog (#391). Nothing runs in the container yet: the Run
  window and Terminal use it with their own tickets.
- Stopped distributions are not listed (as asked in the ticket); opening a `\\wsl.localhost\...`
  path by hand still works.
