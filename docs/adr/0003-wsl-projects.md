# ADR 0003: WSL projects run inside the distribution

- Status: **Accepted** (maintainer, 2026-12-03)
- Ticket: #83
- Date: 2026-12-03

## Context

A project opened as `\wsl.localhost\<distro>\...` is read by Windows processes through the network
share. Observed on a real project that is developed in WSL (Nix flake with `devenv`, loaded by
direnv):

- the file watcher cannot start (`ReadDirectoryChangesW`, os error 1), so the index goes stale (#78);
- the first answer of the language server takes more than half a minute (#77);
- UNC paths needed special handling in file URIs (#75);
- PHP and the project tools of such a project live in the Linux distribution.

## Wanted user experience

As described by the maintainer from PhpStorm (to be checked against PhpStorm in the parity doc of
the implementing ticket):

1. The *New Project* dialog asks where the code runs: local, WSL, Docker, ...
2. For WSL it lists the running distributions.
3. After choosing one, the user browses the file system of the distribution and picks the project.
4. The shell of the distribution is the shell of the IDE (Terminal tool window).

## Measurement

Same pinned `phpantom_lsp` 1.1.0, same project (about 8,300 own and 20,700 `vendor/` PHP files),
same go-to-definition request. Time from process start to the first answer, two runs each, Windows
11 with WSL 2, Ubuntu 24.04; the file system caches were not dropped between runs.

| Server runs | First answer | Second request |
|---|---|---|
| Windows, project over `\wsl.localhost` | 36.5 s, 37.7 s | 1.8 ms |
| Linux, inside the distribution | 0.35 s, 0.34 s | 0.6 ms |

Starting the Linux server from Windows with `wsl.exe -d <distro> --exec <server>` works over stdio
(`initialize` answered after 0.06 s with the distribution already running).

Scripts: `spikes/wsl-remote/`.

Not measured: a cold distribution, file watching inside WSL, running the PHP interpreter of the distribution.

## Options

1. **Keep reading through the share** and mitigate (polling #78, longer waits #77). Simple, stays
   slow.
2. **PHPR on Windows, file-heavy and project processes inside the distribution** (language server,
   file watching, later PHP tools), talking over the stdio of `wsl.exe`.
3. **Run all of PHPR inside WSL** (WSLg). No path translation, but the UI then depends on WSLg
   graphics, input and fonts; Windows users get a Linux window.
4. **Remote backend process** with an own protocol, as in Remote Development. Most capable, by far
   the largest effort.

## Decision

Option 2.

- Where the code runs is a property of the project (local or a WSL distribution; Docker later). It
  is chosen in the project dialog as described above; opening a `\wsl.localhost` path by hand
  selects the distribution too.
- The Terminal tool window of a WSL project runs the shell of the distribution in the project
  directory.
- A project whose path is `\wsl.localhost\<distro>\<path>` (or `\wsl$\...`) is a WSL project of
  that distribution with the Linux path `/<path>`.
- The language server is started with `wsl.exe -d <distro> --exec`; paths are translated between
  the Windows and the Linux form at the boundary of `phpr-lsp`.
- PHPR ships a Linux build of the pinned backend and installs it into the distribution under the
  user's cache directory. The build must not depend on the libraries of one distribution (static
  `musl` build; to be verified, the spike binary depends on the Nix store).
- File changes are watched by a small helper inside the distribution; polling (#78) remains the
  fallback.
- The language server does not need PHP or any project environment: it is enough that the code is
  in the distribution.
- Project tools (PHP, Composer, PHPUnit, PHPStan) use the PHP interpreter of the distribution, as
  PhpStorm's WSL interpreter does: `php` from the login shell, or a path set in the settings.
- **Environment managers** (Nix, direnv, devenv): see "Environments" below (#329).
- **Docker** interpreters (Compose, DDEV) are a later, separate decision; they can build on the
  same "run a command somewhere else with path mapping" abstraction.

## Consequences

- Positive: indexing and watching run on the native file system; the project's own PHP is used.
- Negative: a second backend build in CI and in releases; path translation is a new source of
  bugs; behavior depends on `wsl.exe` and the state of the distribution. A project whose PHP
  exists only inside an environment manager cannot run its tools until that is supported.
- Open: how the helper and the backend are updated inside the distribution; what happens for WSL 1.

## Follow-up tickets (after acceptance)

1. Detect WSL projects and translate paths.
2. Portable Linux build of the backend and its installation into the distribution.
3. Start the language server inside WSL.
4. Project dialog: choose where the code runs, list the running distributions, browse their file
   system.
5. Watch files inside WSL.
6. Terminal tool window with the shell of the distribution (needs a terminal emulator; its own
   design decision).
7. PHP interpreter of the distribution (needed with Run/Test features).

## Environments (#329)

The program of a WSL project is started through the login shell of the distribution and `direnv exec .`
(`phpr_project::wsl_shell`), as the terminal would. That is all that is needed when `php` comes from a
`.envrc`, also one that loads a Nix flake or devenv (`use flake . --no-pure-eval`): the check on the
maintainer's machine (Ubuntu 24.04, Nix and `direnv` installed by Nix, no system PHP) found PHP 8.3.36
in `php-design-patterns` and PHP 8.5.13 in `erp3000`, both in the Nix store, in about one second once the
environment was built.

- **Supported:** `direnv` with any `.envrc`; a path (or a script) in the settings, per project, per
  distribution or for all local projects.
- **A folder that `direnv` has not been told to allow:** the program is not run; PHPR says `Run
  `direnv allow` in the project folder` (`InterpreterError::Blocked`), not that PHP is missing.
- **A slow first start:** an environment that is built or downloaded takes minutes. `detect` waits two
  minutes (`DETECT_LIMIT`), then says that PHP did not answer in time and that the environment keeps
  loading in the distribution (`InterpreterError::TimedOut`); the next try is fast. The Settings dialog
  allows one test at a time.
- **Not supported:** a project with only `nix develop` or `devenv shell` and no `direnv`. Set the path to
  a script in the distribution that enters the environment and runs `php`, for example
  `exec nix develop /home/me/app --command php "$@"`; the arguments and the working folder are passed on
  (tested with a script).

## Status of the follow-up tickets

- **PHP interpreter of the distribution (#91):** `phpr_project::PhpInterpreter`. The program is the
  path in `php.wsl_paths.<distribution>` of the settings file, else `php` as the login shell and
  `direnv` of the distribution find it (the same start as for Git hooks, `phpr_project::wsl_shell`).
  `detect()` asks for `PHP_VERSION` and `PHP_BINARY`; `run()` starts it in the project folder with
  the arguments that are paths of the distribution translated to Linux paths; `local_paths_in()`
  turns the Linux paths in what it wrote into `\wsl.localhost\...` paths. Local projects use
  `php.path` or `php` from the `PATH`. The paths are set in the Settings dialog (#330, per project since #334) or in the file. No feature runs PHP yet
  (Run and Test); nothing in the window uses it so far.
