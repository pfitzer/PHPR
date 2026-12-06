# Contributing to PHPR

Thank you for your interest. PHPR aims to match PhpStorm in look, behavior and shortcuts, so
changes are judged against PhpStorm's actual behavior.

## Language

Everything that is persisted is **English**: issues, pull requests, commit messages, code comments,
documentation and log/error messages.

## Workflow

1. **Open or pick an issue.** No code change without a ticket. Describe the PhpStorm reference
   behavior (menus, shortcuts, defaults) in the issue for user-visible features.
2. **Branch** from an up-to-date `main`: `<type>/<issue-number>-<short-slug>`, for example
   `feat/12-editor-gutter`. Types: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`,
   `chore`.
3. **Implement** with tests. Bug fixes start with a failing regression test. User-visible features
   add or update a page in `docs/parity/`.
4. **Run the quality gate** (it must be green):
   ```
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --all-features -- -D warnings
   cargo test --workspace --all-features
   cargo deny check
   ```
5. **Commit** with [Conventional Commits](https://www.conventionalcommits.org/) that reference the
   issue: `feat(editor): add line number gutter (#12)`.
6. **Open a pull request** whose body contains `Closes #<n>`. Keep it focused on one issue.

## Engineering standards

- Stable Rust only, edition 2024.
- No `unwrap()`, `expect()`, `panic!`, `todo!`, `dbg!`, `println!` or `unsafe` in non-test code
  (enforced by workspace lints). Use typed errors (`thiserror` in libraries).
- Public items have doc comments; modules have a `//!` description.
- Log with `tracing`.
- Keep the UI thread free: indexing, parsing and file IO run off-thread.
- Add dependencies deliberately and only to `[workspace.dependencies]` first. Licenses must pass
  `cargo deny check`; copyleft licenses beyond MPL-2.0 are not accepted.
- After changing dependencies regenerate the notices: `cargo about generate about.hbs -o THIRD_PARTY_NOTICES.md`.

## Clean-room rule

PHPR is an independent implementation. Do **not** copy source code, icons, images or text from
JetBrains products or from their decompiled or proprietary parts. Observing documented behavior,
default keymaps and default color values is fine; record their source in `docs/parity/`.

## AI agent instructions

`CLAUDE.md` and `.claude/skills/` hold the instructions the maintainer's coding agent follows (workflow, quality gate, parity notes). They describe the same rules as this file; you can ignore them.

## Licensing of contributions

By submitting a contribution you agree that it is licensed under the Apache License 2.0, as stated
in section 5 of that license.
