# Spikes

Throwaway measurement programs. They are **not** part of the PHPR workspace (each has its own
`[workspace]` root), are not built by CI and must not be depended on by PHPR crates. Results are
recorded in `docs/` (see `docs/benchmarks/editor-performance.md`).

## gpui-editor-bench (ticket #11)

Compares gpui-component's built-in code editor with a custom `uniform_list` view on
`phpr-editor` + `phpr-syntax`.

```
(cd spikes/gpui-editor-bench    && cargo build --release)   # builtin (no highlighting) + custom
(cd spikes/gpui-editor-bench-hl && cargo build --release)   # builtin with gpui-component's highlighter
bash spikes/run-bench.sh results.jsonl                       # whole matrix, one window per run
```

`gpui-editor-bench-hl` builds the same `src/main.rs`; it is a separate package because
gpui-component's tree-sitter feature (0.26) conflicts with `phpr-syntax` (0.27).

Single run: `gpui-editor-bench.exe <builtin|custom> <1|10|50|line> <scroll|type|interactive>`
prints one JSON line (or keeps the window open for `interactive`, for manual IME/HiDPI checks).
Do not use the machine while the matrix runs; frame times are vsync-bound at the display rate.

## php-intelligence (ticket #45)

Measures PHP language intelligence candidates on a fixed question set (see
`docs/adr/0002-php-intelligence.md`). Needs a checkout of `symfony/symfony` (any PSR-4 project with a
`composer.json` works), Python 3 and, per candidate, the server.

```
python spikes/php-intelligence/gen_questions.py <symfony checkout> questions.json 150
# language servers (stdio), any LSP server works:
python spikes/php-intelligence/lsp_bench.py intelephense out.json questions.json -- node <intelephense.js> --stdio
python spikes/php-intelligence/lsp_bench.py phpantom_lsp out.json questions.json -- <phpantom_lsp>
# own tree-sitter prototype:
(cd spikes/php-intelligence/own && cargo run --release -- <symfony checkout> questions.json)
```

`lsp_bench.py` reports the time to `initialize`, to the first go to declaration and to the end of
indexing, latency and accuracy of go to declaration (class references and `$this->method()`
calls), completion hit rates and the working set of the server. The results of the run behind the
ADR are in `spikes/php-intelligence/results/`. One question of the set is a false positive of the
question generator (a class name inside a doc comment) that every candidate answers with nothing.

### Extended evaluation (ticket #69)

A small fixture project with fixed expectations for generics, PHPDoc types, traits, magic members,
common type narrowing and a `vendor/` dependency (`make_fixtures.py`, `fixture_questions.json`).
CI runs it against the pinned backend:

```
python spikes/php-intelligence/eval_fixtures.py <phpantom_lsp> [--vendor-classes 20000] [--json out.json]
```

It exits with 1 if an expected answer is missing, or if a question listed in `fixture_gaps.json`
(known gaps) passes. `--vendor-classes` adds generated classes to `vendor/` to see
how the time to the first answer grows. Results: `docs/parity/php-intelligence.md`.

## git-backend (ticket #46)

Times status, diff, blame and log of a repository with the `git` command line, gix and libgit2, and
checks whether their commits run hooks. Results: `docs/adr/0004-git-backend.md`.

```
(cd spikes/git-backend && cargo build --release)
spikes/git-backend/target/release/git-backend-spike <repository> <modified file> <blame file>
```

`SPIKE_SHORT=1` leaves out blame and hooks (for network shares). The hook check creates a
repository `hooks` next to the measured one and deletes an existing directory of that name.

## terminal (ticket #134)

Runs PowerShell, `cmd.exe` and a WSL shell in pseudo terminals and compares what
`alacritty_terminal` and `vt100` show. Results: `docs/adr/0005-terminal.md`.

```
(cd spikes/terminal && cargo build --release)
spikes/terminal/target/release/terminal-spike [WSL distribution]
```

With a distribution it creates and removes `/tmp/phpr term spike` there and needs `vim` and `htop`.

## js-intelligence (ticket #183)

Measures language servers for JavaScript/TypeScript, HTML, CSS and YAML (see
`docs/adr/0006-js-ts-intelligence.md`). Needs Python 3, Node and the servers, for example
`npm i typescript typescript-language-server @vtsls/language-server vscode-langservers-extracted yaml-language-server`
(plus `typescript@5` for `typescript-language-server`) and a checkout of `colinhacks/zod`.

```
python spikes/js-intelligence/bench.py ts <label> out.json <project root> <src dir> -- <server command>
python spikes/js-intelligence/bench.py web <label> out.json html|css|yaml -- <server command>
```

`typescript-language-server` needs `INIT_OPTIONS='{"tsserver":{"path":"<typescript>/lib/tsserver.js"}}'`
or a TypeScript 5 in the project's `node_modules`; TypeScript 7 runs as `tsc --lsp --stdio`.

## xdebug-dbgp (ticket #186)

Standard-library-only DBGp client for `docs/adr/0007-xdebug-debugging.md`: listens, accepts one
Xdebug connection, sets a line breakpoint, runs and prints the stop, stack and variables.

```
(cd spikes/xdebug-dbgp && cargo build --release)
spikes/xdebug-dbgp/target/release/xdebug-dbgp-spike 127.0.0.1:9003 file:///app/src/Cart.php 25
```

Then start a request against a PHP with Xdebug (`xdebug.start_with_request=yes`).
