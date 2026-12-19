# PHPR – PhpStorm Port in Rust

PHPR is a port of JetBrains PhpStorm to Rust. Look and feel, keyboard shortcuts, behavior and
features must match PhpStorm (default "IntelliJ Light"/"Darcula" themes, default keymap).

## Language rules

- Conversation with the maintainer: German.
- **Everything persisted is English**: GitHub issues, PRs, commit messages, code comments, doc
  comments, docs, branch names, log/error messages.

## Workflow (mandatory)

1. **Every task has a GitHub issue.** No code change without a ticket. Create one with the
   `new-ticket` skill (uses `gh issue create`).
2. Work on a branch `<type>/<issue-number>-<short-slug>` (e.g. `feat/12-editor-gutter`).
   Never commit directly to `main`.
3. Implement with the `start-task` skill. It enforces the quality gate (`rust-quality-gate`).
4. Commits follow Conventional Commits and reference the issue:
   `feat(editor): add line number gutter (#12)`.
   Types: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`, `chore`.
5. Open a PR with `gh pr create`, body contains `Closes #<n>`. Do not merge without the
   maintainer's approval.
6. Commit/push/PR only when the maintainer asks (or the skill is invoked explicitly).

## Repository

- Private GitHub repo `pfitzer/PHPR` (via `gh`). Default branch: `main`.
- Edition 2024. Commit `Cargo.lock` (this is an application).
- Never commit secrets, `target/`, `.idea/`.

## Engineering standards (enterprise grade)

- Stable Rust only; `rust-version` is 1.100 (the current stable). The GPUI stack uses recent std APIs
  without declaring a `rust-version` (`slice::as_array`, `str::trim_prefix`, `oo7` needs 1.92), so there
  is no older supported compiler; raise it when a dependency needs it (see ADR 0001).
- `cargo fmt --all`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`,
  `cargo test --workspace --all-features` must pass before every commit.
- No `unwrap()`/`expect()`/`panic!` in non-test code; use typed errors (`thiserror` in libraries,
  `anyhow` only in the binary crate). No `unsafe` unless documented with a `// SAFETY:` comment
  and approved in the ticket.
- Public items have doc comments. Modules have a short `//!` description.
- Logging via `tracing`, never `println!` outside CLI output.
- Every feature ships with tests (unit tests next to code, integration tests in `tests/`).
  Bug fixes start with a failing regression test.
- Keep the UI thread free: heavy work (indexing, parsing, file IO) runs off-thread; communicate
  via channels/messages.
- Add dependencies deliberately: check license (MIT/Apache-2.0/BSD preferred), maintenance state,
  and mention the reason in the PR.
- Prefer small, focused PRs tied to one ticket.

## Target architecture (Cargo workspace, to be introduced incrementally)

The repo is a Cargo workspace (`crates/*`). Existing crates: `phpr-app` (binary `phpr`), `phpr-ui`, `phpr-editor`,
`phpr-syntax`, `phpr-keymap`, `phpr-settings`, `phpr-project`, `phpr-lsp`, `phpr-terminal`, `phpr-vcs`. Add the other crates when a ticket requires them; do not create empty
crates speculatively. Shared metadata, dependencies and lints live in the root `Cargo.toml`
(`workspace.package`, `workspace.dependencies`, `workspace.lints`); crates inherit them with
`.workspace = true` and `[lints] workspace = true`. Add new dependencies only to
`[workspace.dependencies]` first.

| Crate (planned)  | Responsibility                                                         |
|------------------|------------------------------------------------------------------------|
| `phpr-app`       | Binary, startup, wiring, settings                                      |
| `phpr-ui`        | Windowing, theming, widgets, tool windows, PhpStorm look & feel        |
| `phpr-editor`    | Text buffer (rope), selections, undo/redo, rendering model, gutters    |
| `phpr-syntax`    | PHP/HTML/CSS/JS lexing + parsing (tree-sitter), highlighting           |
| `phpr-index`     | Project indexing, symbol tables, search (Search Everywhere, Find Usages)|
| `phpr-lsp`       | Language intelligence / LSP client (completion, inspections, refactor) |
| `phpr-project`   | Project model, VFS, file watching, run configurations                  |
| `phpr-terminal`  | Shells in pseudo terminals and their screens (ADR 0005)                |
| `phpr-vcs`       | Git integration                                                        |
| `phpr-debug`     | Xdebug (DBGp) client                                                   |
| `phpr-keymap`    | Action system and PhpStorm default keymap                              |
| `phpr-settings`  | Versioned settings storage, window state, recent projects              |

Key architectural decisions (UI toolkit, parser strategy, LSP vs. native analysis) are recorded as
ADRs in `docs/adr/NNNN-title.md` (copy `docs/adr/0000-template.md`) and must have a ticket. UI toolkit: GPUI via `gpui-kit` behind `phpr-ui` with a custom editor view on `phpr-editor`
(ADR 0001, accepted). Do not enable `gpui-kit`'s `tree-sitter` features (version conflict with
`phpr-syntax`).

## PhpStorm parity

Behavior reference is PhpStorm (current stable). Use the `phpstorm-parity` skill when
implementing any user-visible feature: record the reference behavior (menus, shortcuts, dialogs,
defaults) in the ticket before coding, and add it to `docs/parity/<feature>.md`.
Use action IDs and shortcut names exactly as in PhpStorm's default keymap.

## Commands

```
cargo build --workspace
cargo run                      # opens the main window; log filter via PHPR_LOG (default: info)
cargo run -- --theme light     # darcula (default) or light; also PHPR_THEME
cargo run -- path/to/file.php  # opens a UTF-8 file in the editor (Ctrl+S saves)
cargo run -- path/to/project   # opens a folder as the project (without arguments: the last project)
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
gh issue list / gh pr list
```

## Skills (in `.claude/skills/`)

- `new-ticket` – create a well-formed GitHub issue (English) with labels and acceptance criteria.
- `start-task` – take a ticket from issue to PR: branch, implement, gate, commit, PR.
- `rust-quality-gate` – run fmt/clippy/test and fix findings.
- `phpstorm-parity` – capture and verify PhpStorm reference behavior for a feature.
- `desktop-ui-design` – build or change a dialog, tool window or form the PHPR way (PhpStorm parity,
  click-to-focus, scrolling, keys, tests); use whenever UI code in `crates/phpr-ui` is written or reviewed.
