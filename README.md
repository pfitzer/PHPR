# PHPR

[![CI](https://github.com/pfitzer/PHPR/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/pfitzer/PHPR/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Rust 1.100+](https://img.shields.io/badge/rust-1.100%2B-orange.svg?logo=rust)](https://www.rust-lang.org/)
[![Status: alpha](https://img.shields.io/badge/status-alpha-yellow.svg)](#features)
[![Platform: Windows | Linux](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-lightgrey.svg)](#get-phpr)
[![Issues](https://img.shields.io/github/issues/pfitzer/PHPR.svg)](https://github.com/pfitzer/PHPR/issues)
[![AI-assisted contributions welcome](https://img.shields.io/badge/AI--assisted%20contributions-welcome-brightgreen.svg)](#ai-assisted-development)

PHPR is an open source re-implementation of the [PhpStorm](https://www.jetbrains.com/phpstorm/) IDE
in Rust: the same look and feel, the same default keymap and the same features, on a native, fast
code base. The [website](https://pfitzer.github.io/PHPR/) shows the features with screenshots.

> **Alpha, unsigned.** PHPR can browse, edit, run and debug PHP projects, but large parts of an IDE
> are still missing (see [Not there yet](#not-there-yet)). Do not use it for work you cannot lose:
> it saves files, so keep backups and version control.

| Darcula | IntelliJ Light |
|---|---|
| ![PHPR with the Darcula theme: the Project view and a PHP file](docs/images/editor-darcula.png) | ![PHPR with the IntelliJ Light theme](docs/images/editor-light.png) |

![The Problems window lists what the language server found in the file in the editor](docs/images/problems-darcula.png)

*The run widget in the header, the Project view with the status of Git, and the Problems window
with two findings of the language server. The pictures are made by
[`scripts/readme-screenshots.py`](scripts/readme-screenshots.py).*

PHPR is not affiliated with, endorsed by or sponsored by JetBrains s.r.o. "PhpStorm" and "JetBrains"
are trademarks of JetBrains s.r.o. PHPR does not ship JetBrains logos or icons; its
[icons](docs/parity/icons.md) are from Lucide. What PHPR takes from PhpStorm and under which terms is
listed in [docs/jetbrains-references.md](docs/jetbrains-references.md).

## Contents

[Get PHPR](#get-phpr) · [Features](#features) · [Not there yet](#not-there-yet) ·
[Build from source](#build-from-source) · [Project layout](#project-layout) ·
[Contributing](#contributing) · [License](#license)

## Get PHPR

The [releases](https://github.com/pfitzer/PHPR/releases) have a build for each system. They are
alphas and not signed yet ([#266](https://github.com/pfitzer/PHPR/issues/266)); check the file
against the checksums in the notes of the release.

| System | Package | How |
|---|---|---|
| Windows 10/11, x64 | `PHPR-<version>-windows-x64.msi` or `.zip` | Run the installer (per user, no administrator rights) or unpack the ZIP and start `phpr.exe`. SmartScreen warns about an unsigned program: *More info*, then *Run anyway*. |
| Debian 12+, Ubuntu 22.04+ | `PHPR-<version>-linux-x86_64.deb` | `sudo apt install ./PHPR-<version>-linux-x86_64.deb`, which also installs the libraries; install a newer file to upgrade, `sudo apt remove phpr` removes it. Needs a Vulkan driver. |
| Fedora, openSUSE | `PHPR-<version>-linux-x86_64.rpm` | `sudo dnf install ./PHPR-<version>-linux-x86_64.rpm` or `sudo zypper install --allow-unsigned-rpm ./PHPR-<version>-linux-x86_64.rpm` (the package is not signed), which also installs the libraries; `sudo dnf remove phpr` or `sudo zypper remove phpr` removes it. Needs a Vulkan driver. |
| Linux, x86_64 | `PHPR-<version>-linux-x86_64.tar.gz` | Unpack it and run `./install.sh` (per user; `--uninstall` removes it). Needs the [libraries of the UI toolkit](docs/development.md#system-libraries) and a Vulkan driver. |
| Linux, x86_64 | `PHPR-<version>-linux-x86_64.AppImage` | `chmod +x` it and run it: nothing to install, no administrator rights, no sandbox (the terminal, `php`, Composer, Docker and Git of the host work unchanged). Needs `libfuse2` (or run it with `--appimage-extract-and-run`) and the same libraries and Vulkan driver as the archive. `Tools \| Create Desktop Entry` points the entry at the AppImage file. |
| Windows with projects in WSL | the Windows package | The language servers for the distribution are in the package. |
| Any | [from source](#build-from-source) | `cargo build --release`. |

Windows is the platform PHPR is developed on and tested on; Linux is less tested. macOS is not
supported yet.

## Features

Shortcuts are those of PhpStorm's default keymap for Windows and Linux. Behavior is documented per
feature in [docs/parity](docs/parity/), including where it differs from PhpStorm; much of it has
not been compared side by side yet.

| Area | What there is |
|---|---|
| **Window and projects** | Main menu, tool window stripes, status bar, Darcula and IntelliJ Light. The project widget in the header opens a popup with the recent projects, `Open...`, `New Project...` and `Clone Repository...`. A [Welcome screen](docs/parity/welcome-screen.md) with the recent projects, `Clone Repository` and [`New Project`](docs/parity/new-project.md) (on this system, in a running WSL distribution, or with a Docker container that runs the tools of the project). A [Settings dialog](docs/parity/settings.md) (`Ctrl+Alt+S`) with the paths of Git and PHP per project and named PHP interpreters (`CLI Interpreters`: local, Docker, Docker Compose with configuration files, environment variables, the path of PHP and `exec` or `run` as its lifecycle, Docker container) with one chosen per project (find the folder, test PHP; Run, tests and Debug then run in it). An unknown folder is only opened after [`Trust and Open Project?`](docs/parity/git.md). |
| **Project view** | A tree that follows changes on disk, [an icon per file type](docs/parity/icons.md) (PHP, JS, TS, CSS, HTML, JSON, YAML, XML, SQL, Docker, `.env`, images, lock files and more), [scratch files](docs/parity/scratches.md) (`Ctrl+Alt+Shift+Insert`, in the node `Scratches and Consoles`), the node [`External Libraries`](docs/parity/external-libraries.md) with the Composer packages of `vendor`, the status colors of Git, [multiple selection](docs/parity/project-multi-select.md) (`Ctrl`/`Shift`+click, `Shift+Up/Down`, `Ctrl+A`) for delete, cut/copy/paste and drag and drop, `Rename...` (`Shift+F6`) and `Move...` (`F6`, drag and drop) with open tabs following, cut/copy/paste of files (also with Explorer), `Copy Path/Reference...`, speed search, the header buttons and the `⋮` menu ([notes](docs/parity/project-view.md)). |
| **Editor** | [Tabs and editor groups](docs/parity/editor-tabs.md) (pinning, preview tab, `Ctrl+Tab` switcher, `Split Right/Down`, restored with the project), undo/redo, autosave, encodings and line endings. [Multiple carets](docs/parity/multiple-carets.md), [paste history](docs/parity/clipboard.md), [smart typing](docs/parity/smart-typing.md) and [line actions](docs/parity/line-actions.md), [code folding](docs/parity/folding.md), [indent guides, whitespace marks and bracket highlighting](docs/parity/editor-appearance.md). An [image viewer](docs/parity/image-viewer.md) for PNG, JPG, GIF, BMP, WebP, ICO and SVG (zoom, fit, actual size, transparency chessboard). Highlighting for PHP, JavaScript, TypeScript, HTML, CSS, SCSS, Less, Twig, YAML, JSON and XML, also HTML inside JavaScript template literals ([notes](docs/parity/web-highlighting.md)). |
| **Search and navigation** | [Search Everywhere](docs/parity/search-everywhere.md) (double `Shift`) and Find Action (`Ctrl+Shift+A`), [Find and Replace in the file](docs/parity/find-in-file.md) and [in files](docs/parity/find-in-files.md), Go to File (`Ctrl+Shift+N`), [Go to Class and Symbol](docs/parity/go-to-class.md) (`Ctrl+N`, `Ctrl+Alt+Shift+N`), [Go to Line, Back and Forward, Recent Locations and bookmarks](docs/parity/navigation.md). |
| **PHP intelligence** | The bundled language server: completion with `use` imports (`Ctrl+Space`), Go to Declaration (`Ctrl+B`), [Find Usages](docs/parity/find-usages.md) (`Alt+F7`), Show Usages (`Ctrl+Alt+F7`), Highlight Usages in File (`Ctrl+Shift+F7`), [Rename](docs/parity/rename.md) (`Shift+F6`) of classes, functions, methods, properties, constants and variables in all files, [Reformat Code and Optimize Imports](docs/parity/reformat.md) (`Ctrl+Alt+L`, `Ctrl+Alt+O`), [context actions](docs/parity/intentions.md) (`Alt+Enter` for quick fixes and refactorings, `Ctrl+Alt+M` for Extract Function; what the bundled server offers), [Quick Documentation and Parameter Info](docs/parity/quick-documentation.md) (`Ctrl+Q`, on hover, `Ctrl+P`, and while typing the arguments of a call), and the [Problems window](docs/parity/problems.md) (`Alt+6`) with underlines, the error stripe and `F2` to the next one. JavaScript and TypeScript through the native TypeScript 7 server in trusted projects ([notes](docs/typescript.md)); HTML and CSS complete tags, attributes, properties and values from static data ([notes](docs/parity/web-completion.md)). |
| **Run and debug** | [Run configurations and the Run window](docs/parity/run.md): `Shift+F10`, `Ctrl+Shift+F10` (the current file), `Ctrl+F5`, the run widget in the header and `Run \| Edit Configurations...`; output with clickable paths. [Xdebug](docs/parity/debugging.md): breakpoints (`Ctrl+F8`), listening on port 9003 with `Incoming Connection From Xdebug`, stepping (`F8`, `F7`, `Shift+F8`, `Alt+F9`), the Debug window (`Alt+5`) with call stack, variables and watches, `Alt+F8` to evaluate, the value of a variable under the mouse, and `Shift+F9` / `Ctrl+Shift+F9` to start a configuration with the debugger. In a Docker container it says when Xdebug is not installed there and what to check when no connection arrives. |
| **Git** | [Status colors, change markers with rollback, commit (also single blocks of a file), push, pull, fetch, diffs, the history of a file, `Annotate with Git Blame`, the branch popup (recent, local and remote branches, favorites, ahead/behind counts), merge and rebase, a three-column conflict resolver, `Rollback...`, a context menu in the Commit window's Changes tree, `Stash Changes...` with a `Stash` tab, a `Worktrees` tab (new worktrees start at a chosen branch and copy the files of `.worktreeinclude`, a worktree can be locked), and the `Log` tab with a commit graph, a tree of branches and tags, filters, the files and the diff of a commit, and a console](docs/parity/git.md). It uses the Git of the system the code is on (in WSL: of the distribution). |
| **Database** | [The `Database` tool window](docs/parity/database.md) with data sources for MariaDB, MySQL and SQLite: add, edit, test and remove them; passwords go to the system keychain. The schema tree shows schemas, tables, views, columns, keys and indexes, loaded when opened (`Ctrl+F5` refreshes); the `Schemas` tab of a data source chooses which schemas are shown. Double click a table to open it: paging, sorting, a `WHERE` filter and editing with `Submit` in one transaction. Show the DDL, create, rename and drop objects, import table data, `Export Data` (CSV, TSV, JSON or SQL with options such as `INSERT`/`CREATE TABLE`, to a file or the clipboard), copy tables, compare two schemas, show a diagram and dump or restore with `mysqldump`. `Ctrl+Shift+F10` opens a SQL console: run statements, results in grids, manual transactions, history. `+ | From Project and Docker` offers the databases of `.env`, the Compose file and running containers (also for projects in WSL). |
| **Terminal and WSL** | [`Alt+F12`](docs/parity/terminal.md): several tabs, a menu to choose the shell, `Open in Terminal`, a context menu, and [`Ctrl+Click` on URLs and file paths](docs/parity/terminal-links.md) (with `:line:column`) in the output. A project with a Docker container gets a shell in it from the shell menu. Projects opened through `\\wsl.localhost\...` use the shell, Git, PHP (also in `direnv` and Nix environments), language servers and file watching of their distribution. |
| **Accessibility** | The editor is [visible to assistive technology](docs/accessibility.md) (not yet tried with a screen reader). |

## Not there yet

The road ahead, by the open tickets (the epics are
[here](https://github.com/pfitzer/PHPR/issues?q=is%3Aissue+label%3Aepic)):

| Area | Missing |
|---|---|
| **Running and tools** | [A PHPUnit and Pest runner](https://github.com/pfitzer/PHPR/issues/353) with [run icons in the gutter, `Debug` for tests, saved `PHPUnit` and `Pest` run configurations, and `Show Ignored`, search, collapsing and the difference of a failed comparison in the results](docs/parity/tests.md), [`Tools | Composer`](docs/parity/composer.md) (Install, Update, Validate, Dump Autoloader and more, with the output in the Run window, and a bar above `composer.json` that offers `Install` and `Update`; a `Composer` settings page with browse buttons, also for the files inside a Docker container, `Manage Dependencies`, `Init Composer` and `Show Log`), [PHPStan and PHP_CodeSniffer](docs/parity/quality-tools.md) (settings pages, runs on idle, on save or on the fly with the interpreter of the project, and the findings as underlines and in the Problems window; PHP CS Fixer with `Code | PHP CS Fixer: fix the whole file`), [`direnv` support](https://github.com/pfitzer/PHPR/issues/363), Docker as a place where the tools run (see [Run](docs/parity/run.md) and [ADR 0010](docs/adr/0010-docker-projects.md); [#302](https://github.com/pfitzer/PHPR/issues/302) is open until the last follow-up is merged). |
| **Editing and intelligence** | [the File Structure popup and the Structure window](https://github.com/pfitzer/PHPR/issues/350), [Go to Implementation and the hierarchies](https://github.com/pfitzer/PHPR/issues/351). The Problems window shows what the language server finds, not the inspections of PhpStorm; the refactorings are Rename and what the server offers as context actions. |
| **Git** | [Drop-downs for the Log filters](https://github.com/pfitzer/PHPR/issues/336), [several branches in the Log tree](https://github.com/pfitzer/PHPR/issues/337), single lines in a partial commit, `Unstash Changes`. |
| **Editor groups** | [Unsplit](https://github.com/pfitzer/PHPR/issues/325), resizing groups and dragging tabs between them ([#326](https://github.com/pfitzer/PHPR/issues/326)). |
| **Release** | The Windows installer is not signed ([#266](https://github.com/pfitzer/PHPR/issues/266)); macOS is not supported. |

The tool windows `Structure` and `Notifications` are still empty.

## Build from source

Requirements: the current stable Rust toolchain (see `rust-version` in `Cargo.toml`).

- **Windows:** MSVC build tools (Visual Studio Build Tools). This is the platform PHPR is developed
  and tested on.
- **Linux:** system packages for GPUI, see [docs/development.md](docs/development.md#system-libraries).
  CI builds and tests on Ubuntu and Windows ([quality gate](docs/development.md#quality-gate));
  Linux is less tested in daily use than Windows.
- macOS is not supported yet.

```
scripts/backend.sh install     # once: builds the language server (takes several minutes)
cargo run                      # opens the last project
cargo run -- path/to/project   # opens a folder or a file
cargo run -- --theme light     # IntelliJ Light; also PHPR_THEME=light
PHPR_LOG=debug cargo run       # log filter
```

For JavaScript and TypeScript intelligence run `scripts/typescript.sh install` (downloads the pinned
TypeScript 7 server; `scripts/typescript.sh linux` for WSL projects); a project can also bring its
own in `node_modules`.

For projects inside WSL (opened through `\\wsl.localhost\...`) also build the Linux programs (language server and file watcher)
with `scripts/backend.sh linux` (needs Docker); it then runs inside the distribution.

Without the first step PHPR runs, but without completion and navigation
(see [docs/backend.md](docs/backend.md); on Windows run the script from Git Bash). Settings are
described in [docs/settings.md](docs/settings.md).

## Project layout

PHPR is a Cargo workspace:

| Crate | Responsibility |
|---|---|
| `phpr-app` | Binary `phpr`: startup, command line, logging |
| `phpr-ui` | Windowing, theming, widgets (GPUI), PhpStorm look and feel |
| `phpr-editor` | Text buffer (rope), selections, undo/redo, typing and line actions |
| `phpr-syntax` | Parsing and highlighting for PHP, JS/TS, HTML, CSS, YAML, JSON, XML (tree-sitter) |
| `phpr-keymap` | Action system and the PhpStorm default keymap |
| `phpr-settings` | Settings storage, window state, recent projects |
| `phpr-project` | Project model, file watching, file index, search |
| `phpr-lsp` | Client for the language servers (completion, navigation, problems, rename, formatting, imports, documentation, signatures, symbols) |
| `phpr-terminal` | Shells in pseudo terminals and their screens |
| `phpr-vcs` | Git: status, commit, log, merge, stash, worktrees |
| `phpr-debug` | Xdebug client (DBGp): listener, sessions, path mappings |

Design decisions are recorded as [ADRs](docs/adr/), PhpStorm reference behavior in
[docs/parity](docs/parity/), and performance numbers in [docs/benchmarks](docs/benchmarks/).
Releases (a Windows installer, a ZIP, and a Linux `tar.gz`, AppImage, `.deb` and `.rpm` from every version tag) are described in
[docs/releasing.md](docs/releasing.md); the changes are in [CHANGELOG.md](CHANGELOG.md).

## Contributing

Every change starts with an issue. Please read [CONTRIBUTING.md](CONTRIBUTING.md) and the
[Code of Conduct](CODE_OF_CONDUCT.md). Report security problems as described in
[SECURITY.md](SECURITY.md).

## AI-assisted development

PHPR is developed with an AI coding agent ([Claude Code](https://claude.com/claude-code)), and
**contributions made with AI tools are expressly welcome**: code, tests, docs, issues and reviews.
You do not have to say that a tool helped. What counts is that you stand behind the change: you
have read and understood it, it passes the [quality gate](docs/development.md#quality-gate), it
follows the [clean-room rule](CONTRIBUTING.md#clean-room-rule) (no code, icons or text copied from
JetBrains products) and you may license it under the Apache License 2.0. The instructions the
maintainer's agent follows are in [`CLAUDE.md`](CLAUDE.md) and `.claude/skills/`.

## License

PHPR is licensed under the [Apache License 2.0](LICENSE). Third-party licenses are listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). The bundled JetBrains Mono font is licensed under
the SIL Open Font License 1.1, the Lucide icons under the ISC License.
