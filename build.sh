#!/bin/sh
# Compile the scene engine to WebAssembly and put it next to the page.
set -eu
cd "$(dirname "$0")"
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/tulips.wasm web/tulips.wasm
ls -l web/tulips.wasm
