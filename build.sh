#!/bin/sh
set -eu
cd "$(dirname "$0")"
rustup target add wasm32-wasip2
cargo build --release --target wasm32-wasip2
mkdir -p dist
cp target/wasm32-wasip2/release/openidea_github_plus.wasm dist/plugin.wasm
echo "dist/plugin.wasm"
