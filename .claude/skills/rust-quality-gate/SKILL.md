---
name: rust-quality-gate
description: Run and fix the PHPR Rust quality gate (cargo fmt, clippy with -D warnings, tests, optional audit/deny). Use before every commit and PR, or when asked to check code quality.
---

# rust-quality-gate

Run from the repository root, in this order, and fix every finding at the root cause
(no blanket `#[allow]`; a narrowly scoped `#[allow(..., reason = "...")]` is acceptable with justification).

```
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

Optional, when installed or when dependencies changed:

```
cargo audit
cargo deny check
```

## Manual review checklist

- No `unwrap()`/`expect()`/`panic!`/`todo!()` in non-test code.
- No `unsafe` without `// SAFETY:` and ticket approval.
- Public API documented; module-level `//!` present.
- Errors are typed and carry context; no swallowed errors.
- No blocking work on the UI thread.
- No stray `println!`/`dbg!`; use `tracing`.
- New dependency justified (license, maintenance).
- Tests added for new behavior / regression test for bug fixes.

Report the result briefly (in German): which steps passed, what was fixed.
