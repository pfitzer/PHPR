# Editor performance on GPUI (ticket #11)

Measurements behind the editor decision in [ADR 0001](../adr/0001-ui-toolkit.md). The code lives in
`spikes/` (throwaway, not part of the workspace, not built by CI) and `crates/phpr-syntax/benches`.

## Environment

- Windows 11 Pro, Intel Core i7-10700F, 64 GB RAM, NVIDIA GeForce RTX 3070.
- Primary display 1920x1080 at **100 % scale (scale factor 1.0), 60 Hz**.
- Release builds, rustc 1.100.1, gpui-kit 0.12.0 (`gpui-pre` 0.3.15), tree-sitter-php 0.25.2.
- RustRover was open and idle in the background. One run per case; results of single runs have
  some noise (a few ms in `max`).

## Method

Test files are generated in memory (no data files): realistic PHP classes (1, 10 and 50 MB; 50,944 lines per MB, so 2,499,284 lines at
50 MB) and one 1 MB single line (`<?php $a = ["item0", "item1", ...];`).

Three editors are compared (`spikes/run-bench.sh` runs the matrix, one window per run):

| Name | What it is |
|---|---|
| `builtin` | `gpui-component` `Editor`, no syntax highlighting. |
| `builtin-hl` | The same with gpui-component's tree-sitter PHP highlighting (feature `tree-sitter-php`). Separate package, because gpui-component needs tree-sitter 0.26 and `phpr-syntax` uses 0.27, which cannot share one build. |
| `custom` | `uniform_list` over a `phpr_editor::Document`; every visible line is drawn with `StyledText` and highlight spans from `phpr_syntax::PhpSyntax`, queried per line on every frame. Parsing and edits run **on the UI thread** in the spike (the production design uses `SyntaxWorker`). |

Scenarios:

- **scroll**: 400 frames; every frame the view moves 3 lines further (builtin: cursor moves, custom:
  `scroll_to_item`). Frame time is the interval between consecutive frame callbacks. The display is
  vsync-bound at 60 Hz, so a healthy value is 16.7 ms; larger values are dropped frames.
- **type**: 200 keystrokes at the middle of the file. `sync` is the time spent in the edit call on
  the UI thread, `frame` is the time from the edit call until the next frame starts (includes up to
  one vsync interval).
- **open**: time from creating the view with the text until the first frame callback.
- RSS is the working set of the process at the end of the run.

## Results

### Scroll (frame interval, ms, 60 Hz)

| File | Editor | p50 | p99 | max | RSS MB |
|---|---|---|---|---|---|
| 1 MB | builtin | 16.7 | 19.4 | 23.7 | 69 |
| 1 MB | builtin-hl | 16.7 | 17.1 | 19.5 | 119 |
| 1 MB | custom | 16.7 | 17.2 | 20.7 | 106 |
| 10 MB | builtin | 16.7 | 17.6 | 21.3 | 130 |
| 10 MB | builtin-hl | 16.7 | 17.5 | 21.1 | 547 |
| 10 MB | custom | 16.7 | 17.7 | 19.5 | 497 |
| 50 MB | builtin | 16.7 | 17.5 | 18.6 | 406 |
| 50 MB | builtin-hl | 16.7 | 17.5 | 28.1 | 1766 |
| 50 MB | custom | 16.7 | 19.3 | 19.9 | 2230 |
| 1 MB line | builtin | 16.7 | 33.7 | 43.2 | 76 |
| 1 MB line | builtin-hl | 16.7 | 17.0 | 21.1 | 160 |
| 1 MB line | custom | **no result within 90 s** | | | | |

### Open (ms)

| File | builtin | builtin-hl | custom |
|---|---|---|---|
| 1 MB | 29 | 59 | 236 |
| 10 MB | 163 | 191 | 1964 |
| 50 MB | 744 | 772 | 9677 |
| 1 MB line | 27 | 55 | timeout |

`custom` is dominated by the synchronous full tree-sitter parse (see below).

### Typing

| File | Editor | sync p50 / p99 (ms) | syntax edit p50 (ms) | next frame p50 / p99 / max (ms) |
|---|---|---|---|---|
| 1 MB | builtin | 0.1 / 0.2 | – | 16.7 / 17.2 / 17.3 |
| 1 MB | custom | 0.0 / 0.0 | 6.5 | 16.7 / 17.1 / 17.2 |
| 10 MB | builtin | 0.1 / 0.2 | – | 16.7 / 17.5 / 17.5 |
| 10 MB | builtin-hl | 0.1 / 0.2 | – | 16.7 / 17.6 / 17.6 |
| 10 MB | custom | 0.0 / 0.0 | 68.5 | **70.0 / 74.8 / 82.5** |
| 50 MB | builtin | 0.1 / 0.2 | – | 16.7 / 17.7 / 30.4 |
| 50 MB | builtin-hl | 0.1 / 0.2 | – | 16.7 / 17.4 / 17.5 |
| 50 MB | custom | 0.0 / 0.0 | 358 | **360 / 407 / 5253** |
| 1 MB line | builtin | 4.3 / 4.9 | – | 16.7 / 16.9 / 16.9 |
| 1 MB line | custom | **no result within 90 s** | | |

