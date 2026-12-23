#!/usr/bin/env bash
# Build the spreadsheet engine and its view into editor/engine/: IronCalc, at the
# commits named in ironcalc.rev, with the changes in patches/ (see README.md). The
# first one is for the engine, and the second for the view: an older one, that is
# smaller and has all we need.
#
# Needs git, the wasm32-unknown-unknown target, a wasm-bindgen CLI matching the
# engine's Cargo.lock (cargo install wasm-bindgen-cli --version 0.2.130) and the
# packages of the editor (npm ci in editor/).
#
# IRONCALC=/some/folder builds a copy you are working on, as it is; VIEW_ONLY=1 then
# only takes over the view. WASM_OPT names a wasm-opt you have. Without it, on Linux
# the one of the Binaryen project is fetched; elsewhere that step is left out, and the
# engine works the same but is about a quarter larger.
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
  { read -r engine; read -r view; } < ironcalc.rev
  git -C "$src" init -q
  git -C "$src" fetch -q --depth 1 https://github.com/ironcalc/IronCalc "$engine" "$view"
  git -C "$src" checkout -q -f "$engine"
  git -C "$src" clean -fdq -e target
  git -C "$src" rm -rq webapp
  git -C "$src" checkout -q "$view" -- webapp
  git -C "$src" apply --whitespace=nowarn "$here"/patches/*.patch
fi

cd "$src"
view() {
  # TypeScript; editor/build.mjs bundles it
  rm -rf "$out/view"
  cp -r webapp/IronCalc/src "$out/view"
  find "$out/view" -name '*.stories.tsx' -delete
}
if [ -n "${VIEW_ONLY:-}" ]; then view; exit; fi

# As small as it gets without being slow: "s", not "z".
(
  cd bindings/wasm
  RUSTFLAGS="-C panic=abort -C opt-level=s -C codegen-units=1" \
    cargo build --release --locked --target wasm32-unknown-unknown --features xlsx ${EXTRA_CARGO_FLAGS:-}
)

rm -rf "$out"
mkdir -p "$out"
wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section \
  --out-dir "$out" "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/wasm.wasm"

if [ -z "${WASM_OPT:-}" ] && [ "$(uname -sm)" = "Linux x86_64" ]; then
  v=version_124
  sum=0290c3779fedf592b8da0ded3032ff55c41a2b7bfa2d6bf7b7bac6f0e6e28963
  WASM_OPT=$here/build/binaryen-$v/bin/wasm-opt
  if [ ! -x "$WASM_OPT" ]; then
    curl -fsSL -o "$here/build/binaryen.tar.gz" "https://github.com/WebAssembly/binaryen/releases/download/$v/binaryen-$v-x86_64-linux.tar.gz"
    echo "$sum  $here/build/binaryen.tar.gz" | sha256sum -c --quiet
    tar xzf "$here/build/binaryen.tar.gz" -C "$here/build"
  fi
fi
if [ -n "${WASM_OPT:-}" ]; then
  "$WASM_OPT" -O2 --all-features "$out/wasm_bg.wasm" -o "$out/wasm_bg.opt"
  mv "$out/wasm_bg.opt" "$out/wasm_bg.wasm"
fi

# the enums that belong to the engine's interface
"$tools/esbuild" bindings/wasm/types.ts --format=esm --log-level=warning > "$out/types.js"
echo 'export * from "./types.js";' >> "$out/wasm.js"
cp LICENSE-MIT LICENSE-Apache-2.0 "$out/"
view
ls -l "$out" | awk '{print $5, $9}'
