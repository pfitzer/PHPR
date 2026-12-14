> **Alpha, unsigned.** PHPR is a port of PhpStorm to Rust. It can browse and edit PHP projects, but
> large parts of an IDE are missing. Do not use it for work you cannot lose: it saves files, so keep
> backups and version control.

## What works, and what does not

Works: the main window with the Darcula and IntelliJ Light themes, the Welcome screen with the
recent projects and `Clone Repository`, the Project view, the editor
(carets, folding, find and replace, smart typing), PHP, JS/TS and web completion and Go to
Declaration, Git (status, commit, push, pull, merge, conflicts, history, blame, rollback), the
terminal, projects in WSL, and a first step of the Xdebug debugger. The details, with every
difference from PhpStorm, are in [docs/parity](https://github.com/pfitzer/PHPR/tree/main/docs/parity).

Not there yet: Find Usages, refactorings, inspections and the Problems view, Go to Class and
Symbol, run configurations and testing, a settings dialog, the commit graph, stash and worktrees,
Docker interpreters. Much of what exists has not been compared with PhpStorm side by side. See the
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

## Changes
