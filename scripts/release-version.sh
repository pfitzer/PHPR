#!/usr/bin/env bash
# The version of a release (ticket #21, docs/releasing.md).
#
# Usage: scripts/release-version.sh [<tag>]
#   Without a tag: prints the version in Cargo.toml (`workspace.package`).
#   With a tag: checks that the tag is `v<version>` and prints `version=...` and `prerelease=...`
#   (true for a version with a suffix such as `0.2.0-alpha.1`), ready for $GITHUB_OUTPUT.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"

version="$(sed -n '/^\[workspace.package\]/,/^\[/{s/^version = "\(.*\)"/\1/p}' "$root/Cargo.toml")"
# SemVer: `1.2.3` or `1.2.3-alpha.1` (no build metadata: the MSI version ignores it).
if ! printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?$'; then
    echo "not a SemVer version in Cargo.toml: '$version'" >&2
    exit 1
fi
if [ $# -eq 0 ]; then
    echo "$version"
    exit 0
fi
if [ "$1" != "v$version" ]; then
    echo "the tag '$1' does not match the version in Cargo.toml (expected 'v$version')" >&2
    exit 1
fi
echo "version=$version"
case "$version" in
    *-*) echo "prerelease=true" ;;
    *) echo "prerelease=false" ;;
esac
