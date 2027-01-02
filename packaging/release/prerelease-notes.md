> **Alpha, unsigned.** PHPR is a port of PhpStorm to Rust. It can browse and edit PHP projects, but
> large parts of an IDE are missing. Do not use it for work you cannot lose: it saves files, so keep
> backups and version control.

## What works, and what does not

Works: the main window with the Darcula and IntelliJ Light themes, the Welcome screen with the
recent projects and `Clone Repository`, the Project view, the editor
(carets, folding, find and replace, smart typing), PHP, JS/TS and web completion, Go to
Declaration, Find Usages, Show Usages and Highlight Usages, Go to Class and Symbol, Rename of PHP
symbols, Reformat Code, Optimize Imports, Quick Documentation and Parameter Info, the Problems window with the errors of the language server, Git (status, commit, push,
pull, merge, conflicts, history, blame, rollback, stash, worktrees), the terminal, projects in WSL,
the Settings dialog, running PHP scripts and PHPUnit/Pest tests with run configurations and the Run window, Docker
projects (the project folder stays local; PHP, tests, the debugger and a terminal shell run in a
container), and the Xdebug debugger, also started from a run configuration. The details, with every difference from
PhpStorm, are in [docs/parity](https://github.com/pfitzer/PHPR/tree/main/docs/parity).

Not there yet: refactorings other than Rename, the inspections of the IDE (only what the language
server finds is shown), the commit graph, DDEV, Lando and Dev Containers. Much of what exists has not
been compared with PhpStorm side by side. See the
[README](https://github.com/pfitzer/PHPR#not-there-yet).

## Installing (Windows 10 or 11, 64 bit)

Run `PHPR-<version>-windows-x64.msi`, or unpack the ZIP and start `phpr.exe`.

The installer is **not signed yet** ([#266](https://github.com/pfitzer/PHPR/issues/266)), so
Windows SmartScreen shows "Windows protected your PC". Choose **More info**, then **Run anyway**.
To be sure the file is the one built by this repository's release workflow, compare its checksum
with the one at the end of these notes:

```powershell
Get-FileHash .\PHPR-<version>-windows-x64.msi -Algorithm SHA256
```

Projects in WSL work with an x86_64 distribution; the language servers for them are in the package.

## Installing (Linux, x86_64)

Unpack `PHPR-<version>-linux-x86_64.tar.gz` and run `./install.sh` in the folder (per user,
without administrator rights; `./install.sh --uninstall` removes it again). PHPR then starts with
`phpr` or from the application menu. It needs the libraries of its UI toolkit, on Debian and
Ubuntu: `sudo apt-get install libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libxcb1
libfontconfig1 libdbus-1-3 libvulkan1`, and a Vulkan driver for your GPU. The file choosers need
`xdg-desktop-portal` or `zenity`, which a WSL distribution may not have. Linux is less tested than
Windows. Check the file with `sha256sum -c` against the checksums below.

Or use the AppImage, which needs no installation: `chmod +x PHPR-<version>-linux-x86_64.AppImage`
and run it. It needs the same libraries and Vulkan driver, and `libfuse2` (on Debian and Ubuntu:
`sudo apt-get install libfuse2`; without it run it with `--appimage-extract-and-run`). It is not
sandboxed: the terminal, PHP, Composer, Docker and Git of your system work as they do for the
archive. There is no automatic update.

Or install the package of your distribution with its libraries: on Debian 12 and Ubuntu 22.04 or
newer `sudo apt install ./PHPR-<version>-linux-x86_64.deb`, on Fedora
`sudo dnf install ./PHPR-<version>-linux-x86_64.rpm`, on openSUSE
`sudo zypper install --allow-unsigned-rpm ./PHPR-<version>-linux-x86_64.rpm`. The packages are not
signed. To upgrade, install the file of the newer version.

## Changes
