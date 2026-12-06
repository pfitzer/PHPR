# ADR 0006: Language intelligence for JavaScript, TypeScript, HTML, CSS and YAML

- Status: **Proposed** (needs the maintainer's acceptance)
- Ticket: #183
- Date: 2026-12-06

## Context

Highlighting for these languages exists (#182). Completion, Go to Declaration and errors need
semantic analysis. ADR 0002 chose "a language server behind `phpr-lsp`" for PHP, with a bundled
backend and no runtime to install. The same criteria apply here (single download, permissive
licenses, quality, latency, small team, offline), plus two new ones: a server may run **code of the
project** (plugins), and WSL projects run their servers inside the distribution (ADR 0003).

## Options

| | Option | Runtime | License | Notes |
|---|---|---|---|---|
| A | `typescript` 7.x native (`tsc --lsp --stdio`, the Go port) | none (native binary, 24 MB `tsc.exe`) | Apache-2.0 | JS and TS (and JSX/TSX); stable since 7.0 (`latest` on npm is 7.0.2) |
| B | `typescript-language-server` 6.1 on `tsserver` (TypeScript 5) | Node | Apache-2.0 | The classic; runs project TypeScript and its plugins |
| C | `@vtsls/language-server` 0.3 (VS Code's TypeScript extension) | Node | MIT | Richer VS Code features, bundles its own TypeScript |
| D | `vscode-langservers-extracted` (HTML, CSS/SCSS/Less, JSON) | Node | MIT | 67 MB installed |
| E | `yaml-language-server` 2.0 | Node | MIT | Completion and validation need a JSON schema |
| F | Own analysis on tree-sitter | none | ours | Cheap for HTML tag/CSS property completion from static data; a type model for JS/TS is out of reach (see ADR 0002 A) |

## Measurements

Script: `spikes/js-intelligence/bench.py`, raw results in `spikes/js-intelligence/results/`.
Setup: Windows 11, i7-10700F, Node 22.12, one run per server, warm file cache. Corpus:
`colinhacks/zod` (`packages/zod`, 333 `.ts` files, module `nodenext`, TypeScript 5 linked into
`node_modules` for B).

Questions (fixed, independent of the servers): 149 Go to Declaration queries on named imports from
relative modules, right if the returned file declares the name; 60 completion queries (the first
three characters of an imported name typed at the end of the file; the items are filtered by prefix
as an editor does and ranked by `sortText`, right if the name is in the first 20).

| | A: TypeScript 7 | B: typescript-language-server | C: vtsls |
|---|---|---|---|
| `initialize` answered after | 0.08 s | 0.13 s | 0.19 s |
| First Go to Declaration | 0.18 s | 0.80 s | 0.88 s |
| Go to Declaration correct | 147/149 | 97/149 | 98/149 |
| Go to Declaration p50 / p95 | 0.2 / 1.4 ms | 0.9 / 17.0 ms | 1.0 / 17.4 ms |
| Completion in top 20 | 39/60 | 44/60 | 40/60 |
| Completion p50 / p95 | 32 / 44 ms | 73 / 104 ms | 85 / 109 ms |
| Working set | 41 MB | 102 MB | 128 MB |

HTML, CSS and YAML (one completion on a tiny snippet, `bench.py web`):

| | D: HTML | D: CSS | E: YAML |
|---|---|---|---|
| `initialize` | 0.62 s | 0.38 s | 0.54 s |
| Completion | 116 items, 8 ms, `div` found | 888 items, 18 ms, `color` found | 0 items (no schema) |
| Working set | 103 MB | 69 MB | 91 MB |

What this does and does not show:

- B and C often answer with an importing file instead of the declaring one (the sample misses in
  the result files are import aliases). The cause is **not** analysed; it may be how `tsserver`
  treats an import alias, not a defect, so "97/149" must not be read as an error rate of the
  servers.
- The completion question is crude (names that are already imported); it does not measure
  auto-import, member completion or ranking against PhpStorm. 20 of the 60 probes returned the
  name outside the top 20 for every server.
- One project, one run, only `zod`'s own sources (no `node_modules` types, no JSX, no Vue, no
  JavaScript with JSDoc). Results were not compared with PhpStorm.
- The YAML result says nothing about schema-based completion.

## Decision

1. **JavaScript and TypeScript: TypeScript 7's native language server (A)**, behind the existing
   `phpr-lsp` abstraction. It needs no Node, is the fastest and lightest of the three, and is
   Apache-2.0. It is found in the project (`node_modules/typescript` 7.x, so the project's own
   version is used) and otherwise comes from a bundled copy in the installation directory. The
   Node servers B and C stay possible as a **custom backend** (the settings already allow one) for
   projects that need TypeScript below 7 or `tsserver` plugins.
2. **HTML and CSS: no Node server by default.** Completion for tags, attributes and CSS properties
   comes from static data (F; for example the MIT-licensed `vscode-web-custom-data`) with the
   tree-sitter trees of #182, in a follow-up. D can be configured as a custom backend.
3. **YAML: no completion without a schema.** `yaml-language-server` (E) is an optional custom
   backend; schema support is a later ticket.
4. **More than one server:** `phpr-lsp` runs one `LanguageServer` (own thread, own document sync)
   per server kind, chosen by the file's `phpr_syntax::Language`: PHP to the PHP backend, JavaScript,
   TypeScript and TSX to the TypeScript backend. A document is sent only to the server of its
   language. HTML in PHP and `<script>` blocks stay with the file's own server.
5. **Trust:** a server of the project's own `node_modules` (or any custom backend) is started only
   for projects in `trusted_projects`; the bundled TypeScript 7 binary has no plugin mechanism of
   `tsserver` (not verified; check before relying on it) and may run in untrusted projects without
   loading project code.
6. **WSL (ADR 0003):** the server runs inside the distribution, so the Linux build of TypeScript 7
   (`@typescript/typescript-linux-x64`) ships next to the Windows one, like `phpantom_lsp`.

## Consequences

- Positive: JS/TS intelligence with the same architecture as PHP, no runtime, low latency and
  memory; HTML and CSS completion works offline without a 70 MB Node bundle.
- Negative / risks:
  - The native TypeScript server is new (7.0 in 2026): feature gaps against `tsserver`
    (plugins, some refactorings) are not measured. Mitigation: the custom backend.
  - Bundling adds about 25 MB per platform; Node-based servers are not bundled at all.
  - HTML/CSS completion from static data covers less than the VS Code servers (no embedded
    language awareness beyond what #182 provides).
- Follow-up tickets: multi-server support in `phpr-lsp`; TypeScript 7 backend (discovery, bundling,
  notices, WSL build); static HTML/CSS completion; trust gate for project servers; a larger
  question set (JSX, JSDoc, `node_modules` types, auto-import) and a PhpStorm comparison.

## How to reproduce

See `spikes/README.md` (section *js-intelligence*).
