# PHPR

[![CI](https://github.com/pfitzer/PHPR/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/pfitzer/PHPR/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Rust 1.100+](https://img.shields.io/badge/rust-1.100%2B-orange.svg?logo=rust)](https://www.rust-lang.org/)
[![Status: alpha](https://img.shields.io/badge/status-alpha-yellow.svg)](#what-works)
[![Platform: Windows | Linux](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-lightgrey.svg)](#building-and-running)
[![Issues](https://img.shields.io/github/issues/pfitzer/PHPR.svg)](https://github.com/pfitzer/PHPR/issues)
[![AI-assisted contributions welcome](https://img.shields.io/badge/AI--assisted%20contributions-welcome-brightgreen.svg)](#ai-assisted-development)

PHPR is an open source re-implementation of the [PhpStorm](https://www.jetbrains.com/phpstorm/) IDE
in Rust. The goal is the same look and feel, the same default keymap and the same features, on a
native, fast code base.

> **Status: alpha.** PHPR can be used to browse, edit, run and debug PHP projects, but large parts
> of an IDE are still missing (see [Not there yet](#not-there-yet)): most refactorings, quick fixes
> and the inspections of the IDE, a test runner, Composer. Windows is the primary platform and the
> only one that is tested regularly; Linux builds exist but are less tested, and macOS is not
> supported yet. The
> [releases](https://github.com/pfitzer/PHPR/releases) have an unsigned Windows installer and a Linux archive (`tar.gz` with an install script); or build from source (see below). Do not use it for work you cannot lose; it saves
> files, so keep backups and version control. Follow the
> [roadmap epics](https://github.com/pfitzer/PHPR/issues?q=is%3Aissue+label%3Aepic) for progress.

PHPR is not affiliated with, endorsed by or sponsored by JetBrains s.r.o. "PhpStorm" and "JetBrains"
are trademarks of JetBrains s.r.o. PHPR does not ship JetBrains logos or icons; its
[icons](docs/parity/icons.md) are from Lucide. What PHPR takes from PhpStorm and under which terms is listed in
[docs/jetbrains-references.md](docs/jetbrains-references.md).

| Darcula | IntelliJ Light |
|---|---|
| ![PHPR with the Darcula theme](docs/images/editor-darcula.png) | ![PHPR with the IntelliJ Light theme](docs/images/editor-light.png) |

## What works

Shortcuts are those of PhpStorm's default keymap for Windows and Linux.

- **Window:** main menu, tool window stripes, status bar, Darcula and IntelliJ Light.
- **Projects:** open a folder, Project tree that follows changes on disk, recent project reopened at
  start, a [Welcome screen](docs/parity/welcome-screen.md) with the recent projects and a search when no project is open, `File | Recent Projects`, `Clone Repository`, [`New Project`](docs/parity/new-project.md) (choose where the code runs, this system or a running WSL distribution, and browse its folders), [editor groups](docs/parity/editor-tabs.md) (`Split Right`, `Split Down`, the same file in two groups stays equal, tabs and groups come back when a project is opened again), a [Settings dialog](docs/parity/settings.md) (`Ctrl+Alt+S`) with the paths of Git and PHP per project, `Rename...` (`Shift+F6`) and `Move...` (`F6`, drag and drop) of files and folders with open tabs following, cut/copy/paste of files (also with Explorer), `Copy Path/Reference...`, and the Project view's header buttons and `⋮` menu (behavior options, sort order, file details, speed search).
- **Editor:** tabs (pinning, reordering, `Ctrl+Tab` switcher, a context menu with close, copy path and pin, a preview tab for single clicks), undo/redo, autosave, encodings and
  line endings, syntax highlighting for PHP, JavaScript, TypeScript, HTML, CSS, SCSS, Less, Twig, YAML, JSON and XML ([parity notes](docs/parity/web-highlighting.md)).
- **Carets and clipboard:** [multiple carets and column selection](docs/parity/multiple-carets.md)
  (`Alt+Shift+Click`, `Alt+J`), [line-wise paste and paste history](docs/parity/clipboard.md)
  (`Ctrl+Shift+V`).
- **View:** [syntax errors on an error stripe](docs/parity/editor-appearance.md), soft wrap, [code folding](docs/parity/folding.md) (also JavaScript, TypeScript, HTML, CSS, YAML; syntax errors too), [indent guides, whitespace marks, right margin
  and bracket highlighting](docs/parity/editor-appearance.md).
- **Typing:** paired brackets and quotes, smart Enter and indentation
  ([rules](docs/parity/smart-typing.md)); duplicate, move, join, comment and other
  [line actions](docs/parity/line-actions.md).
- **Search:** [Search Everywhere](docs/parity/search-everywhere.md) (double `Shift`) and Find
  Action (`Ctrl+Shift+A`), [Find and Replace in the file](docs/parity/find-in-file.md)
  (`Ctrl+F`/`R`), Go to
  File (`Ctrl+Shift+N`), [Go to Class and Symbol](docs/parity/go-to-class.md) (`Ctrl+N`,
  `Ctrl+Alt+Shift+N`), Find and Replace in Files (`Ctrl+Shift+F`/`R`).
- **Refactoring:** [Rename](docs/parity/rename.md) (`Shift+F6`) of PHP classes, functions,
  methods, properties, constants and variables in all files of the project.
- **Run:** [Run configurations and the Run window](docs/parity/run.md): `Shift+F10`,
  `Ctrl+Shift+F10` (current file), `Ctrl+F5`, `Alt+Shift+F10`; output with clickable paths, also
  for projects in WSL; `Shift+F9` and `Ctrl+Shift+F9` start the script with the debugger.
- **Problems:** the errors and warnings of the PHP language server, see
  [Problems](docs/parity/problems.md): underlines, the error stripe, the `Problems` window
  (`Alt+6`) for the file and the project, `F2` to the next one.
- **Navigation:** [Go to Line, Back and Forward, Recent Locations and
  bookmarks](docs/parity/navigation.md) (`Ctrl+G`, `Ctrl+Alt+Left`/`Right`, `F11`).
- **PHP intelligence** through the bundled language server: code completion with `use` imports
  (`Ctrl+Space`), Go to Declaration (`Ctrl+B`, `Ctrl+Click`) and
  [Find Usages](docs/parity/find-usages.md) (`Alt+F7`), Show Usages (`Ctrl+Alt+F7`) and
  Highlight Usages in File (`Ctrl+Shift+F7`); the same for JavaScript and
  TypeScript files through the native TypeScript 7 server in trusted projects
  ([docs/typescript.md](docs/typescript.md)).
  HTML and CSS files (and `<style>` blocks and `style=""` attributes) complete tags, attributes,
  properties and values from static data ([parity notes](docs/parity/web-completion.md)).
- **Git** ([behavior and differences](docs/parity/git.md)): file status colors, the branch and
  change markers with rollback, committing, pushing, diffs, the history of a file, `Annotate with Git
  Blame`, the branch popup (switch, create, rename, delete), `Fetch`, `Pull...` and
  `Update Project` (`Ctrl+T`) with the incoming and outgoing counts in the status bar, the history of
  commit messages, merge and rebase with `Continue`/`Abort`, resolving conflicts
  (`Accept Yours`, `Accept Theirs`, a three-column `Merge...` dialog with an editable result), `Rollback...` (`Ctrl+Alt+Z`), committing single blocks of a file (checkboxes in the diff), `Stash Changes...` with a `Stash` tab (pop, apply, drop, clear), a `Worktrees` tab (add, open, delete, prune), the `Log` tab with a commit graph, a tree of branches and tags and filters (text, user, date, paths) (commits of all branches with labels, search by text or hash, the files and the diff of a commit; a click on an annotation jumps to its commit) and a console, with the Git of the system the code is on (WSL: of that
  distribution).
- **Trust:** an unknown folder is only opened after [`Trust and Open Project?`](docs/parity/git.md).
- **Terminal:** [`Alt+F12`](docs/parity/terminal.md) opens a shell in the project directory; for a
  project in WSL the shell of its distribution. Several tabs, a menu to choose the shell, `Open in Terminal` in the Project view, a context menu with copy, paste, select all, clear and scrolling, a scrollbar, and the mouse wheel in full screen programs.
- **Debugging (first step):** [`Ctrl+F8`](docs/parity/debugging.md) or a click at the left edge of the gutter sets a
  line breakpoint; `Run | Start Listening for PHP Debug Connections` waits for Xdebug on port 9003 and asks about a new connection (`Incoming Connection From Xdebug`, which saves the path mapping); a script
  that reaches a breakpoint is shown on its line and the Debug window (`Alt+5`) lists the call stack and
  the variables; `F8`, `F7`, `Shift+F8`, `Alt+F9` step, `F9` resumes and `Ctrl+F2` ends the session. `Alt+F8` or the evaluate bar of the Debug window evaluates an expression, the Watches
  (saved per project) are trees that can be edited, and resting the mouse on a variable shows its value.
- **Accessibility:** the editor is [visible to assistive technology](docs/accessibility.md) (not yet
  tried with a screen reader).

Behavior is documented per feature in [docs/parity](docs/parity/), including where it differs from
PhpStorm. Much of it has not been compared side by side yet.

## Not there yet

The road ahead, by the open tickets (the epics are
[here](https://github.com/pfitzer/PHPR/issues?q=is%3Aissue+label%3Aepic)):

- **Editing and intelligence:** [Reformat Code and Optimize Imports](https://github.com/pfitzer/PHPR/issues/347),
  [Quick Documentation and Parameter Info](https://github.com/pfitzer/PHPR/issues/348),
  [quick fixes, intentions and Extract refactorings](https://github.com/pfitzer/PHPR/issues/349),
  [the File Structure popup and the Structure window](https://github.com/pfitzer/PHPR/issues/350),
  [Go to Implementation and the hierarchies](https://github.com/pfitzer/PHPR/issues/351). The
  Problems window shows what the language server finds, not the inspections of PhpStorm, and
  Rename is the only refactoring.
- **Running and tools:** [a PHPUnit and Pest runner](https://github.com/pfitzer/PHPR/issues/353),
  [Composer](https://github.com/pfitzer/PHPR/issues/354),
  [PHPStan and PHP_CodeSniffer findings](https://github.com/pfitzer/PHPR/issues/355),
  [`direnv` support](https://github.com/pfitzer/PHPR/issues/363), Docker as a place where the code
  runs ([#302](https://github.com/pfitzer/PHPR/issues/302)).
- **Git:** [drop-downs for the Log filters](https://github.com/pfitzer/PHPR/issues/336),
  [several branches in the Log tree](https://github.com/pfitzer/PHPR/issues/337), single lines in a
  partial commit, lock and unlock of worktrees, `Unstash Changes`.
- **Editor groups:** [unsplit](https://github.com/pfitzer/PHPR/issues/325), resizing groups and
  dragging tabs between them ([#326](https://github.com/pfitzer/PHPR/issues/326)).
- **Release:** the Windows installer is not signed
  ([#266](https://github.com/pfitzer/PHPR/issues/266)); macOS is not supported.

The tool windows `Structure`, `Database` and `Notifications` are still empty. Of the WSL support
the language servers, the PHP interpreter (also in `direnv` and Nix environments), file watching,
Git and the terminal exist.

## Building and running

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
| `phpr-lsp` | Client for the language servers (completion, navigation, problems, rename, symbols) |
| `phpr-terminal` | Shells in pseudo terminals and their screens |
| `phpr-vcs` | Git: status, commit, log, merge, stash, worktrees |
| `phpr-debug` | Xdebug client (DBGp): listener, sessions, path mappings |

Design decisions are recorded as [ADRs](docs/adr/), PhpStorm reference behavior in
[docs/parity](docs/parity/), and performance numbers in [docs/benchmarks](docs/benchmarks/).
Releases (a Windows installer, a ZIP and a Linux `tar.gz` from every version tag) are described in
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
