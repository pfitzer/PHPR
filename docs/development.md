# Development

## Quality gate

CI (`.github/workflows/ci.yml`) runs on every push to `main` and on every pull request:

| Job | What it checks |
|---|---|
| Format | `cargo fmt --all --check` |
| Clippy | `cargo clippy --workspace --all-targets --all-features -- -D warnings` on Linux and Windows |
| Test | `cargo test --workspace --all-features` on Linux and Windows |
| MSRV | `cargo check` with Rust 1.91 (the `rust-version` of the workspace) |
| Dependencies | `cargo deny check advisories bans licenses sources` (RustSec advisories, licenses, sources) |

Run the same checks locally before committing (see the `rust-quality-gate` skill):

```
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo deny check        # requires: cargo install cargo-deny --locked
```

The license allowlist and source rules live in `deny.toml`. A new license must be reviewed by the
maintainer before it is added. MPL-2.0 (file-level copyleft) is not generally allowed; the three
crates of the GPUI stack that use it (`dwrote`, `option-ext`, `cbindgen`) are listed as exceptions.

## System libraries

The UI (GPUI) needs system packages on Linux. CI installs them; locally on Debian/Ubuntu:

```
sudo apt-get install -y libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev \n  libxcb1-dev libfontconfig-dev libvulkan-dev libasound2-dev libssl-dev
```

Windows needs only the MSVC build tools. macOS is not supported by CI yet (see below).

macOS is not part of the CI matrix for now: the hosted macOS runners queued for a long time. Add
`macos-latest` back to the `clippy` and `test` matrices (and to the branch protection checks) once
macOS support becomes a goal.

## Branch protection for `main`

Recommended settings (to be applied by the maintainer; not applied automatically):

- Require a pull request before merging.
- Require status checks to pass: `Format`, `Clippy (ubuntu-latest)`, `Clippy (windows-latest)`,
  `Test (ubuntu-latest)`, `Test (windows-latest)`, `MSRV (1.91)`, `Dependencies (cargo-deny)`.
- Require branches to be up to date before merging.
- Block force pushes and deletions.

Command (needs GitHub Pro/Team for private repositories; run after CI has run once so that the check
names exist):

```
gh api -X PUT repos/pfitzer/PHPR/branches/main/protection --input - <<'JSON'
{
  "required_status_checks": {
    "strict": true,
    "contexts": [
      "Format",
      "Clippy (ubuntu-latest)", "Clippy (windows-latest)",
      "Test (ubuntu-latest)", "Test (windows-latest)",
      "MSRV (1.91)", "Dependencies (cargo-deny)"
    ]
  },
  "enforce_admins": false,
  "required_pull_request_reviews": null,
  "restrictions": null,
  "allow_force_pushes": false,
  "allow_deletions": false
}
JSON
```
