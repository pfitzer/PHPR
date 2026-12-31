# Settings dialog

Tickets: #330 (dialog), #334 (paths per project). Reference: the `Settings` dialog of PhpStorm
(`ShowSettings`, `Ctrl+Alt+S`; texts of the pages from the installed PhpStorm 2026.3 where they
are quoted). Not compared on screen with a running PhpStorm.

Implementation: `crates/phpr-ui/src/window/settings_dialog.rs`. The paths are chosen by
`phpr_project::ExecutablePaths`.

## Behavior

- `File | Settings...` and `Ctrl+Alt+S` open the dialog; `Escape` or `Cancel` closes it and writes
  nothing; `Enter` or `OK` writes and closes; `Apply` writes and keeps it open. Everything is
  written to the user's `settings.json` through the settings store, on the UI thread as the other
  settings (a small file).
- Every text field takes the keyboard when it is clicked (#496): the search of the tree, the path of
  Git and PHP, the folder in the container, and `Name` and `PHP executable` of `CLI Interpreters`;
  `Tab` still goes through them.
- A tree at the left with a search field (`Tab` goes between the search and the page): the groups
  `Appearance & Behavior` (page `System Settings`), `Version Control` (page `Git`) and the page
  `PHP`. The search matches the names and what is on a page (`reopen`, `executable`, ...).
- `System Settings`: `Reopen projects on startup` (`reopen_last_project`); click or `Space`. Takes
  effect at the next start.
- `Git`: `Path to Git executable:`, `...` and `Test`.
- `PHP` (#467, ADR 0010): with a project open, `CLI Interpreter:` offers `Project Default` and the
  named interpreters the project can see, and `...` opens `CLI Interpreters`. `Project Default` is
  what the page was before: the path field, `For:` and `Test`. A local interpreter puts its path
  into the path of the project (one place for both, so `Project Default` is empty again after a
  `OK`). A Docker interpreter shows `Folder in the container:`, `Detect` and `Test`: `Detect`
  reads that folder from the bind mounts and warns when a volume covers a folder inside it
  (`/app/vendor`); `Test` runs PHP there (`exec` in a running service or container, `run --rm`
  otherwise; the project must be trusted) and shows `PHP 8.3.6 (/usr/local/bin/php) in the compose
  service php`, or why not (Docker missing, daemon not running, no PHP in the container).
  `OK`/`Apply` save the interpreter list (`php.interpreters`), the choice (`php.chosen.<key>`) and,
  for what Run, tests, `Debug` (#393) and the shell menu of the Terminal (#392) read, the
  container per project (`docker.<key>`) or the path (`php.projects.<key>`). Without a project
  the page is the path field as before.
- `CLI Interpreters` (#467): a list of the named interpreters (`+ Local`, `+ Remote...`, `-`,
  `Copy`; PhpStorm has one `+` with a menu) and, for the selected one, `Name:`, `Visible only for
  this project` and `PHP executable:` (local) or what the container is (Docker). `OK` keeps the
  list, `Cancel` or `Escape` restores it; `Enter` is `OK`, `Tab` switches between the fields.
  Names are unique; renaming an interpreter that a project uses keeps the choice, removing it
  makes the project use `Project Default` (its container stays in `docker.<key>` until the next
  `OK`).
- `Configure Remote PHP Interpreter` (#467): `Docker` (an image), `Docker Compose` (a service of
  the Compose file of the project folder) and `Container` (a running container; PHPR only, PhpStorm
  has none), the name typed or taken from the names Docker lists, `OK` adds the interpreter as
  `Docker Compose: web` (for all projects, `Visible only for this project` is off as in PhpStorm).
  Below the name (#478): `Configuration files` (Docker Compose only, above the service as in
  PhpStorm; the files separated by `;`, relative to the project folder or absolute; the services
  are listed from them, asked again when `Tab` leaves the field), `Environment variables`
  (`NAME=value;NAME2=value2`, given to every command in the container with `-e`; PhpStorm opens
  an editor dialog for them) and `PHP interpreter path` (`php`; used for Run, tests, `Test` and
  Debug). `Tab` goes through the fields, a click chooses one. For Docker Compose a group
  `Lifecycle` (#494) chooses how a command goes into the service, with PhpStorm's two texts:
  `Always start a new container ('docker-compose run')` (`compose run --rm`, a fresh container even
  if the service runs, so that a test run does not share the running service) and `Connect to
  existing container ('docker-compose exec')` (the container that runs; a service that does not
  run is reported with `docker compose up -d <service>`). PHPR adds `Automatic`, the default and
  what it did before: `exec` if the service runs, else `run --rm`. Run, tests, `Test`, Debug and
  the shell of the Terminal follow it. The dialog's body scrolls when the window is low. The detail pane of a Docker
  interpreter in `CLI Interpreters` lists them and has `Configure...`, which opens the dialog
  again for that interpreter (`OK` changes it, its name stays).
- A container saved before the named interpreters (the `Docker` page of #391/#458, which is gone)
  appears as an interpreter that only its project sees and is chosen, when the dialog opens; `OK`
  writes it.
- `...` (#372) opens the file chooser of the system (one file); the file goes into the field of the
  scope that is set, as if it were typed. For a project in a WSL distribution a file of that
  distribution becomes its Linux path (`\\wsl.localhost\Ubuntu\usr\bin\php` gives `/usr/bin/php`);
  a file of Windows or of another distribution is refused with a message in the place of the
  answer of `Test`, because the program has to run in the distribution.
- With a project open, `Git` and `PHP` ask for whom the path is set: `This project`, or `All
  projects in <distribution>` (a project in WSL) / `All local projects`. Each has its own value; an
  empty one removes the setting. Without a project (the Welcome screen) only the second exists, and
  it is for local projects.
- Under the field the page says which setting is in effect for the project: the path set for the
  project, for its distribution, for all local projects, or none (`git` from the `PATH`, `php` as the
  login shell of the distribution finds it). It follows what is typed.
- `Test` runs the program that is typed (for the folder of the project, or a temporary folder
  without one) off the UI thread and shows the answer: `git 2.51.1`, `PHP 8.3.6 (/usr/bin/php)`, or
  why it could not be run (not found, too old, ...). Typing clears the answer.
  For a PHP that comes from a Nix environment loaded by `direnv` (#329) the answer can take minutes
  the first time (the dialog says so while it waits); after two minutes it says that PHP did not
  answer in time and that the environment keeps loading, so that a second `Test` is fast. A project
  whose `.envrc` is not allowed gets `Run `direnv allow` in the project folder`.

- `Test` for `git` waits 30 seconds at most. A program whose name says it opens a terminal window
  (`git-bash.exe`, `git-cmd.exe`, `bash.exe`: the launchers of Git for Windows, which are not `git`)
  is not started: the answer says to choose `git.exe` in the folder `cmd` or `bin` instead; the `...`
  button says so as soon as such a file is chosen.

- `Quality Tools | PHPStan` and `PHP_CodeSniffer` (#503): see [quality-tools.md](quality-tools.md).

## Where the paths are stored (#334)

In `settings.json`: `git.path`, `git.wsl_paths.<distribution>`, `git.projects.<key>` and the same
for `php`. The key of a project is its folder written in one form (`/`, the distribution in lower
case, `\wsl$` and `\wsl.localhost` the same, lower case on Windows). The order is: the project
(the longest key that starts the folder, so a folder inside a project belongs to it), then its
distribution or, for a local folder, the general path, then the default. A path is **never** read
from a file of the project: a cloned repository must not choose a program PHPR starts.

## PhpStorm reference for the PHP interpreter (seen in PhpStorm, #458)

- `Settings | PHP | CLI Interpreter | ...` opens `CLI Interpreters`: a list of named interpreters at the
  left (`+`, `-`, copy) and, at the right, `Name`, `Visible only for this project`, `PHP executable`,
  `Configuration file`, `PHP version` and `Debugger`.
- `+ | Remote...` opens `Configure Remote PHP Interpreter` with the types `SSH`, `Docker`, `Docker
  Compose`, `Vagrant`, `WSL` and `DDEV`. `Docker Compose` has `Server` (with `New...`),
  `Configuration files`, `Service`, `Environment variables` and `PHP interpreter path` (`php`).
- `Open File or Project` has the tabs `Local`, `WSL` and `Docker`; the Docker tab lists the
  containers and uses paths like `\\docker.ij\<container id>@\`.
- Deviations (intentional): `+ Local` and `+ Remote...` are two buttons; the interpreter of a
  project is chosen with chips on the `PHP` page, not a drop-down; `Container` is an extra type;
  the environment is one field with `;`, not an editor dialog; `WSL` and
  `SSH`, `Vagrant`, `DDEV` are not offered (WSL projects run in their distribution, ADR 0003).

## Not there yet

- Other pages (editor, keymap, themes, plugins, `Languages & Frameworks`), the `Debugger` and `Configuration file` fields of an interpreter, and the check of `php.ini`, Composer and the language level.
- `Detect`.
- Keyboard use of the scope buttons (a click chooses), a `Reset` and the hint `Not saved` while
  the dialog has changes.
- Changes to the Git path take effect when the project is opened again.

## File and folder choosers (#497)

The `...` buttons (PHP and Git path, Composer paths, run configuration fields, `Restore` of a
dump, `Import Data from File`), `File | Open` and `Clone` open the chooser of the system in a
folder we choose: the folder of the path in the field (relative paths from the project folder),
else the project folder, else the home folder. For a project in WSL that is the UNC path of the
folder. The dialogs come from the `rfd` crate (MIT) because the UI library's chooser has no starting
folder: on Windows the common item dialog, on Linux the desktop portal, else `zenity`. `File | Open` picks a
folder, as before. Not there yet: no combined file-or-folder chooser, and the dialogs that save a
file (`Export`, `Dump`) keep their own starting folder.

If the system has no chooser (Linux without the portal and `zenity`, often in WSL), the status bar
says so and names what to install; cancelling says nothing. The dialogs that save a file need the
portal. Not noticed: a portal that is installed but has no backend for file choosers.
