# ADR 0002: PHP language intelligence strategy

- Status: **Proposed** (maintainer decision pending)
- Ticket: #45
- Date: 2026-12-03

## Context

Completion, go to declaration, find usages, inspections and refactorings need semantic analysis of
PHP: name resolution, class hierarchies, traits, generics and PHPDoc types, and the signatures of
the built-in functions and classes. The decision is which analysis engine PHPR builds on before the
symbol index and the navigation tickets (epic #51) are started.

Criteria, in the order they weigh for PHPR:

1. **One binary, no runtime to install** (PHP or Node would break "download and run").
2. **Licensing** compatible with the Apache-2.0 project (MIT/Apache-2.0/BSD preferred; GPL/AGPL and
   proprietary components need an explicit decision by the maintainer).
3. **Result quality** against PhpStorm: correct targets, PHPDoc/generic awareness, framework stubs.
4. **Latency and memory** on large projects (time to the first result, per request, working set).
5. **Effort and maintainability** for a small team.
6. **Offline use.**

## Options

| | Option | Language / runtime | License | Notes |
|---|---|---|---|---|
| A | Own analyzer on tree-sitter + stubs | Rust, in process | ours | Full control; the whole type model is ours to build |
| B | Phpactor over LSP | PHP >= 8.1 (Composer, mbstring) | MIT | The platform package is MIT; needs a PHP runtime on the user's machine |
| C | Intelephense over LSP | Node.js | proprietary (freemium), client MIT | Free: navigation, completion, diagnostics. Premium (licence key): rename, type hierarchy, code lens, ...; redistribution terms not verified |
| D | `mago` crates as the analysis base | Rust, in process | MIT OR Apache-2.0 | Parser, name resolution, formatter, linter and analyzer as libraries; very active (1.62, 65k downloads) |
| E | `phpantom_lsp` (Rust language server) | Rust binary or library | MIT | Generics, PHPStan annotations, Laravel; embeds phpstorm-stubs; built on `mago` crates; v1.1.0, young project (about 1,300 downloads) |
| F | `php-lsp` / `mir-analyzer` (Rust) | Rust | MIT | Smaller and younger; not evaluated further |

Sources for the facts about candidates: crates.io API (versions, licenses, downloads),
the Packagist page of `phpactor/language-server`, the Intelephense site and documentation, the
`phpantom_lsp` README and `Cargo.toml`. License texts of Phpactor and Intelephense were not read in
full; the Intelephense redistribution terms need a check before any bundling.

## Measurements

Prototypes for **C** (Intelephense 1.18.5, Node 22.12) and **E** (`phpantom_lsp` 1.1.0) as language
servers, and for **A** (own tree-sitter index, no type model). Code and raw results are in
`spikes/php-intelligence/` (not part of the workspace).

Setup: Windows 11, Intel i7-10700F (16 threads), 64 GB RAM, release builds, rustc 1.100.1. Corpus:
the `symfony/symfony` monorepo at commit `253d8ab` (6,219 PHP files, 64 MB including tests, no
`vendor/`). One run per candidate, warm file cache; latencies of single runs vary by a few
milliseconds. The servers are driven like an editor would: `initialize`, `didOpen`, requests.

Question set (fixed, seeded, `gen_questions.py`), ground truth independent of the candidates
(regular expressions, `use` imports and the PSR-4 map; only questions whose expected file exists):

- 150 **class references** (`new X`, `extends X`, `implements X`): 75 resolved through a `use`
  import, 75 through the file's namespace;
- 60 **method calls** `$this->name(`: 30 declared in the same file, 30 declared in the direct parent
  class (inherited);
- 60 **completion** queries: the first three characters of a class name after `new`/`extends`,
  success if the class is among the first 20 items.

| | Intelephense | phpantom_lsp | own prototype |
|---|---|---|---|
| `initialize` answered after | 0.40 s | 0.01 s | n/a |
| First useful go to declaration | 1.55 s | 0.66 s | n/a |
| Indexing announced as finished | 5.8 s (14.4 s on a cold run) | no notification | n/a |
| Full index of 6,219 files | 5.8 s | within 0.7 s (lazy) | 8.9 s on 1 thread, 5.0 s on 16 threads (parse + declarations only) |
| Go to declaration, class references | 149/150 | 149/150 | 149/150 |
| Go to declaration, `$this->method()` same file / parent | 30/30, 30/30 | 30/30, 30/30 | not implemented |
| Go to declaration latency p50 / p95 | 5.9 ms / 21.5 ms | 0.9 ms / 3.4 ms | < 0.01 ms (hash lookup) |
| Completion, in top 20 | 59/60 | 59/60 | 59/60 (own ranking: imported, same namespace, shorter) |
| Completion latency p50 / p95 | 7.5 ms / 22.4 ms | 3.6 ms / 23.9 ms | n/a |
| Working set after the run | 497 MB | 309 MB | not measured |

The one miss of every candidate is the same question: the regular expression found the word inside
a doc comment, so the question is wrong, not the candidates. Effectively all valid questions were
answered correctly by all three.

What the measurements say, and what they do not:

- Both language servers reach the same accuracy on this question set, so the set does not separate
  them. It covers name resolution and simple inheritance only. It does **not** cover generics,
  PHPDoc types, traits, magic members, closures, framework behavior (Laravel facades), or
  PhpStorm's specific result ordering. The own prototype shows that resolving class names is
  trivial; the member and type model is where the cost lies (the language server `phpantom_lsp` is
  about 48,000 lines for the top-level modules alone).
- `phpantom_lsp` is faster and lighter than Intelephense and needs no runtime. Intelephense needs
  Node and is proprietary.
- Results were **not** compared against PhpStorm itself (no automated way to run its inspections or
  navigation headless was available), so "parity of results" is unverified.
- No project with a large `vendor/` directory, no Windows/Linux/macOS comparison, single runs.

## Decision (proposed)

**Use a language server as the analysis engine, with `phpantom_lsp` as the first backend, behind
an LSP client abstraction in a new `phpr-lsp` crate. Do not build an own semantic analyzer.**

- The client speaks LSP 3.17 over stdio to a child process, so a backend can be replaced without
  touching the editor: `phpantom_lsp` (bundled), Phpactor or Intelephense as optional
  user-installed alternatives (PHP/Node and, for Intelephense, its license are the user's concern).
- The binary of the default backend is built from a pinned version of `phpantom_lsp` (MIT) and
  shipped next to `phpr`; PHPR stays a single download without a runtime.
- A **fork or vendoring** of `phpantom_lsp` stays possible because of the MIT license; if the
  project is abandoned PHPR can maintain it, or switch to `mago` crates (D) plus its own type model.
- Embedding `phpantom_lsp` as a library (it exposes one) instead of a child process is a later
  optimization, not part of this decision.
- Features that the language server does not offer and that PHPR needs anyway stay in PHPR crates:
  the file index (done in #41), Search Everywhere, the structure view from tree-sitter, text search.
- **Stubs for built-in PHP:** `JetBrains/phpstorm-stubs` (Apache-2.0 per Packagist; the PHPDoc texts
  of PHP's documentation inside are CC-BY 3.0 and need attribution). `phpantom_lsp` already embeds
  them; PHPR uses the same source for its own features (documentation popups) so there is one copy.

Rejected for the default: **A** (the cost of a type model that matches PhpStorm is the project's
largest risk, and a mature implementation already exists under a permissive license), **B** (needs
PHP on the user's machine), **C** (proprietary, premium features locked, needs Node).

## Consequences

- Positive: semantic features can start with the LSP client and the existing backend; latency is
  low; no runtime dependency; the backend can change.
- Negative / risks:
  - `phpantom_lsp` is young (1.1.0, one organization, few users). Mitigation: pin the version,
    keep the abstraction, run the question set in CI against the pinned backend, be prepared to
    vendor it.
  - PhpStorm parity of results depends on the backend; differences must be recorded per feature in
    `docs/parity/` and, where necessary, fixed upstream or in the fork.
  - Behavior that the LSP does not model (for example PhpStorm-specific inspections, refactorings
    with preview) needs native code later.
- Follow-up tickets (to be created after acceptance): `phpr-lsp` crate (process management,
  document sync from `phpr-editor` changes, capability negotiation); bundling and notices for the
  backend and the stubs; go to declaration, completion, hover, diagnostics as separate tickets;
  a larger question set including generics, traits and a project with `vendor/`; a comparison against
  PhpStorm on the same questions.

## How to reproduce

See `spikes/README.md` (section *php-intelligence*).
