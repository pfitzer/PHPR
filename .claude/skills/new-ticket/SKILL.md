---
name: new-ticket
description: Create a GitHub issue (ticket) for a PHPR task via gh. Use whenever a new task, feature, bug, or chore is identified, before any code is written. All ticket text is English.
---

# new-ticket

Every task in PHPR needs a GitHub issue. Write it in **English**.

## Steps

1. Determine the type: `feature`, `bug`, `chore`, `docs`, `adr`.
2. Check for duplicates: `gh issue list --search "<keywords>" --state all`.
3. Ensure labels exist (create once, ignore errors if present):
   ```
   gh label create feature --color 0E8A16 --force
   gh label create bug --color D73A4A --force
   gh label create chore --color C5DEF5 --force
   gh label create docs --color 0075CA --force
   gh label create adr --color 5319E7 --force
   gh label create parity --color FBCA04 --description "PhpStorm behavior parity" --force
   ```
   Add area labels as needed (`area:editor`, `area:ui`, `area:syntax`, `area:index`, `area:vcs`, ...).
4. Create the issue with a body file or heredoc:
   ```
   gh issue create --title "<imperative, ≤72 chars>" --label <type>[,parity][,area:x] --body-file <file>
   ```
5. Report the issue number and URL to the maintainer (in German).

## Title

Imperative, specific, no prefix noise: `Add line number gutter to editor`.

## Body template

```markdown
## Summary
One or two sentences: what and why.

## PhpStorm reference
Behavior in PhpStorm (menu path, shortcut, defaults, screenshots/links). Write "n/a" for non-user-facing work.

## Scope
- [ ] item
- [ ] item

## Out of scope
- ...

## Acceptance criteria
- [ ] Verifiable criterion
- [ ] Tests added (unit/integration)
- [ ] `cargo fmt`, `clippy -D warnings`, `cargo test` pass

## Notes
Dependencies, related issues (#n), risks.
```

Keep tickets small enough for one PR. Split large work into an epic issue with a task list that links child issues.
