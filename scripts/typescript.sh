#!/usr/bin/env bash
# Installs the bundled native TypeScript language server (ADR 0006) next to the PHPR executables
# (`target/debug/typescript`, `target/release/typescript`), where `phpr` looks for it.
#
# Usage: scripts/typescript.sh [install|linux|version]
#   linux    the same for the Linux x86_64 package, into `typescript-linux-x64/` (with a `VERSION`
#            file), which `phpr` installs into WSL distributions for projects there
#   install  download the pinned `@typescript/typescript-<platform>` package from npm, check its
#            integrity hash and copy `lib/` (the program and the standard library `.d.ts` files)
#            plus LICENSE and NOTICE.txt
#   version  print the pinned version
#
# Needs: npm (only to download), openssl, tar.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"

version=7.0.2

# The integrity hashes (`npm view @typescript/typescript-<platform>@<version> dist.integrity`).
integrity() {
    case "$1" in
        win32-x64) echo "sha512-0BQ3HkAHHlKLSp1qRvf3SUhGpGsDuhB/jgFw75guyqbxJqEaS0Cw/VFO8i2nHglJUzQCRtMMR/IBAKE3ETMC4g==" ;;
        win32-arm64) echo "sha512-Gyl1Vy6OsWesLzmq+EP0Fb7b4Nid5232AvcA2SFcdYreldpNtYFFofPjnt62y9hQy7VTaZp65ICJjuAQRaVcIQ==" ;;
        linux-x64) echo "sha512-EYdf2cNg7rgCWJnxCdJ+F3V39O8ihb37eHAu1LK8oAFizgTQbPOK7zHHXbPt8rX24COqODXeI3sIf0fCXG7H/A==" ;;
        linux-arm64) echo "sha512-Qh4eU4/y3yDjnfjjyPYihMj5/ODIlmt+Bzu17OI+fiSRDW57QmU5SiN63exPRNJPKUzcc1INa1NXdrJ+MqHjUQ==" ;;
        darwin-x64) echo "sha512-SZ9xZInqApNlNGc9s0W1VSsktYSOe9cFqNOIqmN1Gs8SmkjKZYFt017G4VwPxASInODuAdbTW7sXiFUf893RgA==" ;;
        darwin-arm64) echo "sha512-gowzar9MwS/aRWp6f3a4KUqzRjAZjOsmGNCM6LcTgXum+dBfgsBVMN+AgvOCCbguXyick6LJhpBszxMebJ8syA==" ;;
        *) echo "no pinned hash for $1" >&2; exit 1 ;;
    esac
}

platform() {
    local os arch
    case "$(uname -s)" in
        MINGW* | MSYS* | CYGWIN*) os=win32 ;;
        Darwin) os=darwin ;;
        Linux) os=linux ;;
        *) echo "unsupported system $(uname -s)" >&2; exit 1 ;;
    esac
    case "$(uname -m)" in
        x86_64 | AMD64) arch=x64 ;;
        arm64 | aarch64) arch=arm64 ;;
        *) echo "unsupported architecture $(uname -m)" >&2; exit 1 ;;
    esac
    echo "$os-$arch"
}

# Downloads and checks the package of `$1` and installs it to `typescript` (`$2`) in both
# profiles of `target/`.
install() {
    local plat tarball actual
    plat="$1"
    tmp="$(mktemp -d)"  # global: the trap runs after the function returns
    trap 'rm -rf "$tmp"' EXIT
    echo "downloading @typescript/typescript-$plat@$version" >&2
    (cd "$tmp" && npm pack "@typescript/typescript-$plat@$version" --silent >/dev/null)
    tarball="$(ls "$tmp"/*.tgz)"
    actual="sha512-$(openssl dgst -sha512 -binary "$tarball" | openssl base64 -A)"
    if [ "$actual" != "$(integrity "$plat")" ]; then
        echo "integrity check failed for $plat: $actual" >&2
        exit 1
    fi
    tar -xzf "$tarball" -C "$tmp"
    for profile in debug release; do
        local dest="$root/target/$profile/$2"
        rm -rf "$dest"
        mkdir -p "$dest"
        cp "$tmp"/package/lib/* "$dest/"
        cp "$tmp/package/LICENSE" "$tmp/package/NOTICE.txt" "$dest/"
        echo "$version" > "$dest/VERSION"
        echo "installed target/$profile/$2" >&2
    done
}

case "${1:-install}" in
    install) install "${TYPESCRIPT_PLATFORM:-$(platform)}" typescript ;;
    linux) install linux-x64 typescript-linux-x64 ;;
    version) echo "$version" ;;
    *) echo "usage: $0 [install|linux|version]" >&2; exit 2 ;;
esac
