#!/usr/bin/env bash
# Put the libraries that offsed changes into engine/build, with these changes (see
# README.md):
#
#   ironcalc    the spreadsheet engine, at the commits named in ironcalc.rev: the first one
#               is for the engine, and the second for its view on web pages, an older one
#               that is smaller and has all we need
#   vello_cpu   what paints the documents of the program
#   epaint      what lays out the texts of its toolbars and dialogs
#
# Needs git and curl. What is there already stays, until its version or its patch changes;
# a link to a copy you are working on stays, too.
set -euo pipefail
cd "$(dirname "$0")"
here=$PWD
mkdir -p build

# made name version: whether this version is there already
made() { [ -L "build/$1" ] || [ "$(cat "build/$1.version" 2>/dev/null || true)" = "$2" ]; }
sum256() { if command -v sha256sum > /dev/null; then sha256sum; else shasum -a 256; fi | cut -d' ' -f1; }

version=$(cat ironcalc.rev patches/ironcalc.patch | git hash-object --stdin)
if ! made ironcalc "$version"; then
  src=$here/build/ironcalc
  mkdir -p "$src"
  { read -r engine; read -r view; } < ironcalc.rev
  git -C "$src" init -q
  # (Windows would change the ends of lines, and the patch would not fit)
  git -C "$src" config core.autocrlf false
  git -C "$src" fetch -q --depth 1 https://github.com/ironcalc/IronCalc "$engine" "$view"
  git -C "$src" checkout -q -f "$engine"
  git -C "$src" clean -fdq -e target
  git -C "$src" rm -rq webapp
  git -C "$src" checkout -q "$view" -- webapp
  git -C "$src" apply --whitespace=nowarn "$here/patches/ironcalc.patch"
  echo "$version" > build/ironcalc.version
fi

# library name version sum: from crates.io, with the changes in patches/name.patch
library() {
  local crate=$1-$2 version
  version=$({ echo "$crate"; cat "patches/$1.patch"; } | git hash-object --stdin)
  if made "$1" "$version"; then return; fi
  rm -rf "build/$1" "build/$crate"
  curl -fsSL -o "build/$crate.crate" "https://static.crates.io/crates/$1/$crate.crate"
  [ "$(sum256 < "build/$crate.crate")" = "$3" ] || { echo "this is not $crate: engine/build/$crate.crate" >&2; exit 1; }
  tar xzf "build/$crate.crate" -C build
  mv "build/$crate" "build/$1"
  # (git applies a patch only where it is not told to ignore the files)
  git -C "build/$1" init -q
  git -C "build/$1" config core.autocrlf false
  git -C "build/$1" apply "$here/patches/$1.patch"
  echo "$version" > "build/$1.version"
}
library vello_cpu 0.4.0 5d6b3db720c5d3aa8783cb1c042d8a77142df70bd0f742dc9005f6d6efe33ebf
library epaint 0.38.1 7e3c896059bf64a121101c8f6c2f45d067f95a8856e197f31a1b362c3e7380ba
