#!/usr/bin/env bash
# Tests the Linux packaging (tickets #149 and #405) with stand-ins for the big files: the archive,
# the AppDir and the call of appimagetool, the checksums, the install script (install, install again, uninstall) and the desktop entry it writes.
# Linux only (tar --sort, a shell for the stand-in program).
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }

# --- stand-ins for the build results
release="$work/release"
mkdir -p "$release/typescript/lib"
printf '#!/bin/sh\necho phpr stand-in\n' > "$release/phpr"
echo "stand-in for the backend" > "$release/phpantom_lsp-linux-x86_64"
echo "stand-in for tsc" > "$release/typescript/tsc"
echo "declare" > "$release/typescript/lib/lib.d.ts"
export PHPR_RELEASE_DIR="$release" PHPR_PACKAGE_DIR="$work/package"

# --- a missing part is reported
rm "$release/phpr"
if "$root/scripts/package-linux.sh" >/dev/null 2>"$work/err"; then fail "a missing phpr was accepted"; fi
grep -q "phpr" "$work/err" || fail "the missing file is not named"
printf '#!/bin/sh\necho phpr stand-in\n' > "$release/phpr"

# --- a version that is none
"$root/scripts/package-linux.sh" --version 1.x >/dev/null 2>&1 && fail "a bad version was accepted"

# --- the archive
"$root/scripts/package-linux.sh" --version 3.4.5-alpha.2 >/dev/null 2>&1 || fail "packaging failed"
dist="$work/package/dist"
name="PHPR-3.4.5-alpha.2-linux-x86_64"
[ -f "$dist/$name.tar.gz" ] || fail "the archive was not made"
(cd "$dist" && sha256sum --check --quiet SHA256SUMS-linux.txt) || fail "the checksum does not match"
tar -tzf "$dist/$name.tar.gz" | sort > "$work/listed.txt"
for file in phpr phpantom_lsp typescript/tsc typescript/lib/lib.d.ts THIRD_PARTY_NOTICES.md LICENSE \
    install.sh io.github.pfitzer.PHPR.desktop io.github.pfitzer.PHPR.svg; do
    grep -qx "$name/$file" "$work/listed.txt" || fail "$file is not in the archive"
done
! grep -qv "^$name/\?" "$work/listed.txt" || fail "something is outside the folder $name"
# The same input gives the same archive.
cp "$dist/$name.tar.gz" "$work/first.tar.gz"
"$root/scripts/package-linux.sh" --version 3.4.5-alpha.2 >/dev/null 2>&1
cmp "$work/first.tar.gz" "$dist/$name.tar.gz" || fail "the archive is not reproducible"

# --- the AppDir: the same payload below usr/lib/phpr, started by AppRun
appdir="$work/package/PHPR.AppDir"
for file in AppRun io.github.pfitzer.PHPR.desktop io.github.pfitzer.PHPR.svg .DirIcon usr/bin/phpr     usr/lib/phpr/phpr usr/lib/phpr/phpantom_lsp usr/lib/phpr/typescript/lib/lib.d.ts     usr/lib/phpr/THIRD_PARTY_NOTICES.md usr/lib/phpr/LICENSE     usr/share/applications/io.github.pfitzer.PHPR.desktop     usr/share/icons/hicolor/scalable/apps/io.github.pfitzer.PHPR.svg; do
    [ -e "$appdir/$file" ] || fail "$file is not in the AppDir"
done
[ -x "$appdir/AppRun" ] || fail "AppRun is not executable"
[ ! -e "$appdir/usr/lib/phpr/install.sh" ] || fail "install.sh is in the AppImage"
# AppRun starts the program next to it and passes the arguments on, with the environment as it is.
printf '#!/bin/sh
echo "phpr $*|${PHPR_TEST_VARIABLE:-}|${LD_LIBRARY_PATH:-}"
' > "$appdir/usr/lib/phpr/phpr"
[ "$(PHPR_TEST_VARIABLE=kept "$appdir/AppRun" --theme light a.php)" = "phpr --theme light a.php|kept|" ]     || fail "AppRun does not start phpr with its arguments and the environment unchanged"
# Starting it through a link works too, as the desktop does with the file of the image.
ln -s "$appdir/AppRun" "$work/linked-apprun"
[ "$("$work/linked-apprun" x)" = "phpr x||" ] || fail "AppRun does not find the program through a link"
[ ! -e "$dist/$name.AppImage" ] || fail "an AppImage was made without the tool"

