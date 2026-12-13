#!/usr/bin/env bash
# Packages a Windows release of PHPR (ticket #21): a ZIP and an MSI installer with SHA-256 sums.
#
# Usage: scripts/package-windows.sh [--version <semver>]
#   Without a version the one in Cargo.toml (`workspace.package`) is used.
#
# Needs these, all in target/release, or in $PHPR_RELEASE_DIR if that is set (see docs/releasing.md for how the release workflow gets them):
#   phpr.exe                          cargo build --release --locked -p phpr-app
#   phpantom_lsp.exe                  scripts/backend.sh install
#   typescript/                       scripts/typescript.sh install
#   typescript-linux-x64/             scripts/typescript.sh linux
#   phpantom_lsp-linux-x86_64         scripts/backend.sh linux (needs Docker, so a Linux machine)
#   phpr-wsl-watch-linux-x86_64       scripts/backend.sh linux
# and `wix` (dotnet tool install --global wix --version 5.0.2) for the MSI, python3 for the ZIP.
#
# Output (in $PHPR_PACKAGE_DIR, default target/package): dist/PHPR-<version>-windows-x64.{msi,zip} and SHA256SUMS.txt.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
release="${PHPR_RELEASE_DIR:-$root/target/release}"
package="${PHPR_PACKAGE_DIR:-$root/target/package}"
stage="$package/stage"
dist="$package/dist"

version=""
while [ $# -gt 0 ]; do
    case "$1" in
        --version) version="${2:?--version needs a value}"; shift 2 ;;
        *) echo "usage: $0 [--version <semver>]" >&2; exit 2 ;;
    esac
done
[ -n "$version" ] || version="$("$root/scripts/release-version.sh")"
# `1.2.3` or `1.2.3-alpha.1`; the MSI version is the numeric part.
case "$version" in
    [0-9]*.[0-9]*.[0-9]* ) ;;
    *) echo "not a version: '$version'" >&2; exit 1 ;;
esac
msi_version="${version%%-*}"
case "$msi_version" in
    *[!0-9.]* | *..* | .* | *. ) echo "not a version: '$version'" >&2; exit 1 ;;
esac

required=(
    phpr.exe phpantom_lsp.exe typescript typescript-linux-x64
    phpantom_lsp-linux-x86_64 phpr-wsl-watch-linux-x86_64
)
missing=0
for item in "${required[@]}"; do
    if [ ! -e "$release/$item" ]; then
        echo "missing $release/$item" >&2
        missing=1
    fi
done
for item in THIRD_PARTY_NOTICES.md LICENSE README.md; do
    [ -e "$root/$item" ] || { echo "missing $item" >&2; missing=1; }
done
[ "$missing" = 0 ] || { echo "see the header of this script for how to build them" >&2; exit 1; }

name="PHPR-$version-windows-x64"
rm -rf "$stage" "$dist"
mkdir -p "$stage" "$dist"
for item in "${required[@]}"; do
    cp -R "$release/$item" "$stage/$item"
done
cp "$root/THIRD_PARTY_NOTICES.md" "$root/LICENSE" "$root/README.md" "$stage/"

echo "ZIP: $name.zip" >&2
# `python3` can be a stub on Windows, so the first one that runs is used.
python=""
for candidate in python3 python; do
    if "$candidate" -c "" >/dev/null 2>&1; then python="$candidate"; break; fi
done
[ -n "$python" ] || { echo "python is needed for the ZIP" >&2; exit 1; }
"$python" - "$stage" "$dist/$name.zip" "$name" <<'PY'
import os, sys, zipfile
stage, target, top = sys.argv[1:4]
with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
    for folder, _, files in os.walk(stage):
        for file in sorted(files):
            path = os.path.join(folder, file)
            archive.write(path, os.path.join(top, os.path.relpath(path, stage)))
PY

echo "MSI: $name.msi" >&2
wix build "$root/packaging/windows/Package.wxs" -arch x64 \
    -d "Version=$msi_version" \
    -d "StageDir=$stage" \
    -d "IconFile=$root/packaging/windows/phpr.ico" \
    -pdbtype none \
    -o "$dist/$name.msi"

(cd "$dist" && sha256sum "$name.zip" "$name.msi" > SHA256SUMS.txt && cat SHA256SUMS.txt)
