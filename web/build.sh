#!/usr/bin/env bash
# Build the offsed web app into one self-contained HTML file (default: dist/index.html).
# Needs the wasm32-unknown-unknown target and a wasm-bindgen CLI matching Cargo.lock:
#   rustup target add wasm32-unknown-unknown
#   cargo install wasm-bindgen-cli --version 0.2.130
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -p offsed-web --target wasm32-unknown-unknown --profile web ${EXTRA_CARGO_FLAGS:-}
wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section \
  --out-dir web/pkg target/wasm32-unknown-unknown/web/offsed_web.wasm
python3 web/bundle.py "${1:-dist/index.html}"
