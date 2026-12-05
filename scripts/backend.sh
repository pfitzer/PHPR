#!/usr/bin/env bash
# Builds the bundled language server backend (`phpantom_lsp`, ADR 0002) from the version pinned in
# `backend/Cargo.toml` with the dependency versions of `backend/Cargo.lock`, and installs it next
# to the PHPR executables (`target/debug`, `target/release`), where `phpr` looks for it.
#
# Usage: scripts/backend.sh [install|linux|path|version]
#   install  build (release) and copy the binary next to the PHPR executables (default)
#   linux    build static Linux x86_64 binaries for WSL projects in an Alpine container (needs
#            Docker) and copy them next to the PHPR executables: the language server
#            (phpantom_lsp-linux-x86_64) and the file watcher (phpr-wsl-watch-linux-x86_64)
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
watcher_name=phpr-wsl-watch-linux-x86_64

# Docker on Windows wants Windows paths.
mount_path() {
    if command -v cygpath >/dev/null; then cygpath -w "$1"; else echo "$1"; fi
}

# Runs a release build in the container, so that the binary needs no library of any distribution
# (static musl). Arguments: source directory, output directory, target volume, package, binary.
build_in_container() {
    # Git Bash must not rewrite the paths inside the container.
    MSYS_NO_PATHCONV=1 docker run --rm \
        -v "$(mount_path "$1"):/src:ro" \
        -v "$(mount_path "$2"):/out" \
        -v phpr-backend-registry:/usr/local/cargo/registry \
        -v "$3:/target" \
        -e CARGO_TARGET_DIR=/target \
        "$linux_image" sh -euc '
            apk add --no-cache musl-dev >/dev/null
            cargo build --release --locked --manifest-path /src/Cargo.toml -p "$1" --bin "$2"
            cp "/target/release/$2" "/out/$2"
        ' sh "$4" "$5"
}

# Copies a Linux binary next to the PHPR executables under its name.
install_linux() {
    for profile in debug release; do
        mkdir -p "$root/target/$profile"
        cp "$1" "$root/target/$profile/$2"
        echo "installed target/$profile/$2" >&2
    done
}

build_linux() {
    local out="$build_dir/linux-musl"
    mkdir -p "$out"
    echo "building phpantom_lsp $(version) for Linux in $linux_image" >&2
    build_in_container "$root/backend" "$out" phpr-backend-target phpantom_lsp phpantom_lsp
    install_linux "$out/phpantom_lsp" "$linux_name"
    echo "building the WSL file watcher in $linux_image" >&2
    build_in_container "$root" "$out" phpr-watcher-target phpr-project phpr-wsl-watch
    install_linux "$out/phpr-wsl-watch" "$watcher_name"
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
