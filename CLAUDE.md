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

- Stable Rust only; pin MSRV in `Cargo.toml` (`rust-version`) once chosen.
- `cargo fmt --all`, `cargo clippy --all-targets --all-features -- -D warnings`,
  `cargo test --all-features` must pass before every commit.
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

The repo currently is a single binary crate. Split into a workspace when the ticket requires it;
do not restructure speculatively.

| Crate (planned)  | Responsibility                                                         |
|------------------|------------------------------------------------------------------------|
| `phpr-app`       | Binary, startup, wiring, settings                                      |
| `phpr-ui`        | Windowing, theming, widgets, tool windows, PhpStorm look & feel        |
| `phpr-editor`    | Text buffer (rope), selections, undo/redo, rendering model, gutters    |
| `phpr-syntax`    | PHP/HTML/CSS/JS lexing + parsing (tree-sitter), highlighting           |
| `phpr-index`     | Project indexing, symbol tables, search (Search Everywhere, Find Usages)|
| `phpr-lsp`       | Language intelligence / LSP client (completion, inspections, refactor) |
| `phpr-project`   | Project model, VFS, file watching, run configurations                  |
| `phpr-vcs`       | Git integration                                                        |
| `phpr-debug`     | Xdebug (DBGp) client                                                   |
| `phpr-keymap`    | Action system and PhpStorm default keymap                              |

Key architectural decisions (UI toolkit, parser strategy, LSP vs. native analysis) are recorded as
ADRs in `docs/adr/NNNN-title.md` and must have a ticket. **Open decision:** UI toolkit.

## PhpStorm parity

Behavior reference is PhpStorm (current stable). Use the `phpstorm-parity` skill when
implementing any user-visible feature: record the reference behavior (menus, shortcuts, dialogs,
defaults) in the ticket before coding, and add it to `docs/parity/<feature>.md`.
Use action IDs and shortcut names exactly as in PhpStorm's default keymap.

## Commands

```
cargo build
cargo run
cargo fmt --all
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
gh issue list / gh pr list
```

## Skills (in `.claude/skills/`)

- `new-ticket` – create a well-formed GitHub issue (English) with labels and acceptance criteria.
- `start-task` – take a ticket from issue to PR: branch, implement, gate, commit, PR.
- `rust-quality-gate` – run fmt/clippy/test and fix findings.
- `phpstorm-parity` – capture and verify PhpStorm reference behavior for a feature.
