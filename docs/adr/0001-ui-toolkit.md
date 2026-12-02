# ADR 0001: UI toolkit and rendering approach

- Status: **Proposed** (awaiting maintainer decision)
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

## Spike status

See "Spike results" — to be completed before this ADR is accepted.

### Spike results

- GPUI 0.2.2 + gpui-component 0.12.0 `cargo check` on Windows 11 with rustc 1.90.0: **dependency resolution fails** because transitive crates (`notify` 9.0.0, `notify-types` 2.3.1) require rustc 1.91. Needs a toolchain upgrade (or pinning older versions) before the compile spike can continue. Not yet compiled.
- Second candidate (iced): _not yet run_
- Window + tabs + text area + 1 MB text scrolling: _not yet run_
