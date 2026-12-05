#!/usr/bin/env bash
# Builds the bundled language server backend (`phpantom_lsp`, ADR 0002) from the version pinned in
# `backend/Cargo.toml` with the dependency versions of `backend/Cargo.lock`, and installs it next
# to the PHPR executables (`target/debug`, `target/release`), where `phpr` looks for it.
#
# Usage: scripts/backend.sh [install|linux|path|version]
#   install  build (release) and copy the binary next to the PHPR executables (default)
#   linux    build a static Linux x86_64 binary in an Alpine container (needs Docker) and copy it
#            next to the PHPR executables as phpantom_lsp-linux-x86_64, for WSL projects
#   path     print the path of the built binary
#   version  print the pinned version
#
# The build downloads the pinned `phpstorm-stubs` (hash-checked by `phpantom_lsp`'s `stubs.lock`).
# Set PHPANTOM_STUBS_DIR to an extracted phpstorm-stubs tree to build without network access
# for the stubs.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
build_dir="$root/backend/target"
exe=phpantom_lsp
case "$(uname -s)" in MINGW* | MSYS* | CYGWIN*) exe=phpantom_lsp.exe ;; esac

version() {
    sed -n 's/^phpantom_lsp = .*version = "=\([0-9][^"]*\)".*/\1/p' "$root/backend/Cargo.toml"
}

build() {
    local pinned
    pinned="$(version)"
    [ -n "$pinned" ] || { echo "no pinned version in backend/Cargo.toml" >&2; exit 1; }
    echo "building phpantom_lsp $pinned" >&2
    CARGO_TARGET_DIR="$build_dir" cargo build --release --locked \
        --manifest-path "$root/backend/Cargo.toml" -p phpantom_lsp --bin phpantom_lsp
}

# The compiler image of the Linux build.
linux_image="rust:1.100-alpine"
linux_name=phpantom_lsp-linux-x86_64

# Builds in a container, so that the binary needs no library of any distribution (static musl).
build_linux() {
    local source="$root/backend" out="$build_dir/linux-musl"
    mkdir -p "$out"
    local out_mount="$out"
    # Docker on Windows wants Windows paths, and Git Bash must not rewrite the container paths.
    if command -v cygpath >/dev/null; then
        source="$(cygpath -w "$source")"
        out_mount="$(cygpath -w "$out")"
    fi
    echo "building phpantom_lsp $(version) for Linux in $linux_image" >&2
    MSYS_NO_PATHCONV=1 docker run --rm         -v "$source:/src:ro"         -v "$out_mount:/out"         -v phpr-backend-registry:/usr/local/cargo/registry         -v phpr-backend-target:/target         -e CARGO_TARGET_DIR=/target         "$linux_image" sh -euc '
            apk add --no-cache musl-dev >/dev/null
            cargo build --release --locked --manifest-path /src/Cargo.toml                 -p phpantom_lsp --bin phpantom_lsp
            cp /target/release/phpantom_lsp /out/phpantom_lsp
        '
    for profile in debug release; do
        mkdir -p "$root/target/$profile"
        cp "$out/phpantom_lsp" "$root/target/$profile/$linux_name"
        echo "installed target/$profile/$linux_name" >&2
    done
}

case "${1:-install}" in
    install)
        build
        for profile in debug release; do
            mkdir -p "$root/target/$profile"
            cp "$build_dir/release/$exe" "$root/target/$profile/$exe"
            echo "installed target/$profile/$exe" >&2
        done
        ;;
    linux) build_linux ;;
    path) echo "$build_dir/release/$exe" ;;
    version) version ;;
    *) echo "usage: $0 [install|linux|path|version]" >&2; exit 2 ;;
esac