# --- the AppImage is made by the tool, with the pinned runtime; stand-in for it
fake="$work/appimagetool"
cat > "$fake" <<'FAKE'
#!/bin/sh
# Records how it was called and writes the AppDir as the "image".
echo "$APPIMAGE_EXTRACT_AND_RUN $ARCH $*" > "$FAKE_LOG"
for last; do :; done
tar -cf "$last" -C "$(eval echo "${FAKE_APPDIR}")" .
FAKE
chmod 755 "$fake"
echo runtime > "$work/runtime"
export FAKE_LOG="$work/fake.log" FAKE_APPDIR="$work/package/PHPR.AppDir"
printf '#!/bin/sh
echo phpr stand-in
' > "$release/phpr"
PHPR_APPIMAGETOOL="$fake" PHPR_APPIMAGE_RUNTIME="$work/runtime"     "$root/scripts/package-linux.sh" --version 3.4.5-alpha.2 >/dev/null 2>&1 || fail "packaging with the tool failed"
image="$dist/$name.AppImage"
[ -x "$image" ] || fail "the AppImage was not made or is not executable"
grep -q "^1 x86_64 --runtime-file $work/runtime $work/package/PHPR.AppDir $image$" "$work/fake.log"     || fail "the tool was called with: $(cat "$work/fake.log")"
(cd "$dist" && sha256sum --check --quiet SHA256SUMS-linux.txt) || fail "the checksums do not match"
[ "$(wc -l < "$dist/SHA256SUMS-linux.txt")" = 2 ] || fail "the checksums are not those of the archive and the AppImage"
grep -q "$name.AppImage" "$dist/SHA256SUMS-linux.txt" || fail "the AppImage has no checksum"
# A tool that makes nothing is an error.
printf '#!/bin/sh
exit 0
' > "$fake"
if PHPR_APPIMAGETOOL="$fake" "$root/scripts/package-linux.sh" --version 3.4.5-alpha.2 >/dev/null 2>&1; then
    fail "a tool that made no AppImage was accepted"
fi
"$root/scripts/package-linux.sh" --version 3.4.5-alpha.2 >/dev/null 2>&1 || fail "packaging failed again"

# --- installing from the unpacked archive
mkdir "$work/unpacked"
tar -xzf "$dist/$name.tar.gz" -C "$work/unpacked"
home="$work/home"
mkdir -p "$home"
run_install() { (cd "$work/unpacked/$name" && HOME="$home" XDG_DATA_HOME="" ./install.sh "$@"); }
run_install >/dev/null || fail "the install failed"
target="$home/.local/opt/PHPR"
[ -x "$target/phpr" ] || fail "phpr is not installed"
[ "$("$home/.local/bin/phpr")" = "phpr stand-in" ] || fail "the link in bin does not start phpr"
[ "$(cat "$target/phpantom_lsp")" = "stand-in for the backend" ] || fail "the backend is not next to phpr"
[ -f "$target/typescript/lib/lib.d.ts" ] || fail "the TypeScript server is not installed"
[ ! -e "$target/install.sh" ] || fail "install.sh was copied into the installation"
entry="$home/.local/share/applications/io.github.pfitzer.PHPR.desktop"
grep -qx "Exec=$target/phpr %f" "$entry" || fail "the desktop entry does not start the installed program"
grep -qx "Icon=io.github.pfitzer.PHPR" "$entry" || fail "the desktop entry has no icon"
[ -f "$home/.local/share/icons/hicolor/scalable/apps/io.github.pfitzer.PHPR.svg" ] || fail "the icon is missing"

# --- installing again replaces what an older version left
echo old > "$target/leftover"
run_install >/dev/null || fail "installing again failed"
[ ! -e "$target/leftover" ] || fail "a file of the older installation is still there"

# --- a prefix that cannot be written into the entry is refused before anything changes
if (cd "$work/unpacked/$name" && HOME="$home" ./install.sh --prefix "$work/with space" >/dev/null 2>&1); then
    fail "a prefix with a space was accepted"
fi
[ ! -e "$work/with space" ] || fail "something was created for a refused prefix"

# --- uninstalling removes it all, and leaves foreign links alone
run_install --uninstall >/dev/null || fail "the uninstall failed"
[ ! -e "$target" ] && [ ! -e "$entry" ] && [ ! -e "$home/.local/bin/phpr" ] || fail "something is left"
mkdir -p "$home/.local/bin"
echo foreign > "$home/.local/bin/phpr"
run_install --uninstall >/dev/null
[ "$(cat "$home/.local/bin/phpr")" = foreign ] || fail "a file that is not ours was removed"
echo "ok"
