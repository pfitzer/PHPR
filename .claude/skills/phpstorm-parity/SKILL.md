---
name: phpstorm-parity
description: Capture and verify PhpStorm reference behavior (UI, shortcuts, defaults, dialogs) for a PHPR feature. Use before implementing or reviewing any user-visible feature so PHPR matches PhpStorm.
---

# phpstorm-parity

PHPR must look and behave like PhpStorm. Do not implement from memory of "how editors usually work".

## Steps

1. **Gather the reference** for the feature: official JetBrains docs (jetbrains.com/help/phpstorm), the
   default keymap reference, and, if available, the installed PhpStorm. Use WebSearch/WebFetch.
2. **Write `docs/parity/<feature>.md`** (English) with:
   - Where it lives: menu path, tool window, context menu, action ID (e.g. `GotoClass`, `EditorDuplicateLines`).
   - Default shortcuts for Windows/Linux and macOS.
   - Visual spec: layout, icons, colors, spacing, fonts for Light and Darcula themes.
   - Behavior: edge cases, defaults, settings (Settings path), persistence.
   - Known deviations (intentional) and why.
3. **Link the doc** in the GitHub issue (section "PhpStorm reference").
4. **Implement** against the doc; use PhpStorm action names and shortcuts verbatim in the keymap.
5. **Verify**: add tests for deterministic behavior; list manual comparison steps in the PR
   (side-by-side screenshots against PhpStorm where visual).

## Rules

- Cite sources (URL) in the doc; do not copy JetBrains proprietary assets (icons, fonts, code). Use
  open equivalents (e.g. JetBrains Mono is OFL-licensed and allowed; icons must be redrawn or
  taken from permissively licensed sets) and note this in the ticket.
- If PhpStorm behavior is unclear, say so in the ticket and ask the maintainer instead of guessing.
