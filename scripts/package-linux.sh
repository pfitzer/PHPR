#!/usr/bin/env bash
# Packages a Linux release of PHPR (tickets #149 and #405): a tar.gz with an install script, an
# AppImage of the same files, and SHA-256 sums.
#
# Usage: scripts/package-linux.sh [--version <semver>]
#   Without a version the one in Cargo.toml (`workspace.package`) is used.
#
# Needs these, all in target/release, or in $PHPR_RELEASE_DIR if that is set (see docs/releasing.md):
#   phpr                          cargo build --release --locked -p phpr-app
#   phpantom_lsp-linux-x86_64     scripts/backend.sh linux (static, so it runs on every distribution)
#   typescript/                   scripts/typescript.sh install (on a Linux machine)
#
# The AppImage is made with `appimagetool` (MIT license), which the release workflow downloads with
# a pinned checksum: set PHPR_APPIMAGETOOL to it, and PHPR_APPIMAGE_RUNTIME to the pinned runtime
# file to embed (`--runtime-file`; without it the tool fetches the latest one). Without
# PHPR_APPIMAGETOOL only the AppDir is made, which is what the tests use.
#
# Output (in $PHPR_PACKAGE_DIR, default target/package-linux): dist/PHPR-<version>-linux-x86_64.tar.gz,
# dist/PHPR-<version>-linux-x86_64.AppImage and dist/SHA256SUMS-linux.txt. The archive holds one
# folder, `PHPR-<version>/`, with the program and what it looks for next to itself (the language
# servers), the notices, the license, the desktop entry and icon, and `install.sh`. The AppImage
# holds the same files below `usr/lib/phpr/`, started by `AppRun`; it needs no installation and no
# administrator rights, and it changes nothing of the environment of the programs PHPR starts.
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
for item in THIRD_PARTY_NOTICES.md LICENSE README.md packaging/linux/install.sh packaging/linux/AppRun \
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

# --- the AppImage: the same payload below usr/lib/phpr, started by AppRun
app_id=io.github.pfitzer.PHPR
appdir="$package/PHPR.AppDir"
mkdir -p "$appdir/usr/lib" "$appdir/usr/bin" "$appdir/usr/share/applications" \
    "$appdir/usr/share/icons/hicolor/scalable/apps"
cp -R "$folder" "$appdir/usr/lib/phpr"
# What belongs to installing from the archive is not part of the image.
rm -f "$appdir/usr/lib/phpr/install.sh" "$appdir/usr/lib/phpr/$app_id.desktop" \
    "$appdir/usr/lib/phpr/$app_id.svg"
ln -s ../lib/phpr/phpr "$appdir/usr/bin/phpr"
cp "$root/packaging/linux/AppRun" "$appdir/AppRun"
chmod 755 "$appdir/AppRun"
cp "$root/packaging/linux/$app_id.desktop" "$appdir/$app_id.desktop"
cp "$root/packaging/linux/$app_id.desktop" "$appdir/usr/share/applications/"
cp "$folder/$app_id.svg" "$appdir/$app_id.svg"
cp "$folder/$app_id.svg" "$appdir/usr/share/icons/hicolor/scalable/apps/"
ln -s "$app_id.svg" "$appdir/.DirIcon"
# The same input gives the same image: no timestamps of the build machine.
find "$appdir" -exec touch -h -d "@${SOURCE_DATE_EPOCH:-0}" {} +

image="$name.AppImage"
if [ -n "${PHPR_APPIMAGETOOL:-}" ]; then
    echo "AppImage: $image" >&2
    runtime=()
    [ -z "${PHPR_APPIMAGE_RUNTIME:-}" ] || runtime=(--runtime-file "$PHPR_APPIMAGE_RUNTIME")
    # The tool is an AppImage itself: it is run without FUSE, as on the runners.
    APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 "$PHPR_APPIMAGETOOL" "${runtime[@]}" \
        "$appdir" "$dist/$image" >&2
    [ -s "$dist/$image" ] || { echo "appimagetool made no $image" >&2; exit 1; }
    chmod 755 "$dist/$image"
else
    echo "PHPR_APPIMAGETOOL is not set: only the AppDir was made ($appdir), no AppImage" >&2
fi
# One line for every file of the release that this script made.
(cd "$dist" && sha256sum -- "$name".* > SHA256SUMS-linux.txt && cat SHA256SUMS-linux.txt)
