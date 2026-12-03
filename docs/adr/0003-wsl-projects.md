# ADR 0003: WSL projects run inside the distribution

- Status: **Proposed**
- Ticket: #83
- Date: 2026-12-03

## Context

A project opened as `\wsl.localhost\<distro>\...` is read by Windows processes through the network
share. Observed on a real project that is developed in WSL (Nix flake with `devenv`, loaded by
direnv):

- the file watcher cannot start (`ReadDirectoryChangesW`, os error 1), so the index goes stale (#78);
- the first answer of the language server takes more than half a minute (#77);
- UNC paths needed special handling in file URIs (#75);
- PHP and the project tools exist only inside the project's Linux environment.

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

Not measured: a cold distribution, file watching inside WSL, running project tools through direnv.

## Options

1. **Keep reading through the share** and mitigate (polling #78, longer waits #77). Simple, stays
   slow.
2. **PHPR on Windows, file-heavy and project processes inside the distribution** (language server,
   file watching, later PHP tools), talking over the stdio of `wsl.exe`.
3. **Run all of PHPR inside WSL** (WSLg). No path translation, but the UI then depends on WSLg
   graphics, input and fonts; Windows users get a Linux window.
4. **Remote backend process** with an own protocol, as in Remote Development. Most capable, by far
   the largest effort.

## Decision (proposed)

Option 2.

- A project whose path is `\wsl.localhost\<distro>\<path>` (or `\wsl$\...`) is a WSL project of
  that distribution with the Linux path `/<path>`.
- The language server is started with `wsl.exe -d <distro> --exec`; paths are translated between
  the Windows and the Linux form at the boundary of `phpr-lsp`.
- PHPR ships a Linux build of the pinned backend and installs it into the distribution under the
  user's cache directory. The build must not depend on the libraries of one distribution (static
  `musl` build; to be verified, the spike binary depends on the Nix store).
- File changes are watched by a small helper inside the distribution; polling (#78) remains the
  fallback.
- Project tools (PHP, Composer, PHPUnit, PHPStan) run in the project environment: `direnv exec
  <project>` if there is an `.envrc`, `nix develop` for a bare flake, otherwise the login shell.
  PHPR only does this for a project the user trusts, because it executes project code.
- **Docker** interpreters (Compose, DDEV) are a later, separate decision; they can build on the
  same "run a command in an environment with path mapping" abstraction.

## Consequences

- Positive: indexing and watching run on the native file system; the project's own PHP is used.
- Negative: a second backend build in CI and in releases; path translation is a new source of
  bugs; behavior depends on `wsl.exe` and the state of the distribution.
- Open: how the helper and the backend are updated inside the distribution; what happens for WSL 1.

## Follow-up tickets (after acceptance)

1. Detect WSL projects and translate paths.
2. Portable Linux build of the backend and its installation into the distribution.
3. Start the language server inside WSL.
4. Watch files inside WSL.
5. Run commands in the project environment (needed with Run/Test features).
