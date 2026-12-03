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
