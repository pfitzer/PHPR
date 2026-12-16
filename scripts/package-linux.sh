#!/usr/bin/env bash
# Packages a Linux release of PHPR (ticket #149): a tar.gz with an install script, and SHA-256 sums.
#
# Usage: scripts/package-linux.sh [--version <semver>]
#   Without a version the one in Cargo.toml (`workspace.package`) is used.
#
# Needs these, all in target/release, or in $PHPR_RELEASE_DIR if that is set (see docs/releasing.md):
#   phpr                          cargo build --release --locked -p phpr-app
#   phpantom_lsp-linux-x86_64     scripts/backend.sh linux (static, so it runs on every distribution)
#   typescript/                   scripts/typescript.sh install (on a Linux machine)
#
# Output (in $PHPR_PACKAGE_DIR, default target/package-linux): dist/PHPR-<version>-linux-x86_64.tar.gz
# and dist/SHA256SUMS-linux.txt. The archive holds one folder, `PHPR-<version>/`, with the program
# and what it looks for next to itself (the language servers), the notices, the license, the
# desktop entry and icon, and `install.sh`.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
release="${PHPR_RELEASE_DIR:-$root/target/release}"
package="${PHPR_PACKAGE_DIR:-$root/target/package-linux}"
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
# `1.2.3` or `1.2.3-alpha.1`.
printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?$' \
    || { echo "not a version: '$version'" >&2; exit 1; }

required=(phpr phpantom_lsp-linux-x86_64 typescript)
missing=0
for item in "${required[@]}"; do
    if [ ! -e "$release/$item" ]; then
        echo "missing $release/$item" >&2
        missing=1
    fi
done
for item in THIRD_PARTY_NOTICES.md LICENSE README.md packaging/linux/install.sh \
    packaging/linux/io.github.pfitzer.PHPR.desktop \
    crates/phpr-ui/assets/icons/io.github.pfitzer.PHPR.svg; do
    [ -e "$root/$item" ] || { echo "missing $item" >&2; missing=1; }
done
[ "$missing" = 0 ] || { echo "see the header of this script for how to build them" >&2; exit 1; }

name="PHPR-$version-linux-x86_64"
rm -rf "$package"
mkdir -p "$stage/$name" "$dist"
folder="$stage/$name"
# `phpr` looks for the language servers next to itself, under the names of the host: the static
# build of the backend (made for projects in WSL) is the one for every Linux.
cp "$release/phpr" "$folder/phpr"
cp "$release/phpantom_lsp-linux-x86_64" "$folder/phpantom_lsp"
cp -R "$release/typescript" "$folder/typescript"
chmod 755 "$folder/phpr" "$folder/phpantom_lsp"
cp "$root/THIRD_PARTY_NOTICES.md" "$root/LICENSE" "$root/README.md" "$folder/"
cp "$root/packaging/linux/install.sh" "$root/packaging/linux/io.github.pfitzer.PHPR.desktop" "$folder/"
cp "$root/crates/phpr-ui/assets/icons/io.github.pfitzer.PHPR.svg" "$folder/"
chmod 755 "$folder/install.sh"

echo "tar.gz: $name.tar.gz" >&2
# Sorted names, owner root and no timestamps of the build machine: the same input gives the same
# archive.
(cd "$stage" && tar --sort=name --owner=0 --group=0 --numeric-owner \
    --mtime="@${SOURCE_DATE_EPOCH:-0}" -czf "$dist/$name.tar.gz" "$name")
(cd "$dist" && sha256sum "$name.tar.gz" > SHA256SUMS-linux.txt && cat SHA256SUMS-linux.txt)
