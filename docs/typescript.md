# JavaScript and TypeScript intelligence

Completion (`Ctrl+Space`) and Go to Declaration (`Ctrl+B`) for `.js .jsx .mjs .cjs .ts .mts .cts
.tsx` files come from the native TypeScript language server (`tsc --lsp --stdio`, TypeScript 7,
Apache-2.0, no Node), chosen in ADR 0006. It runs behind `phpr-lsp` as its own server next to the
PHP one (`ServerSet`).

## Where the server comes from

In this order (`phpr_lsp::backend::resolve_typescript`):

1. `intelligence.typescript_command` in the settings (any LSP server over stdio).
2. The project's own TypeScript 7 or later: `node_modules/typescript` (version from its
   `package.json`) with the native program in `node_modules/@typescript/typescript-<platform>/lib`.
   TypeScript 5 and 6 have no native server and are ignored.
3. The copy next to the `phpr` executable, in `typescript/`. A project in WSL gets the Linux
   build in `typescript-linux-x64/` instead (see below).

**The server only starts in trusted projects** (`trusted_projects`), whatever the source. ADR 0006
allowed the bundled one in untrusted projects as well, if TypeScript 7 loads no project code;
that is not verified, so PHPR does not rely on it.

## Install the bundled copy

```
scripts/typescript.sh install    # downloads @typescript/typescript-<platform>@7.0.2 from npm
```

The script checks the integrity hash pinned in it and copies `lib/` (the program and the
standard library `.d.ts` files, about 28 MB) plus `LICENSE` and `NOTICE.txt` to
`target/{debug,release}/typescript/`. For a release put that directory next to `phpr` with
`THIRD_PARTY_NOTICES.md`. To update, change `version` and the hashes
(`npm view @typescript/typescript-<platform>@<version> dist.integrity`) and run `scripts/notices.sh`.

## Projects in WSL

```
scripts/typescript.sh linux      # downloads @typescript/typescript-linux-x64, no Docker needed
```

puts `typescript-linux-x64/` (program, `lib*.d.ts`, `LICENSE`, `NOTICE.txt`, `VERSION`) next to
`phpr`. When the server of a WSL project starts, `phpr_project::install_bundle_in_wsl` copies the
directory as a tar stream into `~/.cache/phpr/typescript/<version>/` of the distribution (once;
an update goes next to the old one, which is removed), checks that `tsc --version` runs and
starts it with `wsl.exe -d <distro> --cd <folder> --exec`. Only x86_64 distributions are
supported. A project's own `typescript-linux-x64` package in `node_modules` is preferred.

## Test against the real server

```
PHPR_TEST_TYPESCRIPT=target/debug/typescript/tsc.exe cargo test -p phpr-lsp --test server real_typescript
```

Against a real distribution (installs into the user's cache there):

```
PHPR_TEST_WSL_DISTRO=Ubuntu-24.04 PHPR_TEST_LINUX_TYPESCRIPT=target/debug/typescript-linux-x64   cargo test -p phpr-lsp --test wsl_server typescript
PHPR_TEST_WSL_DISTRO=Ubuntu-24.04 cargo test -p phpr-project --test wsl_install bundle
```

## Not done yet

- Diagnostics (errors), hover and auto-import are not used by the editor; only completion and
  Go to Declaration are wired.
