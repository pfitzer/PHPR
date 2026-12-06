#!/usr/bin/env bash
# Generates THIRD_PARTY_NOTICES.md: the crates of the workspace, the static text about the
# language server backend and the crates of the backend (`backend/`).
#
# Usage: scripts/notices.sh [output file]     (default: THIRD_PARTY_NOTICES.md)
# Needs: cargo install cargo-about --locked --features cli
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-THIRD_PARTY_NOTICES.md}"
tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT
{
    cargo about generate about.hbs
    cat docs/notices/backend.md
    cat docs/notices/typescript.md
    cat docs/notices/intellij-platform.md
    cat docs/notices/web-data.md
    cargo about generate --manifest-path backend/Cargo.toml --config backend/about.toml about-backend.hbs
} | tr -d '\r' > "$tmp"
cp "$tmp" "$out"
