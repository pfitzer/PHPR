# ADR 0009: The Linux package

- Status: **Accepted** (maintainer, ticket #149)
- Ticket: #149
- Date: 2026-12-16

## Context

The release pipeline (ADR 0008) makes a Windows installer and a ZIP. A Linux user has to build
PHPR from source. `phpr` finds the language server (`phpantom_lsp`) and the TypeScript server
(`typescript/`) next to its own executable (ADR 0002, 0006), so a package has to put them
together. The application already offers `Tools | Create Desktop Entry` and ships the desktop entry
and the icon (`docs/parity/desktop-entry.md`).

## Options considered

- **tar.gz** (what PhpStorm ships): unpack anywhere, runs from there; a small install script adds
  the menu entry. No build tool beyond `tar`, any distribution.
- **Snap** (PhpStorm also ships one): confinement gets in the way of an IDE that starts shells,
  `php`, Git and Xdebug; needs the snap store or a self-hosted channel.
- **AppImage**: one file, but needs FUSE on the user's side and a packaging tool in CI, and the
  GPU libraries (Vulkan) must come from the host anyway.
- **.deb / .rpm**: want a maintained set of dependency names per distribution; worth it once the
  project has users that ask for it.
- **Flatpak**: same confinement question as Snap.

## Decision

A **tar.gz** (`PHPR-<version>-linux-x86_64.tar.gz`), built by `scripts/package-linux.sh`, with the
same flat layout as the Windows ZIP so that `phpr` finds what it needs unchanged:

```
PHPR-<version>/
  phpr  phpantom_lsp  typescript/        the program and the language servers
  THIRD_PARTY_NOTICES.md  LICENSE  README.md
  install.sh                             per user: ~/.local/opt/PHPR, a link in ~/.local/bin,
                                         the desktop entry and the icon; --uninstall
  io.github.pfitzer.PHPR.desktop  io.github.pfitzer.PHPR.svg
```

- `phpantom_lsp` is the **static musl build** that is made for projects in WSL
  (`scripts/backend.sh linux`): it needs no library of any distribution.
- `phpr` is built on `ubuntu-22.04`, the oldest hosted runner, so that it runs on every
  distribution with a glibc at least as new (2.35). It needs the shared libraries of the UI toolkit
  on the user's machine (libxkbcommon, Wayland or X11, fontconfig, Vulkan); they are listed in the
  release notes.
- The archive is reproducible (sorted names, no timestamps, owner root), so that its checksum is
  the checksum of the input.
- The install script needs no administrator rights and refuses a prefix that would need quoting in
  the `Exec` key. Installing again replaces an older version completely.
- The checksums of both platforms are one `SHA256SUMS.txt` in the release.
- x86_64 only; no signing yet (#266).

## Consequences

- Snap, AppImage, `.deb` and `.rpm` can be added next to the archive from the same staged folder.
- The archive was tried in CI on the runner that builds it and in WSL (Ubuntu 24.04) with stand-in
  files; a start on a clean desktop with a GPU is not part of CI.

## Addition: .deb and .rpm

- Both hold the payload of the archive in `/usr/lib/phpr`, a link in `/usr/bin`, the
  desktop entry and the icon. They are attached to the release; there is no repository.
- They are made by `dpkg-deb` and `rpmbuild`, which the runner has or installs. `cargo-deb` and
  `cargo-generate-rpm` expect the files of a Cargo build rather than a finished tree, and
  `cargo-generate-rpm` 0.21.1 fails for folders, which would be left behind on removal.
- The dependencies are one list, `packaging/linux/libraries.txt`. The `.rpm` requires the library
  names (`libxcb.so.1()(64bit)`), which are the same on Fedora and openSUSE. It is written by hand
  because Vulkan and Wayland are loaded at run time, which no tool finds.
- Packaging fails if a program is linked to a library that is not listed, and the glibc version is
  read from the programs.
