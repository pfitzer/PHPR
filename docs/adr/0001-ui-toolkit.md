# ADR 0001: UI toolkit and rendering approach

- Status: **Accepted** (maintainer, 2026-12-02)
- Ticket: #1
- Date: 2026-12-02

## Context

PHPR must reproduce PhpStorm's look and feel: custom themes (Darcula / IntelliJ Light), docked
tool windows with stripes, editor tabs and splits, a custom-rendered code editor, popups,
tree views, and a full action/keymap system. Requirements that drive the choice:

1. Pixel-level control over theming and widget appearance.
2. High-quality, fast text rendering; large files (50 MB+) with virtualized scrolling.
3. Docking/tool-window/split layouts.
4. Retained UI state suited to a long-lived, complex application (not a tool panel).
5. IME, HiDPI, accessibility, native-feeling input on Windows/Linux/macOS.
6. Permissive licensing and a maintained codebase.

## Candidates

Versions verified on crates.io on 2026-12-02.

| Candidate | Version | Model | Notes |
|---|---|---|---|
| GPUI (+ `gpui-component`) | gpui 0.2.2, gpui-component 0.12.0 | Retained/hybrid, GPU-rendered, Zed's framework | Built for a code editor (Zed). `gpui-component` provides 60+ widgets, docking, tree-sitter-enabled editor component. Apache-2.0. API is pre-1.0 and changes frequently; ecosystem smaller. |
| iced | 0.14.0 | Elm architecture, wgpu/tiny-skia | Clean architecture, custom widgets possible; docking and a high-performance editor widget would be largely self-built. |
| egui / eframe | 0.38.0 | Immediate mode | Fastest to prototype; immediate-mode layout/state is a poor fit for pixel-exact, themed, deeply stateful IDE UI; text/IME/accessibility weaker for editor use. |
| Slint | 1.19.1 | Declarative markup, compiled | Good theming, but custom editor rendering and docking require escape hatches; licensing (GPLv3 / royalty-free / commercial) needs review. |
| Custom: winit + wgpu + parley/cosmic-text (+ vello) | wgpu 30.0.2, parley 0.13.0, cosmic-text 0.19.0, vello 0.12.0 | Own widget toolkit | Maximum control and exact PhpStorm fidelity; by far the highest cost (layout, input, focus, a11y, IME all ours). |

## Evaluation

Score 1 (poor) – 5 (excellent). Preliminary, based on documentation and ecosystem research;
spike results (below) must confirm or change the scores.

| Criterion | GPUI | iced | egui | Slint | Custom |
|---|---|---|---|---|---|
| Theming / pixel control | 4 | 4 | 2 | 3 | 5 |
| Text rendering / large files | 5 | 3 | 2 | 3 | 4 |
| Docking / tool windows | 3 (component lib) | 2 | 2 | 2 | 1 (all ours) |
| Fit for stateful IDE | 5 | 4 | 2 | 3 | 5 |
| IME / a11y | 3 | 3 | 2 | 3 | 1 |
| Time to first usable UI | 4 | 3 | 5 | 3 | 1 |
| Stability / maturity risk | 2 | 3 | 4 | 4 | 3 |
| License fit | 5 | 5 | 5 | 2 | 5 |

## Recommendation (proposed)

**Use GPUI with `gpui-component` as the UI layer**, with PHPR's own editor view and theming on top,
pinned to exact versions in `[workspace.dependencies]`.

