#!/usr/bin/env bash
# Builds the pinned language server (backend/) inside a WSL distribution that has Nix, without
# touching any project (ticket #83). Everything goes to ~/.cache/phpr-spike.
#
# Usage (inside WSL): build-backend.sh <path to the PHPR checkout>
set -euo pipefail
repo="$1"
work="$HOME/.cache/phpr-spike"
mkdir -p "$work/backend/src"
cp "$repo/backend/Cargo.toml" "$repo/backend/Cargo.lock" "$work/backend/"
cp "$repo/backend/src/lib.rs" "$work/backend/src/"
export RUSTUP_HOME="$work/rustup" CARGO_HOME="$work/cargo" CARGO_TARGET_DIR="$work/target"
nix --extra-experimental-features 'nix-command flakes' shell nixpkgs#rustup nixpkgs#gcc nixpkgs#curl -c bash -c "
  rustup toolchain install stable --profile minimal &&
  cargo +stable build --release --locked --manifest-path '$work/backend/Cargo.toml' -p phpantom_lsp --bin phpantom_lsp
"
echo "built $work/target/release/phpantom_lsp"
