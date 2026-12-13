#!/usr/bin/env bash
# Tests the release scripts (ticket #21) with stand-ins for the big files: the version rules, the
# ZIP, and the MSI, which is unpacked (administrative install, needs no rights) and compared with
# what was staged. Windows only; needs `wix` and Python.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }

# --- the version of a release
version="$("$root/scripts/release-version.sh")"
[ "$("$root/scripts/release-version.sh" "v$version")" = "$(printf 'version=%s\nprerelease=%s' "$version" "$(case "$version" in *-*) echo true;; *) echo false;; esac)")" ] \
    || fail "release-version.sh output for its own tag"
"$root/scripts/release-version.sh" "v9.9.9" >/dev/null 2>&1 && fail "a tag that is not the version was accepted"
"$root/scripts/release-version.sh" "$version" >/dev/null 2>&1 && fail "a tag without v was accepted"

# --- stand-ins for the build results
release="$work/release"
mkdir -p "$release/typescript/lib" "$release/typescript-linux-x64"
for file in phpr.exe phpantom_lsp.exe phpantom_lsp-linux-x86_64 phpr-wsl-watch-linux-x86_64 \
    typescript/tsc.exe typescript/lib/lib.d.ts typescript-linux-x64/tsc typescript-linux-x64/VERSION; do
    echo "stand-in for $file" > "$release/$file"
done
export PHPR_RELEASE_DIR="$release" PHPR_PACKAGE_DIR="$work/package"

# --- a missing part is reported, and nothing is built
rm "$release/phpr.exe"
if "$root/scripts/package-windows.sh" >/dev/null 2>"$work/err"; then fail "a missing phpr.exe was accepted"; fi
grep -q "phpr.exe" "$work/err" || fail "the missing file is not named"
echo "stand-in for phpr.exe" > "$release/phpr.exe"

# --- a version that is none
"$root/scripts/package-windows.sh" --version 1.x >/dev/null 2>&1 && fail "a bad version was accepted"

# --- a pre-release: the MSI gets the numeric part, the files the whole version
"$root/scripts/package-windows.sh" --version 3.4.5-alpha.2 >/dev/null 2>&1 || fail "packaging failed"
dist="$work/package/dist"
name="PHPR-3.4.5-alpha.2-windows-x64"
for file in "$name.zip" "$name.msi" SHA256SUMS.txt; do
    [ -f "$dist/$file" ] || fail "$file was not made"
done
(cd "$dist" && sha256sum --check --quiet SHA256SUMS.txt) || fail "the checksums do not match"
[ "$(wc -l < "$dist/SHA256SUMS.txt")" = 2 ] || fail "SHA256SUMS.txt should list the ZIP and the MSI"

# What is installed: the staged files, and nothing else.
(cd "$work/package/stage" && find . -type f | sort) > "$work/staged.txt"
[ "$(wc -l < "$work/staged.txt")" -ge 10 ] || fail "too few staged files"
grep -q "./THIRD_PARTY_NOTICES.md" "$work/staged.txt" || fail "the notices are not in the package"

python="python3"; "$python" -c "" 2>/dev/null || python="python"
"$python" - "$dist/$name.zip" "$name" "$work/staged.txt" <<'PY'
import sys, zipfile
archive, top, staged = sys.argv[1:4]
names = sorted(n for n in zipfile.ZipFile(archive).namelist() if not n.endswith("/"))
expected = sorted(f"{top}/{line.strip()[2:]}" for line in open(staged))
assert names == expected, f"ZIP differs from the staged files:\n{names}\n{expected}"
PY

msi="$(cygpath -w "$dist/$name.msi")"
target="$(cygpath -w "$work/extract")"
powershell -NoProfile -Command "\$p = Start-Process msiexec -ArgumentList '/a','$msi','/qn','TARGETDIR=$target' -Wait -PassThru -NoNewWindow; exit \$p.ExitCode" \
    || fail "msiexec could not unpack the MSI"
# The folder in the image depends on where the package installs (per user: LocalAppData\Programs).
installed="$(dirname "$(find "$work/extract" -name phpr.exe | head -n 1)")"
[ -d "$installed" ] || fail "phpr.exe is not in the unpacked MSI"
(cd "$installed" && find . -type f | sort) > "$work/installed.txt"
diff "$work/staged.txt" "$work/installed.txt" || fail "the MSI does not contain the staged files"

# The version of the MSI: the suffix is dropped.
wix msi decompile "$dist/$name.msi" -x "$work/decompiled" -o "$work/msi.wxs" >/dev/null
grep -q 'Version="3.4.5"' "$work/msi.wxs" || fail "the MSI version is not 3.4.5"
grep -q 'Name="PHPR"' "$work/msi.wxs" || fail "the Start menu entry is missing"
# No administrator rights: per user, with the registry entries under HKCU.
grep -q 'LocalAppDataFolder' "$work/msi.wxs" || fail "the MSI does not install into LocalAppData"
! grep -q 'Root="HKLM"' "$work/msi.wxs" || fail "the MSI writes to HKLM"
grep -q '<Shortcut' "$work/msi.wxs" || fail "the Start menu entry is missing"
echo "ok"
