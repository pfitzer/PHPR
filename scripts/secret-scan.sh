#!/usr/bin/env bash
# Scans the whole git history (all refs) for secrets with gitleaks (ticket #226). Findings are
# printed redacted, so the output is safe to paste into a ticket.
#
# Usage: scripts/secret-scan.sh [extra gitleaks arguments]
# Needs: Docker, or `gitleaks` on the PATH.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
# The pinned image (gitleaks v8.30.1).
image="zricethezav/gitleaks@sha256:c00b6bd0aeb3071cbcb79009cb16a60dd9e0a7c60e2be9ab65d25e6bc8abbb7f"

if command -v gitleaks >/dev/null; then
    cd "$root"
    exec gitleaks git . --redact --no-banner --log-opts="--all" "$@"
fi
mount="$root"
if command -v cygpath >/dev/null; then mount="$(cygpath -w "$root")"; fi
# Git Bash must not rewrite the paths inside the container.
MSYS_NO_PATHCONV=1 exec docker run --rm -v "$mount:/repo:ro" "$image" \
    git /repo --redact --no-banner --log-opts="--all" "$@"
