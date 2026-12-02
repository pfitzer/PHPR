---
name: start-task
description: Take a PHPR GitHub issue from ticket to pull request - branch, implement, run quality gate, commit, push, open PR. Use when the maintainer says to work on / implement issue #N.
---

# start-task

Argument: issue number (e.g. `12`). If none is given and there is no ticket for the work, run `new-ticket` first.

## Steps

1. **Read the ticket**: `gh issue view <n>`. Clarify only real blockers with the maintainer.
2. **Branch** from up-to-date `main`:
   ```
   git switch main && git pull --ff-only
   git switch -c <type>/<n>-<slug>
   ```
   `<type>` ∈ feat, fix, refactor, perf, test, docs, build, ci, chore.
3. **Parity**: for user-visible features follow the `phpstorm-parity` skill first.
4. **Implement** in small steps following the standards in `CLAUDE.md` (typed errors, no unwrap, docs, tests).
5. **Quality gate**: run the `rust-quality-gate` skill. Everything must be green.
6. **Commit** (English, Conventional Commits, reference the issue):
   ```
   feat(editor): add line number gutter (#12)
   ```
   Body explains the why. One logical change per commit. Never commit secrets, `target/`, `.idea/`.
7. **Push and PR** (only when the maintainer has asked for it or invoked this skill explicitly):
   ```
   git push -u origin HEAD
   gh pr create --title "<same as main commit>" --body "Closes #<n>\n\n## Changes\n...\n\n## Testing\n..."
   ```
8. Do **not** merge. Report PR URL and summary to the maintainer (in German).

## Definition of done

- Acceptance criteria in the ticket are met and checked off.
- Tests cover new behavior; gate is green.
- Docs updated (`docs/parity/…`, ADR if an architectural decision was made).
