#!/bin/sh
# Build a game's logic: sh games/build.sh GAME OUT.wasm (games/GAME; its converter keeps the result and writes it into
# the pak).
set -e
[ $# = 2 ] || { echo "usage: sh games/build.sh GAME OUT.wasm" >&2; exit 1; }
out=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
cd "$(dirname "$0")/.."
name=$(sed -n 's/^name = "\(.*\)"/\1/p' "games/$1/Cargo.toml" | head -1)
rustup target add wasm32-wasip1 >/dev/null 2>&1 || true
# (no path of this computer in what is published)
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~" \
    cargo build --profile dist --target wasm32-wasip1 -p "$name"
cp "${CARGO_TARGET_DIR:-target}/wasm32-wasip1/dist/$name.wasm" "$out"
