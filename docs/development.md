# Development

## Quality gate

**CI is currently disabled** (GitHub-hosted minutes are too expensive for the private repository);
the local quality gate below is the only check. A self-hosted runner is planned in #100; re-enable the
workflow with `gh workflow enable ci.yml`. When enabled, CI (`.github/workflows/ci.yml`) runs on every
push to `main` and on every pull request:

| Job | What it checks |
|---|---|
| Format | `cargo fmt --all --check` |
| Clippy | `cargo clippy --workspace --all-targets --all-features -- -D warnings` on Linux |
| Test | `cargo test --workspace --all-features` on Linux |
| Dependencies | `cargo deny check advisories bans licenses sources` (RustSec advisories, licenses, sources) |

CI runs on Linux only, because Windows runners cost more. Windows is covered by running the gate
locally on Windows before every commit; code behind `cfg(windows)` is checked nowhere else.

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

Windows needs only the MSVC build tools. macOS is not supported by CI yet (see below).

macOS is not part of the CI matrix for now: the hosted macOS runners queued for a long time. Add a
`macos-latest` matrix to the `clippy` and `test` jobs once macOS support becomes a goal.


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

Branch protection and required status checks are not available for the private repository on the
free GitHub plan, so CI is advisory: always check `gh pr checks` before merging. Revisit this when
the repository is public (required checks: `Format`, `Clippy`, `Test` on Ubuntu and Windows,
`Dependencies (cargo-deny)`, `Third-party notices`).

## Secret scan

`scripts/secret-scan.sh` runs gitleaks over the whole history (all refs) with a pinned version, in Docker or with a local `gitleaks`, and prints findings redacted. Run it before making a repository public and after anything that touched credentials; CI runs it as the `Secret scan` job.