The `custom` editing itself (`phpr_editor::Document`, 0.0 ms) is not the cost; the blocking cost is
the incremental tree-sitter reparse in the spike.

### Syntax layer on its own (`cargo bench -p phpr-syntax`)

| File | Full parse | Edit (insert + delete a char = 2 reparses) | Highlights of 60 lines |
|---|---|---|---|
| 1 MB | 215 ms | 12.6 ms | 348 µs |
| 10 MB | 2.05 s | 157 ms | 357 µs |
| 50 MB | 15.5 s (11.8-19.9) | 803 ms | 456 µs |

An ad-hoc profile of one edit at 10 MB: tree-sitter incremental parse 92-98 ms, newline counting for
the row/column 2.4 ms, `String` splice 0.35 ms, `Tree::edit` 7.5 µs. The cost is tree-sitter's
reparse of a very flat tree (the generated file has 112,026 top-level nodes under the root), so it
scales with the number of siblings, not only the file size. Real files rarely have that many
top-level statements, but data files and generated code do.

## Findings

1. **GPUI's rendering path is not the bottleneck.** `custom` scrolls 1, 10 and 50 MB files at the
   vsync rate (p99 17.2 / 17.7 / 19.3 ms) with per-line highlight queries on every frame
   (about 0.35-0.5 ms for 60 lines).
2. **Full tree-sitter parsing does not scale to huge files**: 15 s and 2.2 GB RSS at 50 MB; a single
   keystroke costs 6.5 ms at 1 MB, 68 ms at 10 MB, 360 ms at 50 MB. It must run off the UI thread
   and be limited by file size.
3. **The built-in editor stays smooth up to 50 MB** (scroll, typing, open < 1 s) **but its
   highlighter gives up on large files**: the screenshot-verified result is colored text at 1 MB
   and 10 MB and *plain text at 50 MB* (no error, no indication). Its numbers at 50 MB measure
   unhighlighted text.
4. **Single 1 MB line**: the built-in editor copes (typing 4.3 ms). The custom view hangs, because
   it shapes the whole line as one text run; it needs to clip/virtualize long lines.
5. **Memory** (50 MB): builtin 406 MB (8x the file), builtin-hl 1.8 GB, custom 2.2 GB (rope + text
   copy for the parser + syntax tree).
6. **tree-sitter version conflict**: `gpui-component` (feature `tree-sitter`) requires tree-sitter
   ^0.26.13; `phpr-syntax` uses 0.27.2. Because of `links = "tree-sitter"` only one can exist in a
   build. Using PHPR's own editor view avoids enabling gpui-component's highlighter; otherwise
   `phpr-syntax` must move to 0.26.
7. **Accessibility (UI Automation probe)**: the built-in editor window exposes one `Edit` node
   (AccessKit is bridged to UIA on Windows, but the node has no name); the custom view exposes **no
   nodes** (0 descendants). The custom editor view must publish its own text/caret nodes.
8. **DPI**: all runs used scale factor 1.0 (the only display). HiDPI behavior was not measured.

## Thresholds for the production editor view (#6)

At 60 Hz (re-evaluate on 120/144 Hz displays; the limits scale with the vsync interval `V`):

| Metric | Threshold |
|---|---|
| Scroll frame interval | p99 <= 1.2 V (20 ms at 60 Hz), max <= 2 V, on the 50 MB file |
| Typing, work on the UI thread per keystroke | <= 4 ms (a quarter frame) |
| Keystroke to next frame | p99 <= 1.2 V; parsing and highlighting never block it |
| First painted frame (plain text) | <= 1 s for 50 MB, <= 250 ms for <= 10 MB; highlighting may arrive later |
| Long lines | a 1 MB line scrolls and accepts typing within the same frame limits |
| Memory, plain text | <= 10x file size |
| Syntax tree | built only below a size limit (proposal: 2.5 MB, PhpStorm's default limit for full code insight); above it, plain text or a lexer-only highlighter |

## Not measured / manual checks (maintainer)

These need a human at the keyboard or other displays. `gpui-editor-bench.exe <builtin|custom> <1|10|50|line> interactive` (see `spikes/README.md`) opens
the window for them.

- [ ] IME: Japanese/Chinese composition, dead keys on the German layout (`^` + `e`, `~`, `` ` ``),
  AltGr combinations, in builtin and custom.
- [ ] HiDPI: 125 %, 150 %, 200 % scaling, and dragging the window between monitors with different
  scaling.
- [ ] Narrator: reads the editor text (builtin), what the custom view must provide.
- [ ] Comparison with PhpStorm on the same files (scroll feel, typing latency).
