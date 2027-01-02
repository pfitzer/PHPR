#!/usr/bin/env bash
# Packages a Linux release of PHPR: a tar.gz with an install script, an AppImage, a .deb and an .rpm
# of the same files, and SHA-256 sums.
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
# The .deb needs `dpkg-deb` and the .rpm `rpmbuild`; without the tool its package is left out. Both
# install to /usr/lib/phpr and depend on what packaging/linux/libraries.txt lists; a library that is
# missing there is an error.
#
# Output (in $PHPR_PACKAGE_DIR, default target/package-linux): dist/PHPR-<version>-linux-x86_64.tar.gz,
# the same name with .AppImage, .deb and .rpm, and dist/SHA256SUMS-linux.txt. The archive holds one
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
    packaging/linux/copyright packaging/linux/libraries.txt \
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
# --- the tree of the .deb and the .rpm: the one of the AppImage without its own files
tree="$package/tree"
mkdir "$tree"
cp -a "$appdir/usr" "$tree/usr"
mkdir -p "$tree/usr/share/doc/phpr"
cp "$root/packaging/linux/copyright" "$tree/usr/share/doc/phpr/copyright"
# The modes do not depend on the umask of the build.
find "$tree" -type d -exec chmod 755 {} +
find "$tree" -type f -perm -u+x -exec chmod 755 {} +
find "$tree" -type f ! -perm -u+x -exec chmod 644 {} +
find "$tree" -exec touch -h -d "@${SOURCE_DATE_EPOCH:-0}" {} +

# Every library a program of the payload is linked to must be listed, and the newest glibc symbol
# they use is the oldest glibc they run with. Stand-ins that are no ELF files need nothing.
libraries="$(grep -Ev '^(#|$)' "$root/packaging/linux/libraries.txt")"
glibc=""
while IFS= read -r -d '' file; do
    [ "$(head -c 4 "$file" | tail -c 3 | tr -d '\0')" = ELF ] || continue
    dynamic="$(LC_ALL=C readelf --wide --dynamic "$file")"
    while IFS= read -r library; do
        [ -n "$library" ] || continue
        awk -v name="$library" '$1 == name { found = 1 } END { exit !found }' <<< "$libraries" \
            || { echo "${file#"$tree"} needs $library, which is not in packaging/linux/libraries.txt" >&2; exit 1; }
    done < <(sed -n 's/.*(NEEDED).*\[\(.*\)\].*/\1/p' <<< "$dynamic")
    symbols="$(LC_ALL=C readelf --wide --version-info "$file" | grep -o 'Name: GLIBC_[0-9.]*' || true)"
    glibc="$(printf '%s\n%s\n' "$glibc" "${symbols//Name: GLIBC_/}" | sort -V | tail -n 1)"
done < <(find "$tree" -type f -print0)

# A pre-release sorts before its release: `1.2.3~alpha.1`.
package_version="${version/-/\~}"
summary="PHP IDE in the style of PhpStorm"
url="https://github.com/pfitzer/PHPR"

if command -v dpkg-deb >/dev/null; then
    echo "deb: $name.deb" >&2
    debian="$package/deb"
    cp -a "$tree" "$debian"
    mkdir -m 755 "$debian/DEBIAN"
    depends="$(awk '{ $1 = ""; sub(/^ /, ""); print }' <<< "$libraries" | sort -u \
        | sed "s/^libc6\$/libc6${glibc:+ (>= $glibc)}/" | paste -sd, | sed 's/,/, /g')"
    cat > "$debian/DEBIAN/control" <<CONTROL
Package: phpr
Version: $package_version
Architecture: amd64
Maintainer: PHPR contributors <pfitzer@users.noreply.github.com>
Installed-Size: $(du -sk --apparent-size "$tree" | cut -f1)
Depends: $depends
Recommends: mesa-vulkan-drivers | vulkan-icd, xdg-desktop-portal | zenity
Section: devel
Priority: optional
Homepage: $url
Description: $summary
 An editor for PHP projects with code intelligence, Git, a terminal, a
 database client and debugging with Xdebug.
CONTROL
    chmod 644 "$debian/DEBIAN/control"
    SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-0}" dpkg-deb --root-owner-group -Zxz --build \
        "$debian" "$dist/$name.deb" >&2
else
    echo "dpkg-deb is not there: no .deb was made" >&2
fi

if command -v rpmbuild >/dev/null; then
    echo "rpm: $name.rpm" >&2
    # The files are ready: nothing is stripped, and nothing is searched for dependencies.
    cat > "$package/phpr.spec" <<SPEC
%global __os_install_post %{nil}
%global debug_package %{nil}
%global _build_id_links none
%global _binary_payload w9.zstdio
%global _buildhost localhost
%global use_source_date_epoch_as_buildtime 1
Name: phpr
Version: $package_version
Release: 1
Summary: $summary
License: Apache-2.0
URL: $url
AutoReqProv: no
$(awk '{ print "Requires: " $1 "()(64bit)" }' <<< "$libraries")
${glibc:+Requires: libc.so.6(GLIBC_$glibc)(64bit)}
Recommends: mesa-vulkan-drivers
Recommends: xdg-desktop-portal

%description
An editor for PHP projects with code intelligence, Git, a terminal, a
database client and debugging with Xdebug.

%install
mkdir -p "%{buildroot}"
cp -a "$tree/usr" "%{buildroot}/usr"

%files
%defattr(-,root,root,-)
/usr/bin/phpr
/usr/lib/phpr
/usr/share/doc/phpr
/usr/share/applications/$app_id.desktop
/usr/share/icons/hicolor/scalable/apps/$app_id.svg
SPEC
    SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-0}" rpmbuild -bb --quiet --target x86_64 \
        --define "_topdir $package/rpm" --define "_rpmfilename $name.rpm" --define "_rpmdir $dist" \
        --dbpath "$package/rpm/db" "$package/phpr.spec" >&2
    [ -s "$dist/$name.rpm" ] || { echo "rpmbuild made no $name.rpm" >&2; exit 1; }
else
    echo "rpmbuild is not there: no .rpm was made" >&2
fi
# One line for every file of the release that this script made.
(cd "$dist" && sha256sum -- "$name".* > SHA256SUMS-linux.txt && cat SHA256SUMS-linux.txt)
