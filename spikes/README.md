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
