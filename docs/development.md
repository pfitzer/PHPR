# Development

## Quality gate

CI (`.github/workflows/ci.yml`, GitHub-hosted runners) runs on every push to `main`, on every pull
request and on demand (`gh workflow run ci.yml`; a run on a branch is replaced by a newer push to
the same branch). Run the same checks locally before committing; `main` is protected and needs the
checks listed under "Branch protection".

| Job | What it checks |
|---|---|
| Format | `cargo fmt --all --check` |
| Clippy | `cargo clippy --workspace --all-targets --all-features -- -D warnings` on Linux and Windows |
| Test | `cargo test --workspace --all-features` on Linux and Windows |
| Dependencies | `cargo deny check advisories bans licenses sources` (RustSec advisories, licenses, sources), also for `backend/` |
| Third-party notices | `scripts/notices.sh` succeeds (no unaccepted or unclear license) |
| Secret scan | gitleaks over the whole history (`scripts/secret-scan.sh`) |
| Language server backend | builds the pinned backend and the static Linux build, talks to it and to the pinned TypeScript server (`PHPR_TEST_LSP_BACKEND`, `PHPR_TEST_TYPESCRIPT`), evaluates the PHP fixtures; needs Docker, not a required check |

Tests that need a WSL distribution (`PHPR_TEST_WSL_DISTRO`) are skipped in CI. Run the gate locally
on Windows before every commit as well; it also covers what the hosted runners cannot (WSL).

Run the same checks locally before committing (see the `rust-quality-gate` skill):

```
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo deny check        # requires: cargo install cargo-deny --locked
```

The license allowlist and source rules live in `deny.toml`. A new license must be reviewed by the
maintainer before it is added. MPL-2.0 (file-level copyleft) is allowed, as PHPR is open source
(maintainer decision, ticket #5); GPL/LGPL/AGPL are not.

## UI tests

`crates/phpr-ui/src/window/ui_tests.rs` drives the main window without a screen (GPUI's test
platform): keys go through the keymap, text through the text input, mouse events through hit
testing. They run with `cargo test`. Add one for every user-visible interaction.

The test platform differs from the real one in two ways to keep in mind: it measures text with a
stand-in text system, so only relative positions (`Ui::point_of`) are meaningful, and its simulated
keystrokes would also type a line break or tab, so `Ui::keys` sends key events only.

### Screenshot comparison

GPUI cannot render images without a window on Windows, so this is a separate, opt-in check of the
real application:

```
cargo build
python scripts/ui-screenshots.py             # compare with tests-ui/reference/
python scripts/ui-screenshots.py --update    # after an intended visual change
```

It needs Pillow, opens a PHPR window twice (without taking the focus) and compares both themes.
The pictures depend on display scale and graphics driver: references only fit the machine setup
they were made on (currently the maintainer's, at 100% scale). Commit updated references together
with the change that caused them and look at them first. They show PHPR only.

## PHP

The tests of running a script and of starting it with the debugger use a stand-in for `php`. To
try them against a real PHP, name it; the test with Xdebug runs only if the extension is loaded
(`php -m`), and the others are skipped without the variable:

```
PHPR_TEST_PHP=C:/tools/php85/php.exe cargo test -p phpr-project --test real_php
```

## WSL

A path under `\\wsl.localhost\<distro>\` or `\\wsl$\<distro>\` is code in that distribution
(`phpr_project::Location`, ADR 0003 and 0004). Tests that need a real distribution are skipped
unless it is named:

```
PHPR_TEST_WSL_DISTRO=Ubuntu-24.04 cargo test -p phpr-project --test wsl
```

Windows cannot watch the share of a distribution. PHPR therefore runs a small watcher of its own
inside it (`phpr-wsl-watch`, built by `scripts/backend.sh linux` and installed like the language
server). The file index watches the project without its ignored directories, the Project tree the
expanded ones; the watcher ends when PHPR closes its input. Without the binary a warning is logged
and changes show after reopening. Test:

```
PHPR_TEST_WSL_DISTRO=Ubuntu-24.04 PHPR_TEST_LINUX_WATCHER=target/release/phpr-wsl-watch-linux-x86_64 \
  cargo test -p phpr-project --test wsl_watch
```

## System libraries

The UI (GPUI) needs system packages on Linux. CI installs them; locally on Debian/Ubuntu:

```
sudo apt-get install -y libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev \n  libxcb1-dev libfontconfig-dev libvulkan-dev libasound2-dev libssl-dev
```

The Linux archive of a release needs the same libraries on the machine that runs it (the packages
without `-dev`: `libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libxcb1 libfontconfig1
libdbus-1-3 libvulkan1`, and a Vulkan driver for the GPU); the release notes say so. The `.deb` and
the `.rpm` install them: a library that PHPR starts to need goes into `packaging/linux/libraries.txt`.

The file and folder choosers come from the desktop: `xdg-desktop-portal` with a backend (for example
`xdg-desktop-portal-gtk`), or `zenity` for the choosers that open something. Desktops have the portal;
a plain WSL distribution has neither: `sudo apt-get install zenity`.

Windows needs only the MSVC build tools. macOS is not supported by CI yet (see below).

macOS is not part of the CI matrix for now: the hosted macOS runners queued for a long time. Add a
`macos-latest` matrix to the `clippy` and `test` jobs once macOS support becomes a goal.


## Website

The website (GitHub Pages) is built by `scripts/build-site.py`, which holds the text; the style and
the screenshots are in `site/`. `.github/workflows/pages.yml` deploys it from `main`.

```
python3 scripts/site-screenshots.py          # needs Docker, target/debug/phpr and phpantom_lsp
python3 scripts/site-screenshots.py rename   # single pictures
python3 scripts/build-site.py                # into target/site
```

The pictures are taken in a container with a virtual X server, so they are the same on every
machine and contain only the sample project. Retake them after visible changes of the UI and look
at them: a step that no longer works still gives a picture. A new feature gets a picture in
`site-screenshots.py` and an entry in `build-site.py`; the build fails if one of them is missing.
The image of the container needs a glibc that is at least as new as the one `phpr` was built with.

## Third-party notices

`THIRD_PARTY_NOTICES.md` is generated. CI verifies that generation succeeds, i.e. that every dependency
has an accepted license (the output differs slightly between Windows and Linux, so CI does not diff
it). Regenerate the file after changing dependencies and before every release:

```
cargo install cargo-about --locked --features cli
scripts/notices.sh
```

The script covers the workspace crates and the dependency tree of the bundled language server
backend (`backend/`, see `docs/backend.md`). The accepted licenses in `about.toml` and
`backend/about.toml` must stay in sync with `deny.toml` (the backend adds two per-crate
exceptions there).

## Branch protection

`main` is protected (`scripts/protect-main.sh`, run once for the public repository). These checks
must pass: `Format`, `Clippy` and `Test` on Ubuntu and Windows, `Dependencies (cargo-deny)`,
`Third-party notices` and `Secret scan`. Force pushes and deleting `main` are refused.
Administrators can still merge, because there is one maintainer; no reviews are required. The
`Language server backend` job (builds the backend, needs Docker) is not required: it takes long
and depends on downloads. Keep the names in the script in sync with `ci.yml`. A pull request whose
checks are red is not merged.

## Secret scan

`scripts/secret-scan.sh` runs gitleaks over the whole history (all refs) with a pinned version, in Docker or with a local `gitleaks`, and prints findings redacted. Run it before making a repository public and after anything that touched credentials; CI runs it as the `Secret scan` job.
