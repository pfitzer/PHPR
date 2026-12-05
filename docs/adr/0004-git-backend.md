# ADR 0004: Git backend

- Status: Accepted
- Ticket: #46
- Date: 2026-12-05

## Context

The tooling epic (#52) needs Git status in the Project view and the editor gutter, a branch
widget, diff, blame, history and commit. Criteria: correct results on Windows and for WSL projects
(ADR 0003), speed on large repositories, commits that behave like the user's own (hooks,
configuration, signing, credentials), build effort and license.

## Options considered

1. **The `git` command line** of the system, started as a process.
2. **gitoxide (`gix` 0.91)**, a Git implementation in Rust (MIT or Apache-2.0).
3. **libgit2 (`git2` 0.21, libgit2 1.9.7)**, bindings to a C library.

### Measurements

Program: `spikes/git-backend`. Repository: symfony/symfony (17,080 files, 88,557 commits), one
modified file. Windows 11, release build, git 2.51.1, median of 3 to 5 runs. Times of the `git`
column include starting the process.

| Local NTFS | `git` | gix | libgit2 |
|---|---|---|---|
| Status incl. untracked | 81 ms | 249 ms | 381 ms |
| Diff of one file | 29 ms | 11 ms | 31 ms |
| Blame, file with 2,271 commits | 0.5 s | 0.9 s | **36 s** |
| Log, 200 commits | 25 ms | 12 ms | 8 ms (unsorted; 970 ms sorted by time) |
| Commit runs `pre-commit` hook | **yes** | no | no |
| Crates added (normal and build) | none | 114 | 14, plus a C library |

The diff times are not like for like: `git` and libgit2 produce a patch, the gix code only
computes the changed hunks.

The same repository inside WSL (Ubuntu 24.04):

| Repository in the distribution | Status | Result |
|---|---|---|
| `git` run inside it (`wsl.exe --exec`) | 99 ms | **correct** (1 change) |
| Windows `git` over `\\wsl.localhost` | 1,036 ms | **wrong**: 31 changes; executable bits and a symlink cannot be read over the share |
| gix over the share | | status fails (`os error 1`); log 191 ms, diff 156 ms work |
| libgit2 over the share | | refuses to open (owner check, on by default) |

Over the share `git` also refuses the repository until it is marked as a safe directory; the
measurement did that for its own process only. Inside the distribution, blame took 515 ms and log
78 ms, including the start of `wsl.exe`.

### Assessment

- `git`: correct everywhere, including WSL when run inside the distribution; commits run hooks
  and use the user's configuration. Costs: it must be installed, its output must be parsed (stable
  formats exist: `--porcelain=v2`, `-z`), and every call starts a process (about 25 ms on Windows).
- gix: fast for object access, no process start, pure Rust. Status was three times slower than
  `git` here and failed over the share; hooks would have to be implemented by PHPR; its API still
  changes between minor versions.
- libgit2: no hooks, blame unusable on files with long history, a C build. The library is GPL-2.0
  with a linking exception, which `cargo deny` does not see (the Rust crates are MIT/Apache-2.0);
  adopting it would need a license decision.

PhpStorm itself uses a Git executable (*Settings | Version Control | Git | Path to Git
executable*).

## Decision

**Option 1, the `git` command line**, for everything that reads or changes a repository.

- A `phpr-vcs` crate runs `git` with machine-readable output, off the UI thread, and is the only
  place that does. A setting holds the path of the executable, per system (Windows and each
  distribution separately); the default is `git` from the `PATH` of that system. Configuration,
  hooks, signing and credentials are therefore those of that system.
- **PHPR always uses the `git` of the system on which the code lies** (maintainer requirement).
  For code in a WSL distribution that is the `git` of exactly this distribution (the one named in
  the project path, not the default one), run through the same "run a command there" mechanism as
  ADR 0003. There is **no fallback** to the Windows `git` or to another distribution: if `git` is
  missing there, PHPR says so and offers no Git functions for the project.
- Live gutter markers must not start a process per keystroke: `phpr-vcs` reads the staged text of
  a file once and compares it with the editor buffer in memory.
- Git is only run in projects the user trusts: repository configuration can make Git execute
  programs (for example hooks and `core.fsmonitor`).
- gix stays an option for single read paths if process starts turn out too slow; that would be a
  new decision backed by a measurement.

## Consequences

- Positive: same behavior as the user's terminal, little code for commit, push and credentials,
  no large dependency, WSL works.
- Negative: PHPR needs an installed Git and must report clearly if it is missing or too old;
  output parsing needs tests against real repositories.
- Settled in #171: in WSL, commands that run hooks use the user's shell environment, including
  `direnv`; reading commands do not.
- Changed in #127: the markers compare with the **committed** text, not the staged one, as
  PhpStorm does without its staging area.
- Settled in #125: the oldest supported Git is 2.15 (raised to 2.26 in #128); the trust question follows PhpStorm's dialog
  (#161).
- Open: whether to use `fsmonitor` and the untracked cache for
  large repositories (not measured).

## Not measured

Push, fetch and merge; repositories with submodules or LFS; Linux and macOS.

## Follow-up tickets

1. `phpr-vcs`: find and run `git`, status of a project, tests with real repositories.
2. Status colors in the Project view and tabs; branch widget in the status bar.
3. Change markers in the editor gutter with the rollback popup.
4. Commit tool window (Ctrl+K) with diff.
5. Diff viewer, file history, annotate.
