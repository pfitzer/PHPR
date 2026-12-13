# ADR 0008: The Windows installer and the release pipeline

- Status: Accepted
- Ticket: #21
- Date: 2026-12-13

## Context

PHPR is more than one executable. `phpr.exe` finds the language server (`phpantom_lsp.exe`), the
bundled TypeScript server (`typescript/`) and, for projects in WSL, the static Linux builds
(`phpantom_lsp-linux-x86_64`, `phpr-wsl-watch-linux-x86_64`, `typescript-linux-x64/`) in its own
folder (ADR 0002, 0003, 0006). A release has to put all of them next to each other, with the
notices of the third-party licenses, and install them like an application: Start menu entry, an
icon, an entry in "Apps & features", upgrades.

## Options considered

- **WiX Toolset v5** (MS-RL, `dotnet tool install --global wix`): the source of the MSI is a file in
  the repository, the folder is staged by a script and harvested by a glob, so that the extra
  files need no configuration. Also builds on the hosted Windows runner.
- **cargo-dist**: generates the workflow and an MSI (through WiX as well). Little to write, but the
  extra files next to the executable do not fit its model and the generated workflow is not ours.
- **Inno Setup / NSIS**: not MSI; no advantage here over WiX.
- Only a ZIP: no Start menu entry, no uninstall.

## Decision

WiX v5, pinned to 5.0.2 (`packaging/windows/Package.wxs`), built by `scripts/package-windows.sh`,
which stages the files and also makes a ZIP of the same content and `SHA256SUMS.txt`.

- The MSI installs **per user** (#278) into `%LocalAppData%\Programs\PHPR` and writes to `HKCU`, so
  it needs no administrator rights; there is no all-users package yet. It has a Start menu shortcut and the
  icon (`packaging/windows/phpr.ico`, drawn from the SVG by `scripts/make-icon.py`).
- The file association is a placeholder: PHPR is listed in "Open with" for `.php` files; it does not
  become the default program.
- The MSI version is the numeric part of the SemVer version (`0.2.0` for `0.2.0-alpha.1`). Windows
  ignores the fourth field, so **every build that is published needs a new `major.minor.patch`**
  for an upgrade to replace the old one.
- The Linux builds need Docker's Linux containers, so they are built in a job on `ubuntu-latest`
  and passed to the Windows job as an artifact. The release workflow is `.github/workflows/release.yml`
  (tag `v<version>`); the notes come from `git-cliff` (`cliff.toml`).
- No signing (#266) and no UI beyond the progress bar; both can be added later without changing
  this layout.

## Consequences

- Installing, upgrading and removing work like any MSI. Without administrator rights anyone can try
  PHPR, but the installation is for one user only; deployment by policy would want an all-users
  package, which can be added next to this one.
- The icon is not embedded in `phpr.exe` (the shortcut and "Apps & features" show it; Explorer
  shows the default icon for the file): that needs a resource compiler in every build.
- WiX is a tool of the release job only; no Rust dependency is added.
- Linux and macOS packages are not made (macOS is out of scope until CI supports it).
