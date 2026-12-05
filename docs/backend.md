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

## Linux build for WSL

```
scripts/backend.sh linux        # needs Docker
```

builds the same pinned sources (and PHPR's file watcher for WSL, see `docs/development.md`) for Linux x86_64 in an Alpine container (`rust:1.100-alpine`). The
result is linked statically against musl, so it needs no library of the distribution, and is put
next to `phpr` as `phpantom_lsp-linux-x86_64`. The build downloads the image, the crates and the
stubs; crates and compiled output are kept in the Docker volumes `phpr-backend-registry` and
`phpr-backend-target`.

`phpr_project::install_in_wsl` installs it into a distribution under
`~/.cache/phpr/backend/<tag>/` (`$XDG_CACHE_HOME` if set), once per content: an update goes next
to the old version, which is then removed. The program is started once to check that it runs. Only
x86_64 distributions are supported. Test against a real distribution:

```
PHPR_TEST_WSL_DISTRO=Ubuntu-24.04 PHPR_TEST_LINUX_BACKEND=target/release/phpantom_lsp-linux-x86_64   cargo test -p phpr-project --test wsl_install
```

## Projects in WSL

For a project opened through `\\wsl.localhost\<distro>\...` or `\\wsl$\...`,
`LanguageServer::for_project` installs the Linux build if needed (on the server's thread) and runs
it with `wsl.exe -d <distro> --cd <folder> --exec`. Paths are translated at the boundary of
`phpr-lsp`; files outside the distribution are not sent to this server. A `custom` backend command
names a program of the distribution. Without `phpantom_lsp-linux-x86_64` next to `phpr` the status
bar says that PHP intelligence is unavailable. Test:
`cargo test -p phpr-lsp --test wsl_server` with the variables above.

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
