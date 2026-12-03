#!/usr/bin/env bash
# Builds the bundled language server backend (`phpantom_lsp`, ADR 0002) from the version pinned in
# `backend/Cargo.toml` with the dependency versions of `backend/Cargo.lock`, and installs it next
# to the PHPR executables (`target/debug`, `target/release`), where `phpr` looks for it.
#
# Usage: scripts/backend.sh [install|path|version]
#   install  build (release) and copy the binary next to the PHPR executables (default)
#   path     print the path of the built binary
#   version  print the pinned version
#
# The build downloads the pinned `phpstorm-stubs` (hash-checked by `phpantom_lsp`'s `stubs.lock`).
# Set PHPANTOM_STUBS_DIR to an extracted phpstorm-stubs tree to build without network access
# for the stubs.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
build_dir="$root/target/backend-build"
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

case "${1:-install}" in
    install)
        build
        for profile in debug release; do
            mkdir -p "$root/target/$profile"
            cp "$build_dir/release/$exe" "$root/target/$profile/$exe"
            echo "installed target/$profile/$exe" >&2
        done
        ;;
    path) echo "$build_dir/release/$exe" ;;
    version) version ;;
    *) echo "usage: $0 [install|path|version]" >&2; exit 2 ;;
esac
