#!/usr/bin/env bash
# Build the spreadsheet engine and its view into editor/engine/: IronCalc, at the
# commit named in ironcalc.rev, with the changes in patches/ (see README.md).
#
# Needs git, the wasm32-unknown-unknown target, a wasm-bindgen CLI matching the
# engine's Cargo.lock (cargo install wasm-bindgen-cli --version 0.2.130) and the
# packages of the editor (npm ci in editor/).
#
# IRONCALC=/some/folder builds a copy you are working on, as it is; VIEW_ONLY=1 then
# only takes over the view. WASM_OPT names a wasm-opt you have; otherwise npx
# fetches one.
set -euo pipefail
cd "$(dirname "$0")"
here=$PWD
tools=$here/../editor/node_modules/.bin
out=$here/../editor/engine

if [ -n "${IRONCALC:-}" ]; then
  src=$IRONCALC
else
  src=$here/build/ironcalc
  mkdir -p "$src"
  git -C "$src" init -q
  git -C "$src" fetch -q --depth 1 https://github.com/ironcalc/IronCalc "$(cat ironcalc.rev)"
  git -C "$src" checkout -q -f FETCH_HEAD
  git -C "$src" clean -fdq
  git -C "$src" apply "$here"/patches/*.patch
fi

cd "$src"
view() {
  # TypeScript; editor/build.mjs bundles it
  rm -rf "$out/view"
  cp -r webapp/IronCalc/src "$out/view"
  find "$out/view" -name '*.stories.tsx' -delete
}
if [ -n "${VIEW_ONLY:-}" ]; then view; exit; fi

cargo build --release --locked --target wasm32-unknown-unknown \
  --manifest-path bindings/wasm/Cargo.toml --features xlsx ${EXTRA_CARGO_FLAGS:-}

rm -rf "$out"
mkdir -p "$out"
wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section \
  --out-dir "$out" "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/wasm.wasm"

${WASM_OPT:-npx --yes --package=binaryen@134.0.0 -- wasm-opt} -O3 --all-features "$out/wasm_bg.wasm" -o "$out/wasm_bg.opt"
mv "$out/wasm_bg.opt" "$out/wasm_bg.wasm"

# the enums that belong to the engine's interface
"$tools/esbuild" bindings/wasm/types.ts --format=esm --log-level=warning > "$out/types.js"
echo 'export * from "./types.js";' >> "$out/wasm.js"
cp LICENSE-MIT LICENSE-Apache-2.0 "$out/"
view
ls -l "$out" | awk '{print $5, $9}'