Reasoning: it is the only candidate designed from the start for a high-performance code editor,
it already provides docking, trees, tabs and an editor component to build on, and Apache-2.0
fits. The main risk is API churn and a thinner ecosystem; mitigate by pinning versions, wrapping GPUI
behind a thin `phpr-ui` layer (no GPUI types in `phpr-editor`/`phpr-syntax`/`phpr-index`), and
keeping the editor model UI-independent (ticket for the text buffer, #4).

**Fallback:** iced, with the same isolation boundary, if the GPUI spike shows blocking problems
(Windows build, IME, stability).

**Rejected:** egui (immediate mode unsuitable for pixel-exact IDE chrome), Slint (licensing and custom
editor rendering), fully custom wgpu stack (cost; revisit only for the editor surface if GPUI text
rendering is insufficient).

## Consequences

- Core crates stay UI-agnostic; only `phpr-ui` and `phpr-app` depend on the toolkit.
- Version upgrades of GPUI are explicit, ticketed work.
- If GPUI is abandoned, migrating to iced or a custom stack is limited to `phpr-ui`.

### Spike results

Setup: Windows 11, rustc 1.100.1, release builds, single window with two tabs and one editor
showing a generated ~1 MB PHP file (~11,000 lines) with PHP highlighting. Throwaway code, not part
of the repository. Measured 5 s after window creation.

| | GPUI (gpui-kit 0.12.0) | iced 0.14.0 |
|---|---|---|
| Builds on Windows | yes (needs rustc >= 1.91 via `notify` 9) | yes |
| Release build time (cold) | ~2 min (+ ~2 min for deps on first check) | ~2 min |
| Binary size | 26.8 MB | 13.3 MB |
| Window visible after | ~0.93 s | ~0.76 s |
| Working set with 1 MB file | **117 MB** | **558 MB** |
| Line-number gutter | built in | not provided (`text_editor` has none) |
| PHP highlighting | yes (feature `tree-sitter-php`) | yes (syntect, `highlighter` feature) |
| Tabs | `TabBar`/`Tab` component | plain buttons (no tab widget) |
| Docking | `dock` module in gpui-component (not yet evaluated) | none |

**Not measured:** scrolling and typing latency, 50 MB files, IME, HiDPI behavior, and
accessibility. These must be covered by follow-up tickets before the editor view (#6) is built.

### Findings

- `gpui-component`/`gpui-kit` are **not built on the crates.io `gpui` 0.2.2**. They depend on
  `gpui-pre` 0.3.15, a snapshot of Zed's GPUI (`zed@a36d485`), and the platform entry point is
  `gpui_kit::application()`. PHPR must depend on `gpui-kit` (single dependency) and must not mix in
  `gpui` 0.2.2, or types will not match.
- GPUI Kit's README claims a stable code editor at 200K lines, while the `gpui-base` source docs
  state "up to about 50K lines" and "not a full-featured code editor". PhpStorm handles far larger
  files; PHPR will likely need its own editor view (rope buffer from #4, own rendering) on top of GPUI
  primitives rather than relying on the built-in editor component.
- The toolkit requires a very recent stable Rust and declares no `rust-version`: `notify` 9 needs
  1.91, `oo7` (Linux) 1.92, `gpui-pre-util` uses `slice::as_array` (1.93) and `gpui-pre-macros` uses
  `str::trim_prefix` (newer still; found by CI in #5). The workspace `rust-version` therefore follows
  the current stable (1.100) and there is no MSRV CI job.
- iced's `text_editor` is a basic widget: no gutter, no tabs, ~5x the memory for the same file.
  Reaching PhpStorm's feature set means building most of the editor chrome ourselves.
- Both toolkits start in under a second.

### Performance spike (#11)

Full method, environment and tables: [docs/benchmarks/editor-performance.md](../benchmarks/editor-performance.md).
Summary (Windows 11, i7-10700F, RTX 3070, 60 Hz, scale 1.0; 1 / 10 / 50 MB PHP and one 1 MB line):

| | builtin `Editor` | builtin + its highlighter | custom view (`phpr-editor` + `phpr-syntax`) |
|---|---|---|---|
| Scroll frame p99 at 50 MB | 17.5 ms | 17.5 ms (but **no colors at 50 MB**) | 19.3 ms |
| Typing, UI-thread cost per key | 0.1 ms | 0.1 ms | 0.0 ms edit + **358 ms** syntax reparse at 50 MB (6.5 ms at 1 MB, 68 ms at 10 MB) |
| First frame | 744 ms (50 MB) | 772 ms | **9.7 s** (full parse on the UI thread) |
| RSS at 50 MB | 406 MB | 1.8 GB | 2.2 GB |
| 1 MB single line | scrolls, 4.3 ms per key | scrolls | **hangs** (no result in 90 s) |
| Accessibility (UIA probe) | one unnamed `Edit` node | same | no nodes |
| Model | own text model and undo | same | `phpr_editor::Document` (multi-caret, column selection, line endings, undo coalescing) |

- GPUI renders and scrolls a 50 MB document at the vsync rate, also through a custom
  `uniform_list` view; the rendering path is not the limiting factor.
- The built-in highlighter silently stops coloring somewhere between 10 and 50 MB.
- tree-sitter parsing is the expensive part: full parse 15 s and a 360 ms reparse per keystroke at
  50 MB (flat 112k-node file); a size limit and a worker thread are required.
- `gpui-component`'s highlighter needs tree-sitter 0.26, `phpr-syntax` uses 0.27: both cannot be
  in one build.

### Decision

Accepted by the maintainer on 2026-12-02 (ticket #11 benchmark results):

- **Go: GPUI + `gpui-kit` behind `phpr-ui`** (unchanged). Rendering performance is sufficient.
- **Go: a custom editor view** built on `phpr-editor` (model) and `phpr-syntax` (highlighting) with
  GPUI primitives (`uniform_list`, `StyledText`).
- **No-go: the built-in `gpui-component` `Editor` as PHPR's code editor.** It performs well, but it
  has its own text model (PHPR's multi-caret/column-selection/line-ending/undo model from
  `phpr-editor` cannot drive it), its highlighter cannot coexist with `phpr-syntax` and fails
  silently on large files. It remains usable for small inputs (dialogs, search fields).
- Conditions for the custom view (to be covered by the #6 ticket and follow-ups): parse and highlight
  off the UI thread via `SyntaxWorker` and show plain text first; a size limit for the syntax tree
  (proposal 2.5 MB); clipping/virtualization of very long lines; own accessibility nodes; verify IME
  and HiDPI (manual checks open, see the benchmark doc). Thresholds are listed in the benchmark doc.
