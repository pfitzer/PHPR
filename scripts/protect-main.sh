#!/usr/bin/env bash
# Protects `main` of the GitHub repository (ticket #229): the checks of `.github/workflows/ci.yml`
# must pass before a change reaches `main`; force pushes and deletion are refused. Administrators
# can still merge (the maintainer works alone).
#
# Usage: scripts/protect-main.sh [owner/repo]     (default: the repository of the current directory)
# Needs: `gh` logged in with admin rights. Works only for a public repository on the free plan.
set -euo pipefail

repo="${1:-$(gh repo view --json nameWithOwner -q .nameWithOwner)}"

# The names of the jobs of ci.yml (`name:` with the matrix values filled in).
checks='[
  "Format",
  "Clippy (ubuntu-latest)",
  "Clippy (windows-latest)",
  "Test (ubuntu-latest)",
  "Test (windows-latest)",
  "Dependencies (cargo-deny)",
  "Third-party notices",
  "Secret scan"
]'

echo "protecting main of $repo" >&2
gh api -X PUT "repos/$repo/branches/main/protection" --input - <<JSON
{
  "required_status_checks": { "strict": false, "contexts": $checks },
  "enforce_admins": false,
  "required_pull_request_reviews": null,
  "restrictions": null,
  "allow_force_pushes": false,
  "allow_deletions": false
}
JSON
