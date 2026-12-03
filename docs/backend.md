# Language server backend

PHP intelligence comes from a language server behind the `phpr-lsp` client (ADR 0002). The default
backend is [`phpantom_lsp`](https://github.com/PHPantom-dev/phpantom_lsp) (MIT, Rust), shipped as a
binary next to the `phpr` executable.

## Build and install

```
scripts/backend.sh install      # release build, copied to target/debug and target/release
```

`cargo build` does not build the backend (it is not a workspace member and takes several minutes).
After the script, `phpr` finds `phpantom_lsp[.exe]` in its own directory; the start-up log says so
(`language server backend found`) or warns that the backend is missing. A custom backend is selected
with `intelligence.backend`/`intelligence.command` (see `docs/settings.md`).

For a release, run `scripts/backend.sh install` and put `target/release/phpantom_lsp[.exe]` into
the same directory as `phpr` in the package, together with `THIRD_PARTY_NOTICES.md`.

## Pin and audit

- `backend/Cargo.toml` pins the version (`phpantom_lsp = "=x.y.z"`); `backend/Cargo.lock` pins every
  dependency. The package builds nothing itself: `cargo build -p phpantom_lsp --bin phpantom_lsp`
  is run in it (`--locked`), so the binary has exactly the audited dependency versions.
- CI audits that tree with `cargo deny` (advisories, licenses, sources) and lists its licenses in
  `THIRD_PARTY_NOTICES.md`; the `Language server backend` job builds the binary and runs the
  `phpr-lsp` tests against it (`PHPR_TEST_LSP_BACKEND`).
- The upstream lock of `phpantom_lsp` 1.1.0 contained crates with known advisories (`url`,
  `rustls-webpki`, `webpki-roots`, `zip`) and a yanked `pin-project-lite`; they were updated in
  `backend/Cargo.lock` with `cargo update -p ...` (compatible versions only).
- The PHP standard library stubs (`phpstorm-stubs`, Apache-2.0; documentation text CC-BY 3.0) are
  fetched at build time at the commit and hash pinned in the `stubs.lock` of `phpantom_lsp`, and
  embedded in the binary. Set `PHPANTOM_STUBS_DIR` to build without that download.

## Update

1. Change the version in `backend/Cargo.toml`, run `cargo update -p phpantom_lsp` in `backend/`.
2. `cargo deny --manifest-path backend/Cargo.toml --config deny.toml check`; fix advisories with
   `cargo update -p <crate>`.
3. `scripts/backend.sh install`, run `PHPR_TEST_LSP_BACKEND=$(scripts/backend.sh path) cargo test -p phpr-lsp`.
4. `scripts/notices.sh`.
